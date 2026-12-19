//! The game language: words, the program a game is, and the grammar.
//!
//! A game is a short program. Its structure is a stream of tokens the game model learns and
//! writes; its text (title, names, dialogue) sits on separate lines the model never sees.
//! [`expect`] reads a prefix of tokens and says which tokens may come next, so the model can be
//! held to programs that always run.

use std::fmt::Write as _;

macro_rules! words {
    ($(#[$m:meta])* $name:ident { $($v:ident = $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn word(self) -> &'static str {
                match self { $($name::$v => $s),* }
            }
            pub fn from_word(w: &str) -> Option<Self> {
                match w { $($s => Some($name::$v),)* _ => None }
            }
        }
    };
}

words!(Dims { Two = "2d", Three = "3d" });
words!(
    /// The ground the game is played on. Maze is a walled arena from a map.
    Terrain { Empty = "empty", Blocks = "blocks", Hills = "hills", Asteroids = "asteroids",
              City = "city", Maze = "maze" }
);
words!(Gravity { Zero = "zero", Low = "low", Normal = "normal", Heavy = "heavy" });
words!(Pace { Slow = "slow", Steady = "steady", Fast = "fast" });
words!(PMove { Walk = "walk", Fly = "fly", Platform = "platform" });
words!(
    /// What a kind of thing is for.
    Role { Pickup = "pickup", Enemy = "enemy", Hazard = "hazard", Npc = "npc", Goal = "goal",
           Prop = "prop", Wall = "wall", Shot = "shot" }
);
words!(Shape { Box = "box", Ball = "ball", Spike = "spike", Tall = "tall", Flat = "flat" });
words!(Size { Small = "small", Medium = "medium", Big = "big" });
words!(
    /// How a kind of thing moves.
    Motion { Still = "still", Wander = "wander", Chase = "chase", Flee = "flee",
             Patrol = "patrol", Orbit = "orbit", Bounce = "bounce", Swarm = "swarm" }
);
words!(Place { Scatter = "scatter", Ring = "ring", Line = "line", Near = "near", Far = "far",
               Center = "center", Edges = "edges", Grid = "grid" });
words!(Goal { Collect = "collect", Defeat = "defeat", Reach = "reach", Talk = "talk" });
words!(
    /// What a line of dialogue is for.
    LineType { Greet = "greet", Hint = "hint", Offer = "offer", Thanks = "thanks",
               Taunt = "taunt", Joke = "joke", Rumor = "rumor", Warn = "warn", Cheer = "cheer" }
);
words!(Stat { Score = "score", Lives = "lives" });

/// The numbers the language can say. Few, so the model learns them.
pub const NUMS: &[u32] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 20, 25, 30, 40, 50, 60, 90, 120, 180, 300,
];
pub const MAX_KINDS: usize = 8;
pub const MAX_QUESTS: usize = 4;
pub const MAX_RULES: usize = 28;
pub const MAX_EFFECTS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct World {
    pub dims: Dims,
    pub terrain: Terrain,
    pub gravity: Gravity,
    pub pace: Pace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    pub motion: PMove,
    pub lives: u32,
    pub speed: u32,
}

