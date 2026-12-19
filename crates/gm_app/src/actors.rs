//! Actors: things the player asked for by name ("robots", "sheep", "a dragon"). Each is a
//! body under the world's laws with a little wandering mind that drives it through the same
//! control model as the player, so a robot in a platformer runs and jumps, and one in deep
//! space drifts and turns.

use glam::DVec3;
use gm_laws::{GravityMode, Laws};
use gm_math::WorldPos;
use gm_physics::{Body, ControlScheme, Controls};
use gm_worldgen::Content;

/// Collision radius of an actor in metres.
pub const ACTOR_RADIUS: f64 = 1.5;
/// Most actors one world holds, so a typo can't flood the simulation.
pub const MAX_ACTORS: usize = 96;
/// Wandering speed in m/s.
const CRUISE: f64 = 5.0;

/// One named thing in a world.
#[derive(Clone, Debug)]
pub struct Actor {
    /// Singular name, e.g. "robot".
    pub kind: String,
    pub body: Body,
    pub color: [u8; 3],
    /// Current turning intent, -1..=1.
    turn: f64,
    /// Ticks spent pushing without moving.
    stuck: u32,
    rng: u64,
}

/// A stable colour per kind: every robot is the same colour, sheep differ from robots.
pub fn color_for(kind: &str) -> [u8; 3] {
    let mut h: u32 = 0x811c_9dc5;
    for b in kind.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    let hue = (h % 360) as f64 / 60.0;
    let x = 1.0 - (hue % 2.0 - 1.0).abs();
    let (r, g, b) = match hue as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let c = |v: f64| (90.0 + v * 150.0) as u8;
    [c(r), c(g), c(b)]
}

fn grounded_world(laws: &Laws) -> bool {
    laws.gravity_mode == GravityMode::Uniform && laws.gravity > 0.0
}

/// The highest solid surface under (x, y) in world coordinates, if any.
pub fn floor_under(content: &Content, laws: &Laws, o: [f64; 3]) -> Option<f64> {
    let two_d = laws.dimensions == gm_laws::Dimensions::Two;
    let solid = if two_d {
        content.height_at(o[0], 0.0)
    } else {
        content.height_at(o[0], o[1])
    };
    match (solid, laws.ground) {
        (Some(h), true) => Some(h.max(0.0)),
        (Some(h), false) => Some(h),
        (None, true) => Some(0.0),
        (None, false) => None,
    }
}

