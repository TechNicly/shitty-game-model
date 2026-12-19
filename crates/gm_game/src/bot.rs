//! A bot that plays any game program, for the benchmark. It reads the rules to tell good
//! things from bad, follows quests, talks to npcs and shoots what shots can hit. It steers the
//! player directly, so it proves a game *can* be won, not that it's fun.

use glam::DVec3;

use crate::lang::*;
use crate::play::{Ground, Input, Outcome, Play, PlayerView, TALK_RANGE};

/// What touching a kind does to you, read from the rules.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Touch {
    good: bool,
    bad: bool,
}

pub struct Bot {
    /// The thing it's heading for, for debugging.
    pub target: Option<usize>,
    last_talk: f64,
    last_fire: f64,
    heading: f64,
    /// How often each npc kind has been talked to, so a giver who never gives is left alone.
    asked: Vec<u32>,
    /// (when, where) at the last stall check.
    stall: (f64, DVec3),
    sidestep_until: f64,
}

impl Default for Bot {
    fn default() -> Self {
        Self {
            target: None,
            last_talk: -10.0,
            last_fire: -10.0,
            heading: 0.0,
            asked: Vec::new(),
            stall: (0.0, DVec3::splat(f64::MAX)),
            sidestep_until: 0.0,
        }
    }
}

fn touch_of(g: &Game, k: usize) -> Touch {
    let mut t = Touch::default();
    for r in &g.rules {
        let hit = matches!(r.event, Event::Touch(Actor::Player, Actor::Kind(x)) if x == k)
            || matches!(r.event, Event::Touch(Actor::Kind(x), Actor::Player) if x == k);
        if !hit {
            continue;
        }
        for e in &r.effects {
            match e {
                Effect::Add(_, _) | Effect::Win | Effect::Grow => t.good = true,
                Effect::Remove(_) if g.kinds[k].role != Role::Enemy => t.good = true,
                Effect::Lose | Effect::Sub(Stat::Lives, _) | Effect::Respawn => t.bad = true,
                Effect::Sub(Stat::Score, _) => t.bad = true,
                _ => {}
            }
        }
    }
    // Anything that wins the game by touching it is worth the risk.
    if g.rules.iter().any(|r| {
        r.effects.contains(&Effect::Win)
            && matches!(r.event, Event::Touch(Actor::Player, Actor::Kind(x)) if x == k)
    }) {
        t.good = true;
        t.bad = false;
    }
    t
}

/// Kinds a shot removes.
fn shootable(g: &Game, k: usize) -> bool {
    g.rules.iter().any(|r| match r.event {
        Event::Touch(Actor::Kind(a), Actor::Kind(b)) => {
            let shot = |x: usize| g.kinds[x].role == Role::Shot;
            ((shot(a) && b == k) || (shot(b) && a == k))
                && r.effects.iter().any(|e| matches!(e, Effect::Remove(_)))
        }
        _ => false,
    })
}

