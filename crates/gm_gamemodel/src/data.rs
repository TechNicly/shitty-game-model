//! Training data: library games, grown by mutation and crossover.
//!
//! The library is a few dozen games, far too few to train on alone. Each game is mutated many
//! times (behaviours, counts, roles, places, rules added or dropped) and crossed with other
//! games (a kind and its rules carried over, with both games' tags). Every child has to pass
//! the grammar, so the model only ever sees programs that run.

use gm_game::lang::*;

/// A tiny deterministic random source (splitmix64).
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

/// One training example: tags, a depth bucket and the program.
#[derive(Clone, Debug)]
pub struct Example {
    pub tags: Vec<String>,
    pub depth: Depth,
    pub tokens: Vec<String>,
}

/// How much game there is, in four buckets. The scale model predicts it; the transformer is
/// told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    Tiny,
    Small,
    Medium,
    Deep,
}

impl Depth {
    pub const ALL: [Depth; 4] = [Depth::Tiny, Depth::Small, Depth::Medium, Depth::Deep];
    pub fn token(self) -> &'static str {
        match self {
            Depth::Tiny => "d:tiny",
            Depth::Small => "d:small",
            Depth::Medium => "d:medium",
            Depth::Deep => "d:deep",
        }
    }
    pub fn word(self) -> &'static str {
        &self.token()[2..]
    }
    pub fn of_score(s: f64) -> Depth {
        if s < 14.0 {
            Depth::Tiny
        } else if s < 22.0 {
            Depth::Small
        } else if s < 34.0 {
            Depth::Medium
        } else {
            Depth::Deep
        }
    }
    /// The middle of the bucket, for regression targets.
    pub fn centre(self) -> f64 {
        match self {
            Depth::Tiny => 10.0,
            Depth::Small => 18.0,
            Depth::Medium => 28.0,
            Depth::Deep => 45.0,
        }
    }
    /// How many tokens a game of this depth should take, roughly.
    pub fn budget(self) -> usize {
        match self {
            Depth::Tiny => 110,
            Depth::Small => 170,
            Depth::Medium => 260,
            Depth::Deep => 380,
        }
    }
}

/// Words that describe size rather than genre; they belong to the scale model.
pub const SIZE_WORDS: &[&str] = &["tiny", "small", "medium", "deep"];

/// The genre and subject tags of a game, without its size words.
pub fn tags_of(g: &Game) -> Vec<String> {
    g.tags
        .iter()
        .filter(|t| !SIZE_WORDS.contains(&t.as_str()))
        .cloned()
        .collect()
}

pub fn example(g: &Game, tags: Vec<String>) -> Example {
    Example {
        tags,
        depth: Depth::of_score(g.depth_score()),
        tokens: g.tokens(),
    }
}

/// Re-reads a game through the grammar: true if it would run.
pub fn valid(g: &Game) -> bool {
    parse_tokens(&g.tokens()).is_ok()
}

fn near_num(rng: &mut Rng, n: u32, lo: u32, hi: u32) -> u32 {
    let i = NUMS.iter().position(|x| *x == n).unwrap_or(0) as isize;
    let j = (i + rng.pick(&[-2isize, -1, 1, 2])).clamp(0, NUMS.len() as isize - 1) as usize;
    NUMS[j].clamp(lo, hi)
}

/// One random change. Returns None if the change didn't make sense for this game.
pub fn mutate(g: &Game, rng: &mut Rng) -> Option<Game> {
    let mut c = g.clone();
    let nk = c.kinds.len();
    match rng.below(12) {
        0 => {
            let k = rng.below(nk);
            if c.kinds[k].role == Role::Shot {
                return None;
            }
            c.kinds[k].motion = rng.pick(Motion::ALL);
        }
        1 => {
            let k = rng.below(nk);
            c.kinds[k].count = near_num(rng, c.kinds[k].count, 0, 60);
        }
        2 => {
            let k = rng.below(nk);
            c.kinds[k].speed = near_num(rng, c.kinds[k].speed, 0, 60);
        }
        3 => {
            let k = rng.below(nk);
            c.kinds[k].place = rng.pick(Place::ALL);
        }
        4 => {
            let k = rng.below(nk);
            c.kinds[k].shape = rng.pick(Shape::ALL);
            c.kinds[k].size = rng.pick(Size::ALL);
        }
        5 => {
            // Swap within families: things to get, things to avoid.
            let k = rng.below(nk);
            c.kinds[k].role = match c.kinds[k].role {
                Role::Pickup => Role::Goal,
                Role::Goal => Role::Pickup,
                Role::Enemy => Role::Hazard,
                Role::Hazard => Role::Enemy,
                _ => return None,
            };
        }
        6 => {
            c.world.terrain = rng.pick(&[
                Terrain::Empty,
                Terrain::Blocks,
                Terrain::Hills,
                Terrain::Asteroids,
                Terrain::City,
            ]);
            if c.world.dims == Dims::Two && c.world.terrain == Terrain::Asteroids {
                return None;
            }
        }
        7 => {
            c.world.gravity = rng.pick(Gravity::ALL);
            c.player.motion = match (c.world.dims, c.world.gravity) {
                (Dims::Two, _) => PMove::Platform,
                (_, Gravity::Zero) => PMove::Fly,
                _ => PMove::Walk,
            };
        }
        8 => c.world.pace = rng.pick(Pace::ALL),
        9 => {
            // Drop a rule (the grammar rejects it if it was the only win or lose).
            if c.rules.len() < 3 {
                return None;
            }
            let r = rng.below(c.rules.len());
            c.rules.remove(r);
        }
        10 => {
            // A timed wave of something that isn't a shot.
            let ks: Vec<usize> = (0..nk).filter(|k| c.kinds[*k].role != Role::Shot).collect();
            if ks.is_empty() || c.rules.len() >= MAX_RULES {
                return None;
            }
            let k = rng.pick(&ks);
            let every = rng.pick(&[5, 8, 10, 12, 15, 20, 30]);
            let n = rng.pick(&[1, 2, 3, 4]);
            let at = c.rules.len().min(rng.below(c.rules.len() + 1));
            c.rules.insert(
                at,
                Rule {
                    event: Event::Every(every),
                    effects: vec![Effect::Spawn(k, n, rng.pick(Place::ALL))],
                },
            );
        }
        _ => {
            c.player.speed = near_num(rng, c.player.speed, 2, 60);
            c.player.lives = near_num(rng, c.player.lives, 1, 10);
        }
    }
    valid(&c).then_some(c)
}