/// The player leaves a trail behind them, like a snake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trail {
    pub deadly: bool,
    pub start: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub role: Role,
    pub shape: Shape,
    pub size: Size,
    pub motion: Motion,
    pub speed: u32,
    pub count: u32,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quest {
    pub goal: Goal,
    pub target: usize,
    pub count: u32,
    pub giver: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    Player,
    Trail,
    Kind(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Touch(Actor, Actor),
    Every(u32),
    Start,
    Talk(usize),
    Fire,
    Cleared(usize),
    Score(u32),
    Time(u32),
    Dead,
    Done(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Add(Stat, u32),
    Sub(Stat, u32),
    /// Remove one side of a touch: false = the first, true = the second.
    Remove(bool),
    Spawn(usize, u32, Place),
    Win,
    Lose,
    Grow,
    Faster,
    Slower,
    Respawn,
    Say(LineType),
    Begin(usize),
    Shoot(usize),
    Set(usize, Motion),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub event: Event,
    pub effects: Vec<Effect>,
}

/// A whole game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub title: String,
    pub tags: Vec<String>,
    /// A library map for maze terrain.
    pub map: Option<String>,
    pub world: World,
    pub player: Player,
    pub trail: Option<Trail>,
    pub kinds: Vec<Kind>,
    pub quests: Vec<Quest>,
    pub rules: Vec<Rule>,
    /// A name per kind, if it has one.
    pub names: Vec<Option<String>>,
    pub quest_names: Vec<Option<String>>,
    /// Dialogue: (kind, what the line is for, the words).
    pub lines: Vec<(usize, LineType, String)>,
}

impl Game {
    /// What a kind is called: its name, or its role.
    pub fn name_of(&self, k: usize) -> String {
        self.names
            .get(k)
            .cloned()
            .flatten()
            .unwrap_or_else(|| self.kinds.get(k).map_or("thing", |k| k.role.word()).into())
    }

    pub fn quest_name(&self, q: usize) -> String {
        if let Some(Some(n)) = self.quest_names.get(q) {
            return n.clone();
        }
        let Some(quest) = self.quests.get(q) else {
            return "a quest".into();
        };
        let target = self.name_of(quest.target);
        match quest.goal {
            Goal::Collect => format!("collect {} {target}", quest.count),
            Goal::Defeat => format!("defeat {} {target}", quest.count),
            Goal::Reach => format!("reach the {target}"),
            Goal::Talk => format!("talk to {target}"),
        }
    }

    /// Statements, npcs, quests and dialogue: how much game there is. The scale model learns
    /// to predict this from tags.
    pub fn depth_score(&self) -> f64 {
        let npcs = self.kinds.iter().filter(|k| k.role == Role::Npc).count();
        let talk = self
            .rules
            .iter()
            .filter(|r| matches!(r.event, Event::Talk(_)))
            .count();
        self.kinds.len() as f64
            + self.rules.len() as f64
            + 3.0 * npcs as f64
            + 4.0 * self.quests.len() as f64
            + 2.0 * talk as f64
            + 0.5 * self.lines.len() as f64
    }

    /// The structure as model tokens (no text).
    pub fn tokens(&self) -> Vec<String> {
        self.statements().concat()
    }

    /// The structure, one statement per entry.
    pub fn statements(&self) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = vec![vec!["game".into()]];
        let mut t: Vec<String> = Vec::new();
        macro_rules! push {
            ($x:expr) => {
                t.push(($x).to_string())
            };
        }
        macro_rules! done {
            () => {
                out.push(std::mem::take(&mut t))
            };
        }
        let w = &self.world;
        for s in [
            "world",
            w.dims.word(),
            w.terrain.word(),
            w.gravity.word(),
            w.pace.word(),
        ] {
            push!(s);
        }
        let p = &self.player;
        push!("player");
        push!(p.motion.word());
        push!("lives");
        push!(&p.lives.to_string());
        push!("speed");
        push!(&p.speed.to_string());
        done!();
        if let Some(tr) = self.trail {
            push!("trail");
            push!(if tr.deadly { "deadly" } else { "safe" });
            push!(&tr.start.to_string());
            done!();
        }
        for (i, k) in self.kinds.iter().enumerate() {
            push!("kind");
            push!(&format!("k{i}"));
            for s in [
                k.role.word(),
                k.shape.word(),
                k.size.word(),
                k.motion.word(),
            ] {
                push!(s);
            }
            push!("speed");
            push!(&k.speed.to_string());
            push!("count");
            push!(&k.count.to_string());
            push!("place");
            push!(k.place.word());
            done!();
        }
        for (i, q) in self.quests.iter().enumerate() {
            push!("quest");
            push!(&format!("q{i}"));
            push!(q.goal.word());
            push!(&format!("k{}", q.target));
            push!("count");
            push!(&q.count.to_string());
            push!("giver");
            push!(&format!("k{}", q.giver));
            done!();
        }
        for r in &self.rules {
            push!("on");
            for s in event_tokens(&r.event) {
                push!(&s);
            }
            push!("do");
            for e in &r.effects {
                for s in effect_tokens(e) {
                    push!(&s);
                }
            }
            push!(";");
            done!();
        }
        push!("end");
        done!();
        out
    }

    /// The game as a library file.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        if !self.title.is_empty() {
            let _ = writeln!(out, "title \"{}\"", clean_text(&self.title));
        }
        if !self.tags.is_empty() {
            let _ = writeln!(out, "tags {}", self.tags.join(" "));
        }
        if let Some(m) = &self.map {
            let _ = writeln!(out, "map {m}");
        }
        // One statement per line.
        for st in self.statements() {
            out.push_str(&st.join(" "));
            out.push('\n');
        }
        for (k, n) in self.names.iter().enumerate() {
            if let Some(n) = n {
                let _ = writeln!(out, "name k{k} \"{}\"", clean_text(n));
            }
        }
        for (q, n) in self.quest_names.iter().enumerate() {
            if let Some(n) = n {
                let _ = writeln!(out, "name q{q} \"{}\"", clean_text(n));
            }
        }
        for (k, ty, text) in &self.lines {
            let _ = writeln!(out, "line k{k} {} \"{}\"", ty.word(), clean_text(text));
        }
        out
    }
}

