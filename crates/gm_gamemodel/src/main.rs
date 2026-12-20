//! The game model's command line.
//!
//! - `train [epochs] [mutants-per-game]`: grow the library into training data and train the
//!   transformer on this PC. Weights go to `library/model/`.
//! - `make "<prompt>" [seed]`: write one game and print it.
//! - `bench [prompts] [seed]`: the benchmark; writes `docs/BENCH.md`.

use std::time::Instant;

use gm_gamemodel::{bench, data, model, model_dir, GameModel};

fn main() {
    // Leave the PC usable: half the cores unless told otherwise.
    if std::env::var_os("RAYON_NUM_THREADS").is_none() {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        std::env::set_var("RAYON_NUM_THREADS", (n / 2).max(1).to_string());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = gm_game::library::find_dir() else {
        eprintln!("can't find the library folder (library/games)");
        std::process::exit(1);
    };
    match args.first().map(String::as_str) {
        Some("train") => {
            let epochs = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6);
            let per = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(80);
            let m = GameModel::load(&dir);
            for e in &m.library.errors {
                eprintln!("skipped {e}");
            }
            let games = m.library_games();
            let set = data::build(&games, per, 7);
            let vocab = model::Vocab::new(m.library_tags());
            println!(
                "training on {} examples grown from {} library games, vocabulary {}",
                set.len(),
                games.len(),
                vocab.len()
            );
            let t0 = Instant::now();
            let universe = gm_mapmodel::tagspace::universe(&m.library);
            let trained = model::train(&set, vocab, epochs, 11, &universe, |p| {
                println!(
                    "epoch {}/{}  step {}/{}  loss {:.3}  {:.0}s",
                    p.epoch + 1,
                    p.epochs,
                    p.step,
                    p.steps,
                    p.loss,
                    t0.elapsed().as_secs_f32()
                );
            })
            .unwrap_or_else(|e| {
                eprintln!("training failed: {e}");
                std::process::exit(1);
            });
            trained.save(&model_dir(&dir)).unwrap_or_else(|e| {
                eprintln!("couldn't save: {e}");
                std::process::exit(1);
            });
            println!("saved to {}", model_dir(&dir).display());
        }
        Some("make") => {
            let prompt = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| "a shitty snake game".into());
            let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
            let m = GameModel::load(&dir);
            let t0 = Instant::now();
            let made = m.make(&prompt, seed);
            println!(
                "# {} · depth {} · tags {:?} · nouns {:?}",
                if made.by_model {
                    "written by the game model"
                } else {
                    "fallback (no model)"
                },
                made.depth.word(),
                made.reading.tags,
                made.reading.nouns
            );
            println!(
                "# closest library game: {} (novelty {:.2}) · {:.1}s",
                made.closest,
                made.novelty,
                t0.elapsed().as_secs_f32()
            );
            for n in &made.notes {
                println!("# {n}");
            }
            print!("{}", made.game.to_text());
        }
        Some("bench") => {
            let n = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
            let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2026);
            let tier: u8 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
            let m = GameModel::load(&dir);
            if !m.ready() {
                eprintln!(
                    "no trained model in {}; run train first",
                    model_dir(&dir).display()
                );
            }
            let t0 = Instant::now();
            let rows = bench::run(&m, n, seed, tier, |r| {
                println!(
                    "{} {:50} {}",
                    if r.pass() { "pass" } else { "FAIL" },
                    r.prompt,
                    r.bot
                );
            });
            let header = format!(
                "# benchmark\n\n{} random prompts, seed {}, quality tier {} ({} game tries, {} map draws), trained on {} library + {} corpus games, map model {}, {:.0}s. made by `cargo run -p gm_gamemodel --release -- bench {} {} {}`.\n\nhow to read it: while writing each game, the model story-checks it and has the bot play it, and retries on failure (that's the product's loop). the benchmark then plays every game again with a different seed, so a pass means it held up in a second, independent playthrough. the bot steers the player directly: it proves a game can be won, not that it's fun.",
                n,
                seed,
                tier,
                gm_gamemodel::Effort::tier(tier).game_tries,
                gm_gamemodel::Effort::tier(tier).map_tries,
                m.library.games.len(),
                m.library.corpus.len(),
                if m.maps.is_some() { "loaded" } else { "not trained yet (carved mazes)" },
                t0.elapsed().as_secs_f32(),
                n,
                seed,
                tier
            );
            let text = bench::report(&rows, &header);
            let out = dir.parent().unwrap_or(&dir).join("docs").join("BENCH.md");
            if std::fs::write(&out, &text).is_ok() {
                println!("wrote {}", out.display());
            }
            let pass = rows.iter().filter(|r| r.pass()).count();
            println!("passed {pass}/{n}");
        }
        _ => {
            eprintln!("usage: gm_gamemodel train [epochs] [mutants] | make \"<prompt>\" [seed] | bench [prompts] [seed]");
        }
    }
}
