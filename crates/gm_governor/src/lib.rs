//! The governor: conservation of budget.
//!
//! Every world is a node in a tree. A child world can only be created by carving quota out of
//! its parent, so the children never add up to more than the parent and the root equals what
//! the machine has. Anything that asks for too much gets a typed error, never a panic.
//!
//! This starter version uses plain `&mut` access. The full plan moves charge and refund to
//! lock-free atomics and adds world states, recipes and the pressure controller.

use std::fmt;

/// Resource allowance for one world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Quota {
    /// Guest instruction fuel per tick.
    pub cpu_fuel_per_tick: u64,
    /// Bytes of memory.
    pub memory_bytes: u64,
    /// Live entities.
    pub entities: u64,
    /// How many worlds may exist below this one, at any depth.
    pub child_worlds: u64,
    /// How many more levels of nesting are allowed below this one.
    pub remaining_depth: u32,
}

/// Handle to a budget node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BudgetId(usize);

/// Why a budget request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetError {
    /// The parent doesn't have enough of this resource left.
    Insufficient(&'static str),
    /// No more nesting is allowed here.
    TooDeep,
    /// The world was deleted or never existed.
    NotFound,
    /// The root can't be removed.
    IsRoot,
}

impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BudgetError::Insufficient(what) => write!(f, "not enough {what} left in the parent"),
            BudgetError::TooDeep => write!(f, "no more nesting allowed here"),
            BudgetError::NotFound => write!(f, "that world no longer exists"),
            BudgetError::IsRoot => write!(f, "the root world can't be removed"),
        }
    }
}

impl std::error::Error for BudgetError {}

#[derive(Clone, Debug)]
struct Node {
    name: String,
    parent: Option<usize>,
    children: Vec<usize>,
    quota: Quota,
    used_memory: u64,
    used_entities: u64,
    /// Quota handed to children (including the slot each child itself takes).
    carved: Quota,
    alive: bool,
}

/// The tree of world budgets.
#[derive(Clone, Debug)]
pub struct BudgetTree {
    nodes: Vec<Node>,
}

impl BudgetTree {
    /// Creates a tree whose root owns `root` (normally measured from the hardware).
    pub fn new(name: impl Into<String>, root: Quota) -> (Self, BudgetId) {
        let node = Node {
            name: name.into(),
            parent: None,
            children: Vec::new(),
            quota: root,
            used_memory: 0,
            used_entities: 0,
            carved: Quota::default(),
            alive: true,
        };
        (Self { nodes: vec![node] }, BudgetId(0))
    }

    fn node(&self, id: BudgetId) -> Result<&Node, BudgetError> {
        self.nodes
            .get(id.0)
            .filter(|n| n.alive)
            .ok_or(BudgetError::NotFound)
    }

    /// What is still free in this world, after its own use and what it gave its children.
    pub fn available(&self, id: BudgetId) -> Result<Quota, BudgetError> {
        let n = self.node(id)?;
        Ok(Quota {
            cpu_fuel_per_tick: n.quota.cpu_fuel_per_tick - n.carved.cpu_fuel_per_tick,
            memory_bytes: n.quota.memory_bytes - n.carved.memory_bytes - n.used_memory,
            entities: n.quota.entities - n.carved.entities - n.used_entities,
            child_worlds: n.quota.child_worlds - n.carved.child_worlds,
            remaining_depth: n.quota.remaining_depth,
        })
    }

