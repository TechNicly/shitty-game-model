//! The engine that plays a game program: things move, touch, fire rules, give quests and
//! talk, until you win or lose.
//!
//! It works in metres around the world origin and doesn't own the player: each step it reads
//! where the player is and may move them (respawn, walls). The app moves the player with the
//! real physics; the benchmark's bot moves them directly.

use std::collections::{HashSet, VecDeque};

use glam::DVec3;
use gm_laws::Laws;
use gm_worldgen::Content;

use crate::lang::*;
use crate::maze::{self, Map};
use crate::phrases;

/// How the game finds the floor.
pub trait Ground {
    /// The height of whatever is solid under (x, y), in 3D worlds; under x in 2D worlds.
    fn floor(&self, x: f64, y: f64) -> Option<f64>;
}

/// Floors from generated world content and its laws.
pub struct ContentGround<'a> {
    pub content: &'a Content,
    pub laws: &'a Laws,
}

impl Ground for ContentGround<'_> {
    fn floor(&self, x: f64, y: f64) -> Option<f64> {
        let two_d = self.laws.dimensions == gm_laws::Dimensions::Two;
        let solid = self.content.height_at(x, if two_d { 0.0 } else { y });
        match (solid, self.laws.ground) {
            (Some(h), true) => Some(h.max(0.0)),
            (Some(h), false) => Some(h),
            (None, true) => Some(0.0),
            (None, false) => None,
        }
    }
}

/// No floor anywhere.
pub struct NoGround;
impl Ground for NoGround {
    fn floor(&self, _: f64, _: f64) -> Option<f64> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Playing,
    Won,
    Lost,
}

/// One thing in play.
#[derive(Clone, Debug)]
pub struct Ent {
    pub id: u32,
    pub kind: usize,
    pub pos: DVec3,
    pub vel: DVec3,
    pub motion: Motion,
    pub alive: bool,
    pub age: f64,
    home: DVec3,
    heading: f64,
    touching_player: bool,
    /// Seconds this thing has been touching the player.
    touch_time: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuestState {
    pub active: bool,
    pub progress: u32,
    pub done: bool,
}

/// The player as the game sees them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerView {
    pub pos: DVec3,
    pub vel: DVec3,
    /// Unit vector the player faces.
    pub facing: DVec3,
}

/// Buttons pressed this step (edges, not holds).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub fire: bool,
    pub interact: bool,
    /// Jump. The physics does jumping; the game ignores it. The bot sets it in side views.
    pub jump: bool,
}

/// What the player can talk to from here.
pub const TALK_RANGE: f64 = 6.0;
const MAX_ENTS: usize = 220;
const SHOT_LIFE: f64 = 3.0;
const HURT_GRACE: f64 = 1.5;

#[derive(Clone)]
pub struct Play {
    pub game: Game,
    pub ents: Vec<Ent>,
    pub score: i64,
    pub lives: i64,
    pub time: f64,
    pub outcome: Outcome,
    pub quests: Vec<QuestState>,
    /// Things said and done, newest last.
    pub log: Vec<String>,
    /// Multiplies the player's speed ("faster", "slower").
    pub speed_mul: f64,
    /// Trail points, newest first.
    pub trail: VecDeque<DVec3>,
    pub trail_len: usize,
    /// Wall cell centres for maze games.
    pub walls: Vec<DVec3>,
    /// Where the player starts and respawns.
    pub start: DVec3,
    pub player_radius: f64,
    two_d: bool,
    falls: bool,
    map: Option<Map>,
    started: bool,
    rng: u64,
    next_id: u32,
    hurt_grace: f64,
    every_due: Vec<f64>,
    once_fired: Vec<bool>,
    cleared_armed: Vec<bool>,
    touching_trail: bool,
    touching_pairs: HashSet<(u32, u32)>,
    said: usize,
    /// Kinds whose touch hurts the player.
    harms: Vec<bool>,
}

/// The world words the game wants, for the world model: e.g. "rolling hills, low-g, 3d".
pub fn world_design(w: &World) -> String {
    let terrain = match w.terrain {
        Terrain::Empty | Terrain::Maze => "empty",
        Terrain::Blocks => "block world",
        Terrain::Hills => "rolling hills",
        Terrain::Asteroids => "asteroid field",
        Terrain::City => "city",
    };
    let gravity = match w.gravity {
        Gravity::Zero => "zero-g",
        Gravity::Low => "low-g",
        Gravity::Normal => "gravity",
        Gravity::Heavy => "heavy",
    };
    let pace = match w.pace {
        Pace::Slow => "slow",
        Pace::Steady => "arcade",
        Pace::Fast => "insane",
    };
    format!("{terrain}, {gravity}, {pace}, {}", w.dims.word())
}

/// Gravity in m/s^2 for a game's gravity word, from the same traits the app's laws use.
pub fn gravity_of(g: Gravity) -> f64 {
    let word = match g {
        Gravity::Zero => return 0.0,
        Gravity::Low => "low-g",
        Gravity::Normal => "gravity",
        Gravity::Heavy => "heavy",
    };
    gm_laws::jump::gravity_of(&gm_laws::traits::compose(&[word]))
}

