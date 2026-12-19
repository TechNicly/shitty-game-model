//! Intents: everything typed into the prompt box, not just world designs.
//!
//! A line like "build a city with robots, then teleport me into the sky" holds three kinds of
//! request: a world design ("a city"), things to put in it ("robots") and actions ("teleport
//! me into the sky"). [`read`] splits a line into clauses, picks out actions, hands the rest
//! to the world model as design text, and turns words the world model didn't know into
//! things to spawn. The point: whatever you type, something sensible happens, and the reply
//! says what.

use crate::{KeywordModel, WorldModel};

/// Where a teleport goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// High above the ground.
    Sky,
    /// Standing on whatever is below.
    Ground,
    /// The world's spawn point.
    Home,
    /// Straight up by this many metres.
    Up(f64),
    /// Ahead by this many metres.
    Forward(f64),
}

/// Something to do right away.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Teleport(Place),
    /// Put `count` of a thing near the player. `thing` is singular ("robot").
    Spawn {
        thing: String,
        count: u32,
    },
    /// Remove things of one kind, or every spawned thing when `None`.
    Clear(Option<String>),
    /// Stop moving.
    Stop,
    /// Undo the last request.
    Undo,
    /// Let the player fly (gravity stops pulling them), or walk again.
    Fly(bool),
    /// Put the player and the loose rocks back where they started.
    Restart,
    /// A whole game was asked for ("make a snake game"): the game model's job, not a thing
    /// to spawn. Holds the clause.
    Game(String),
    /// Something understood but not possible yet. Holds the honest reply.
    Unsupported(String),
}

/// A whole line, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub actions: Vec<Action>,
    /// What's left for the world model: the design part of the line. Empty if none.
    pub design: String,
}

impl Request {
    /// A short plan for the live preview, e.g. "city · add 8 robots · teleport to the sky".
    pub fn describe(&self) -> Vec<String> {
        self.actions.iter().map(describe_action).collect()
    }
}

/// How an action reads back to the player.
pub fn describe_action(a: &Action) -> String {
    match a {
        Action::Teleport(Place::Sky) => "teleport to the sky".into(),
        Action::Teleport(Place::Ground) => "teleport to the ground".into(),
        Action::Teleport(Place::Home) => "teleport home".into(),
        Action::Teleport(Place::Up(m)) => format!("move up {m:.0} m"),
        Action::Teleport(Place::Forward(m)) => format!("move forward {m:.0} m"),
        Action::Spawn { thing, count } => format!("add {count} {}", plural(thing, *count)),
        Action::Clear(Some(t)) => format!("remove every {t}"),
        Action::Clear(None) => "remove everything added".into(),
        Action::Stop => "stop".into(),
        Action::Undo => "undo".into(),
        Action::Fly(true) => "let you fly".into(),
        Action::Fly(false) => "walk again".into(),
        Action::Restart => "reset".into(),
        Action::Game(g) => format!("make a game: {g}"),
        Action::Unsupported(why) => why.clone(),
    }
}

/// Most things spawned at once.
pub const MAX_SPAWN: u32 = 32;
/// How many a plural with no number means ("robots").
pub const DEFAULT_MANY: u32 = 8;

