//! The game model: writes a new game program from a prompt.
//!
//! 1. [`read_prompt`] finds the prompt's tags (words the library knows as genres and subjects),
//!    its nouns (names for things) and any size words.
//! 2. The [`scale`] model turns the tags into a depth.
//! 3. The [`model`] transformer writes a program token by token, conditioned on tags and depth,
//!    held to the grammar so it always runs.
//! 4. Things are named from the prompt's nouns, using what the library says each noun usually
//!    is (zombies chase you, coins get picked up), and the rest from library names.
//!
//! See docs/GAME_MODEL.md.

pub mod bench;
pub mod data;
pub mod model;
pub mod scale;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gm_game::lang::{expect, parse_tokens, Role, Stop, Terrain};
use gm_game::library::Library;
use gm_game::maze::Map;
use gm_game::Game;

use data::{tags_of, Depth, Rng};
use model::Trained;
use scale::ScaleModel;

/// What a prompt asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// Library tags found in the prompt.
    pub tags: Vec<String>,
    /// Words that should name things ("zombie", "cop").
    pub nouns: Vec<String>,
    /// A size word pushed depth: +1 bigger, -1 smaller.
    pub size: i32,
}

const STOP: &[&str] = &[
    "a",
    "an",
    "the",
    "of",
    "in",
    "on",
    "at",
    "to",
    "with",
    "and",
    "or",
    "but",
    "for",
    "from",
    "by",
    "into",
    "onto",
    "where",
    "you",
    "your",
    "me",
    "my",
    "i",
    "we",
    "it",
    "its",
    "is",
    "are",
    "be",
    "make",
    "build",
    "create",
    "give",
    "want",
    "need",
    "game",
    "games",
    "shitty",
    "shit",
    "some",
    "lots",
    "lot",
    "loads",
    "many",
    "few",
    "that",
    "this",
    "these",
    "those",
    "like",
    "kind",
    "sort",
    "really",
    "very",
    "super",
    "please",
    "just",
    "one",
    "two",
    "three",
    "four",
    "five",
    "avoid",
    "collect",
    "catch",
    "kill",
    "fight",
    "escape",
    "dodge",
    "find",
    "get",
    "save",
    "protect",
    "defend",
    "chase",
    "run",
    "jump",
    "shoot",
    "talk",
    "deliver",
    "survive",
    "while",
    "all",
    "every",
    "everything",
    "more",
    "less",
    "not",
    "no",
    "around",
    "about",
    "full",
    "everywhere",
    "there",
    "here",
    "who",
    "what",
    "which",
    "lite",
    "ish",
    "version",
    "style",
];
const BIGGER: &[&str] = &[
    "huge", "big", "epic", "long", "massive", "deep", "giant", "open",
];
const SMALLER: &[&str] = &[
    "tiny", "quick", "simple", "short", "little", "mini", "small",
];
/// Tags that describe the kind of game rather than a thing in it.
const GENRES: &[&str] = &[
    "arcade",
    "shooter",
    "rpg",
    "platformer",
    "survival",
    "puzzle",
    "classic",
    "horror",
    "stealth",
    "racing",
    "mystery",
    "sim",
    "defense",
    "comedy",
    "dialogue",
    "quests",
    "npcs",
    "collect",
    "chase",
    "explore",
    "2d",
    "dodge",
    "maze",
    "boss",
    "delivery",
    "heist",
    "farming",
    "waves",
    "tower",
    "time",
    "speed",
    "driving",
    "jump",
    "catch",
    "herding",
    "destruction",
    "duel",
    "swim",
    "sandbox",
    "mining",
    "noir",
    "scifi",
    "fantasy",
    "medieval",
    "postapocalyptic",
    "dark",
    "low",
    "gravity",
    "map",
    "treasure",
    "security",
    "fallout",
    "wasteland",
    "space",
    "city",
    "moon",
    "island",
    "farm",
    "underwater",
    "ocean",
    "village",
    "station",
    "house",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// "zombies" -> "zombie", "ponies" -> "pony", "boxes" -> "box".
pub fn singular(w: &str) -> String {
    if w.len() > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    for end in ["ches", "shes", "sses", "xes"] {
        if w.len() > end.len() + 1 && w.ends_with(end) {
            return w[..w.len() - 2].to_string();
        }
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// Reads a prompt against the tags the model knows.
pub fn read_prompt(prompt: &str, known: &dyn Fn(&str) -> bool) -> Reading {
    let mut r = Reading::default();
    let ws = words(prompt);
    for (i, w) in ws.iter().cloned().enumerate() {
        // "snake game", "farming sim": the word before says what kind of game, not a thing.
        let names_genre = ws
            .get(i + 1)
            .is_some_and(|n| ["game", "games", "sim", "simulator", "fight"].contains(&n.as_str()));
        if BIGGER.contains(&w.as_str()) {
            r.size += 1;
        }
        if SMALLER.contains(&w.as_str()) {
            r.size -= 1;
        }
        let s = singular(&w);
        let tag = if known(&w) {
            Some(w.clone())
        } else if known(&s) {
            Some(s.clone())
        } else {
            None
        };
        if let Some(t) = &tag {
            if !r.tags.contains(t) {
                r.tags.push(t.clone());
            }
        }
        let is_genre = names_genre || GENRES.contains(&w.as_str()) || GENRES.contains(&s.as_str());
        if !is_genre
            && !STOP.contains(&w.as_str())
            && !BIGGER.contains(&w.as_str())
            && !SMALLER.contains(&w.as_str())
            && w.parse::<f64>().is_err()
            && w.len() > 2
            && !r.nouns.contains(&s)
        {
            r.nouns.push(s);
        }
    }
    r
}

/// A made game and how it was made.
#[derive(Clone, Debug)]
pub struct Made {
    pub game: Game,
    pub depth: Depth,
    pub reading: Reading,
    /// True if the transformer wrote it; false if it fell back to mutating a library game.
    pub by_model: bool,
    /// How different it is from the closest library game: 0 = identical, 1 = nothing alike.
    pub novelty: f64,
    pub closest: String,
    pub notes: Vec<String>,
    /// The map the map model drew for it, if the game is played on a map.
    pub map: Option<Map>,
}

/// How hard to try: how many times each sub-model may generate and be checked before the best
/// attempt is kept. The quality slider sets it, so "shitty" iterates once and "best" keeps going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effort {
    /// Game-model attempts (each one parsed, then story-checked).
    pub game_tries: u32,
    /// Map-model draws (each one reach-checked and repaired).
    pub map_tries: u32,
}

impl Effort {
    /// Effort for a quality tier, 0 (shitty) to 3 (best).
    pub fn tier(q: u8) -> Self {
        match q {
            0 => Self {
                game_tries: 1,
                map_tries: 1,
            },
            1 => Self {
                game_tries: 2,
                map_tries: 2,
            },
            2 => Self {
                game_tries: 4,
                map_tries: 6,
            },
            _ => Self {
                game_tries: 8,
                map_tries: 10,
            },
        }
    }
}

impl Default for Effort {
    fn default() -> Self {
        Self::tier(2)
    }
}

/// Prompt words that ask for a level to move through, so the game gets a drawn map.
const MAP_WORDS: &[&str] = &[
    "level",
    "levels",
    "dungeon",
    "dungeons",
    "maze",
    "labyrinth",
    "platformer",
    "cave",
    "caves",
    "rooms",
    "castle",
    "mansion",
    "base",
    "bunker",
    "station",
    "sewer",
    "sewers",
    "tomb",
    "temple",
    "vault",
    "fortress",
    "prison",
    "sokoban",
    "map",
    "metroidvania",
    "roguelike",
    "crawler",
    "house",
    "office",
    "school",
    "mall",
    "hospital",
    "ship",
];

/// Everything needed to write games.
pub struct GameModel {
    pub trained: Option<Trained>,
    pub scale: ScaleModel,
    pub library: Library,
    /// The map model, if it has been trained (`library/model/map`).
    pub maps: Option<gm_mapmodel::MapModel>,
    /// noun -> role counts, from library names.
    roles: HashMap<String, HashMap<&'static str, u32>>,
}

/// Where the trained weights live.
pub fn model_dir(library: &Path) -> PathBuf {
    library.join("model")
}

impl GameModel {
    /// Loads the library, fits the scale model and loads the trained weights if there are any.
    pub fn load(library_dir: &Path) -> Self {
        let library = Library::load(library_dir);
        let games: Vec<Game> = library.games.iter().map(|(_, g)| g.clone()).collect();
        let scale = ScaleModel::fit(&games, 1.0);
        let trained = Trained::load(&model_dir(library_dir)).ok();
        let maps = gm_mapmodel::MapModel::load(&model_dir(library_dir).join("map")).ok();
        let mut roles: HashMap<String, HashMap<&'static str, u32>> = HashMap::new();
        for g in &games {
            for (k, n) in g.names.iter().enumerate() {
                if let Some(n) = n {
                    for w in words(n) {
                        *roles
                            .entry(singular(&w))
                            .or_default()
                            .entry(g.kinds[k].role.word())
                            .or_default() += 1;
                    }
                }
            }
        }
        Self {
            trained,
            scale,
            library,
            maps,
            roles,
        }
    }

    pub fn ready(&self) -> bool {
        self.trained.is_some()
    }

    fn knows_tag(&self, t: &str) -> bool {
        self.scale.tags().any(|x| x == t)
    }

    /// The role the library most often gives a noun, if it has seen it.
    pub fn role_of(&self, noun: &str) -> Option<Role> {
        let counts = self.roles.get(noun)?;
        let (w, _) = counts.iter().max_by_key(|(w, c)| (**c, **w))?;
        Role::from_word(w)
    }

    /// Writes a game for `prompt`. `seed` makes it random; the prompt makes it specific.
    pub fn make(&self, prompt: &str, seed: u64) -> Made {
        self.make_with(prompt, seed, Effort::default())
    }

    /// Writes a game, trying up to `effort` times per sub-model. Each game the model writes is
    /// story-checked (quests start and finish, the win is reachable); one that fails is fed
    /// back as a note and the model tries again. The first that passes is kept, else the
    /// least broken.
    pub fn make_with(&self, prompt: &str, seed: u64, effort: Effort) -> Made {
        let reading = read_prompt(prompt, &|t| self.knows_tag(t));
        let base = self.scale.depth(&reading.tags);
        let idx = (base as i32 + reading.size.clamp(-2, 2)).clamp(0, 3) as usize;
        let depth = Depth::ALL[idx];
        let mut notes = Vec::new();
        let mut rng = Rng(seed ^ 0x6a09_e667_f3bc_c908);
        let mut game = None;
        if let Some(t) = &self.trained {
            let mut best: Option<(usize, Game)> = None;
            for attempt in 0..effort.game_tries.max(1) as u64 {
                match write(t, &reading.tags, depth, seed.wrapping_add(attempt * 7919)) {
                    Ok(g) => {
                        let story = gm_game::check::story(&g);
                        if story.ok() {
                            notes.push(format!(
                                "attempt {}: story checks out ({} of {} quests finishable, {} of {} npcs talk)",
                                attempt + 1,
                                story.quests_ok,
                                story.quests,
                                story.npcs_talk,
                                story.npcs
                            ));
                            best = Some((0, g));
                            break;
                        }
                        notes.push(format!(
                            "attempt {}: story check failed: {}",
                            attempt + 1,
                            story.broken.join("; ")
                        ));
                        if best.as_ref().map_or(true, |(n, _)| story.broken.len() < *n) {
                            best = Some((story.broken.len(), g));
                        }
                    }
                    Err(e) => notes.push(format!("attempt {}: {e}", attempt + 1)),
                }
            }
            game = best.map(|(_, g)| g);
        } else {
            notes.push("no trained game model yet; run training first".into());
        }
        let by_model = game.is_some();
        let mut game = match game {
            Some(g) => g,
            None => self.fallback(&reading, &mut rng),
        };
        self.name_things(&mut game, &reading, &mut rng);
        game.title = title_for(prompt);
        let mut tags = reading.tags.clone();
        tags.push(depth.word().to_string());
        game.tags = tags;
        let wants_map = prompt
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| MAP_WORDS.contains(&w));
        if wants_map && game.world.terrain != Terrain::Maze {
            game.world.terrain = Terrain::Maze;
            notes.push("the prompt asks for a level, so it's played on a drawn map".into());
        }
        let map = self.draw_map(&game, seed, effort.map_tries, &mut notes);
        let (closest, novelty) = self.closest(&game);
        Made {
            game,
            depth,
            reading,
            by_model,
            novelty,
            closest,
            notes,
            map,
        }
    }

    /// A map for a game played on one, drawn by the map model and bound to the game's kinds.
    /// Without a map model the engine carves a maze instead.
    pub fn draw_map(
        &self,
        game: &Game,
        seed: u64,
        tries: u32,
        notes: &mut Vec<String>,
    ) -> Option<Map> {
        if game.world.terrain != Terrain::Maze {
            return None;
        }
        let Some(m) = &self.maps else {
            notes.push("no map model yet, so the engine carves a maze".into());
            return None;
        };
        let (view, style) = gm_mapmodel::fit(game, &game.tags);
        let t0 = std::time::Instant::now();
        // Jump reach from the same law the physics runs, at this game's gravity and speed.
        let g = gm_game::play::gravity_of(game.world.gravity);
        let jump = gm_laws::jump::reach_cells(g, game.player.speed as f64, gm_game::maze::CELL);
        let (grid, rep) = m.make(view, style, jump, tries, seed)?;
        notes.push(format!(
            "map drawn by the map model ({} view, {style} style) in {:.1}s, {} tr{}: {} of {} open cells reachable, goal {}",
            view.word(),
            t0.elapsed().as_secs_f32(),
            rep.attempts,
            if rep.attempts == 1 { "y" } else { "ies" },
            rep.reachable,
            rep.open,
            if rep.goal_reachable { "reachable" } else { "not reachable" },
        ));
        Some(grid.bind(game))
    }

    /// Without a model: the library game sharing the most tags, mutated a few times.
    fn fallback(&self, reading: &Reading, rng: &mut Rng) -> Game {
        let pick = rng.below(1000);
        let mut g = self
            .library
            .games
            .iter()
            .enumerate()
            .max_by_key(|(i, (_, g))| {
                (
                    g.tags.iter().filter(|t| reading.tags.contains(t)).count(),
                    (i * 7919 + pick) % 1000,
                )
            })
            .map(|(_, (_, g))| g.clone())
            .expect("the library has games");
        for _ in 0..4 {
            if let Some(m) = data::mutate(&g, rng) {
                g = m;
            }
        }
        g
    }

    /// Names kinds from the prompt's nouns, then fills the rest from library names.
    fn name_things(&self, g: &mut Game, reading: &Reading, rng: &mut Rng) {
        g.names = vec![None; g.kinds.len()];
        let priority = [
            Role::Enemy,
            Role::Pickup,
            Role::Npc,
            Role::Goal,
            Role::Hazard,
            Role::Prop,
            Role::Wall,
        ];
        // Most important first: by role, then by how many there are.
        let mut order: Vec<usize> = (0..g.kinds.len())
            .filter(|k| g.kinds[*k].role != Role::Shot)
            .collect();
        order.sort_by_key(|k| {
            let p = priority
                .iter()
                .position(|r| *r == g.kinds[*k].role)
                .unwrap_or(9);
            (p, std::cmp::Reverse(g.kinds[*k].count))
        });
        // Nouns the library knows go to a kind with their usual role.
        let mut left: Vec<String> = Vec::new();
        for n in &reading.nouns {
            let slot = self.role_of(n).and_then(|role| {
                order
                    .iter()
                    .copied()
                    .find(|k| g.kinds[*k].role == role && g.names[*k].is_none())
            });
            match slot {
                Some(k) => g.names[k] = Some(n.clone()),
                None => left.push(n.clone()),
            }
        }
        // Nouns it doesn't know go to the most important kinds still unnamed.
        for n in left {
            if let Some(&k) = order.iter().find(|k| g.names[**k].is_none()) {
                g.names[k] = Some(n);
            }
        }
        // Everything else: a library name for that role, from games sharing tags if possible.
        for k in 0..g.kinds.len() {
            if g.names[k].is_some() {
                continue;
            }
            let role = g.kinds[k].role;
            let mut pool: Vec<(usize, String)> = Vec::new();
            for (_, lg) in &self.library.games {
                let shared = lg.tags.iter().filter(|t| reading.tags.contains(t)).count();
                for (j, n) in lg.names.iter().enumerate() {
                    if let Some(n) = n {
                        if lg.kinds.get(j).map(|x| x.role) == Some(role) {
                            pool.push((shared, n.clone()));
                        }
                    }
                }
            }
            let best = pool.iter().map(|(s, _)| *s).max().unwrap_or(0);
            let top: Vec<String> = pool
                .into_iter()
                .filter(|(s, n)| *s == best && !g.names.contains(&Some(n.clone())))
                .map(|(_, n)| n)
                .collect();
            if !top.is_empty() {
                g.names[k] = Some(top[rng.below(top.len())].clone());
            }
        }
        g.quest_names = vec![None; g.quests.len()];
        g.lines.clear();
    }

    /// The library game with the fewest token edits away, and the distance (0 to 1).
    pub fn closest(&self, g: &Game) -> (String, f64) {
        let mine = g.tokens();
        self.library
            .games
            .iter()
            .map(|(n, lg)| {
                let theirs = lg.tokens();
                let d = edit_distance(&mine, &theirs) as f64 / mine.len().max(theirs.len()) as f64;
                (n.clone(), d)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or_default()
    }

    /// The library's games as training data.
    /// Everything training learns from: the library's games and the translated corpus.
    pub fn library_games(&self) -> Vec<Game> {
        self.library
            .games
            .iter()
            .chain(&self.library.corpus)
            .map(|(_, g)| g.clone())
            .collect()
    }

    /// All tags in the library, without size words.
    pub fn library_tags(&self) -> Vec<String> {
        let mut t: Vec<String> = self
            .library
            .games
            .iter()
            .chain(&self.library.corpus)
            .flat_map(|(_, g)| tags_of(g))
            .collect();
        t.sort();
        t.dedup();
        t
    }
}

fn title_for(prompt: &str) -> String {
    let w: Vec<String> = words(prompt).into_iter().take(8).collect();
    let t = w.join(" ");
    if t.contains("shitty") {
        t
    } else {
        format!("shitty {t}")
    }
}

/// Samples a program from the network, one token at a time, under the grammar.
pub fn write(t: &Trained, tags: &[String], depth: Depth, seed: u64) -> Result<Game, String> {
    let v = &t.vocab;
    let mut ids = v.prefix(tags, depth);
    let start = ids.len();
    let mut program: Vec<String> = Vec::new();
    let mut rng = Rng(seed);
    let budget = depth.budget();
    let limit = t.net.cfg.ctx.saturating_sub(start);
    let (end, semi, win, lose) = (v.id("end"), v.id(";"), v.id("win"), v.id("lose"));
    while program.len() < limit {
        let allowed: Vec<u32> = match expect(&program) {
            Ok(()) => break,
            Err(Stop::Bad(b)) => return Err(format!("grammar broke: {b}")),
            Err(Stop::Need(opts)) => opts.iter().filter_map(|o| v.id(o)).collect(),
        };
        if allowed.is_empty() {
            return Err("nothing allowed next".into());
        }
        let logits = t.net.next_logits(&ids).map_err(|e| e.to_string())?;
        let over = program.len() as f64 / budget as f64;
        let temp = 0.85;
        let scored: Vec<(u32, f64)> = allowed
            .iter()
            .map(|&id| {
                let mut l = logits[id as usize] as f64 / temp;
                // Depth control: hold off ending while short, wrap up once past the budget.
                if Some(id) == end {
                    l += if over < 0.6 { -3.0 } else { 4.0 * (over - 0.6) };
                }
                if over > 1.0 && (Some(id) == semi || Some(id) == win || Some(id) == lose) {
                    l += 2.0 * (over - 1.0) + 1.0;
                }
                (id, l)
            })
            .collect();
        let max = scored.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max);
        let total: f64 = scored.iter().map(|s| (s.1 - max).exp()).sum();
        let mut pick = rng.unit() * total;
        let mut chosen = scored[0].0;
        for (id, l) in &scored {
            pick -= (l - max).exp();
            if pick <= 0.0 {
                chosen = *id;
                break;
            }
        }
        ids.push(chosen);
        program.push(v.tokens[chosen as usize].clone());
        if v.tokens[chosen as usize] == "end" {
            break;
        }
    }
    parse_tokens(&program).map_err(|e| format!("ran out of room: {e}"))
}

/// Token-level Levenshtein distance.
pub fn edit_distance(a: &[String], b: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(x != y);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_split_into_tags_nouns_and_size() {
        let known = |t: &str| ["snake", "city", "rpg", "fallout", "zombies"].contains(&t);
        let r = read_prompt(
            "a huge shitty snake game in a city with cops and tacos",
            &known,
        );
        assert_eq!(r.tags, vec!["snake", "city"]);
        assert!(r.nouns.contains(&"cop".to_string()));
        assert!(r.nouns.contains(&"taco".to_string()));
        assert!(!r.nouns.contains(&"city".to_string()));
        assert_eq!(r.size, 1);
        let r = read_prompt("make shitty fallout", &known);
        assert_eq!(r.tags, vec!["fallout"]);
    }

    #[test]
    fn edit_distance_counts_token_changes() {
        let t = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(edit_distance(&t("a b c"), &t("a x c")), 1);
        assert_eq!(edit_distance(&t("a b c"), &t("a b c d")), 1);
    }

    #[test]
    fn without_weights_it_still_makes_a_runnable_game_and_says_so() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
        let mut m = GameModel::load(&dir);
        m.trained = None;
        let made = m.make("a shitty snake game with cops", 3);
        assert!(!made.by_model);
        assert!(parse_tokens(&made.game.tokens()).is_ok());
        assert!(made.game.names.iter().flatten().any(|n| n == "cop"));
    }
}