pub fn radius(s: Size) -> f64 {
    match s {
        Size::Small => 0.9,
        Size::Medium => 1.6,
        Size::Big => 3.2,
    }
}

impl Play {
    /// Sets a game up around `player`. `map` is the library map for maze games, if any.
    pub fn new(
        game: Game,
        player: &PlayerView,
        ground: &dyn Ground,
        map: Option<Map>,
        seed: u64,
        player_radius: f64,
    ) -> Self {
        let two_d = game.world.dims == Dims::Two;
        let falls = game.world.gravity != Gravity::Zero && game.player.motion != PMove::Fly;
        let map = if game.world.terrain == Terrain::Maze {
            Some(map.unwrap_or_else(|| Map::carve(seed, 13)))
        } else {
            None
        };
        let mut p = Self {
            ents: Vec::new(),
            score: 0,
            lives: game.player.lives as i64,
            time: 0.0,
            outcome: Outcome::Playing,
            quests: vec![QuestState::default(); game.quests.len()],
            log: Vec::new(),
            speed_mul: 1.0,
            trail: VecDeque::new(),
            trail_len: game.trail.map_or(0, |t| t.start as usize * 4),
            walls: Vec::new(),
            start: player.pos,
            player_radius,
            two_d,
            falls,
            map: None,
            started: false,
            rng: seed ^ 0x9e37_79b9_7f4a_7c15,
            next_id: 1,
            hurt_grace: 0.0,
            every_due: game
                .rules
                .iter()
                .map(|r| match r.event {
                    Event::Every(n) => n as f64,
                    _ => f64::INFINITY,
                })
                .collect(),
            once_fired: vec![false; game.rules.len()],
            cleared_armed: vec![false; game.kinds.len()],
            touching_trail: false,
            touching_pairs: HashSet::new(),
            said: 0,
            harms: (0..game.kinds.len())
                .map(|k| {
                    game.rules.iter().any(|r| {
                        let hit = matches!(r.event, Event::Touch(Actor::Player, Actor::Kind(x)) if x == k)
                            || matches!(r.event, Event::Touch(Actor::Kind(x), Actor::Player) if x == k);
                        hit && r.effects.iter().any(|e| {
                            matches!(e, Effect::Sub(Stat::Lives, _) | Effect::Lose)
                        })
                    })
                })
                .collect(),
            game,
        };
        if let Some(m) = map {
            let lift = |c: DVec3| -> DVec3 {
                if two_d {
                    DVec3::new(c.x, -c.y + m.rows.len() as f64 * maze::CELL, 0.0)
                } else {
                    DVec3::new(c.x, c.y, maze::WALL_HEIGHT / 2.0)
                }
            };
            p.walls = m.walls().into_iter().map(lift).collect();
            if let Some(s) = m.start() {
                p.start = lift(s);
                if !two_d {
                    p.start.z = player_radius;
                }
            }
            p.map = Some(m);
        }
        p.start = p.on_floor(p.start, player_radius, ground);
        for k in 0..p.game.kinds.len() {
            let kind = p.game.kinds[k];
            if kind.role != Role::Shot {
                p.spawn(k, kind.count, kind.place, ground);
            }
        }
        p
    }

    fn rand(&mut self) -> f64 {
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Keeps only the directions things move in: the ground plane when things fall, the x
    /// axis in 2D side views.
    fn flat(&self, v: DVec3, falls: bool) -> DVec3 {
        if self.two_d {
            if falls {
                DVec3::new(v.x, 0.0, 0.0)
            } else {
                DVec3::new(v.x, v.y, 0.0)
            }
        } else if falls {
            DVec3::new(v.x, v.y, 0.0)
        } else {
            v
        }
    }

    /// Where something of radius `r` at `p` would stand: on the floor, or on a map wall in side
    /// views. Unchanged in worlds where nothing falls.
    pub fn settle(&self, p: DVec3, r: f64, ground: &dyn Ground) -> DVec3 {
        self.on_floor(p, r, ground)
    }

    /// The next corridor cell to head for on the way from `from` to `to`, in top-down maps.
    pub fn path_step(&self, from: DVec3, to: DVec3) -> Option<DVec3> {
        let m = self.map.as_ref()?;
        if self.two_d {
            return None;
        }
        let (w, h) = (m.width(), m.rows.len());
        let cell = |p: DVec3| -> Option<(usize, usize)> {
            let o = m.centre(0, 0);
            let x = ((p.x - o.x) / maze::CELL + 0.5).floor();
            let y = ((p.y - o.y) / maze::CELL + 0.5).floor();
            (x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h)
                .then_some((x as usize, y as usize))
        };
        let (start, goal) = (cell(from)?, cell(to)?);
        if start == goal {
            return None;
        }
        // Breadth-first search back from the goal, so the first step is read off directly.
        let mut prev = vec![vec![None; w]; h];
        let mut queue = std::collections::VecDeque::from([goal]);
        prev[goal.1][goal.0] = Some(goal);
        while let Some((x, y)) = queue.pop_front() {
            if (x, y) == start {
                break;
            }
            let near = [
                (x + 1, y),
                (x.wrapping_sub(1), y),
                (x, y + 1),
                (x, y.wrapping_sub(1)),
            ];
            for (nx, ny) in near {
                if nx < w && ny < h && m.rows[ny][nx] != '#' && prev[ny][nx].is_none() {
                    prev[ny][nx] = Some((x, y));
                    queue.push_back((nx, ny));
                }
            }
        }
        let (nx, ny) = prev[start.1][start.0]?;
        let c = m.centre(nx, ny);
        Some(DVec3::new(c.x, c.y, from.z))
    }

    /// Centres of the open cells next to `at`, in top-down maps.
    pub fn open_neighbours(&self, at: DVec3) -> Vec<DVec3> {
        let Some(m) = self.map.as_ref().filter(|_| !self.two_d) else {
            return Vec::new();
        };
        let o = m.centre(0, 0);
        let x = ((at.x - o.x) / maze::CELL + 0.5).floor() as isize;
        let y = ((at.y - o.y) / maze::CELL + 0.5).floor() as isize;
        let mut out = Vec::new();
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            let inside =
                nx >= 0 && ny >= 0 && (nx as usize) < m.width() && (ny as usize) < m.rows.len();
            if inside && m.rows[ny as usize][nx as usize] != '#' {
                let c = m.centre(nx as usize, ny as usize);
                out.push(DVec3::new(c.x, c.y, at.z));
            }
        }
        out
    }

