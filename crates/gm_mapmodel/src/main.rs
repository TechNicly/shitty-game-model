//! The map model's command line.
//!
//! - `train [steps]`: train on `data/maps/corpus.txt` (build it with
//!   `tools/mapcorpus/fetch.sh` then `tools/mapcorpus/build_corpus.py`). Weights go to
//!   `library/model/map/`.
//! - `make <side|top> <style> [count] [seed]`: draw maps and print them with their checks.

use std::path::PathBuf;
use std::time::Instant;

use gm_mapmodel::{read_corpus, MapModel, View};

fn root() -> PathBuf {
    let mut d = std::env::current_dir().unwrap_or_default();
    loop {
        if d.join("library").is_dir() {
            return d;
        }
        if !d.pop() {
            return PathBuf::from(".");
        }
    }
}

fn main() {
    if std::env::var_os("RAYON_NUM_THREADS").is_none() {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        std::env::set_var("RAYON_NUM_THREADS", n.to_string());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = root();
    let dir = root.join("library").join("model").join("map");
    match args.first().map(String::as_str) {
        Some("train") => {
            let steps = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3000);
            let corpus = root.join("data").join("maps").join("corpus.txt");
            let text = std::fs::read_to_string(&corpus).unwrap_or_else(|e| {
                eprintln!("can't read {}: {e}", corpus.display());
                std::process::exit(1);
            });
            let samples = read_corpus(&text);
            println!("training on {} maps for {steps} steps", samples.len());
            let t0 = Instant::now();
            let lib = gm_game::library::Library::load(&root.join("library"));
            let universe = gm_mapmodel::tagspace::universe(&lib);
            println!("shared tag space: {} tags", universe.len());
            let m = MapModel::train(&samples, steps, 5, &universe, |p| {
                let held = p
                    .held_out
                    .map_or(String::new(), |h| format!("  held-out {h:.3}"));
                println!(
                    "step {}/{}  loss {:.3}{held}  {:.0}s",
                    p.step,
                    p.steps,
                    p.loss,
                    t0.elapsed().as_secs_f32()
                );
                if p.held_out.is_some() {
                    // Not saved here: the caller saves at the end.
                }
            })
            .unwrap_or_else(|e| {
                eprintln!("training failed: {e}");
                std::process::exit(1);
            });
            m.save(&dir).unwrap_or_else(|e| {
                eprintln!("couldn't save: {e}");
                std::process::exit(1);
            });
            println!("saved to {}", dir.display());
        }
        Some("make") => {
            let view = if args.get(1).map(String::as_str) == Some("side") {
                View::Side
            } else {
                View::Top
            };
            let style = args.get(2).cloned().unwrap_or_else(|| "dungeon".into());
            let n: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
            let seed: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
            let m = MapModel::load(&dir).unwrap_or_else(|e| {
                eprintln!("no map model in {}: {e}", dir.display());
                std::process::exit(1);
            });
            let mut ok = 0;
            for i in 0..n {
                let t0 = Instant::now();
                match m.make(
                    view,
                    &style,
                    gm_laws::jump::reach_cells(9.8, 9.0, 8.0),
                    6,
                    seed + i,
                ) {
                    Some((g, r)) => {
                        ok += r.ok() as u64;
                        println!(
                            "{}\n  reach {} of {} open, goal {}, {} pickups, {} enemies, {} tries, {:.2}s\n",
                            g.to_text(),
                            r.reachable,
                            r.open,
                            if r.goal_reachable { "reachable" } else { "NOT reachable" },
                            r.pickups,
                            r.enemies,
                            r.attempts,
                            t0.elapsed().as_secs_f32()
                        );
                    }
                    None => println!("(no usable map)\n"),
                }
            }
            println!("{ok}/{n} playable");
        }
        _ => eprintln!("usage: gm_mapmodel train [steps] | make <side|top> <style> [count] [seed]"),
    }
}
