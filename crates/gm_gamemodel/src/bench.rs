//! The benchmark: random but specific prompts, a game written for each, a bot playing each.
//!
//! A game passes only if the model wrote it (no fallback), it runs, the bot can win it, it can
//! be lost, it uses the prompt's words, it isn't a copy of a library game, and its depth fits.

use glam::DVec3;
use gm_game::bot::simulate;
use gm_game::lang::{Effect, Event, Role};
use gm_game::play::{Ground, Play, PlayerView};
use gm_game::{Game, Outcome};

use crate::data::{Depth, Rng};
use crate::{GameModel, Made};

const GENRES: &[&str] = &[
    "snake game",
    "shooter",
    "rpg",
    "platformer",
    "maze game",
    "racing game",
    "stealth game",
    "survival game",
    "detective game",
    "farming sim",
    "tower defense",
    "boss fight",
    "collecting game",
    "horror game",
    "delivery game",
    "western",
    "pirate game",
    "dungeon crawler",
    "platformer level",
    "haunted mansion",
    "space station shooter",
    "cave level",
];
const SUBJECTS: &[&str] = &[
    "zombies",
    "cops",
    "robots",
    "ghosts",
    "pirates",
    "dragons",
    "aliens",
    "sheep",
    "bees",
    "cowboys",
    "ninjas",
    "clowns",
    "goblins",
    "sharks",
    "tacos",
    "bananas",
    "skeletons",
    "penguins",
    "wizards",
    "rats",
    "tax collectors",
    "mimes",
    "geese",
    "vampires",
];
const SETTINGS: &[&str] = &[
    "in a city",
    "in space",
    "on the moon",
    "in a maze",
    "on a farm",
    "underwater",
    "in the desert",
    "in a haunted house",
    "in a block world",
    "in the wasteland",
    "on an island",
];

/// A random but specific prompt.
pub fn prompt(rng: &mut Rng) -> String {
    let g = rng.pick(GENRES);
    let s = rng.pick(SUBJECTS);
    let s2 = rng.pick(SUBJECTS);
    let p = rng.pick(SETTINGS);
    match rng.below(6) {
        0 => format!("a shitty {g} with {s} {p}"),
        1 => format!("shitty fallout with {s}"),
        2 => format!("a {g} where you collect {s2} and avoid {s}"),
        3 => format!("a huge {g} {p} with {s}"),
        4 => format!("a tiny {g} with {s}"),
        _ => format!("{s} {g} {p}"),
    }
}

struct Flat;
impl Ground for Flat {
    fn floor(&self, _: f64, _: f64) -> Option<f64> {
        Some(0.0)
    }
}

/// One row of results.
#[derive(Clone, Debug)]
pub struct Row {
    pub prompt: String,
    pub made: Made,
    pub by_model: bool,
    pub runs: bool,
    pub winnable: bool,
    pub losable: bool,
    pub specific: bool,
    pub new: bool,
    pub depth_fits: bool,
    /// The story checker: quests start and finish, npcs answer, the win is reachable.
    pub story: bool,
    /// The game is played on a map the map model drew.
    pub on_map: bool,
    pub bot: String,
}

impl Row {
    pub fn pass(&self) -> bool {
        self.by_model
            && self.runs
            && self.winnable
            && self.losable
            && self.specific
            && self.new
            && self.depth_fits
            && self.story
    }
}

/// Plays a game headless with the bot (or idle) for four minutes: outcome, seconds, quests.
pub fn playtest(
    g: &Game,
    map: Option<gm_game::maze::Map>,
    idle: bool,
    seed: u64,
) -> Option<(Outcome, f64, usize)> {
    let g = g.clone();
    std::panic::catch_unwind(move || {
        let me = PlayerView {
            pos: DVec3::new(0.0, 0.0, 3.0),
            vel: DVec3::ZERO,
            facing: DVec3::X,
        };
        let mut p = Play::new(g, &me, &Flat, map, seed, 3.0);
        let r = simulate(&mut p, &Flat, 240.0, idle);
        (r.outcome, r.seconds, r.quests_done)
    })
    .ok()
}