    fn on_floor(&self, mut p: DVec3, r: f64, ground: &dyn Ground) -> DVec3 {
        if !self.falls && self.map.is_none() {
            return p;
        }
        if self.two_d && self.map.is_some() {
            // Side-view maps: stand on the highest wall below.
            let half = maze::CELL / 2.0;
            let top = self
                .walls
                .iter()
                .filter(|w| (w.x - p.x).abs() < half && w.y + half <= p.y + r * 0.5)
                .map(|w| w.y + half)
                .fold(f64::NEG_INFINITY, f64::max);
            if top.is_finite() {
                p.y = top + r;
            }
            return p;
        }
        let f = if self.two_d {
            ground.floor(p.x, 0.0)
        } else {
            ground.floor(p.x, p.y)
        };
        let floor = if self.map.is_some() && !self.two_d {
            Some(f.unwrap_or(0.0).max(0.0))
        } else {
            f
        };
        if let Some(h) = floor {
            if self.two_d {
                p.y = h + r;
            } else {
                p.z = h + r;
            }
        }
        p
    }

    fn kind_falls(&self, k: usize) -> bool {
        let role = self.game.kinds[k].role;
        self.game.world.gravity != Gravity::Zero && role != Role::Shot
    }

    /// Places `n` of kind `k`.
    pub fn spawn(&mut self, k: usize, n: u32, place: Place, ground: &dyn Ground) {
        let r = radius(self.game.kinds[k].size);
        let marks = self.map.as_ref().map(|m| m.marks(k)).unwrap_or_default();
        let floors = self.map.as_ref().map(|m| m.floors()).unwrap_or_default();
        for i in 0..n {
            if self.ents.iter().filter(|e| e.alive).count() >= MAX_ENTS {
                break;
            }
            let o = self.start;
            let a = self.rand() * std::f64::consts::TAU;
            let rr = self.rand();
            let along = |d: f64, a: f64| DVec3::new(d * a.cos(), d * a.sin(), 0.0);
            let harmful = self.harms.get(k).copied().unwrap_or(false);
            let mut at = if let Some(c) = marks.get(i as usize) {
                *c
            } else if !floors.is_empty() {
                // Random floor cells, but nothing harmful right next to the start.
                let flat_start = DVec3::new(o.x, o.y, 0.0);
                let mut pick = floors[0];
                for _ in 0..12 {
                    let j = (self.rand() * floors.len() as f64) as usize % floors.len();
                    pick = floors[j];
                    let lifted = if self.two_d {
                        let rows = self.map.as_ref().map_or(0, |m| m.rows.len()) as f64;
                        DVec3::new(pick.x, -pick.y + rows * maze::CELL, 0.0)
                    } else {
                        pick
                    };
                    let d = DVec3::new(lifted.x, lifted.y, 0.0).distance(flat_start);
                    if !harmful || d > 20.0 {
                        break;
                    }
                }
                pick
            } else if harmful && matches!(place, Place::Near | Place::Center) {
                o + along(22.0 + rr * 10.0, a)
            } else {
                o + match place {
                    Place::Scatter => along(12.0 + rr * 60.0, a),
                    Place::Ring => along(25.0, i as f64 / n.max(1) as f64 * std::f64::consts::TAU),
                    Place::Line => DVec3::new(15.0 + i as f64 * 6.0, 20.0, 0.0),
                    Place::Near => along(8.0 + rr * 8.0, a),
                    Place::Far => along(70.0 + rr * 40.0, a),
                    Place::Center => along(14.0 + rr * 3.0, a),
                    Place::Edges => along(90.0 + rr * 10.0, a),
                    Place::Grid => {
                        let side = (n as f64).sqrt().ceil().max(1.0) as u32;
                        DVec3::new(
                            12.0 + (i % side) as f64 * 8.0,
                            12.0 + (i / side) as f64 * 8.0,
                            0.0,
                        )
                    }
                }
            };
            if self.map.is_some() {
                // Map cells are in the plane; lift them like the walls.
                let rows = self.map.as_ref().map_or(0, |m| m.rows.len()) as f64;
                at = if self.two_d {
                    DVec3::new(at.x, -at.y + rows * maze::CELL, 0.0)
                } else {
                    DVec3::new(at.x, at.y, r)
                };
            } else if self.two_d {
                at = DVec3::new(at.x, o.y + (at.y - o.y).abs() * 0.2 + 2.0, 0.0);
            } else if !self.kind_falls(k) {
                at.z = o.z + (self.rand() - 0.5) * 30.0;
            }
            if self.kind_falls(k) {
                at = self.on_floor(at, r, ground);
            }
            self.ents.push(Ent {
                id: self.next_id,
                kind: k,
                pos: at,
                vel: DVec3::ZERO,
                motion: self.game.kinds[k].motion,
                alive: true,
                age: 0.0,
                home: at,
                heading: a,
                touching_player: false,
                touch_time: 0.0,
            });
            self.next_id += 1;
        }
    }

