//! The universe: worlds in a tree, each with its own laws and its own slice of the budget.
//! Visitors from other players live in whichever world they joined and are charged to it.

use gm_governor::{BudgetError, BudgetId, BudgetTree, Quota};
use gm_laws::{HardLimits, LawRanges, Laws, Violation};
use gm_math::WorldPos;
use gm_physics::{Body, Controls, Handling};
use std::collections::{BTreeMap, HashMap};

/// A world handle. Same as its budget node.
pub type WorldId = BudgetId;

/// What one visitor costs the world they're in.
const VISITOR_MEMORY: u64 = 1 << 20;

/// A ship flown by a visiting player. The host simulates it from their controls.
pub struct RemoteShip {
    pub name: String,
    pub ship: Body,
    pub controls: Controls,
}

/// One world: laws, the ranges its parent allows, the local player's ship, and visitors.
pub struct World {
    pub name: String,
    /// Stable id used on the network.
    pub net_id: u32,
    pub laws: Laws,
    pub ranges: LawRanges,
    pub limits: HardLimits,
    pub ship: Body,
    pub visitors: BTreeMap<u32, RemoteShip>,
    pub violations: HashMap<Violation, u64>,
}

/// All worlds and their budgets.
pub struct Universe {
    budgets: BudgetTree,
    root: WorldId,
    worlds: HashMap<WorldId, World>,
    next_number: u32,
}

impl Universe {
    /// A universe with one root world sized like a modest PC.
    pub fn new() -> Self {
        let root_quota = Quota {
            cpu_fuel_per_tick: 10_000_000,
            memory_bytes: 4 << 30,
            entities: 1_000_000,
            child_worlds: 64,
            remaining_depth: 8,
        };
        let (budgets, root) = BudgetTree::new("universe", root_quota);
        let mut worlds = HashMap::new();
        worlds.insert(
            root,
            new_world(
                "universe",
                0,
                Laws::realistic_space(),
                LawRanges::everything(),
            ),
        );
        Self {
            budgets,
            root,
            worlds,
            next_number: 1,
        }
    }

    pub fn root(&self) -> WorldId {
        self.root
    }

    pub fn world(&self, id: WorldId) -> Option<&World> {
        self.worlds.get(&id)
    }

    pub fn world_mut(&mut self, id: WorldId) -> Option<&mut World> {
        self.worlds.get_mut(&id)
    }

    pub fn exists(&self, id: WorldId) -> bool {
        self.worlds.contains_key(&id)
    }

    /// Finds a world by its network id.
    pub fn by_net_id(&self, net_id: u32) -> Option<WorldId> {
        self.worlds
            .iter()
            .find(|(_, w)| w.net_id == net_id)
            .map(|(id, _)| *id)
    }

    /// Depth-first list of (world, depth) for drawing the tree.
    pub fn walk(&self) -> Vec<(WorldId, usize)> {
        let mut out = Vec::new();
        let mut stack = vec![(self.root, 0)];
        while let Some((id, depth)) = stack.pop() {
            out.push((id, depth));
            let mut kids = self.budgets.children(id);
            kids.reverse();
            stack.extend(kids.into_iter().map(|k| (k, depth + 1)));
        }
        out
    }

    /// Fraction of this world's child-world slots in use, if it has any.
    pub fn slots_used_fraction(&self, id: WorldId) -> Option<f32> {
        let q = self.budgets.quota(id)?;
        let free = self.budgets.available(id).ok()?;
        (q.child_worlds > 0).then(|| 1.0 - free.child_worlds as f32 / q.child_worlds as f32)
    }

    /// Adds a child world with half of the parent's free child slots and inherited laws.
    pub fn add_child(&mut self, parent: WorldId) -> Result<WorldId, BudgetError> {
        let free = self.budgets.available(parent)?;
        let want = Quota {
            cpu_fuel_per_tick: free.cpu_fuel_per_tick / 4,
            memory_bytes: free.memory_bytes / 4,
            entities: free.entities / 4,
            child_worlds: free.child_worlds.saturating_sub(1) / 2,
            remaining_depth: u32::MAX,
        };
        let name = format!("world {}", self.next_number);
        let id = self.budgets.carve_child(parent, name.clone(), want)?;
        let net_id = self.next_number;
        self.next_number += 1;
        let parent_world = &self.worlds[&parent];
        let ranges = parent_world.ranges.for_child(&parent_world.laws);
        let mut laws = parent_world.laws;
        laws.clamp_to(&ranges);
        self.worlds
            .insert(id, new_world(&name, net_id, laws, ranges));
        let _ = self.budgets.charge(id, 1024, 1); // the local ship
        Ok(id)
    }

