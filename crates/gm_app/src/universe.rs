//! The universe: worlds in a tree, each with its own laws, its own generated content and its
//! own slice of the budget. Visitors from other players live in whichever world they joined
//! and are charged to it.

use crate::actors::{self, Actor, ACTOR_RADIUS, MAX_ACTORS};
use glam::DVec3;
use gm_governor::{BudgetError, BudgetId, BudgetTree, Quota};
use gm_laws::{traits, HardLimits, LawRanges, Laws, Violation};
use gm_math::WorldPos;
use gm_model::intent::Place;
use gm_model::{next_seed, WorldSpec, EXAMPLES};
use gm_physics::{Body, Controls, Handling};
use gm_worldgen::{generate, Content};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A world handle. Same as its budget node.
pub type WorldId = BudgetId;

/// How many loose rocks each world gets, so its laws are visible.
pub const PROPS: usize = 18;
/// Collision radius of a ship in metres.
pub const SHIP_RADIUS: f64 = 3.0;
/// Collision radius of a loose rock in metres.
pub const PROP_RADIUS: f64 = 2.0;

/// What one visitor costs the world they're in.
const VISITOR_MEMORY: u64 = 1 << 20;

/// A ship flown by a visiting player. The host simulates it from their controls.
pub struct RemoteShip {
    pub name: String,
    pub ship: Body,
    pub controls: Controls,
}

/// One world.
pub struct World {
    pub name: String,
    /// Stable id used on the network.
    pub net_id: u32,
    /// Traits plus content recipe: the whole description of the world.
    pub spec: WorldSpec,
    /// True once someone has fine-tuned the laws by hand on top of the traits.
    pub custom: bool,
    pub laws: Laws,
    pub ranges: LawRanges,
    pub limits: HardLimits,
    /// Solid content, regenerated from `spec.recipe` whenever it changes.
    pub content: Arc<Content>,
    pub ship: Body,
    /// Loose rocks that obey the world's laws.
    pub props: Vec<Body>,
    /// Things the player asked for by name.
    pub actors: Vec<Actor>,
    /// Counts spawns, so each batch wanders differently.
    spawned: u64,
    /// The player asked to fly: gravity doesn't pull their ship, and they get flight controls.
    pub fly: bool,
    /// A game being played here, if any.
    pub game: Option<GameRun>,
    /// Talk and fire presses waiting for the next tick.
    game_input: gm_game::Input,
    pub visitors: BTreeMap<u32, RemoteShip>,
    pub violations: HashMap<Violation, u64>,
}

/// Everything a request can change in a world, for undo.
#[derive(Clone)]
pub struct WorldState {
    spec: WorldSpec,
    custom: bool,
    laws: Laws,
    ship: Body,
    actors: Vec<Actor>,
    fly: bool,
    game: Option<GameRun>,
}

/// A game program running in a world.
#[derive(Clone)]
pub struct GameRun {
    pub play: gm_game::Play,
    /// The program as written, for playing again and saving.
    pub source: gm_game::Game,
    pub map: Option<gm_game::maze::Map>,
    pub seed: u64,
}

/// What changed when a spec was applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// The parent world's limits capped something.
    pub capped: bool,
    /// The content was regenerated (new generator or seed).
    pub regenerated: bool,
}

/// All worlds and their budgets.
pub struct Universe {
    budgets: BudgetTree,
    root: WorldId,
    worlds: HashMap<WorldId, World>,
    next_number: u32,
}

fn place(at: DVec3) -> WorldPos {
    WorldPos::from_metres([at.x, at.y, at.z]).unwrap_or(WorldPos::ORIGIN)
}

fn home_ship(content: &Content) -> Body {
    let mut ship = Body::at(place(content.spawn));
    ship.orientation = glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    ship
}