/// Carries one kind and the rules that only involve it (and the player) from `b` into `a`.
pub fn crossover(a: &Game, b: &Game, rng: &mut Rng) -> Option<Game> {
    if a.kinds.len() >= MAX_KINDS || b.kinds.is_empty() {
        return None;
    }
    let j = rng.below(b.kinds.len());
    if matches!(b.kinds[j].role, Role::Shot | Role::Npc) {
        return None;
    }
    let new = a.kinds.len();
    let mut c = a.clone();
    c.kinds.push(b.kinds[j]);
    c.names.push(b.names.get(j).cloned().flatten());
    let only_j = |r: &Rule| -> bool {
        let ev_ok = match r.event {
            Event::Touch(Actor::Player, Actor::Kind(x))
            | Event::Touch(Actor::Kind(x), Actor::Player) => x == j,
            Event::Cleared(x) => x == j,
            _ => false,
        };
        ev_ok
            && r.effects.iter().all(|e| match e {
                Effect::Spawn(x, _, _) | Effect::Set(x, _) => *x == j,
                Effect::Begin(_) | Effect::Shoot(_) | Effect::Grow => false,
                _ => true,
            })
    };
    let remap_actor = |a: Actor| match a {
        Actor::Kind(_) => Actor::Kind(new),
        x => x,
    };
    for r in b.rules.iter().filter(|r| only_j(r)) {
        if c.rules.len() >= MAX_RULES {
            break;
        }
        let event = match r.event {
            Event::Touch(x, y) => Event::Touch(remap_actor(x), remap_actor(y)),
            Event::Cleared(_) => Event::Cleared(new),
            e => e,
        };
        let effects = r
            .effects
            .iter()
            .map(|e| match *e {
                Effect::Spawn(_, n, p) => Effect::Spawn(new, n, p),
                Effect::Set(_, m) => Effect::Set(new, m),
                e => e,
            })
            .collect();
        c.rules.push(Rule { event, effects });
    }
    let mut tags = tags_of(a);
    for t in tags_of(b).into_iter().take(2) {
        if !tags.contains(&t) {
            tags.push(t);
        }
    }
    c.tags = tags;
    valid(&c).then_some(c)
}

/// The whole training set: each library game, `per_game` mutants of it (one to three changes
/// each), and crossovers between random pairs. Tags are sometimes thinned so the model copes
/// with prompts that only name one or two.
pub fn build(games: &[Game], per_game: usize, seed: u64) -> Vec<Example> {
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    for g in games {
        out.push(example(g, tags_of(g)));
        let mut made = 0;
        let mut tries = 0;
        while made < per_game && tries < per_game * 6 {
            tries += 1;
            let mut c = g.clone();
            let steps = 1 + rng.below(3);
            let mut ok = true;
            for _ in 0..steps {
                match mutate(&c, &mut rng) {
                    Some(m) => c = m,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            // Half the time, a crossover on top.
            if rng.unit() < 0.5 && games.len() > 1 {
                let b = &games[rng.below(games.len())];
                if let Some(x) = crossover(&c, b, &mut rng) {
                    c = x;
                }
            }
            let mut tags = if c.tags.is_empty() {
                tags_of(g)
            } else {
                tags_of(&c)
            };
            if tags.len() > 2 && rng.unit() < 0.4 {
                // Keep a random subset of at least two.
                let keep = 2 + rng.below(tags.len() - 1);
                while tags.len() > keep {
                    let i = rng.below(tags.len());
                    tags.remove(i);
                }
            }
            out.push(example(&c, tags));
            made += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Vec<Game> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
        gm_game::library::Library::load(&dir)
            .games
            .into_iter()
            .map(|(_, g)| g)
            .collect()
    }

    #[test]
    fn every_grown_example_passes_the_grammar_and_depth_spreads_out() {
        let games = lib();
        let set = build(&games, 20, 1);
        assert!(set.len() > games.len() * 15, "only {}", set.len());
        for e in &set {
            assert!(parse_tokens(&e.tokens).is_ok());
        }
        let mut counts = [0usize; 4];
        for g in &games {
            counts[Depth::of_score(g.depth_score()) as usize] += 1;
        }
        // The library has every depth in it.
        assert!(counts.iter().all(|c| *c > 0), "{counts:?}");
    }
}