    /// Deletes a world and everything inside it. Visitors in those worlds are moved to the
    /// root world. Returns how many worlds went.
    pub fn remove(&mut self, id: WorldId) -> Result<usize, BudgetError> {
        let mut doomed = vec![id];
        let mut i = 0;
        while i < doomed.len() {
            doomed.extend(self.budgets.children(doomed[i]));
            i += 1;
        }
        let n = self.budgets.remove(id)?;
        let mut displaced = Vec::new();
        for d in doomed {
            if let Some(w) = self.worlds.remove(&d) {
                displaced.extend(w.visitors);
            }
        }
        let root = self.root;
        for (vid, mut v) in displaced {
            if self.budgets.charge(root, VISITOR_MEMORY, 1).is_ok() {
                v.ship = spawn_ship(vid);
                if let Some(w) = self.worlds.get_mut(&root) {
                    w.visitors.insert(vid, v);
                }
            }
        }
        Ok(n)
    }

    /// Adds a visiting player to `world`, charging them to its budget.
    pub fn add_visitor(
        &mut self,
        world: WorldId,
        id: u32,
        name: String,
    ) -> Result<(), BudgetError> {
        if !self.worlds.contains_key(&world) {
            return Err(BudgetError::NotFound);
        }
        self.budgets.charge(world, VISITOR_MEMORY, 1)?;
        if let Some(w) = self.worlds.get_mut(&world) {
            w.visitors.insert(
                id,
                RemoteShip {
                    name,
                    ship: spawn_ship(id),
                    controls: Controls::default(),
                },
            );
        }
        Ok(())
    }

    /// Which world a visitor is in.
    pub fn visitor_world(&self, id: u32) -> Option<WorldId> {
        self.worlds
            .iter()
            .find(|(_, w)| w.visitors.contains_key(&id))
            .map(|(wid, _)| *wid)
    }

    /// Removes a visitor and refunds their world. Returns whether they were found.
    pub fn remove_visitor(&mut self, id: u32) -> bool {
        let Some(world) = self.visitor_world(id) else {
            return false;
        };
        if let Some(w) = self.worlds.get_mut(&world) {
            w.visitors.remove(&id);
        }
        self.budgets.refund(world, VISITOR_MEMORY, 1);
        true
    }

    /// Moves a visitor to another world, if it has room.
    pub fn move_visitor(&mut self, id: u32, to: WorldId) -> Result<(), BudgetError> {
        let from = self.visitor_world(id).ok_or(BudgetError::NotFound)?;
        if from == to {
            return Ok(());
        }
        if !self.worlds.contains_key(&to) {
            return Err(BudgetError::NotFound);
        }
        self.budgets.charge(to, VISITOR_MEMORY, 1)?;
        let mut v = self
            .worlds
            .get_mut(&from)
            .and_then(|w| w.visitors.remove(&id))
            .ok_or(BudgetError::NotFound)?;
        self.budgets.refund(from, VISITOR_MEMORY, 1);
        v.ship = spawn_ship(id);
        if let Some(w) = self.worlds.get_mut(&to) {
            w.visitors.insert(id, v);
        }
        Ok(())
    }

    /// Sets a visitor's latest controls.
    pub fn set_visitor_controls(&mut self, id: u32, controls: Controls) {
        for w in self.worlds.values_mut() {
            if let Some(v) = w.visitors.get_mut(&id) {
                v.controls = controls;
                return;
            }
        }
    }

    /// Moves every visitor's ship one tick under its world's laws. Any world with a visitor
    /// in it is active, even if the local player is elsewhere.
    pub fn step_visitors(&mut self, dt: f64) {
        for w in self.worlds.values_mut() {
            for v in w.visitors.values_mut() {
                let input =
                    gm_physics::pilot(&mut v.ship, &w.laws, &v.controls, &Handling::default(), dt);
                for violation in gm_physics::step(&mut v.ship, &w.laws, &w.limits, input, dt) {
                    *w.violations.entry(violation).or_insert(0) += 1;
                }
            }
        }
    }