fn clean_text(s: &str) -> String {
    s.replace(['"', '\n', '\r'], " ").trim().to_string()
}

fn actor_token(a: &Actor) -> String {
    match a {
        Actor::Player => "player".into(),
        Actor::Trail => "trail".into(),
        Actor::Kind(k) => format!("k{k}"),
    }
}

fn event_tokens(e: &Event) -> Vec<String> {
    let s = |x: &str| x.to_string();
    match e {
        Event::Touch(a, b) => vec![s("touch"), actor_token(a), actor_token(b)],
        Event::Every(n) => vec![s("every"), n.to_string()],
        Event::Start => vec![s("start")],
        Event::Talk(k) => vec![s("talk"), format!("k{k}")],
        Event::Fire => vec![s("fire")],
        Event::Cleared(k) => vec![s("cleared"), format!("k{k}")],
        Event::Score(n) => vec![s("score"), n.to_string()],
        Event::Time(n) => vec![s("time"), n.to_string()],
        Event::Dead => vec![s("dead")],
        Event::Done(q) => vec![s("done"), format!("q{q}")],
    }
}

fn effect_tokens(e: &Effect) -> Vec<String> {
    let s = |x: &str| x.to_string();
    match e {
        Effect::Add(st, n) => vec![s("add"), s(st.word()), n.to_string()],
        Effect::Sub(st, n) => vec![s("sub"), s(st.word()), n.to_string()],
        Effect::Remove(second) => vec![s("remove"), s(if *second { "second" } else { "first" })],
        Effect::Spawn(k, n, p) => vec![s("spawn"), format!("k{k}"), n.to_string(), s(p.word())],
        Effect::Win => vec![s("win")],
        Effect::Lose => vec![s("lose")],
        Effect::Grow => vec![s("grow")],
        Effect::Faster => vec![s("faster")],
        Effect::Slower => vec![s("slower")],
        Effect::Respawn => vec![s("respawn")],
        Effect::Say(t) => vec![s("say"), s(t.word())],
        Effect::Begin(q) => vec![s("begin"), format!("q{q}")],
        Effect::Shoot(k) => vec![s("shoot"), format!("k{k}")],
        Effect::Set(k, m) => vec![s("set"), format!("k{k}"), s(m.word())],
    }
}

/// Every token the structure can use: the model's vocabulary.
pub fn vocabulary() -> Vec<String> {
    let mut v: Vec<String> = [
        "game", "world", "player", "lives", "speed", "trail", "deadly", "safe", "kind", "count",
        "place", "quest", "giver", "on", "do", ";", "end", "touch", "every", "start", "talk",
        "fire", "cleared", "score", "time", "dead", "done", "add", "sub", "remove", "first",
        "second", "spawn", "win", "lose", "grow", "faster", "slower", "respawn", "say", "begin",
        "shoot", "set",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut add = |w: &str| {
        if !v.iter().any(|x| x == w) {
            v.push(w.to_string());
        }
    };
    Dims::ALL.iter().for_each(|x| add(x.word()));
    Terrain::ALL.iter().for_each(|x| add(x.word()));
    Gravity::ALL.iter().for_each(|x| add(x.word()));
    Pace::ALL.iter().for_each(|x| add(x.word()));
    PMove::ALL.iter().for_each(|x| add(x.word()));
    Role::ALL.iter().for_each(|x| add(x.word()));
    Shape::ALL.iter().for_each(|x| add(x.word()));
    Size::ALL.iter().for_each(|x| add(x.word()));
    Motion::ALL.iter().for_each(|x| add(x.word()));
    Place::ALL.iter().for_each(|x| add(x.word()));
    Goal::ALL.iter().for_each(|x| add(x.word()));
    LineType::ALL.iter().for_each(|x| add(x.word()));
    Stat::ALL.iter().for_each(|x| add(x.word()));
    NUMS.iter().for_each(|n| add(&n.to_string()));
    (0..MAX_KINDS).for_each(|k| add(&format!("k{k}")));
    (0..MAX_QUESTS).for_each(|q| add(&format!("q{q}")));
    v
}

/// Why reading stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The tokens ran out; any of these may come next.
    Need(Vec<String>),
    /// A token that can't be there.
    Bad(String),
}

