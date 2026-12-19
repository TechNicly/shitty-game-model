//! The universe: worlds in a tree, each with its own laws and its own slice of the budget.

use gm_governor::{BudgetError, BudgetId, BudgetTree, Quota};
use gm_laws::{HardLimits, LawRanges, Laws, Violation};
use gm_math::WorldPos;
use gm_physics::Body;
use std::collections::HashMap;

/// A world handle. Same as its budget node.
pub type WorldId = BudgetId;

/// One world: laws, the ranges its parent allows, and a ship to fly around.
pub struct World {
    pub name: String,
    pub laws: Laws,
    pub ranges: LawRanges,
    pub limits: HardLimits,
    pub ship: Body,
    pub heading: f64,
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
            new_world("universe", Laws::realistic_space(), LawRanges::everything()),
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

    pub fn name(&self, id: WorldId) -> Option<&str> {
        self.worlds.get(&id).map(|w| w.name.as_str())
    }

    pub fn exists(&self, id: WorldId) -> bool {
        self.worlds.contains_key(&id)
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
        self.next_number += 1;
        let parent_world = &self.worlds[&parent];
        let ranges = parent_world.ranges.for_child(&parent_world.laws);
        let mut laws = parent_world.laws;
        laws.clamp_to(&ranges);
        self.worlds.insert(id, new_world(&name, laws, ranges));
        let _ = self.budgets.charge(id, 1024, 1); // the ship
        Ok(id)
    }

    /// Deletes a world and everything inside it. Returns how many worlds went.
    pub fn remove(&mut self, id: WorldId) -> Result<usize, BudgetError> {
        let mut doomed = vec![id];
        let mut i = 0;
        while i < doomed.len() {
            doomed.extend(self.budgets.children(doomed[i]));
            i += 1;
        }
        let n = self.budgets.remove(id)?;
        for d in doomed {
            self.worlds.remove(&d);
        }
        Ok(n)
    }
}

fn new_world(name: &str, laws: Laws, ranges: LawRanges) -> World {
    World {
        name: name.to_string(),
        laws,
        ranges,
        limits: HardLimits::default(),
        ship: Body::at(WorldPos::ORIGIN),
        heading: std::f64::consts::FRAC_PI_2,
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
}