    /// Total visitors across all worlds.
    pub fn visitor_count(&self) -> usize {
        self.worlds.values().map(|w| w.visitors.len()).sum()
    }
}

/// Where a visitor's ship appears: spread out near the origin so ships don't overlap.
fn spawn_ship(id: u32) -> Body {
    let offset = 25.0 * ((id % 16) as f64 + 1.0);
    let mut ship = Body::at(WorldPos::from_metres([offset, 0.0, 0.0]).unwrap_or(WorldPos::ORIGIN));
    ship.orientation = glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    ship
}

fn new_world(name: &str, net_id: u32, laws: Laws, ranges: LawRanges) -> World {
    let mut ship = Body::at(WorldPos::ORIGIN);
    ship.orientation = glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    World {
        name: name.to_string(),
        net_id,
        laws,
        ranges,
        limits: HardLimits::default(),
        ship,
        visitors: BTreeMap::new(),
        violations: HashMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_inherit_a_lower_speed_limit() {
        let mut u = Universe::new();
        let root = u.root();
        u.world_mut(root).unwrap().laws = Laws::arcade_2d();
        let child = u.add_child(root).unwrap();
        let c = u.world(child).unwrap();
        assert!(c.laws.speed_limit <= Laws::arcade_2d().speed_limit);
    }

    #[test]
    fn deleting_removes_the_whole_subtree() {
        let mut u = Universe::new();
        let a = u.add_child(u.root()).unwrap();
        let b = u.add_child(a).unwrap();
        assert_eq!(u.remove(a).unwrap(), 2);
        assert!(!u.exists(a) && !u.exists(b));
        assert_eq!(u.walk().len(), 1);
    }

    #[test]
    fn nesting_runs_out_gracefully() {
        let mut u = Universe::new();
        let mut cur = u.root();
        let mut made = 0;
        while let Ok(c) = u.add_child(cur) {
            cur = c;
            made += 1;
            assert!(made < 100);
        }
        assert!(made >= 3);
    }

    #[test]
    fn net_ids_are_unique_and_findable() {
        let mut u = Universe::new();
        let a = u.add_child(u.root()).unwrap();
        let b = u.add_child(u.root()).unwrap();
        let na = u.world(a).unwrap().net_id;
        let nb = u.world(b).unwrap().net_id;
        assert_ne!(na, nb);
        assert_eq!(u.by_net_id(na), Some(a));
        assert_eq!(u.by_net_id(0), Some(u.root()));
    }

    #[test]
    fn visitors_fly_under_the_host_world_laws() {
        let mut u = Universe::new();
        let root = u.root();
        u.world_mut(root).unwrap().laws = Laws::arcade_2d();
        u.add_visitor(root, 7, "guest".into()).unwrap();
        u.set_visitor_controls(
            7,
            Controls {
                thrust: 1.0,
                pitch: 1.0,
                ..Default::default()
            },
        );
        for _ in 0..600 {
            u.step_visitors(1.0 / 60.0);
        }
        let v = &u.world(root).unwrap().visitors[&7];
        // 2D host world: the visitor can't climb or exceed the host's speed limit.
        assert_eq!(v.ship.pos.offset_from(&WorldPos::ORIGIN)[2], 0.0);
        assert!(v.ship.vel.length() <= Laws::arcade_2d().speed_limit + 1e-9);
    }

    #[test]
    fn deleting_a_world_moves_its_visitors_home() {
        let mut u = Universe::new();
        let a = u.add_child(u.root()).unwrap();
        u.add_visitor(a, 3, "guest".into()).unwrap();
        u.remove(a).unwrap();
        assert_eq!(u.visitor_world(3), Some(u.root()));
        assert!(u.remove_visitor(3));
        assert_eq!(u.visitor_count(), 0);
    }

    #[test]
    fn moving_and_removing_visitors_keeps_budgets_balanced() {
        let mut u = Universe::new();
        let a = u.add_child(u.root()).unwrap();
        u.add_visitor(u.root(), 1, "one".into()).unwrap();
        u.move_visitor(1, a).unwrap();
        assert_eq!(u.visitor_world(1), Some(a));
        assert!(u.remove_visitor(1));
        assert!(!u.remove_visitor(1));
        // The child's whole budget is free again, so it can still be deleted cleanly.
        assert_eq!(u.remove(a).unwrap(), 1);
    }
}
