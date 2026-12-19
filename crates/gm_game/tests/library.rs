//! Every library game must read, and the bot should be able to win most of them.

use glam::DVec3;
use gm_game::bot::simulate;
use gm_game::library::Library;
use gm_game::play::{Ground, Play, PlayerView};
use gm_game::Outcome;

struct Flat;
impl Ground for Flat {
    fn floor(&self, _: f64, _: f64) -> Option<f64> {
        Some(0.0)
    }
}

#[test]
fn the_library_reads_and_its_games_are_playable() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
    let lib = Library::load(&dir);
    assert!(lib.errors.is_empty(), "{:#?}", lib.errors);
    assert!(lib.games.len() >= 30, "only {} games", lib.games.len());
    let mut won = 0;
    let mut report = Vec::new();
    for (name, g) in &lib.games {
        let me = PlayerView {
            pos: DVec3::new(0.0, 0.0, 3.0),
            vel: DVec3::ZERO,
            facing: DVec3::X,
        };
        let map = lib.map_for(g);
        let mut p = Play::new(g.clone(), &me, &Flat, map, 3, 3.0);
        let r = simulate(&mut p, &Flat, 300.0, false);
        if r.outcome == Outcome::Won {
            won += 1;
        }
        report.push(format!(
            "{name:22} {:?} in {:.0}s score {} quests {}",
            r.outcome, r.seconds, r.score, r.quests_done
        ));
    }
    println!("{}", report.join("\n"));
    let share = won as f64 / lib.games.len() as f64;
    assert!(share >= 0.7, "the bot won only {won}/{}", lib.games.len());
}