    /// Carves a child world out of `parent`. The child's depth is always at least one less
    /// than the parent's, and it takes one of the parent's child-world slots plus its own.
    pub fn carve_child(
        &mut self,
        parent: BudgetId,
        name: impl Into<String>,
        mut want: Quota,
    ) -> Result<BudgetId, BudgetError> {
        let free = self.available(parent)?;
        if free.remaining_depth == 0 {
            return Err(BudgetError::TooDeep);
        }
        want.remaining_depth = want.remaining_depth.min(free.remaining_depth - 1);
        let slots = want
            .child_worlds
            .checked_add(1)
            .ok_or(BudgetError::Insufficient("child world slots"))?;
        if slots > free.child_worlds {
            return Err(BudgetError::Insufficient("child world slots"));
        }
        if want.cpu_fuel_per_tick > free.cpu_fuel_per_tick {
            return Err(BudgetError::Insufficient("cpu fuel"));
        }
        if want.memory_bytes > free.memory_bytes {
            return Err(BudgetError::Insufficient("memory"));
        }
        if want.entities > free.entities {
            return Err(BudgetError::Insufficient("entities"));
        }
        let id = self.nodes.len();
        let p = &mut self.nodes[parent.0];
        p.carved.cpu_fuel_per_tick += want.cpu_fuel_per_tick;
        p.carved.memory_bytes += want.memory_bytes;
        p.carved.entities += want.entities;
        p.carved.child_worlds += slots;
        p.children.push(id);
        self.nodes.push(Node {
            name: name.into(),
            parent: Some(parent.0),
            children: Vec::new(),
            quota: want,
            used_memory: 0,
            used_entities: 0,
            carved: Quota::default(),
            alive: true,
        });
        Ok(BudgetId(id))
    }

    /// Charges memory and entities to a world.
    pub fn charge(
        &mut self,
        id: BudgetId,
        memory_bytes: u64,
        entities: u64,
    ) -> Result<(), BudgetError> {
        let free = self.available(id)?;
        if memory_bytes > free.memory_bytes {
            return Err(BudgetError::Insufficient("memory"));
        }
        if entities > free.entities {
            return Err(BudgetError::Insufficient("entities"));
        }
        let n = &mut self.nodes[id.0];
        n.used_memory += memory_bytes;
        n.used_entities += entities;
        Ok(())
    }

    /// Gives memory and entities back.
    pub fn refund(&mut self, id: BudgetId, memory_bytes: u64, entities: u64) {
        if let Some(n) = self.nodes.get_mut(id.0).filter(|n| n.alive) {
            n.used_memory = n.used_memory.saturating_sub(memory_bytes);
            n.used_entities = n.used_entities.saturating_sub(entities);
        }
    }

    /// Removes a world and everything inside it, returning its whole quota to the parent.
    /// Returns how many worlds were removed.
    pub fn remove(&mut self, id: BudgetId) -> Result<usize, BudgetError> {
        let parent = self.node(id)?.parent.ok_or(BudgetError::IsRoot)?;
        let q = self.nodes[id.0].quota;
        let p = &mut self.nodes[parent];
        p.carved.cpu_fuel_per_tick -= q.cpu_fuel_per_tick;
        p.carved.memory_bytes -= q.memory_bytes;
        p.carved.entities -= q.entities;
        p.carved.child_worlds -= q.child_worlds + 1;
        p.children.retain(|&c| c != id.0);
        let mut removed = 0;
        let mut stack = vec![id.0];
        while let Some(i) = stack.pop() {
            let n = &mut self.nodes[i];
            n.alive = false;
            removed += 1;
            stack.append(&mut n.children);
        }
        Ok(removed)
    }

    /// Direct children of a world.
    pub fn children(&self, id: BudgetId) -> Vec<BudgetId> {
        self.node(id)
            .map(|n| n.children.iter().map(|&c| BudgetId(c)).collect())
            .unwrap_or_default()
    }

    /// The world's name.
    pub fn name(&self, id: BudgetId) -> Option<&str> {
        self.node(id).ok().map(|n| n.name.as_str())
    }

    /// The world's own quota.
    pub fn quota(&self, id: BudgetId) -> Option<Quota> {
        self.node(id).ok().map(|n| n.quota)
    }

    /// The parent world, if any.
    pub fn parent(&self, id: BudgetId) -> Option<BudgetId> {
        self.node(id).ok().and_then(|n| n.parent.map(BudgetId))
    }

