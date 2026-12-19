//! Reads the training corpus and has the bot play every game in it on a carved maze:
//! `cargo run -p gm_game --release --example corpus`.

use glam::DVec3;
use gm_game::bot::simulate;
use gm_game::library::{find_dir, Library};
use gm_game::play::{Ground, Outcome, PlayerView};
use gm_game::Play;

struct Flat;
impl Ground for Flat {
    fn floor(&self, _: f64, _: f64) -> Option<f64> {
        Some(0.0)
    }
}

fn main() {
    let dir = find_dir().expect("library folder");
    let lib = Library::load(&dir);
    // `--prune`: delete corpus games the bot can't win, so training only sees playable ones.
    let prune = std::env::args().any(|a| a == "--prune");
    for e in &lib.corpus_errors {
        println!("unreadable {e}");
        if prune {
            if let Some(path) = e.split(": ").next() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let (mut won, mut lost) = (0, 0);
    for (name, g) in &lib.corpus {
        let me = PlayerView {
            pos: DVec3::new(0.0, 0.0, 3.0),
            vel: DVec3::ZERO,
            facing: DVec3::X,
        };
        let mut p = Play::new(g.clone(), &me, &Flat, None, 3, 3.0);
        let r = simulate(&mut p, &Flat, 240.0, false);
        match r.outcome {
            Outcome::Won => won += 1,
            Outcome::Lost => lost += 1,
            _ => {}
        }
        if prune && r.outcome != Outcome::Won {
            let _ = std::fs::remove_file(dir.join("corpus").join(format!("{name}.game")));
        }
        println!("{name:24} {:?} in {:.0}s", r.outcome, r.seconds);
    }
    println!(
        "{} read, {} unreadable; bot won {won}, lost {lost}",
        lib.corpus.len(),
        lib.corpus_errors.len()
    );
}