/// What a prefix allows next.
pub fn expect(tokens: &[String]) -> Result<(), Stop> {
    Reader::new(tokens).program().map(|_| ())
}

/// Parses a whole token stream.
pub fn parse_tokens(tokens: &[String]) -> Result<Game, String> {
    let mut r = Reader::new(tokens);
    match r.program() {
        Ok(g) if r.i == tokens.len() => Ok(g),
        Ok(_) => Err(format!("extra tokens after end at {}", r.i)),
        Err(Stop::Need(n)) => Err(format!("unfinished: expected one of {}", n.join(" "))),
        Err(Stop::Bad(b)) => Err(b),
    }
}

/// Reads a library file: structure lines plus title, tags, map, name and line lines.
pub fn parse_text(text: &str) -> Result<Game, String> {
    let mut tokens = Vec::new();
    let mut title = String::new();
    let mut tags = Vec::new();
    let mut map = None;
    let mut names: Vec<(String, String)> = Vec::new();
    let mut lines: Vec<(String, String, String)> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        let quoted = || -> Result<String, String> {
            let a = rest
                .find('"')
                .ok_or(format!("line {}: missing quote", n + 1))?;
            let b = rest.rfind('"').filter(|b| *b > a);
            let b = b.ok_or(format!("line {}: missing closing quote", n + 1))?;
            Ok(rest[a + 1..b].trim().to_string())
        };
        match head {
            "title" => title = quoted()?,
            "tags" => tags = rest.split_whitespace().map(|t| t.to_lowercase()).collect(),
            "map" => map = Some(rest.trim().to_string()),
            "name" => {
                let who = rest.split_whitespace().next().unwrap_or("").to_string();
                names.push((who, quoted()?));
            }
            "line" => {
                let mut it = rest.split_whitespace();
                let who = it.next().unwrap_or("").to_string();
                let ty = it.next().unwrap_or("").to_string();
                lines.push((who, ty, quoted()?));
            }
            _ => tokens.extend(line.split_whitespace().map(|t| t.to_lowercase())),
        }
    }
    let mut g = parse_tokens(&tokens)?;
    g.title = title;
    g.tags = tags;
    g.map = map;
    for (who, text) in names {
        if let Some(k) = slot(&who, 'k').filter(|k| *k < g.kinds.len()) {
            g.names[k] = Some(text);
        } else if let Some(q) = slot(&who, 'q').filter(|q| *q < g.quests.len()) {
            g.quest_names[q] = Some(text);
        } else {
            return Err(format!("name for unknown {who}"));
        }
    }
    for (who, ty, text) in lines {
        let k = slot(&who, 'k')
            .filter(|k| *k < g.kinds.len())
            .ok_or(format!("line for unknown {who}"))?;
        let ty = LineType::from_word(&ty).ok_or(format!("unknown line type {ty}"))?;
        g.lines.push((k, ty, text));
    }
    Ok(g)
}

fn slot(w: &str, letter: char) -> Option<usize> {
    w.strip_prefix(letter)?.parse().ok()
}

fn words_of<T: Copy>(all: &[T], word: impl Fn(T) -> &'static str) -> Vec<String> {
    all.iter().map(|x| word(*x).to_string()).collect()
}

fn nums(lo: u32, hi: u32) -> Vec<String> {
    NUMS.iter()
        .filter(|n| **n >= lo && **n <= hi)
        .map(|n| n.to_string())
        .collect()
}