    fn say(&mut self, who: Option<usize>, ty: LineType) {
        let speaker = who.map_or("someone".to_string(), |k| self.game.name_of(k));
        let quest = self
            .game
            .quests
            .iter()
            .enumerate()
            .find(|(_, q)| Some(q.giver) == who)
            .map(|(i, _)| self.game.quest_name(i))
            .unwrap_or_else(|| "keep going".into());
        let own: Vec<&String> = self
            .game
            .lines
            .iter()
            .filter(|(k, t, _)| *t == ty && Some(*k) == who)
            .map(|(_, _, s)| s)
            .collect();
        let any: Vec<&String> = self
            .game
            .lines
            .iter()
            .filter(|(_, t, _)| *t == ty)
            .map(|(_, _, s)| s)
            .collect();
        let n = self.said;
        self.said += 1;
        let text = if let Some(s) = own.get(n % own.len().max(1)) {
            phrases::fill(s, &speaker, &quest)
        } else if let Some(s) = any.get(n % any.len().max(1)) {
            phrases::fill(s, &speaker, &quest)
        } else {
            phrases::line(ty, &speaker, &quest, n)
        };
        self.note(format!("{speaker}: {text}"));
    }

    fn note(&mut self, s: String) {
        self.log.push(s);
        if self.log.len() > 40 {
            self.log.remove(0);
        }
    }

    /// Runs every rule whose event matches. `a` and `b` are the two sides of a touch;
    /// `speaker` is who an npc line comes from.
    fn fire(
        &mut self,
        matches: impl Fn(&Event) -> bool,
        a: Option<usize>,
        b: Option<usize>,
        speaker: Option<usize>,
        ground: &dyn Ground,
        player: &mut PlayerView,
    ) -> bool {
        let rules: Vec<Vec<Effect>> = self
            .game
            .rules
            .iter()
            .filter(|r| matches(&r.event))
            .map(|r| r.effects.clone())
            .collect();
        let any = !rules.is_empty();
        for effects in rules {
            for e in effects {
                if self.outcome != Outcome::Playing {
                    return any;
                }
                self.apply(e, a, b, speaker, ground, player);
            }
        }
        any
    }

