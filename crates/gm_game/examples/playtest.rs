//! Plays one game with the bot and prints what happens: `cargo run -p gm_game --example
//! playtest -- library/games/snek.game [seconds]`.

use glam::DVec3;
use gm_game::bot::Bot;
use gm_game::library::{find_dir, Library};
use gm_game::play::{Ground, Play, PlayerView};
use gm_game::Outcome;

struct Flat;
impl Ground for Flat {
    fn floor(&self, _: f64, _: f64) -> Option<f64> {
        Some(0.0)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("game file");
    let secs: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let g = gm_game::parse_text(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lib = find_dir().map(|d| Library::load(&d)).unwrap_or_default();
    let me0 = PlayerView {
        pos: DVec3::new(0.0, 0.0, 3.0),
        vel: DVec3::ZERO,
        facing: DVec3::X,
    };
    let mut p = Play::new(g.clone(), &me0, &Flat, lib.map_for(&g), 3, 3.0);
    let mut me = PlayerView {
        pos: p.start,
        ..me0
    };
    let mut bot = Bot::default();
    let dt = 0.05;
    let mut seen = 0;
    let mut t = 0.0;
    while t < secs && p.outcome == Outcome::Playing {
        let (dir, input) = bot.act(&p, &me);
        me.vel = dir * g.player.speed as f64 * p.speed_mul;
        if dir.length_squared() > 0.0 {
            me.facing = dir;
        }
        me.pos += me.vel * dt;
        p.step(&mut me, input, &Flat, dt);
        for l in &p.log[seen.min(p.log.len())..] {
            println!("{t:6.1}s  {l}");
        }
        seen = p.log.len();
        if (t / 10.0).floor() != ((t + dt) / 10.0).floor() {
            let near: Vec<String> = p
                .ents
                .iter()
                .filter(|e| e.alive && e.pos.distance(me.pos) < 20.0)
                .map(|e| format!("k{}@{:.0}", e.kind, e.pos.distance(me.pos)))
                .collect();
            let tg = bot
                .target
                .map(|i| (p.ents[i].kind, p.ents[i].pos.distance(me.pos)));
            println!("{t:6.1}s  target {tg:?} dir {dir:.2} score {} lives {} at ({:.0},{:.0},{:.0}) objective: {} alive: {:?} {:?}",
                p.score, p.lives, me.pos.x, me.pos.y, me.pos.z, p.objective(),
                (0..g.kinds.len()).map(|k| p.alive(k)).collect::<Vec<_>>(), near);
        }
        t += dt;
    }
    println!("{:?} after {t:.0}s, score {}", p.outcome, p.score);
}