const TELEPORT_VERBS: &[&str] = &[
    "teleport", "tp", "warp", "take", "put", "send", "move", "bring", "go", "fly", "jump", "beam",
    "drop", "get", "zap", "place", "throw", "launch",
];
const SKY: &[&str] = &[
    "sky", "air", "clouds", "space", "above", "heavens", "orbit", "top",
];
const GROUND: &[&str] = &[
    "ground", "floor", "surface", "land", "down", "earth", "bottom",
];
const HOME: &[&str] = &["home", "spawn", "start", "beginning", "origin", "back"];
const SPAWN_VERBS: &[&str] = &[
    "add", "spawn", "create", "summon", "place", "put", "drop", "make", "give", "bring", "build",
    "throw", "generate", "need", "want",
];
const CLEAR_VERBS: &[&str] = &[
    "clear", "remove", "delete", "kill", "destroy", "despawn", "erase", "wipe", "rid",
];
const UNDO: &[&str] = &[
    "undo",
    "revert",
    "undo that",
    "go back",
    "never mind",
    "nevermind",
];
const STOP: &[&str] = &["stop", "freeze", "halt", "stay", "brake"];
/// Doing words. They never name a thing ("make the asteroids move around" isn't a "move").
const VERBS: &[&str] = &[
    "move", "moves", "moving", "fly", "flies", "run", "runs", "walk", "walks", "chase", "chases",
    "follow", "follows", "attack", "attacks", "spin", "spins", "float", "floats", "bounce",
    "bounces", "explode", "explodes", "grow", "grows", "shrink", "shrinks", "glow", "glows",
    "dance", "dances", "swim", "swims", "shoot", "shoots", "fight", "fights", "talk", "talks",
    "die", "dies", "roam", "roams", "wander", "wanders", "rotate", "rotates", "turn", "turns",
    "go", "goes", "come", "comes", "look", "looks", "jump", "jumps", "work", "works", "act",
    "behave", "react", "hunt", "hunts", "flee", "flees", "hide", "hides", "sing", "sings",
];
const COLOURS: &[&str] = &[
    "red",
    "black",
    "white",
    "blue",
    "green",
    "yellow",
    "purple",
    "pink",
    "orange",
    "brown",
    "grey",
    "gray",
    "gold",
    "golden",
    "silver",
    "cyan",
    "magenta",
    "rainbow",
    "colour",
    "color",
    "colours",
    "colors",
    "colorful",
    "colourful",
];
/// Parts of a game rather than things in a world.
const FEATURES: &[&str] = &[
    "system",
    "systems",
    "chat",
    "announcement",
    "announcements",
    "menu",
    "menus",
    "ui",
    "hud",
    "music",
    "sound",
    "sounds",
    "song",
    "songs",
    "inventory",
    "quest",
    "quests",
    "dialogue",
    "dialog",
    "score",
    "scores",
    "scoreboard",
    "leaderboard",
    "timer",
    "save",
    "saving",
    "feature",
    "features",
    "mode",
    "modes",
    "settings",
    "achievement",
    "achievements",
    "level",
    "levels",
    "story",
    "cutscene",
    "cutscenes",
    "health",
    "lives",
    "ammo",
    "shop",
    "economy",
];
/// Words that mean a whole game is wanted.
const GAME_WORDS: &[&str] = &[
    "game",
    "games",
    "minigame",
    "rpg",
    "shooter",
    "roguelike",
    "puzzle",
    "slot",
    "casino",
    "poker",
    "blackjack",
    "chess",
    "checkers",
    "snake",
    "pong",
    "fallout",
    "catan",
    "tycoon",
    "simulator",
    "sim",
    "quest",
    "dungeon",
    "boss",
    "board",
];
/// Words that never name a thing.
const NOT_THINGS: &[&str] = &[
    "into",
    "onto",
    "up",
    "down",
    "me",
    "us",
    "my",
    "our",
    "here",
    "there",
    "now",
    "then",
    "please",
    "just",
    "also",
    "too",
    "again",
    "for",
    "from",
    "around",
    "over",
    "under",
    "near",
    "by",
    "everywhere",
    "all",
    "every",
    "everything",
    "things",
    "stuff",
    "can",
    "you",
    "could",
    "would",
    "should",
    "will",
    "be",
    "are",
    "was",
    "were",
    "have",
    "has",
    "had",
    "do",
    "does",
    "did",
    "so",
    "but",
    "or",
    "if",
    "when",
    "while",
    "what",
    "how",
    "who",
    "which",
    "them",
    "they",
    "it",
    "its",
    "some",
    "any",
    "no",
    "not",
    "new",
    "big",
    "small",
    "huge",
    "tiny",
    "lots",
    "many",
    "few",
    "bunch",
    "lot",
    "loads",
    "tons",
    "of",
    "teleport",
    "spawn",
    "add",
    "summon",
    "create",
    "remove",
    "clear",
    "delete",
    "kill",
    "metres",
    "meters",
    "m",
    "feet",
    "and",
    "with",
    "a",
    "an",
    "the",
    "to",
    "in",
    "on",
    "at",
    "this",
    "that",
    "these",
    "those",
    "map",
    "maps",
    "world",
    "worlds",
    "place",
    "area",
    "shit",
    "shitty",
    "fuck",
    "fucking",
    "damn",
    "thing",
    "more",
    "less",
    "very",
    "really",
    "super",
    "way",
    "cool",
    "awesome",
    "everyone",
    "everybody",
    "kind",
    "sort",
    "like",
    "lol",
    "i",
    "let",
    "make",
    "build",
    "want",
    "need",
];