    fn apply(
        &mut self,
        e: Effect,
        a: Option<usize>,
        b: Option<usize>,
        speaker: Option<usize>,
        ground: &dyn Ground,
        player: &mut PlayerView,
    ) {
        match e {
            Effect::Add(Stat::Score, n) => self.score += n as i64,
            Effect::Sub(Stat::Score, n) => self.score -= n as i64,
            Effect::Add(Stat::Lives, n) => self.lives += n as i64,
            Effect::Sub(Stat::Lives, n) => {
                if self.hurt_grace <= 0.0 {
                    self.lives -= n as i64;
                    self.hurt_grace = HURT_GRACE;
                    self.note(format!("ouch. {} lives left", self.lives.max(0)));
                }
            }
            Effect::Remove(second) => {
                if let Some(i) = if second { b } else { a } {
                    self.remove(i, player);
                }
            }
            Effect::Spawn(k, n, place) => self.spawn(k, n, place, ground),
            Effect::Win => {
                self.outcome = Outcome::Won;
                self.note("you win!".into());
            }
            Effect::Lose => {
                self.outcome = Outcome::Lost;
                self.note("you lose".into());
            }
            Effect::Grow => self.trail_len += 4,
            Effect::Faster => self.speed_mul = (self.speed_mul * 1.25).min(3.0),
            Effect::Slower => self.speed_mul = (self.speed_mul / 1.25).max(0.3),
            Effect::Respawn => {
                player.pos = self.start;
                player.vel = DVec3::ZERO;
                self.trail.clear();
            }
            Effect::Say(ty) => {
                let who = speaker.or_else(|| {
                    [a, b]
                        .into_iter()
                        .flatten()
                        .map(|i| self.ents[i].kind)
                        .next()
                });
                self.say(who, ty);
            }
            Effect::Begin(q) => {
                if !self.quests[q].active && !self.quests[q].done {
                    self.quests[q].active = true;
                    let name = self.game.quest_name(q);
                    self.note(format!("new quest: {name}"));
                    // A quest can always be finished: top up its targets if there aren't
                    // enough left.
                    let quest = self.game.quests[q];
                    if matches!(quest.goal, Goal::Collect | Goal::Defeat | Goal::Reach) {
                        let need = match quest.goal {
                            Goal::Reach => 1,
                            _ => quest.count as usize,
                        };
                        let have = self.alive(quest.target);
                        if have < need {
                            let place = self.game.kinds[quest.target].place;
                            self.spawn(quest.target, (need - have) as u32, place, ground);
                        }
                    }
                }
            }
            Effect::Shoot(k) => {
                if self.ents.iter().filter(|e| e.alive).count() < MAX_ENTS {
                    let kind = self.game.kinds[k];
                    let dir = self.flat(player.facing, false).normalize_or(DVec3::X);
                    let speed = (kind.speed as f64).max(25.0);
                    self.ents.push(Ent {
                        id: self.next_id,
                        kind: k,
                        pos: player.pos + dir * (self.player_radius + 1.0),
                        vel: dir * speed,
                        motion: Motion::Still,
                        alive: true,
                        age: 0.0,
                        home: player.pos,
                        heading: 0.0,
                        touching_player: true,
                        touch_time: 0.0,
                    });
                    self.next_id += 1;
                }
            }
            Effect::Set(k, m) => {
                for e in self.ents.iter_mut().filter(|e| e.kind == k && e.alive) {
                    e.motion = m;
                }
            }
        }
    }

    fn remove(&mut self, i: usize, _player: &mut PlayerView) {
        if !self.ents[i].alive {
            return;
        }
        self.ents[i].alive = false;
        let k = self.ents[i].kind;
        for (q, quest) in self.game.quests.iter().enumerate() {
            let st = &mut self.quests[q];
            if st.active
                && !st.done
                && quest.target == k
                && matches!(quest.goal, Goal::Collect | Goal::Defeat)
            {
                st.progress += 1;
            }
        }
    }

    fn quest_hit(&mut self, k: usize, goal: Goal) {
        for (q, quest) in self.game.quests.iter().enumerate() {
            let st = &mut self.quests[q];
            if st.active && !st.done && quest.target == k && quest.goal == goal {
                st.progress += 1;
            }
        }
    }