    /// Whether the world still exists.
    pub fn exists(&self, id: BudgetId) -> bool {
        self.node(id).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_quota() -> Quota {
        Quota {
            cpu_fuel_per_tick: 1_000_000,
            memory_bytes: 1 << 30,
            entities: 100_000,
            child_worlds: 1_000,
            remaining_depth: 16,
        }
    }

    fn small() -> Quota {
        Quota {
            cpu_fuel_per_tick: 10,
            memory_bytes: 1024,
            entities: 10,
            child_worlds: 0,
            remaining_depth: 0,
        }
    }

    #[test]
    fn children_never_exceed_parent() {
        let (mut t, root) = BudgetTree::new("root", root_quota());
        let mut made = 0u64;
        while t.carve_child(root, "child", small()).is_ok() {
            made += 1;
            assert!(made <= 1_000, "made more children than slots");
        }
        assert_eq!(made, 1_000);
        assert_eq!(t.available(root).unwrap().child_worlds, 0);
    }

    #[test]
    fn deep_recursion_stops_at_the_depth_limit() {
        let (mut t, root) = BudgetTree::new("root", root_quota());
        let mut cur = root;
        let mut depth = 0;
        loop {
            let want = Quota {
                child_worlds: t.available(cur).unwrap().child_worlds.saturating_sub(1),
                remaining_depth: u32::MAX,
                ..small()
            };
            match t.carve_child(cur, "nested", want) {
                Ok(c) => {
                    cur = c;
                    depth += 1;
                }
                Err(e) => {
                    assert_eq!(e, BudgetError::TooDeep);
                    break;
                }
            }
            assert!(depth <= 10_000);
        }
        assert_eq!(depth, 16);
    }

    #[test]
    fn a_runaway_spawner_hits_the_walls() {
        // Every world tries to spawn as many children as it can, 10000 times over.
        let (mut t, root) = BudgetTree::new("root", root_quota());
        let mut frontier = vec![root];
        let mut attempts = 0;
        let mut created = 0u64;
        while let Some(w) = frontier.pop() {
            for _ in 0..4 {
                attempts += 1;
                if attempts > 10_000 {
                    break;
                }
                let want = Quota {
                    child_worlds: t.available(w).unwrap().child_worlds / 8,
                    remaining_depth: u32::MAX,
                    ..small()
                };
                if let Ok(c) = t.carve_child(w, "spawn", want) {
                    created += 1;
                    frontier.push(c);
                }
            }
        }
        assert!(created <= root_quota().child_worlds);
        let free = t.available(root).unwrap();
        assert!(free.memory_bytes <= root_quota().memory_bytes);
    }

    #[test]
    fn removing_a_world_refunds_its_whole_subtree() {
        let (mut t, root) = BudgetTree::new("root", root_quota());
        let before = t.available(root).unwrap();
        let a = t
            .carve_child(
                root,
                "a",
                Quota {
                    child_worlds: 5,
                    remaining_depth: 4,
                    ..small()
                },
            )
            .unwrap();
        let b = t.carve_child(a, "b", small()).unwrap();
        t.charge(b, 100, 1).unwrap();
        assert_eq!(t.remove(a).unwrap(), 2);
        assert!(!t.exists(a) && !t.exists(b));
        assert_eq!(t.available(root).unwrap(), before);
        assert_eq!(t.remove(root), Err(BudgetError::IsRoot));
    }

    #[test]
    fn charging_beyond_quota_is_refused() {
        let (mut t, root) = BudgetTree::new("root", root_quota());
        let w = t.carve_child(root, "w", small()).unwrap();
        assert!(t.charge(w, 1024, 10).is_ok());
        assert_eq!(t.charge(w, 1, 0), Err(BudgetError::Insufficient("memory")));
        t.refund(w, 1024, 10);
        assert!(t.charge(w, 1, 1).is_ok());
    }
}