fn next(rng: &mut u64) -> f64 {
    *rng = rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *rng;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Makes `count` actors of `kind` around `near`, standing on whatever is below in worlds with
/// gravity, floating nearby in worlds without.
pub fn spawn(
    kind: &str,
    count: usize,
    near: &Body,
    content: &Content,
    laws: &Laws,
    seed: u64,
) -> Vec<Actor> {
    let mut rng = seed ^ 0x5eed;
    let me = near.pos.offset_from(&WorldPos::ORIGIN);
    let two_d = laws.dimensions == gm_laws::Dimensions::Two;
    let axis = gm_physics::up_axis(laws);
    (0..count)
        .map(|i| {
            let angle = next(&mut rng) * std::f64::consts::TAU;
            let dist = 10.0 + 4.0 * i as f64 + next(&mut rng) * 10.0;
            let mut o = me;
            if two_d {
                o[0] += if i % 2 == 0 { dist } else { -dist };
            } else {
                o[0] += angle.cos() * dist;
                o[1] += angle.sin() * dist;
            }
            if grounded_world(laws) {
                if let Some(f) = floor_under(content, laws, o) {
                    o[axis] = f + ACTOR_RADIUS + 2.0;
                }
            } else {
                o[axis] += (next(&mut rng) - 0.5) * 16.0;
            }
            let mut body = Body::at(WorldPos::from_metres(o).unwrap_or(near.pos));
            body.orientation = glam::DQuat::from_rotation_z(angle);
            Actor {
                kind: kind.to_string(),
                body,
                color: color_for(kind),
                turn: 0.0,
                stuck: 0,
                rng: rng ^ (i as u64) << 32,
            }
        })
        .collect()
}

impl Actor {
    /// Decides this tick's controls: wander, keep a gentle pace, jump or turn when blocked.
    pub fn think(&mut self, laws: &Laws) -> Controls {
        let scheme = ControlScheme::for_laws(laws);
        if next(&mut self.rng) < 0.012 {
            let r = next(&mut self.rng);
            self.turn = if r < 0.3 {
                -1.0
            } else if r < 0.6 {
                1.0
            } else {
                0.0
            };
        }
        let speed = match scheme {
            ControlScheme::Platformer2D => self.body.vel.x.abs(),
            ControlScheme::Ground3D => self.body.vel.truncate().length(),
            _ => self.body.vel.length(),
        };
        let pushing = speed < CRUISE;
        self.stuck = if pushing && speed < 0.5 {
            self.stuck + 1
        } else {
            0
        };
        let blocked = self.stuck > 30;
        if blocked {
            self.stuck = 0;
        }
        match scheme {
            ControlScheme::Platformer2D => {
                if self.turn == 0.0 {
                    self.turn = if next(&mut self.rng) < 0.5 { -1.0 } else { 1.0 };
                }
                if blocked && next(&mut self.rng) < 0.3 {
                    self.turn = -self.turn;
                }
                Controls {
                    strafe: if pushing { self.turn * 0.6 } else { 0.0 },
                    jump: blocked,
                    ..Default::default()
                }
            }
            ControlScheme::Ground3D => Controls {
                thrust: if pushing { 0.4 } else { 0.0 },
                yaw: self.turn * 0.5 + if blocked { 1.0 } else { 0.0 },
                jump: blocked,
                ..Default::default()
            },
            ControlScheme::Flight3D | ControlScheme::Flight2D => Controls {
                thrust: if pushing { 0.3 } else { 0.0 },
                yaw: self.turn * 0.4,
                brake: speed > CRUISE * 2.0,
                ..Default::default()
            },
        }
    }

    /// Where the actor is, in metres from the world origin.
    pub fn at(&self) -> DVec3 {
        let o = self.body.pos.offset_from(&WorldPos::ORIGIN);
        DVec3::new(o[0], o[1], o[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gm_laws::traits::compose;
    use gm_worldgen::{generate, Kind, Recipe};

    #[test]
    fn same_kind_same_colour_different_kinds_differ() {
        assert_eq!(color_for("robot"), color_for("robot"));
        assert_ne!(color_for("robot"), color_for("sheep"));
    }

    #[test]
    fn actors_spawn_standing_on_the_ground_in_gravity_worlds() {
        let content = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let laws = compose(&["3d", "gravity"]);
        let me = Body::at(WorldPos::from_metres([0.0, 0.0, 80.0]).unwrap());
        let a = spawn("sheep", 8, &me, &content, &laws, 1);
        assert_eq!(a.len(), 8);
        for s in &a {
            let p = s.at();
            let floor = content.height_at(p.x, p.y).unwrap();
            assert!((p.z - floor - ACTOR_RADIUS - 2.0).abs() < 0.01);
        }
    }

    #[test]
    fn platformer_actors_run_and_blocked_ones_jump() {
        let laws = compose(&["2d", "gravity"]);
        let content = generate(Recipe {
            kind: Kind::Empty,
            seed: 0,
        });
        let me = Body::at(WorldPos::ORIGIN);
        let mut a = spawn("robot", 1, &me, &content, &laws, 2).remove(0);
        let c = a.think(&laws);
        assert!(c.strafe != 0.0);
        let jumped = (0..40).any(|_| a.think(&laws).jump);
        assert!(jumped, "standing still while pushing counts as blocked");
    }
}