    /// The nearest living npc within talking range.
    pub fn npc_in_range(&self, at: DVec3) -> Option<usize> {
        self.ents
            .iter()
            .enumerate()
            .filter(|(_, e)| e.alive && self.game.kinds[e.kind].role == Role::Npc)
            .map(|(i, e)| (i, e.pos.distance(at)))
            .filter(|(_, d)| *d < TALK_RANGE + self.player_radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// What to do next, for the HUD.
    pub fn objective(&self) -> String {
        if let Some((q, st)) = self
            .quests
            .iter()
            .enumerate()
            .find(|(_, s)| s.active && !s.done)
        {
            let quest = &self.game.quests[q];
            return match quest.goal {
                Goal::Collect | Goal::Defeat => {
                    format!(
                        "{} ({}/{})",
                        self.game.quest_name(q),
                        st.progress,
                        quest.count
                    )
                }
                _ => self.game.quest_name(q),
            };
        }
        for r in &self.game.rules {
            if r.effects.contains(&Effect::Win) {
                return match r.event {
                    Event::Score(n) => format!("get {n} points"),
                    Event::Time(n) => format!("survive {n} seconds"),
                    Event::Cleared(k) => {
                        format!("get rid of every {}", self.game.name_of(k))
                    }
                    Event::Touch(_, Actor::Kind(k)) | Event::Touch(Actor::Kind(k), _) => {
                        format!("reach the {}", self.game.name_of(k))
                    }
                    Event::Done(q) => self.game.quest_name(q),
                    Event::Talk(k) => format!("talk to {}", self.game.name_of(k)),
                    _ => continue,
                };
            }
        }
        "survive".into()
    }

    /// Advances the game by `dt` seconds.
    pub fn step(&mut self, player: &mut PlayerView, input: Input, ground: &dyn Ground, dt: f64) {
        if self.outcome != Outcome::Playing {
            return;
        }
        self.time += dt;
        self.hurt_grace -= dt;
        if !self.started {
            self.started = true;
            self.fire(|e| *e == Event::Start, None, None, None, ground, player);
        }
        self.move_things(player, ground, dt);
        self.push_out_of_walls(player);
        self.grow_trail(player);
        self.touches(player, ground, dt);
        if input.interact {
            if let Some(i) = self.npc_in_range(player.pos) {
                let k = self.ents[i].kind;
                let talked = self.fire(
                    |e| *e == Event::Talk(k),
                    Some(i),
                    None,
                    Some(k),
                    ground,
                    player,
                );
                if !talked {
                    self.say(Some(k), LineType::Greet);
                }
                self.quest_hit(k, Goal::Talk);
            }
        }
        if input.fire {
            self.fire(|e| *e == Event::Fire, None, None, None, ground, player);
        }
        self.timers(ground, player);
        self.finish_quests(ground, player);
    }

    fn move_things(&mut self, player: &PlayerView, ground: &dyn Ground, dt: f64) {
        let pace = match self.game.world.pace {
            Pace::Slow => 0.6,
            Pace::Steady => 1.0,
            Pace::Fast => 1.5,
        };
        let me = player.pos;
        for i in 0..self.ents.len() {
            if !self.ents[i].alive {
                continue;
            }
            let k = self.ents[i].kind;
            let kind = self.game.kinds[k];
            let falls = self.kind_falls(k);
            let r = radius(kind.size);
            self.ents[i].age += dt;
            if kind.role == Role::Shot {
                let e = &mut self.ents[i];
                e.pos += e.vel * dt;
                if e.age > SHOT_LIFE {
                    e.alive = false;
                }
                continue;
            }
            let speed = kind.speed as f64 * pace;
            let turn = (self.rand() - 0.5) * 2.0 * dt;
            let jitter = self.rand();
            // In mazes, chasers follow the corridors.
            let pos = self.ents[i].pos;
            let corridor = matches!(self.ents[i].motion, Motion::Chase | Motion::Swarm)
                .then(|| self.path_step(pos, me))
                .flatten()
                .map(|n| n - pos);
            let e = &mut self.ents[i];
            let to_me = corridor.unwrap_or(me - e.pos);
            let dir = match e.motion {
                Motion::Still => DVec3::ZERO,
                Motion::Wander => {
                    e.heading += turn;
                    DVec3::new(e.heading.cos(), e.heading.sin(), 0.0)
                }
                Motion::Chase => to_me,
                Motion::Swarm => {
                    let t = e.age * 2.0 + e.id as f64;
                    to_me + DVec3::new(t.sin(), t.cos(), 0.0) * 8.0
                }
                Motion::Flee => {
                    if to_me.length() < 35.0 {
                        -to_me
                    } else {
                        e.heading += turn;
                        DVec3::new(e.heading.cos(), e.heading.sin(), 0.0)
                    }
                }
                Motion::Patrol => {
                    let off = e.pos.x - e.home.x;
                    if off > 15.0 {
                        e.heading = std::f64::consts::PI;
                    } else if off < -15.0 {
                        e.heading = 0.0;
                    }
                    DVec3::new(e.heading.cos(), 0.0, 0.0)
                }
                Motion::Orbit => {
                    let t = e.age * speed.max(1.0) / 8.0 + e.id as f64;
                    let target = e.home + DVec3::new(t.cos(), t.sin(), 0.0) * 8.0;
                    (target - e.pos) * 4.0
                }
                Motion::Bounce => {
                    if e.vel.length_squared() < 1e-6 {
                        e.vel = DVec3::new(e.heading.cos(), e.heading.sin(), jitter - 0.5)
                            * speed.max(1.0);
                    }
                    if e.pos.distance(e.home) > 40.0 {
                        e.vel = (e.home - e.pos).normalize_or_zero() * speed.max(1.0);
                    }
                    e.vel
                }
            };
            let two_d = self.two_d;
            let flat = |v: DVec3| {
                if two_d {
                    if falls {
                        DVec3::new(v.x, 0.0, 0.0)
                    } else {
                        DVec3::new(v.x, v.y, 0.0)
                    }
                } else if falls {
                    DVec3::new(v.x, v.y, 0.0)
                } else {
                    v
                }
            };
            let step = if e.motion == Motion::Orbit {
                flat(dir).clamp_length_max(speed.max(1.0) * 2.0) * dt
            } else {
                flat(dir).normalize_or_zero() * speed * dt
            };
            e.pos += step;
            // Nothing wanders off forever.
            let from_start = e.pos - self.start;
            if from_start.length() > 130.0 {
                e.pos = self.start + from_start.normalize() * 130.0;
                e.heading += std::f64::consts::PI;
                e.vel = -e.vel;
            }
            if falls || self.map.is_some() {
                let p = e.pos;
                let floored = self.on_floor(p, r, ground);
                self.ents[i].pos = floored;
            }
            // Things stay out of walls too.
            if !self.walls.is_empty() {
                let mut p = self.ents[i].pos;
                push_out(&self.walls, &mut p, r, self.two_d);
                self.ents[i].pos = p;
            }
        }
    }

    fn push_out_of_walls(&self, player: &mut PlayerView) {
        if !self.walls.is_empty() {
            push_out(&self.walls, &mut player.pos, self.player_radius, self.two_d);
        }
    }

    fn grow_trail(&mut self, player: &PlayerView) {
        if self.game.trail.is_none() {
            return;
        }
        let moved = self
            .trail
            .front()
            .is_none_or(|p| p.distance(player.pos) > 1.0);
        if moved {
            self.trail.push_front(player.pos);
            while self.trail.len() > self.trail_len.max(1) {
                self.trail.pop_back();
            }
        }
    }

    fn touches(&mut self, player: &mut PlayerView, ground: &dyn Ground, dt: f64) {
        let me = player.pos;
        let pr = self.player_radius;
        // Player and things: rules fire when a touch starts.
        for i in 0..self.ents.len() {
            if !self.ents[i].alive {
                continue;
            }
            let k = self.ents[i].kind;
            let r = radius(self.game.kinds[k].size);
            let touching = self.ents[i].pos.distance(me) < pr + r;
            let mut began = touching && !self.ents[i].touching_player;
            self.ents[i].touching_player = touching;
            // Something harmful that stays on you keeps hurting.
            if touching {
                self.ents[i].touch_time += dt;
                if self.ents[i].touch_time > HURT_GRACE && self.harms[k] {
                    self.ents[i].touch_time = 0.0;
                    began = true;
                }
            } else {
                self.ents[i].touch_time = 0.0;
            }
            if began && self.game.kinds[k].role != Role::Shot {
                self.quest_hit(k, Goal::Reach);
                self.fire(
                    |e| {
                        matches!(e, Event::Touch(Actor::Player, Actor::Kind(x)) if *x == k)
                            || matches!(e, Event::Touch(Actor::Kind(x), Actor::Player) if *x == k)
                    },
                    // "remove second" in "touch player k0" removes the k0.
                    Some(i),
                    Some(i),
                    Some(k),
                    ground,
                    player,
                );
            }
        }
        // Player and their own trail (skipping the newest bits right behind them).
        if self.game.trail.is_some() {
            let touching = self
                .trail
                .iter()
                .skip(6)
                .any(|p| p.distance(player.pos) < pr * 0.6);
            if touching && !self.touching_trail {
                self.fire(
                    |e| *e == Event::Touch(Actor::Player, Actor::Trail),
                    None,
                    None,
                    None,
                    ground,
                    player,
                );
            }
            self.touching_trail = touching;
        }
        // Thing and thing, only for pairs some rule cares about.
        let pairs: Vec<(usize, usize)> = self
            .game
            .rules
            .iter()
            .filter_map(|r| match r.event {
                Event::Touch(Actor::Kind(a), Actor::Kind(b)) => Some((a, b)),
                _ => None,
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        let mut now = HashSet::new();
        for (ka, kb) in pairs {
            let ra = radius(self.game.kinds[ka].size);
            let rb = radius(self.game.kinds[kb].size);
            let ia: Vec<usize> = (0..self.ents.len())
                .filter(|i| self.ents[*i].alive && self.ents[*i].kind == ka)
                .collect();
            let ib: Vec<usize> = (0..self.ents.len())
                .filter(|i| self.ents[*i].alive && self.ents[*i].kind == kb)
                .collect();
            for &i in &ia {
                for &j in &ib {
                    if i == j || !self.ents[i].alive || !self.ents[j].alive {
                        continue;
                    }
                    let mut d = self.ents[i].pos - self.ents[j].pos;
                    // Shots fly at the shooter's height; along the ground, aim is what counts.
                    let shot = self.game.kinds[ka].role == Role::Shot
                        || self.game.kinds[kb].role == Role::Shot;
                    if shot && self.game.world.gravity != Gravity::Zero {
                        if self.two_d {
                            d.y *= 0.5;
                        } else {
                            d.z = 0.0;
                        }
                    }
                    if d.length() < ra + rb {
                        let key = (self.ents[i].id, self.ents[j].id);
                        now.insert(key);
                        if !self.touching_pairs.contains(&key) {
                            self.fire(
                                |e| *e == Event::Touch(Actor::Kind(ka), Actor::Kind(kb)),
                                Some(i),
                                Some(j),
                                None,
                                ground,
                                player,
                            );
                            if self.outcome != Outcome::Playing {
                                return;
                            }
                        }
                    }
                }
            }
        }
        self.touching_pairs = now;
    }

    fn timers(&mut self, ground: &dyn Ground, player: &mut PlayerView) {
        for r in 0..self.game.rules.len() {
            if self.outcome != Outcome::Playing {
                return;
            }
            let event = self.game.rules[r].event;
            let due = match event {
                Event::Every(n) => {
                    if self.time >= self.every_due[r] {
                        self.every_due[r] += n as f64;
                        true
                    } else {
                        false
                    }
                }
                Event::Score(n) => !self.once_fired[r] && self.score >= n as i64,
                Event::Time(n) => !self.once_fired[r] && self.time >= n as f64,
                Event::Dead => !self.once_fired[r] && self.lives <= 0,
                Event::Cleared(k) => {
                    let alive = self.ents.iter().any(|e| e.alive && e.kind == k);
                    if alive {
                        self.cleared_armed[k] = true;
                        false
                    } else if self.cleared_armed[k] {
                        self.cleared_armed[k] = false;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if due {
                if !matches!(event, Event::Every(_) | Event::Cleared(_)) {
                    self.once_fired[r] = true;
                }
                let effects = self.game.rules[r].effects.clone();
                for e in effects {
                    if self.outcome != Outcome::Playing {
                        return;
                    }
                    self.apply(e, None, None, None, ground, player);
                }
            }
        }
    }

    fn finish_quests(&mut self, ground: &dyn Ground, player: &mut PlayerView) {
        for q in 0..self.quests.len() {
            let quest = self.game.quests[q];
            let need = match quest.goal {
                Goal::Collect | Goal::Defeat => quest.count,
                Goal::Reach | Goal::Talk => 1,
            };
            let st = self.quests[q];
            if st.active && !st.done && st.progress >= need {
                self.quests[q].done = true;
                self.quests[q].active = false;
                let name = self.game.quest_name(q);
                self.note(format!("quest done: {name}"));
                let giver = quest.giver;
                let handled = self.fire(
                    |e| *e == Event::Done(q),
                    None,
                    None,
                    Some(giver),
                    ground,
                    player,
                );
                if !handled {
                    self.score += 10;
                    self.say(Some(giver), LineType::Thanks);
                }
            }
        }
    }

    /// How many of kind `k` are alive.
    pub fn alive(&self, k: usize) -> usize {
        self.ents.iter().filter(|e| e.alive && e.kind == k).count()
    }
}

/// Map walls as solid geometry for the physics engine, in its axes (z up; 2D worlds are the
/// slice at y = 0).
pub struct Walls {
    pub cells: Vec<DVec3>,
    pub two_d: bool,
}

impl Play {
    pub fn walls(&self) -> Walls {
        Walls {
            cells: self.walls.clone(),
            two_d: self.two_d,
        }
    }
}

impl gm_physics::Collider for Walls {
    fn resolve(&self, p: DVec3, r: f64) -> Option<gm_physics::Contact> {
        let half = maze::CELL / 2.0;
        // Into game axes: 2D game positions are (x, height).
        let q = if self.two_d {
            DVec3::new(p.x, p.z, 0.0)
        } else {
            p
        };
        let mut best: Option<(f64, DVec3)> = None;
        for w in &self.cells {
            let (lo, hi) = if self.two_d {
                (
                    DVec3::new(w.x - half, w.y - half, f64::NEG_INFINITY),
                    DVec3::new(w.x + half, w.y + half, f64::INFINITY),
                )
            } else {
                (
                    DVec3::new(w.x - half, w.y - half, 0.0),
                    DVec3::new(w.x + half, w.y + half, maze::WALL_HEIGHT),
                )
            };
            let c = q.clamp(lo, hi);
            let d = q - c;
            let dist = d.length();
            if dist < r && best.is_none_or(|b| dist < b.0) {
                let n = if dist > 1e-9 { d / dist } else { DVec3::Z };
                best = Some((dist, n));
            }
        }
        let (dist, n) = best?;
        let moved = q + n * (r - dist);
        let (position, normal) = if self.two_d {
            (DVec3::new(moved.x, 0.0, moved.y), DVec3::new(n.x, 0.0, n.y))
        } else {
            (moved, n)
        };
        Some(gm_physics::Contact { position, normal })
    }
}

/// Two colliders as one: the world's content and a game's walls.
pub struct Both<'a>(
    pub &'a dyn gm_physics::Collider,
    pub &'a dyn gm_physics::Collider,
);

impl gm_physics::Collider for Both<'_> {
    fn resolve(&self, p: DVec3, r: f64) -> Option<gm_physics::Contact> {
        match self.0.resolve(p, r) {
            Some(a) => Some(self.1.resolve(a.position, r).unwrap_or(a)),
            None => self.1.resolve(p, r),
        }
    }
}

/// Pushes a sphere out of any wall cell it overlaps.
fn push_out(walls: &[DVec3], p: &mut DVec3, r: f64, two_d: bool) {
    let half = maze::CELL / 2.0;
    for w in walls {
        let d = *p - *w;
        let (dx, dy) = (d.x, d.y);
        if dx.abs() > half + r || dy.abs() > half + r {
            continue;
        }
        if !two_d && p.z - r > maze::WALL_HEIGHT {
            continue;
        }
        // Closest point on the cell's square to the centre.
        let cx = dx.clamp(-half, half);
        let cy = dy.clamp(-half, half);
        let (ox, oy) = (dx - cx, dy - cy);
        let dist = (ox * ox + oy * oy).sqrt();
        if dist < r {
            if dist > 1e-6 {
                let push = r - dist;
                p.x += ox / dist * push;
                p.y += oy / dist * push;
            } else if dx.abs() > dy.abs() {
                p.x = w.x + dx.signum() * (half + r);
            } else {
                p.y = w.y + dy.signum() * (half + r);
            }
        }
    }
}