/// Recursive-descent reader that reports what it needed when the tokens run out.
struct Reader<'a> {
    t: &'a [String],
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(t: &'a [String]) -> Self {
        Self { t, i: 0 }
    }

    fn take(&mut self, opts: Vec<String>) -> Result<String, Stop> {
        match self.t.get(self.i) {
            None => Err(Stop::Need(opts)),
            Some(w) if opts.contains(w) => {
                self.i += 1;
                Ok(w.clone())
            }
            Some(w) => Err(Stop::Bad(format!(
                "token {}: \"{w}\" can't go here (expected {})",
                self.i,
                opts.join(" ")
            ))),
        }
    }

    fn word(&mut self, w: &str) -> Result<(), Stop> {
        self.take(vec![w.to_string()]).map(|_| ())
    }

    fn pick<T: Copy>(
        &mut self,
        all: &[T],
        word: impl Fn(T) -> &'static str,
        from: impl Fn(&str) -> Option<T>,
    ) -> Result<T, Stop> {
        let w = self.take(words_of(all, &word))?;
        Ok(from(&w).expect("taken from the list"))
    }

    fn num(&mut self, lo: u32, hi: u32) -> Result<u32, Stop> {
        Ok(self.take(nums(lo, hi))?.parse().expect("numbers parse"))
    }

    fn kref(&mut self, g: &Game, ok: impl Fn(&Kind) -> bool) -> Result<usize, Stop> {
        let opts: Vec<String> = (0..g.kinds.len())
            .filter(|k| ok(&g.kinds[*k]))
            .map(|k| format!("k{k}"))
            .collect();
        let w = self.take(opts)?;
        Ok(slot(&w, 'k').expect("kind slot"))
    }

    fn qref(&mut self, g: &Game) -> Result<usize, Stop> {
        let w = self.take((0..g.quests.len()).map(|q| format!("q{q}")).collect())?;
        Ok(slot(&w, 'q').expect("quest slot"))
    }

    fn program(&mut self) -> Result<Game, Stop> {
        self.word("game")?;
        self.word("world")?;
        let world = World {
            dims: self.pick(Dims::ALL, Dims::word, Dims::from_word)?,
            terrain: self.pick(Terrain::ALL, Terrain::word, Terrain::from_word)?,
            gravity: self.pick(Gravity::ALL, Gravity::word, Gravity::from_word)?,
            pace: self.pick(Pace::ALL, Pace::word, Pace::from_word)?,
        };
        self.word("player")?;
        // How you move has to fit the world: side views are platformers, no gravity means
        // flying, otherwise walk or fly.
        let moves: &[PMove] = match (world.dims, world.gravity) {
            (Dims::Two, _) => &[PMove::Platform],
            (_, Gravity::Zero) => &[PMove::Fly],
            _ => &[PMove::Walk, PMove::Fly],
        };
        let motion = self.pick(moves, PMove::word, PMove::from_word)?;
        self.word("lives")?;
        let lives = self.num(1, 10)?;
        self.word("speed")?;
        let speed = self.num(2, 60)?;
        let mut g = Game {
            title: String::new(),
            tags: Vec::new(),
            map: None,
            world,
            player: Player {
                motion,
                lives,
                speed,
            },
            trail: None,
            kinds: Vec::new(),
            quests: Vec::new(),
            rules: Vec::new(),
            names: Vec::new(),
            quest_names: Vec::new(),
            lines: Vec::new(),
        };
        loop {
            let has = |e: Effect| g.rules.iter().any(|r| r.effects.contains(&e));
            let can_end = !g.kinds.is_empty() && has(Effect::Win) && has(Effect::Lose);
            let mut opts: Vec<String> = Vec::new();
            if g.trail.is_none() && g.kinds.is_empty() {
                opts.push("trail".into());
            }
            if g.kinds.len() < MAX_KINDS {
                opts.push("kind".into());
            }
            let has_npc = g.kinds.iter().any(|k| k.role == Role::Npc);
            if has_npc && g.quests.len() < MAX_QUESTS {
                opts.push("quest".into());
            }
            if !g.kinds.is_empty() && g.rules.len() < MAX_RULES {
                opts.push("on".into());
            }
            if can_end {
                opts.push("end".into());
            }
            match self.take(opts)?.as_str() {
                "trail" => {
                    let deadly = self.take(vec!["deadly".into(), "safe".into()])? == "deadly";
                    let start = self.num(1, 20)?;
                    g.trail = Some(Trail { deadly, start });
                }
                "kind" => {
                    self.word(&format!("k{}", g.kinds.len()))?;
                    let role = self.pick(Role::ALL, Role::word, Role::from_word)?;
                    let shape = self.pick(Shape::ALL, Shape::word, Shape::from_word)?;
                    let size = self.pick(Size::ALL, Size::word, Size::from_word)?;
                    let motion = self.pick(Motion::ALL, Motion::word, Motion::from_word)?;
                    self.word("speed")?;
                    let speed = self.num(0, 60)?;
                    self.word("count")?;
                    let count = self.num(0, 60)?;
                    self.word("place")?;
                    let place = self.pick(Place::ALL, Place::word, Place::from_word)?;
                    g.kinds.push(Kind {
                        role,
                        shape,
                        size,
                        motion,
                        speed,
                        count,
                        place,
                    });
                    g.names.push(None);
                }
                "quest" => {
                    self.word(&format!("q{}", g.quests.len()))?;
                    let goal = self.pick(Goal::ALL, Goal::word, Goal::from_word)?;
                    let target = match goal {
                        Goal::Talk => self.kref(&g, |k| k.role == Role::Npc)?,
                        _ => self.kref(&g, |k| k.role != Role::Shot)?,
                    };
                    self.word("count")?;
                    let count = self.num(1, 30)?;
                    self.word("giver")?;
                    let giver = self.kref(&g, |k| k.role == Role::Npc)?;
                    g.quests.push(Quest {
                        goal,
                        target,
                        count,
                        giver,
                    });
                    g.quest_names.push(None);
                }
                "on" => {
                    let rule = self.rule(&g)?;
                    g.rules.push(rule);
                }
                _ => return Ok(g), // "end"
            }
        }
    }

    fn rule(&mut self, g: &Game) -> Result<Rule, Stop> {
        let mut opts: Vec<&str> = vec!["touch", "every", "start", "cleared", "score", "time"];
        if g.player.lives > 0 {
            opts.push("dead");
        }
        if g.kinds.iter().any(|k| k.role == Role::Npc) {
            opts.push("talk");
        }
        if g.kinds.iter().any(|k| k.role == Role::Shot) {
            opts.push("fire");
        }
        if !g.quests.is_empty() {
            opts.push("done");
        }
        let event = match self
            .take(opts.iter().map(|s| s.to_string()).collect())?
            .as_str()
        {
            "touch" => {
                let mut first = vec!["player".to_string()];
                first.extend((0..g.kinds.len()).map(|k| format!("k{k}")));
                let a = self.take(first)?;
                let mut second: Vec<String> = Vec::new();
                if a == "player" && g.trail.is_some() {
                    second.push("trail".into());
                }
                if a != "player" {
                    second.push("player".into());
                }
                second.extend((0..g.kinds.len()).map(|k| format!("k{k}")));
                let b = self.take(second)?;
                let actor = |w: &str| match w {
                    "player" => Actor::Player,
                    "trail" => Actor::Trail,
                    k => Actor::Kind(slot(k, 'k').expect("kind")),
                };
                Event::Touch(actor(&a), actor(&b))
            }
            "every" => Event::Every(self.num(1, 120)?),
            "start" => Event::Start,
            "talk" => Event::Talk(self.kref(g, |k| k.role == Role::Npc)?),
            "fire" => Event::Fire,
            "cleared" => Event::Cleared(self.kref(g, |_| true)?),
            "score" => Event::Score(self.num(1, 300)?),
            "time" => Event::Time(self.num(5, 300)?),
            "dead" => Event::Dead,
            _ => Event::Done(self.qref(g)?),
        };
        self.word("do")?;
        let mut effects = Vec::new();
        loop {
            let mut opts: Vec<&str> = Vec::new();
            if effects.len() < MAX_EFFECTS {
                opts.extend([
                    "add", "sub", "spawn", "win", "lose", "faster", "slower", "respawn", "say",
                    "set",
                ]);
                if let Event::Touch(a, b) = event {
                    if matches!(a, Actor::Kind(_)) || matches!(b, Actor::Kind(_)) {
                        opts.push("remove");
                    }
                }
                if g.trail.is_some() {
                    opts.push("grow");
                }
                if !g.quests.is_empty() {
                    opts.push("begin");
                }
                if g.kinds.iter().any(|k| k.role == Role::Shot) {
                    opts.push("shoot");
                }
            }
            if !effects.is_empty() {
                opts.push(";");
            }
            let e = match self
                .take(opts.iter().map(|s| s.to_string()).collect())?
                .as_str()
            {
                ";" => break,
                "add" | "sub" => {
                    let add = self.t[self.i - 1] == "add";
                    let stat = self.pick(Stat::ALL, Stat::word, Stat::from_word)?;
                    let n = self.num(1, 100)?;
                    if add {
                        Effect::Add(stat, n)
                    } else {
                        Effect::Sub(stat, n)
                    }
                }
                "remove" => {
                    let mut sides = Vec::new();
                    if let Event::Touch(a, b) = event {
                        if matches!(a, Actor::Kind(_)) {
                            sides.push("first".to_string());
                        }
                        if matches!(b, Actor::Kind(_)) {
                            sides.push("second".to_string());
                        }
                    }
                    Effect::Remove(self.take(sides)? == "second")
                }
                "spawn" => {
                    let k = self.kref(g, |k| k.role != Role::Shot)?;
                    let n = self.num(1, 12)?;
                    let p = self.pick(Place::ALL, Place::word, Place::from_word)?;
                    Effect::Spawn(k, n, p)
                }
                "win" => Effect::Win,
                "lose" => Effect::Lose,
                "grow" => Effect::Grow,
                "faster" => Effect::Faster,
                "slower" => Effect::Slower,
                "respawn" => Effect::Respawn,
                "say" => {
                    Effect::Say(self.pick(LineType::ALL, LineType::word, LineType::from_word)?)
                }
                "begin" => Effect::Begin(self.qref(g)?),
                "shoot" => Effect::Shoot(self.kref(g, |k| k.role == Role::Shot)?),
                _ => {
                    let k = self.kref(g, |k| k.role != Role::Shot)?;
                    Effect::Set(k, self.pick(Motion::ALL, Motion::word, Motion::from_word)?)
                }
            };
            effects.push(e);
        }
        Ok(Rule { event, effects })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SNAKE: &str = r#"
title "snek"
tags arcade snake tiny
game
world 3d blocks normal steady
player walk lives 1 speed 8
trail deadly 3
kind k0 pickup ball small still speed 0 count 5 place scatter
on touch player k0 do add score 1 grow remove second spawn k0 1 scatter ;
on touch player trail do lose ;
on score 20 do win ;
end
name k0 "apple"
"#;

    #[test]
    fn a_library_game_round_trips() {
        let g = parse_text(SNAKE).unwrap();
        assert_eq!(g.title, "snek");
        assert_eq!(g.name_of(0), "apple");
        assert_eq!(
            g.trail,
            Some(Trail {
                deadly: true,
                start: 3
            })
        );
        let again = parse_text(&g.to_text()).unwrap();
        assert_eq!(g, again);
        assert_eq!(parse_tokens(&g.tokens()).unwrap().rules, g.rules);
    }

    #[test]
    fn every_token_is_in_the_vocabulary() {
        let v = vocabulary();
        for t in parse_text(SNAKE).unwrap().tokens() {
            assert!(v.contains(&t), "{t}");
        }
    }

    #[test]
    fn the_grammar_says_what_may_come_next() {
        let toks = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        assert_eq!(expect(&toks("")), Err(Stop::Need(vec!["game".into()])));
        // Kinds are declared in order, so the next one must be k0.
        let after = toks("game world 3d hills low fast player walk lives 3 speed 8 kind");
        assert_eq!(expect(&after), Err(Stop::Need(vec!["k0".into()])));
        // Can't refer to a kind that doesn't exist.
        let bad = toks("game world 3d hills low fast player walk lives 3 speed 8 kind k0 enemy box small chase speed 4 count 3 place ring on touch player k1");
        assert!(matches!(expect(&bad), Err(Stop::Bad(_))));
        // Can't end without a way to win and a way to lose.
        let no_win = toks("game world 3d hills low fast player walk lives 3 speed 8 kind k0 enemy box small chase speed 4 count 3 place ring on dead do lose ; end");
        assert!(matches!(expect(&no_win), Err(Stop::Bad(_))));
    }

    #[test]
    fn quests_need_an_npc_to_give_them() {
        let toks = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let t = toks("game world 3d city normal steady player walk lives 3 speed 8 kind k0 pickup box small still speed 0 count 5 place scatter quest");
        assert!(matches!(expect(&t), Err(Stop::Bad(_))));
    }
}