/// Where a visitor's ship appears: next to the spawn point, spread out by id.
fn visitor_ship(content: &Content, id: u32) -> Body {
    let offset = 12.0 * ((id % 16) as f64 + 1.0);
    let x = content.spawn.x + offset;
    let z = content.height_at(x, content.spawn.y).unwrap_or(0.0) + 6.0;
    let mut ship = Body::at(place(DVec3::new(
        x,
        content.spawn.y,
        z.max(content.spawn.z),
    )));
    ship.orientation = glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    ship
}

/// Scatters rocks around the spawn point, above whatever is there. Deterministic per world.
fn spawn_props(content: &Content, seed: u32) -> Vec<Body> {
    let mut rng = gm_worldgen::noise::Rng::new(seed, 99);
    (0..PROPS)
        .map(|_| {
            let x = content.spawn.x + rng.range(-120.0, 120.0);
            let y = content.spawn.y + rng.range(-120.0, 120.0);
            let floor = content.height_at(x, y).unwrap_or(0.0);
            let z = floor + rng.range(15.0, 70.0);
            let mut b = Body::at(place(DVec3::new(x, y, z)));
            b.vel = DVec3::new(
                rng.range(-2.0, 2.0),
                rng.range(-2.0, 2.0),
                rng.range(-2.0, 2.0),
            );
            b.orientation = glam::DQuat::from_euler(
                glam::EulerRot::XYZ,
                rng.range(0.0, 6.3),
                rng.range(0.0, 6.3),
                rng.range(0.0, 6.3),
            );
            b
        })
        .collect()
}

fn new_world(name: &str, net_id: u32, spec: WorldSpec, ranges: LawRanges) -> World {
    let mut laws = traits::compose(&spec.traits);
    laws.clamp_to(&ranges);
    let content = Arc::new(generate(spec.recipe));
    World {
        name: name.to_string(),
        net_id,
        ship: home_ship(&content),
        props: spawn_props(&content, net_id ^ spec.recipe.seed),
        actors: Vec::new(),
        spawned: 0,
        fly: false,
        game: None,
        game_input: gm_game::Input::default(),
        spec,
        custom: false,
        laws,
        ranges,
        limits: HardLimits::default(),
        content,
        visitors: BTreeMap::new(),
        violations: HashMap::new(),
    }
}

/// The ship as a game sees it.
pub fn player_view(ship: &Body) -> gm_game::PlayerView {
    let o = ship.pos.offset_from(&WorldPos::ORIGIN);
    gm_game::PlayerView {
        pos: DVec3::from_array(o),
        vel: ship.vel,
        facing: ship.forward(),
    }
}

/// The world a new universe starts in: the first example.
pub fn starting_spec() -> WorldSpec {
    use gm_model::WorldModel;
    let ex = &EXAMPLES[0];
    let mut spec = gm_model::apply(
        &WorldSpec::default(),
        &gm_model::KeywordModel.interpret(ex.prompt),
    );
    spec.recipe.seed = ex.seed;
    spec
}