fn number_word(w: &str) -> Option<u32> {
    let n = match w {
        "a" | "an" | "one" | "single" => 1,
        "two" | "couple" | "pair" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "dozen" => 12,
        "few" | "several" => 4,
        "some" => 6,
        "many" | "lots" | "bunch" | "loads" | "tons" | "hundred" | "hundreds" | "army"
        | "horde" | "swarm" | "crowd" => 24,
        _ => return w.parse::<u32>().ok(),
    };
    Some(n)
}

/// "robots" -> "robot", "boxes" -> "box", "cities" -> "city", "sheep" -> "sheep".
pub fn singular(w: &str) -> String {
    let irregular = [
        ("people", "person"),
        ("men", "man"),
        ("women", "woman"),
        ("children", "child"),
        ("mice", "mouse"),
        ("geese", "goose"),
        ("feet", "foot"),
        ("teeth", "tooth"),
        ("wolves", "wolf"),
        ("elves", "elf"),
        ("dwarves", "dwarf"),
        ("knives", "knife"),
        ("leaves", "leaf"),
    ];
    if let Some((_, s)) = irregular.iter().find(|(p, _)| *p == w) {
        return s.to_string();
    }
    if w.len() > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    for end in ["ches", "shes", "sses", "xes", "zes"] {
        if w.len() > end.len() + 1 && w.ends_with(end) {
            return w[..w.len() - 2].to_string();
        }
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// The plural for showing a count: "1 robot", "8 robots".
pub fn plural(thing: &str, count: u32) -> String {
    if count == 1 || thing.ends_with("sheep") || thing.ends_with("fish") || thing.ends_with("deer")
    {
        return thing.to_string();
    }
    let head = thing.rsplit(' ').next().unwrap_or(thing);
    let irregular = [
        ("person", "people"),
        ("man", "men"),
        ("woman", "women"),
        ("child", "children"),
        ("mouse", "mice"),
        ("goose", "geese"),
        ("wolf", "wolves"),
        ("elf", "elves"),
        ("dwarf", "dwarves"),
    ];
    let base = &thing[..thing.len() - head.len()];
    if let Some((_, p)) = irregular.iter().find(|(s, _)| *s == head) {
        return format!("{base}{p}");
    }
    let ends = |e: &str| head.ends_with(e);
    if ends("s") || ends("x") || ends("z") || ends("ch") || ends("sh") {
        format!("{thing}es")
    } else if ends("y") && !(ends("ay") || ends("ey") || ends("oy") || ends("uy")) {
        format!("{}ies", &thing[..thing.len() - 1])
    } else {
        format!("{thing}s")
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

/// Splits a line at commas, semicolons, "then" and "and".
fn clauses(text: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    for piece in text.split([',', ';', '.', '!', '?']) {
        for w in words(piece) {
            if w == "then" || w == "and" || w == "also" {
                out.push(Vec::new());
            } else {
                out.last_mut().unwrap().push(w);
            }
        }
        out.push(Vec::new());
    }
    out.retain(|c| !c.is_empty());
    out
}

fn has(c: &[String], set: &[&str]) -> bool {
    c.iter().any(|w| set.contains(&w.as_str()))
}

fn first_number(c: &[String]) -> Option<f64> {
    c.iter().find_map(|w| {
        let digits = w.trim_end_matches('m');
        digits.parse::<f64>().ok().filter(|n| n.is_finite())
    })
}

/// Reads one clause as an action, if it is one.
fn action(c: &[String]) -> Option<Action> {
    let joined = c.join(" ");
    if UNDO
        .iter()
        .any(|u| joined == *u || joined.starts_with(&format!("{u} ")))
    {
        return Some(Action::Undo);
    }
    if c.len() <= 3 && has(c, &["reset", "restart", "respawn"]) || joined == "start over" {
        return Some(Action::Restart);
    }
    // Flying: "make me fly", "let me fly", "flying mode"; "stop flying" walks again. With a
    // place it's a teleport instead ("fly me to the sky").
    let place = has(c, SKY) || has(c, GROUND) || has(c, HOME);
    if has(c, &["fly", "flying", "flight", "hover"]) && !place {
        let off = has(
            c,
            &["stop", "no", "off", "disable", "without", "cant", "cannot"],
        );
        if off || has(c, &["me", "i", "us", "let", "mode", "on", "can", "enable"]) {
            return Some(Action::Fly(!off));
        }
    }
    if joined == "walk" || has(c, &["land", "walk", "walking"]) && has(c, &["me", "let", "mode"]) {
        return Some(Action::Fly(false));
    }
    if c.len() <= 2 && has(c, STOP) {
        return Some(Action::Stop);
    }
    // A whole game: the game model's job, never a thing called "snake game".
    if has(c, GAME_WORDS) {
        return Some(Action::Game(joined));
    }
    // Parts of a game ("add a chat system") aren't things to put in the world.
    if let Some(f) = c.iter().find(|w| FEATURES.contains(&w.as_str())) {
        return Some(Action::Unsupported(format!(
            "\"{f}\" is part of a game, not a thing to put in the world; game parts come with the game model, which isn't built yet"
        )));
    }
    let first = c.first().map(|w| w.as_str()).unwrap_or("");
    let numbered = c.iter().any(|w| w.parse::<u32>().is_ok());
    // Colours: "make the blocks black". ("add 3 red robots" is still three red robots.)
    if has(c, COLOURS)
        && !numbered
        && (has(c, &["paint", "colour", "color", "recolour", "recolor"])
            || (["make", "turn", "change"].contains(&first)
                && c.last().is_some_and(|w| COLOURS.contains(&w.as_str()))))
    {
        return Some(Action::Unsupported(
            "colours can't be changed yet; the renderer picks them for now".into(),
        ));
    }
    // Behaviour: "make the asteroids move around", "let the robots dance".
    if ["make", "let", "have", "get"].contains(&first) && has(&c[1..], VERBS) && !numbered {
        return Some(Action::Unsupported(
            "i can't change how things behave yet; the world's rocks and things only follow its laws for now".into(),
        ));
    }
    // Teleports: a moving verb plus a place, or "up 200", or "forward 100".
    let moving = has(c, TELEPORT_VERBS) || c.first().is_some_and(|w| w == "to");
    if let Some(n) = first_number(c).map(|n| n.clamp(1.0, 5000.0)) {
        if has(c, &["up", "higher", "upward", "upwards"]) {
            return Some(Action::Teleport(Place::Up(n)));
        }
        if has(c, &["forward", "ahead", "forwards"]) {
            return Some(Action::Teleport(Place::Forward(n)));
        }
    }
    // Without a moving verb, a bare place word only counts if it isn't a world design
    // ("sky" teleports; "empty deep space" is a world).
    let rest: Vec<&str> = c
        .iter()
        .map(|w| w.as_str())
        .filter(|w| !SKY.contains(w) && !HOME.contains(w) && !GROUND.contains(w))
        .collect();
    if moving || (c.len() <= 3 && KeywordModel.interpret(&rest.join(" ")).is_empty()) {
        if has(c, SKY) || (moving && has(c, &["up", "high"])) {
            return Some(Action::Teleport(Place::Sky));
        }
        if has(c, HOME) && (moving || c.len() <= 2) {
            return Some(Action::Teleport(Place::Home));
        }
        if has(c, GROUND) && (moving || c.len() <= 2) {
            return Some(Action::Teleport(Place::Ground));
        }
    }
    // Clearing: "remove the robots", "clear everything", "get rid of sheep".
    if has(c, CLEAR_VERBS) {
        let thing = c
            .iter()
            .rev()
            .find(|w| !NOT_THINGS.contains(&w.as_str()) && !CLEAR_VERBS.contains(&w.as_str()))
            .map(|w| singular(w));
        return Some(Action::Clear(thing));
    }
    None
}

/// Finds runs of words the world model didn't know and turns them into things to spawn:
/// "two flying robots" -> 2 "flying robot". Returns the spawns and the clause with those
/// words removed.
fn things(c: &[String], unknown: &[String], spawning: bool) -> Vec<Action> {
    let unknown = |w: &str| {
        unknown.iter().any(|u| u == w)
            && !NOT_THINGS.contains(&w)
            && !SPAWN_VERBS.contains(&w)
            && !VERBS.contains(&w)
            && number_word(w).is_none()
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !unknown(&c[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && unknown(&c[i]) {
            i += 1;
        }
        let run = &c[start..i];
        let head = run.last().unwrap();
        // A colour describes a thing ("red robot") but is never one.
        if COLOURS.contains(&head.as_str()) {
            continue;
        }
        // Right before a word the world model knows, it describes that word ("spooky hills").
        if !spawning && c.get(i).is_some_and(|n| KeywordModel::knows(n)) {
            continue;
        }
        // A run that ends in a describing word isn't a thing ("spooky", "quickly").
        let adjective = [
            "ly", "ous", "ful", "ish", "ive", "ed", "ing", "less", "able",
        ]
        .iter()
        .any(|e| head.len() > e.len() + 2 && head.ends_with(e));
        if adjective && !spawning {
            continue;
        }
        let mut name: Vec<String> = run[..run.len() - 1].to_vec();
        let single = singular(head);
        let was_plural = single != *head;
        name.push(single);
        // The count sits right before the thing, or before "of" ("a swarm of bees").
        let before = |back: usize| start.checked_sub(back).map(|j| c[j].as_str());
        let count_word = match before(1) {
            Some("of") => before(2),
            w => w,
        };
        let count = count_word
            .and_then(number_word)
            .unwrap_or(if was_plural { DEFAULT_MANY } else { 1 })
            .clamp(1, MAX_SPAWN);
        out.push(Action::Spawn {
            thing: name.join(" "),
            count,
        });
    }
    out
}

/// Reads a whole line. `model` supplies which words are design words; anything it doesn't
/// know that looks like a noun becomes a thing to spawn.
pub fn read(text: &str) -> Request {
    let keywords = KeywordModel;
    let mut req = Request::default();
    let mut design: Vec<String> = Vec::new();
    for c in clauses(text) {
        if let Some(a) = action(&c) {
            req.actions.push(a);
            continue;
        }
        let line = c.join(" ");
        let d = keywords.interpret(&line);
        let spawning = has(&c, SPAWN_VERBS);
        let spawns = things(&c, &d.unknown, spawning);
        let designs = !d.is_empty();
        req.actions.extend(spawns);
        if designs {
            design.push(line);
        }
    }
    req.design = design.join(", ");
    req
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(thing: &str, count: u32) -> Action {
        Action::Spawn {
            thing: thing.into(),
            count,
        }
    }

    #[test]
    fn the_two_lines_that_used_to_do_nothing() {
        let r = read("build a city with robots");
        assert_eq!(r.design, "build a city with robots");
        assert_eq!(r.actions, vec![spawn("robot", DEFAULT_MANY)]);

        let r = read("teleport me into the sky");
        assert_eq!(r.actions, vec![Action::Teleport(Place::Sky)]);
        assert!(r.design.is_empty());
    }

    #[test]
    fn mixed_lines_split_into_design_things_and_actions() {
        let r = read("low gravity hills with three sheep, then take me home");
        assert_eq!(r.design, "low gravity hills with three sheep");
        assert_eq!(
            r.actions,
            vec![spawn("sheep", 3), Action::Teleport(Place::Home)]
        );
    }

    #[test]
    fn numbers_and_descriptions_carry_into_things() {
        assert_eq!(
            read("spawn 5 flying robots").actions,
            vec![spawn("flying robot", 5)]
        );
        assert_eq!(read("add a dragon").actions, vec![spawn("dragon", 1)]);
        assert_eq!(read("add a swarm of bees").actions, vec![spawn("bee", 24)]);
        assert_eq!(
            read("add 9999 boxes").actions,
            vec![spawn("box", MAX_SPAWN)]
        );
    }

    #[test]
    fn actions_read_naturally() {
        let t = |s: &str| read(s).actions;
        assert_eq!(t("go up 200"), vec![Action::Teleport(Place::Up(200.0))]);
        assert_eq!(
            t("forward 50m"),
            vec![Action::Teleport(Place::Forward(50.0))]
        );
        assert_eq!(
            t("put me on the ground"),
            vec![Action::Teleport(Place::Ground)]
        );
        assert_eq!(t("sky"), vec![Action::Teleport(Place::Sky)]);
        assert_eq!(
            t("remove the robots"),
            vec![Action::Clear(Some("robot".into()))]
        );
        assert_eq!(t("clear everything"), vec![Action::Clear(None)]);
        assert_eq!(
            t("get rid of sheep"),
            vec![Action::Clear(Some("sheep".into()))]
        );
        assert_eq!(t("undo"), vec![Action::Undo]);
        assert_eq!(t("stop"), vec![Action::Stop]);
    }

    #[test]
    fn lines_from_the_first_video_no_longer_become_boxes() {
        let t = |s: &str| read(s).actions;
        let unsupported = |s: &str| {
            let a = t(s);
            assert!(
                a.len() == 1 && matches!(a[0], Action::Unsupported(_)),
                "{s}: {a:?}"
            );
        };
        for s in [
            "make a snake game",
            "make a triangle game",
            "make a hex pattern catan game",
            "make a board game",
            "make an arcade game",
            "make shitty fallout",
        ] {
            assert!(
                matches!(t(s).as_slice(), [Action::Game(_)]),
                "{s}: {:?}",
                t(s)
            );
        }
        unsupported("make the asteroids move around");
        unsupported("add announcements");
        unsupported("add a chat system");
        unsupported("make the blocks black");
        assert_eq!(t("make me fly"), vec![Action::Fly(true)]);
        assert_eq!(t("stop flying"), vec![Action::Fly(false)]);
        assert_eq!(t("fly me to the sky"), vec![Action::Teleport(Place::Sky)]);
        assert_eq!(t("reset"), vec![Action::Restart]);
        assert_eq!(
            t("add cows around the map"),
            vec![spawn("cow", DEFAULT_MANY)]
        );
        // "crazy" is a design word now, and "this shit" names nothing.
        let r = read("make this shit crazy");
        assert!(r.actions.is_empty(), "{:?}", r.actions);
        assert_eq!(r.design, "make this shit crazy");
        assert_eq!(t("add 3 red robots"), vec![spawn("red robot", 3)]);
        assert_eq!(t("kill everything"), vec![Action::Clear(None)]);
    }

    #[test]
    fn plain_designs_stay_designs() {
        for s in [
            "blocky hills with low gravity",
            "empty deep space",
            "2d platformer on blocks",
        ] {
            let r = read(s);
            assert!(r.actions.is_empty(), "{s}: {:?}", r.actions);
            assert_eq!(r.design, s);
        }
        // A describing word alone isn't a thing.
        assert!(read("spooky hills").actions.is_empty());
    }

    #[test]
    fn singular_and_plural_round_trip() {
        for (one, many) in [
            ("robot", "robots"),
            ("box", "boxes"),
            ("city", "cities"),
            ("person", "people"),
            ("wolf", "wolves"),
            ("flying robot", "flying robots"),
        ] {
            assert_eq!(plural(one, 2), many);
            assert_eq!(
                singular(many.rsplit(' ').next().unwrap()),
                one.rsplit(' ').next().unwrap()
            );
        }
        assert_eq!(plural("sheep", 5), "sheep");
        assert_eq!(singular("grass"), "grass");
    }
}