impl Bot {
    /// Which way to go (unit vector, or zero) and which buttons to press.
    pub fn act(&mut self, play: &Play, me: &PlayerView) -> (DVec3, Input) {
        let g = &play.game;
        let mut input = Input::default();
        let can_shoot = g.rules.iter().any(|r| {
            r.event == Event::Fire && r.effects.iter().any(|e| matches!(e, Effect::Shoot(_)))
        });
        let touch: Vec<Touch> = (0..g.kinds.len()).map(|k| touch_of(g, k)).collect();
        let nearest = |want: &dyn Fn(usize) -> bool| -> Option<(usize, f64)> {
            play.ents
                .iter()
                .enumerate()
                .filter(|(_, e)| e.alive && want(e.kind))
                .map(|(i, e)| (i, e.pos.distance(me.pos)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
        };

        // 1. Talk to whoever is comfortably in range now and then: it starts quests.
        if self.asked.len() < g.kinds.len() {
            self.asked.resize(g.kinds.len(), 0);
        }
        let close = play
            .npc_in_range(me.pos)
            .filter(|i| play.ents[*i].pos.distance(me.pos) < TALK_RANGE + play.player_radius - 1.5);
        if let Some(i) = close {
            if play.time - self.last_talk > 1.0 {
                input.interact = true;
                self.last_talk = play.time;
                self.asked[play.ents[i].kind] += 1;
            }
        }

        // 2. Pick a target.
        let active = play
            .quests
            .iter()
            .enumerate()
            .find(|(_, s)| s.active && !s.done)
            .map(|(q, _)| g.quests[q]);
        let untaken_giver = g
            .quests
            .iter()
            .enumerate()
            .find(|(q, quest)| {
                !play.quests[*q].active && !play.quests[*q].done && self.asked[quest.giver] < 4
            })
            .map(|(_, quest)| quest.giver);
        let mut fire_at: Option<usize> = None;
        let target = if let Some(quest) = active {
            let t = quest.target;
            let found = nearest(&|k| k == t);
            if quest.goal == Goal::Defeat && can_shoot && shootable(g, t) {
                fire_at = found.map(|(i, _)| i);
            }
            found.or_else(|| nearest(&|k| touch[k].good))
        } else if let Some(giver) = untaken_giver {
            nearest(&|k| k == giver).or_else(|| nearest(&|k| touch[k].good))
        } else if let Some(t) = nearest(&|k| touch[k].good) {
            Some(t)
        } else {
            // Win by clearing something: hunt it.
            let clear: Vec<usize> = g
                .rules
                .iter()
                .filter(|r| r.effects.contains(&Effect::Win))
                .filter_map(|r| match r.event {
                    Event::Cleared(k) => Some(k),
                    _ => None,
                })
                .collect();
            let found = nearest(&|k| clear.contains(&k));
            if let Some((i, _)) = found {
                if can_shoot && shootable(g, play.ents[i].kind) {
                    fire_at = Some(i);
                }
            }
            found
        };
        if fire_at.is_none() && can_shoot {
            // Shoot whatever is dangerous and shootable nearby.
            fire_at = nearest(&|k| touch[k].bad && shootable(g, k))
                .filter(|(_, d)| *d < 40.0)
                .map(|(i, _)| i);
        }

        self.target = target.map(|t| t.0);
        let mut dir = match target {
            // In a maze, follow the corridors instead of walking into walls.
            Some((i, _)) => match play.path_step(me.pos, play.ents[i].pos) {
                Some(next) => next - me.pos,
                None => play.ents[i].pos - me.pos,
            },
            None => {
                self.heading += 0.01;
                DVec3::new(self.heading.cos(), self.heading.sin(), 0.0)
            }
        };
        if let Some(i) = fire_at {
            let to = play.ents[i].pos - me.pos;
            if to.length() < 35.0 {
                dir = to; // face it
                if play.time - self.last_fire > 0.3 {
                    input.fire = true;
                    self.last_fire = play.time;
                }
            }
        }
        // 3. Steer clear of what hurts and of a deadly trail.
        let mut away = DVec3::ZERO;
        for e in play.ents.iter().filter(|e| e.alive && touch[e.kind].bad) {
            let d = me.pos - e.pos;
            let dist = d.length();
            let r = crate::play::radius(g.kinds[e.kind].size) + play.player_radius;
            if dist < r + 8.0 && dist > 1e-6 {
                away += d / dist * (r + 8.0 - dist) * 2.0;
            }
        }
        if g.trail.is_some_and(|t| t.deadly) {
            for p in play.trail.iter().skip(6) {
                let d = me.pos - *p;
                let dist = d.length();
                if dist < 6.0 && dist > 1e-6 {
                    away += d / dist * (6.0 - dist);
                }
            }
        }
        let flat = |v: DVec3| {
            if g.world.dims == Dims::Two {
                DVec3::new(v.x, 0.0, 0.0)
            } else if g.world.gravity != Gravity::Zero && g.player.motion != PMove::Fly {
                DVec3::new(v.x, v.y, 0.0)
            } else {
                v
            }
        };
        // Side views: jump up to things above, and over things that hurt.
        if g.world.dims == Dims::Two {
            if let Some((i, _)) = target {
                if play.ents[i].pos.y > me.pos.y + 1.5 {
                    input.jump = true;
                }
            }
            let ahead = dir.x.signum();
            if play.ents.iter().any(|e| {
                e.alive
                    && touch[e.kind].bad
                    && (e.pos.x - me.pos.x) * ahead > 0.0
                    && (e.pos.x - me.pos.x).abs() < 9.0
            }) {
                input.jump = true;
            }
        }
        // In mazes walls decide where you can go; only dodge what's right on top of you.
        let dodge = if play.path_step(me.pos, me.pos + DVec3::X * 100.0).is_some() {
            0.05
        } else {
            0.15
        };
        let mut d = flat(dir.normalize_or_zero() + away * dodge);
        // Wanting to go and wanting to flee can cancel out. If it hasn't got anywhere for two
        // seconds, sidestep for one.
        if play.time - self.stall.0 > 2.0 {
            if me.pos.distance(self.stall.1) < 1.0 {
                self.sidestep_until = play.time + 1.0;
            }
            self.stall = (play.time, me.pos);
        }
        if play.time < self.sidestep_until {
            let f = flat(dir).normalize_or(DVec3::X);
            d = DVec3::new(-f.y, f.x, 0.0);
        }
        // In a maze with something nasty close, take the open neighbouring cell furthest from it.
        if dodge < 0.1 {
            let threat = play
                .ents
                .iter()
                .filter(|e| e.alive && touch[e.kind].bad)
                .map(|e| e.pos)
                .min_by(|a, b| a.distance(me.pos).total_cmp(&b.distance(me.pos)));
            if let Some(t) = threat.filter(|t| t.distance(me.pos) < 14.0) {
                let ahead = me.pos + d.normalize_or_zero() * crate::maze::CELL;
                if ahead.distance(t) < me.pos.distance(t) {
                    if let Some(best) = play
                        .open_neighbours(me.pos)
                        .into_iter()
                        .max_by(|a, b| a.distance(t).total_cmp(&b.distance(t)))
                    {
                        d = flat(best - me.pos);
                    }
                }
            }
        }
        (d.normalize_or_zero(), input)
    }
}

/// How a simulated game went.
#[derive(Clone, Debug, PartialEq)]
pub struct SimResult {
    pub outcome: Outcome,
    pub seconds: f64,
    pub score: i64,
    pub quests_done: usize,
    pub lines_said: usize,
}

/// Plays `play` with the bot (or, with `idle`, a player who never moves) for up to `seconds`.
pub fn simulate(play: &mut Play, ground: &dyn Ground, seconds: f64, idle: bool) -> SimResult {
    let dt = 1.0 / 20.0;
    let mut bot = Bot::default();
    let mut me = PlayerView {
        pos: play.start,
        vel: DVec3::ZERO,
        facing: DVec3::X,
    };
    let falls = play.game.world.gravity != Gravity::Zero && play.game.player.motion != PMove::Fly;
    let two_d = play.game.world.dims == Dims::Two;
    let g = match play.game.world.gravity {
        Gravity::Zero => 0.0,
        Gravity::Low => 1.6,
        Gravity::Normal => 9.8,
        Gravity::Heavy => 20.0,
    };
    let mut vy = 0.0;
    let mut t = 0.0;
    while t < seconds && play.outcome == Outcome::Playing {
        let (dir, input) = if idle {
            (DVec3::ZERO, Input::default())
        } else {
            bot.act(play, &me)
        };
        let speed = play.game.player.speed as f64 * play.speed_mul;
        me.vel = dir * speed;
        if dir.length_squared() > 0.0 {
            me.facing = dir;
        }
        me.pos += me.vel * dt;
        if falls && two_d {
            // Side views: fall, land on floors and walls, jump.
            let floor = play.settle(me.pos, play.player_radius, ground).y;
            let standing = me.pos.y <= floor + 0.05;
            if standing && input.jump {
                vy = (2.0 * g * 5.0_f64).sqrt();
            }
            vy -= g * dt;
            me.pos.y += vy * dt;
            if me.pos.y < floor {
                me.pos.y = floor;
                vy = 0.0;
            }
        } else if falls {
            // Stand on whatever is below, like the real physics would settle.
            let f = if two_d {
                ground.floor(me.pos.x, 0.0)
            } else {
                ground.floor(me.pos.x, me.pos.y)
            };
            if let Some(h) = f {
                if two_d {
                    me.pos.y = h + play.player_radius;
                } else {
                    me.pos.z = h + play.player_radius;
                }
            }
        }
        play.step(&mut me, input, ground, dt);
        t += dt;
    }
    SimResult {
        outcome: play.outcome,
        seconds: t,
        score: play.score,
        quests_done: play.quests.iter().filter(|q| q.done).count(),
        lines_said: play.log.iter().filter(|l| l.contains(": ")).count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::parse_text;
    use crate::play::Play;

    struct Flat;
    impl Ground for Flat {
        fn floor(&self, _: f64, _: f64) -> Option<f64> {
            Some(0.0)
        }
    }

    fn run(text: &str, idle: bool) -> SimResult {
        let g = parse_text(text).unwrap();
        let me = PlayerView {
            pos: DVec3::new(0.0, 0.0, 3.0),
            vel: DVec3::ZERO,
            facing: DVec3::X,
        };
        let mut p = Play::new(g, &me, &Flat, None, 7, 3.0);
        simulate(&mut p, &Flat, 180.0, idle)
    }

    const COLLECT: &str = "
game
world 3d hills normal steady
player walk lives 3 speed 10
kind k0 pickup ball small still speed 0 count 10 place scatter
kind k1 enemy box medium chase speed 4 count 2 place far
on touch player k0 do add score 1 remove second ;
on touch player k1 do sub lives 1 ;
on score 10 do win ;
on dead do lose ;
end";

    #[test]
    fn the_bot_wins_a_collecting_game_and_an_idle_player_loses_it() {
        assert_eq!(run(COLLECT, false).outcome, Outcome::Won);
        assert_eq!(run(COLLECT, true).outcome, Outcome::Lost);
    }

    const RPG: &str = r#"
game
world 3d city normal steady
player walk lives 3 speed 10
kind k0 npc tall medium still speed 0 count 1 place near
kind k1 pickup box small still speed 0 count 6 place scatter
kind k2 enemy spike medium wander speed 3 count 3 place far
quest q0 collect k1 count 5 giver k0
on talk k0 do say offer begin q0 ;
on done q0 do say thanks win ;
on touch player k1 do remove second ;
on touch player k2 do sub lives 1 ;
on dead do lose ;
end
name k0 "old man jenkins"
name k1 "bottle cap"
line k0 offer "find me {quest}. don't ask why"
"#;

    #[test]
    fn the_bot_talks_takes_a_quest_and_finishes_it() {
        let r = run(RPG, false);
        assert_eq!(r.outcome, Outcome::Won, "{r:?}");
        assert_eq!(r.quests_done, 1);
        assert!(r.lines_said >= 2);
    }

    const SHOOTER: &str = "
game
world 3d asteroids zero fast
player fly lives 3 speed 15
kind k0 enemy ball medium wander speed 3 count 5 place scatter
kind k1 shot ball small still speed 40 count 0 place near
on fire do shoot k1 ;
on touch k1 k0 do remove second remove first add score 1 ;
on cleared k0 do win ;
on touch player k0 do sub lives 1 ;
on dead do lose ;
end";

    #[test]
    fn the_bot_shoots_everything_to_win() {
        let r = run(SHOOTER, false);
        assert_eq!(r.outcome, Outcome::Won, "{r:?}");
    }
}