/// One body's tick: controls, laws, then collision with the world's content.
#[allow(clippy::too_many_arguments)]
fn advance(
    body: &mut Body,
    controls: Option<&Controls>,
    radius: f64,
    laws: &Laws,
    limits: &HardLimits,
    content: &dyn gm_physics::Collider,
    violations: &mut HashMap<Violation, u64>,
    dt: f64,
) {
    let input = match controls {
        Some(c) => {
            gm_physics::try_jump(body, laws, c, content, radius);
            gm_physics::pilot(body, laws, c, &Handling::default(), dt)
        }
        None => DVec3::ZERO,
    };
    for v in gm_physics::step(body, laws, limits, input, dt) {
        *violations.entry(v).or_insert(0) += 1;
    }
    gm_physics::collide(body, laws, content, radius);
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
        let (mut budgets, root) = BudgetTree::new("universe", root_quota);
        let _ = budgets.charge(root, 1024 * (PROPS as u64 + 1), PROPS as u64 + 1);
        let mut worlds = HashMap::new();
        worlds.insert(
            root,
            new_world("universe", 0, starting_spec(), LawRanges::everything()),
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

    /// Applies a new description to a world: rebuilds its laws from the traits (clearing hand
    /// tweaks), and regenerates its content if the recipe changed.
    pub fn apply_spec(&mut self, id: WorldId, spec: WorldSpec) -> Applied {
        let Some(w) = self.worlds.get_mut(&id) else {
            return Applied::default();
        };
        let regenerated = spec.recipe != w.spec.recipe;
        w.spec = spec;
        w.custom = false;
        w.laws = traits::compose(&w.spec.traits);
        let capped = w.laws.clamp_to(&w.ranges);
        if regenerated {
            w.content = Arc::new(generate(w.spec.recipe));
            w.ship = home_ship(&w.content);
            w.props = spawn_props(&w.content, w.net_id ^ w.spec.recipe.seed);
            w.violations.clear();
            // Things you added come along to the new world, placed around you again.
            let kinds: Vec<String> = w.actors.iter().map(|a| a.kind.clone()).collect();
            w.actors.clear();
            let mut i = 0;
            while i < kinds.len() {
                let run = kinds[i..].iter().take_while(|k| **k == kinds[i]).count();
                w.spawned += 1;
                w.actors.extend(actors::spawn(
                    &kinds[i], run, &w.ship, &w.content, &w.laws, w.spawned,
                ));
                i += run;
            }
            let content = w.content.clone();
            for (vid, v) in w.visitors.iter_mut() {
                v.ship = visitor_ship(&content, *vid);
            }
        }
        Applied {
            capped,
            regenerated,
        }
    }

    /// Adds `count` of a named thing near the ship. Returns how many fit under the cap.
    pub fn spawn(&mut self, id: WorldId, thing: &str, count: u32) -> usize {
        let Some(w) = self.worlds.get_mut(&id) else {
            return 0;
        };
        let room = MAX_ACTORS
            .saturating_sub(w.actors.len())
            .min(count as usize);
        w.spawned += 1;
        let seed = w.spawned ^ (w.net_id as u64) << 20;
        w.actors.extend(actors::spawn(
            thing, room, &w.ship, &w.content, &w.laws, seed,
        ));
        room
    }

    /// Removes things of one kind ("robot" also matches "flying robot"), or all of them.
    pub fn clear(&mut self, id: WorldId, thing: Option<&str>) -> usize {
        let Some(w) = self.worlds.get_mut(&id) else {
            return 0;
        };
        let before = w.actors.len();
        match thing {
            Some(t) => w
                .actors
                .retain(|a| a.kind != t && !a.kind.ends_with(&format!(" {t}"))),
            None => w.actors.clear(),
        }
        before - w.actors.len()
    }

    /// Moves the ship. Errors say why it can't, e.g. no ground in deep space.
    pub fn teleport(&mut self, id: WorldId, to: Place) -> Result<(), &'static str> {
        let w = self.worlds.get_mut(&id).ok_or("no such world")?;
        let axis = gm_physics::up_axis(&w.laws);
        let mut o = w.ship.pos.offset_from(&WorldPos::ORIGIN);
        let floor = actors::floor_under(&w.content, &w.laws, o);
        match to {
            Place::Home => {
                w.ship = home_ship(&w.content);
                return Ok(());
            }
            Place::Sky => o[axis] = floor.unwrap_or(o[axis]).max(o[axis] - 300.0) + 300.0,
            Place::Ground => {
                o[axis] = floor.ok_or("there's no ground below you here")? + SHIP_RADIUS + 0.5
            }
            Place::Up(m) => o[axis] += m,
            Place::Forward(m) => {
                let f = w.ship.forward() * m;
                o = [o[0] + f.x, o[1] + f.y, o[2] + f.z];
                if w.laws.dimensions == gm_laws::Dimensions::Two {
                    o[2] = 0.0;
                }
            }
        }
        w.ship.pos = WorldPos::from_metres(o).map_err(|_| "that's outside the universe")?;
        w.ship.vel = DVec3::ZERO;
        Ok(())
    }

    /// Stops the ship dead.
    pub fn stop(&mut self, id: WorldId) {
        if let Some(w) = self.worlds.get_mut(&id) {
            w.ship.vel = DVec3::ZERO;
        }
    }

    /// Everything a request can change, to undo it later.
    pub fn save_state(&self, id: WorldId) -> Option<WorldState> {
        let w = self.worlds.get(&id)?;
        Some(WorldState {
            spec: w.spec.clone(),
            custom: w.custom,
            laws: w.laws,
            ship: w.ship,
            actors: w.actors.clone(),
            fly: w.fly,
            game: w.game.clone(),
        })
    }

    /// Puts a world back the way `save_state` found it.
    pub fn restore_state(&mut self, id: WorldId, state: WorldState) {
        self.apply_spec(id, state.spec);
        if let Some(w) = self.worlds.get_mut(&id) {
            w.custom = state.custom;
            w.laws = state.laws;
            w.ship = state.ship;
            w.actors = state.actors;
            w.fly = state.fly;
            w.game = state.game;
        }
    }

    /// Starts a game in a world whose spec has already been set for it: the ship goes to the
    /// game's start and the game's things appear.
    pub fn start_game(
        &mut self,
        id: WorldId,
        source: gm_game::Game,
        map: Option<gm_game::maze::Map>,
        seed: u64,
    ) {
        let Some(w) = self.worlds.get_mut(&id) else {
            return;
        };
        w.actors.clear();
        w.ship = home_ship(&w.content);
        let ground = gm_game::play::ContentGround {
            content: &w.content,
            laws: &w.laws,
        };
        let me = player_view(&w.ship);
        let play = gm_game::Play::new(source.clone(), &me, &ground, map.clone(), seed, SHIP_RADIUS);
        if let Ok(p) = WorldPos::from_metres(play.start.to_array()) {
            w.ship = Body::at(p);
        }
        w.fly = source.player.motion == gm_game::lang::PMove::Fly
            && source.world.gravity != gm_game::lang::Gravity::Zero;
        w.game = Some(GameRun {
            play,
            source,
            map,
            seed,
        });
    }

    /// Plays the current game again from the start.
    pub fn restart_game(&mut self, id: WorldId) {
        let Some(run) = self.worlds.get(&id).and_then(|w| w.game.clone()) else {
            return;
        };
        self.start_game(id, run.source, run.map, run.seed.wrapping_add(1));
    }

    /// Stops playing; the world stays.
    pub fn stop_game(&mut self, id: WorldId) {
        if let Some(w) = self.worlds.get_mut(&id) {
            w.game = None;
            w.fly = false;
        }
    }

    /// Talk and fire presses for the game, used on the next tick.
    pub fn game_input(&mut self, id: WorldId, input: gm_game::Input) {
        if let Some(w) = self.worlds.get_mut(&id) {
            w.game_input.fire |= input.fire;
            w.game_input.interact |= input.interact;
        }
    }

    /// Lets the player fly, or walk again.
    pub fn set_fly(&mut self, id: WorldId, on: bool) {
        if let Some(w) = self.worlds.get_mut(&id) {
            w.fly = on;
        }
    }

    /// Puts the ship back at the spawn point and scatters fresh rocks.
    pub fn reset_world(&mut self, id: WorldId) {
        if let Some(w) = self.worlds.get_mut(&id) {
            w.ship = home_ship(&w.content);
            w.props = spawn_props(&w.content, w.net_id ^ w.spec.recipe.seed);
            w.violations.clear();
        }
    }

    /// Advances one tick. The local ship flies in `selected` with `own` controls. Every
    /// visitor flies in their world under that world's laws. Rocks move in active worlds:
    /// the selected one and any world with visitors.
    pub fn tick(&mut self, selected: WorldId, own: &Controls, dt: f64) {
        for (id, w) in self.worlds.iter_mut() {
            let active = *id == selected || !w.visitors.is_empty();
            if !active {
                continue;
            }
            let (laws, limits, content) = (w.laws, w.limits, w.content.clone());
            if *id == selected {
                let mut own_laws = laws;
                if w.fly {
                    own_laws.gravity_mode = gm_laws::GravityMode::Off;
                }
                // In a game, the game sets how fast you go and its walls are solid.
                let walls = w.game.as_ref().map(|g| g.play.walls());
                if let Some(g) = &w.game {
                    own_laws.speed_limit = g.source.player.speed as f64 * g.play.speed_mul;
                }
                match &walls {
                    Some(walls) => advance(
                        &mut w.ship,
                        Some(own),
                        SHIP_RADIUS,
                        &own_laws,
                        &limits,
                        &gm_game::play::Both(&*content, walls),
                        &mut w.violations,
                        dt,
                    ),
                    None => advance(
                        &mut w.ship,
                        Some(own),
                        SHIP_RADIUS,
                        &own_laws,
                        &limits,
                        &*content,
                        &mut w.violations,
                        dt,
                    ),
                }
                if let Some(g) = &mut w.game {
                    let input = std::mem::take(&mut w.game_input);
                    let mut me = player_view(&w.ship);
                    let before = me;
                    let ground = gm_game::play::ContentGround {
                        content: &content,
                        laws: &laws,
                    };
                    g.play.step(&mut me, input, &ground, dt);
                    if me.pos != before.pos {
                        if let Ok(p) = WorldPos::from_metres(me.pos.to_array()) {
                            w.ship.pos = p;
                        }
                    }
                    if me.vel != before.vel {
                        w.ship.vel = me.vel;
                    }
                }
            }
            for v in w.visitors.values_mut() {
                advance(
                    &mut v.ship,
                    Some(&v.controls),
                    SHIP_RADIUS,
                    &laws,
                    &limits,
                    &*content,
                    &mut w.violations,
                    dt,
                );
            }
            for p in &mut w.props {
                advance(
                    p,
                    None,
                    PROP_RADIUS,
                    &laws,
                    &limits,
                    &*content,
                    &mut w.violations,
                    dt,
                );
            }
            for a in &mut w.actors {
                let c = a.think(&laws);
                advance(
                    &mut a.body,
                    Some(&c),
                    ACTOR_RADIUS,
                    &laws,
                    &limits,
                    &*content,
                    &mut w.violations,
                    dt,
                );
            }
        }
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

    /// Adds a child world. It inherits its parent's traits and generator with a new seed.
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
        let mut spec = parent_world.spec.clone();
        spec.recipe.seed = next_seed(spec.recipe.seed.wrapping_add(net_id));
        self.worlds
            .insert(id, new_world(&name, net_id, spec, ranges));
        let _ = self
            .budgets
            .charge(id, 1024 * (PROPS as u64 + 1), PROPS as u64 + 1);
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
                if let Some(w) = self.worlds.get_mut(&root) {
                    v.ship = visitor_ship(&w.content, vid);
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
            let ship = visitor_ship(&w.content, id);
            w.visitors.insert(
                id,
                RemoteShip {
                    name,
                    ship,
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
        if let Some(w) = self.worlds.get_mut(&to) {
            v.ship = visitor_ship(&w.content, id);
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

    /// Total visitors across all worlds.
    pub fn visitor_count(&self) -> usize {
        self.worlds.values().map(|w| w.visitors.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gm_worldgen::{Kind, Recipe};

    const DT: f64 = 1.0 / 60.0;

    fn spec(text: &str) -> WorldSpec {
        use gm_model::WorldModel;
        gm_model::apply(
            &WorldSpec::default(),
            &gm_model::KeywordModel.interpret(text),
        )
    }

    #[test]
    fn a_new_universe_starts_in_the_block_world() {
        let u = Universe::new();
        let w = u.world(u.root()).unwrap();
        assert_eq!(w.spec.recipe.kind, Kind::Blocks);
        assert!(!w.content.chunk_faces(0, 0, 1).is_empty());
        assert!(w.laws.ground);
    }

    #[test]
    fn children_inherit_traits_and_a_lower_speed_limit() {
        let mut u = Universe::new();
        let root = u.root();
        u.apply_spec(root, spec("2d arcade slow zero-g"));
        let child = u.add_child(root).unwrap();
        let c = u.world(child).unwrap();
        assert!(c.spec.traits.contains(&"2d"));
        let mut faster = c.spec.clone();
        traits::add(&mut faster.traits, "insane");
        assert!(u.apply_spec(child, faster).capped);
        let parent_limit = u.world(root).unwrap().laws.speed_limit;
        assert!(u.world(child).unwrap().laws.speed_limit <= parent_limit);
    }

    #[test]
    fn the_ship_lands_on_the_blocks_and_stays_above_them() {
        let mut u = Universe::new();
        let root = u.root();
        for _ in 0..600 {
            u.tick(root, &Controls::default(), DT);
        }
        let w = u.world(root).unwrap();
        let p = w.ship.pos.offset_from(&WorldPos::ORIGIN);
        let floor = w.content.height_at(p[0], p[1]).unwrap_or(0.0);
        assert!(
            p[2] >= floor + SHIP_RADIUS - 0.5,
            "ship at {} below floor {floor}",
            p[2]
        );
        assert!(
            w.ship.vel.length() < 1.0,
            "ship should settle, moving at {}",
            w.ship.vel.length()
        );
    }

    #[test]
    fn spawned_things_wander_on_the_ground_and_undo_removes_them() {
        let mut u = Universe::new();
        let root = u.root();
        u.apply_spec(root, spec("city"));
        let before = u.save_state(root).unwrap();
        assert_eq!(u.spawn(root, "robot", 8), 8);
        for _ in 0..600 {
            u.tick(root, &Controls::default(), DT);
        }
        let w = u.world(root).unwrap();
        let moved = w
            .actors
            .iter()
            .filter(|a| a.body.vel.length() > 0.5)
            .count();
        assert!(
            moved >= 4,
            "robots should be wandering, {moved} of 8 moving"
        );
        for a in &w.actors {
            let p = a.at();
            let floor = w.content.height_at(p.x, p.y).unwrap_or(0.0).max(0.0);
            assert!(p.z >= floor - 0.5, "robot fell through the city");
        }
        assert_eq!(u.clear(root, Some("robot")), 8);
        u.spawn(root, "sheep", 3);
        u.restore_state(root, before);
        assert!(u.world(root).unwrap().actors.is_empty());
    }

    #[test]
    fn spawning_is_capped() {
        let mut u = Universe::new();
        let root = u.root();
        for _ in 0..10 {
            u.spawn(root, "box", 32);
        }
        assert_eq!(u.world(root).unwrap().actors.len(), MAX_ACTORS);
    }

    #[test]
    fn teleports_go_where_asked() {
        let mut u = Universe::new();
        let root = u.root();
        u.apply_spec(root, spec("hills with gravity"));
        let z = |u: &Universe| {
            u.world(root)
                .unwrap()
                .ship
                .pos
                .offset_from(&WorldPos::ORIGIN)[2]
        };
        u.teleport(root, Place::Sky).unwrap();
        let high = z(&u);
        u.teleport(root, Place::Ground).unwrap();
        assert!(high - z(&u) > 250.0);
        u.teleport(root, Place::Up(50.0)).unwrap();
        u.apply_spec(root, spec("empty deep space"));
        assert!(u.teleport(root, Place::Ground).is_err());
    }

    fn library_game(name: &str) -> gm_game::Game {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../library/games")
            .join(format!("{name}.game"));
        gm_game::parse_text(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn library_games_run_inside_real_worlds() {
        for name in ["ghost-maze", "wasteland", "jumper"] {
            let g = library_game(name);
            let mut u = Universe::new();
            let root = u.root();
            let design = gm_game::play::world_design(&g.world);
            u.apply_spec(root, spec(&design));
            u.start_game(root, g.clone(), None, 5);
            let things = u
                .world(root)
                .unwrap()
                .game
                .as_ref()
                .unwrap()
                .play
                .ents
                .len();
            assert!(things > 0, "{name}: nothing spawned");
            let walk = Controls {
                thrust: 1.0,
                ..Default::default()
            };
            for _ in 0..600 {
                u.tick(root, &walk, DT);
            }
            let w = u.world(root).unwrap();
            let run = w.game.as_ref().unwrap();
            assert!(run.play.time > 9.0, "{name}: game clock didn't run");
            let o = w.ship.pos.offset_from(&WorldPos::ORIGIN);
            let up = if g.world.dims == gm_game::lang::Dims::Two {
                o[1]
            } else {
                o[2]
            };
            assert!(up > -1.0, "{name}: fell through the floor ({up:.1})");
            // Walls are solid: a maze run never ends up inside a wall cell.
            for c in &run.play.walls {
                let d = DVec3::new(o[0] - c.x, o[1] - c.y, 0.0);
                assert!(
                    d.x.abs() > gm_game::maze::CELL / 2.0 || d.y.abs() > gm_game::maze::CELL / 2.0,
                    "{name}: inside a wall"
                );
            }
        }
    }

    #[test]
    fn flying_stops_gravity_pulling_you() {
        let mut u = Universe::new();
        let root = u.root();
        u.apply_spec(root, spec("hills with gravity"));
        let z = |u: &Universe| {
            u.world(root)
                .unwrap()
                .ship
                .pos
                .offset_from(&WorldPos::ORIGIN)[2]
        };
        u.teleport(root, Place::Sky).unwrap();
        u.set_fly(root, true);
        let start = z(&u);
        for _ in 0..120 {
            u.tick(root, &Controls::default(), DT);
        }
        assert!((start - z(&u)).abs() < 1.0, "fell while flying");
        u.set_fly(root, false);
        for _ in 0..120 {
            u.tick(root, &Controls::default(), DT);
        }
        assert!(start - z(&u) > 5.0, "didn't fall after landing");
    }

    #[test]
    fn rocks_fall_and_settle_on_the_terrain() {
        let mut u = Universe::new();
        let root = u.root();
        u.apply_spec(root, spec("hills with heavy gravity, sticky"));
        for _ in 0..1500 {
            u.tick(root, &Controls::default(), DT);
        }
        let w = u.world(root).unwrap();
        for p in &w.props {
            let o = p.pos.offset_from(&WorldPos::ORIGIN);
            let floor = w.content.height_at(o[0], o[1]).unwrap_or(0.0);
            assert!(o[2] >= floor - 0.5, "rock fell through: {} < {floor}", o[2]);
            assert!(
                o[2] <= floor + PROP_RADIUS + 3.0,
                "rock still floating at {}",
                o[2] - floor
            );
        }
    }

    #[test]
    fn changing_the_recipe_regenerates_and_respawns() {
        let mut u = Universe::new();
        let root = u.root();
        let mut s = u.world(root).unwrap().spec.clone();
        assert!(!u.apply_spec(root, s.clone()).regenerated);
        s.recipe = Recipe {
            kind: Kind::City,
            seed: 3,
        };
        let a = u.apply_spec(root, s);
        assert!(a.regenerated);
        assert_eq!(u.world(root).unwrap().content.recipe.kind, Kind::City);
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
        u.apply_spec(root, spec("empty 2d arcade slow"));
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
            u.tick(root, &Controls::default(), DT);
        }
        let w = u.world(root).unwrap();
        let v = &w.visitors[&7];
        assert_eq!(v.ship.pos.offset_from(&WorldPos::ORIGIN)[2], 0.0);
        assert!(v.ship.vel.length() <= w.laws.speed_limit + 1e-9);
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
        assert_eq!(u.remove(a).unwrap(), 1);
    }
}