/// Can this game be lost at all, by an idle player or by its rules?
pub fn losable(g: &Game, idle: Option<Outcome>) -> bool {
    if idle == Some(Outcome::Lost) {
        return true;
    }
    let harms = g.rules.iter().any(|r| {
        matches!(r.event, Event::Touch(_, _))
            && r.effects
                .iter()
                .any(|e| matches!(e, Effect::Lose | Effect::Sub(gm_game::lang::Stat::Lives, _)))
    });
    let dead_loses = g
        .rules
        .iter()
        .any(|r| r.event == Event::Dead && r.effects.contains(&Effect::Lose));
    let timed = g
        .rules
        .iter()
        .any(|r| matches!(r.event, Event::Time(_)) && r.effects.contains(&Effect::Lose));
    let touch_loses = g
        .rules
        .iter()
        .any(|r| matches!(r.event, Event::Touch(_, _)) && r.effects.contains(&Effect::Lose));
    timed || touch_loses || (harms && dead_loses)
}

/// Runs the benchmark over `n` prompts.
/// Runs the benchmark over `n` prompts at quality tier `tier` (how hard the models iterate).
pub fn run(
    model: &GameModel,
    n: usize,
    seed: u64,
    tier: u8,
    mut each: impl FnMut(&Row),
) -> Vec<Row> {
    let mut rng = Rng(seed);
    let mut rows = Vec::new();
    for i in 0..n {
        let p = prompt(&mut rng);
        let made = model.make_with(
            &p,
            seed.wrapping_add(i as u64 * 104729),
            crate::Effort::tier(tier),
        );
        let g = &made.game;
        let bot = playtest(g, made.map.clone(), false, i as u64 + 1);
        let idle = playtest(g, made.map.clone(), true, i as u64 + 1);
        let runs = bot.is_some() && idle.is_some();
        let winnable = bot.is_some_and(|b| b.0 == Outcome::Won);
        let names: Vec<String> = g.names.iter().flatten().cloned().collect();
        let used = made
            .reading
            .nouns
            .iter()
            .filter(|n| names.contains(n))
            .count();
        let specific = made.reading.nouns.is_empty() || used > 0;
        let depth_now = Depth::of_score(g.depth_score());
        let npcs = g.kinds.iter().filter(|k| k.role == Role::Npc).count();
        let depth_fits = (depth_now as i32 - made.depth as i32).abs() <= 1
            && (made.depth != Depth::Deep || (npcs > 0 && !g.quests.is_empty()));
        let row = Row {
            prompt: p,
            by_model: made.by_model,
            runs,
            winnable,
            losable: losable(g, idle.map(|x| x.0)),
            specific,
            new: made.novelty >= 0.15,
            depth_fits,
            story: gm_game::check::story(g).ok(),
            on_map: made.map.is_some(),
            bot: match bot {
                Some((o, s, q)) => format!("{o:?} in {s:.0}s, {q} quests"),
                None => "crashed".into(),
            },
            made,
        };
        each(&row);
        rows.push(row);
    }
    rows
}

/// A markdown report.
pub fn report(rows: &[Row], header: &str) -> String {
    let n = rows.len().max(1) as f64;
    let rate = |f: &dyn Fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count() as f64 / n * 100.0;
    let mut s = format!("{header}\n\n");
    s.push_str(&format!(
        "| check | rate |\n|---|---|\n| **pass (all checks)** | **{:.0}%** |\n| written by the model | {:.0}% |\n| runs | {:.0}% |\n| bot can win | {:.0}% |\n| can be lost | {:.0}% |\n| uses the prompt's words | {:.0}% |\n| new (not a library copy) | {:.0}% |\n| depth fits | {:.0}% |\n| story checks out | {:.0}% |\n| played on a drawn map | {:.0}% |\n\n",
        rate(&|r| r.pass()),
        rate(&|r| r.by_model),
        rate(&|r| r.runs),
        rate(&|r| r.winnable),
        rate(&|r| r.losable),
        rate(&|r| r.specific),
        rate(&|r| r.new),
        rate(&|r| r.depth_fits),
        rate(&|r| r.story),
        rate(&|r| r.on_map),
    ));
    s.push_str("| prompt | depth | things | map | closest library game | novelty | bot | pass |\n|---|---|---|---|---|---|---|---|\n");
    for r in rows {
        let g = &r.made.game;
        let things: Vec<String> = (0..g.kinds.len())
            .map(|k| format!("{} ({})", g.name_of(k), g.kinds[k].role.word()))
            .collect();
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {:.2} | {} | {} |\n",
            r.prompt,
            r.made.depth.word(),
            things.join(", "),
            if r.on_map { "drawn" } else { "-" },
            r.made.closest,
            r.made.novelty,
            r.bot,
            if r.pass() { "yes" } else { "no" }
        ));
    }
    s
}
