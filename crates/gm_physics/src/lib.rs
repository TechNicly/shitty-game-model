//! Starter physics: moves bodies one tick at a time under a world's laws.
//!
//! Every constant comes from [`gm_laws::Laws`], and the hard laws are enforced after every
//! step. The full plan replaces this with local-frame islands, rapier collision, Kepler rails
//! and Barnes-Hut gravity, keeping the same "laws in, enforced state out" shape.

use glam::DVec3;
use gm_laws::{enforce_velocity, GravityMode, HardLimits, Laws, PhysicsModel, Violation};
use gm_math::WorldPos;

/// A moving body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Where it is.
    pub pos: WorldPos,
    /// Velocity in m/s.
    pub vel: DVec3,
    /// Movement smaller than one position unit (1/1024 m) carried over to the next tick, so
    /// slow bodies don't lose distance to rounding.
    carry: DVec3,
}

impl Body {
    /// A body at rest at `pos`.
    pub fn at(pos: WorldPos) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
            carry: DVec3::ZERO,
        }
    }
}

const UNIT: f64 = 1.0 / gm_math::UNITS_PER_METRE as f64;

/// Advances `body` by one tick of `dt` seconds with `input` acceleration (m/s^2).
/// Returns the hard laws that had to be enforced during the step.
pub fn step(
    body: &mut Body,
    laws: &Laws,
    limits: &HardLimits,
    input: DVec3,
    dt: f64,
) -> Vec<Violation> {
    let dt = dt * laws.time_scale.max(0.0);
    let before = body.vel;
    let gravity = match laws.gravity_mode {
        GravityMode::Uniform => DVec3::new(0.0, -laws.gravity, 0.0),
        GravityMode::Off | GravityMode::NBody => DVec3::ZERO,
    };
    let mut vel = match laws.model {
        PhysicsModel::Realistic => {
            let mut v = before + (input + gravity) * dt;
            if !laws.conserve_momentum && input.length_squared() == 0.0 {
                v *= (1.0 - 4.0 * dt).max(0.0);
            }
            v * (1.0 - laws.linear_drag * dt).max(0.0)
        }
        PhysicsModel::Arcade => {
            let v = before + (input + gravity) * dt;
            let damping = if input.length_squared() == 0.0 {
                laws.linear_drag * 2.0
            } else {
                laws.linear_drag
            };
            v * (1.0 - damping * dt).max(0.0)
        }
        PhysicsModel::None => input.normalize_or_zero() * laws.speed_limit * 0.5,
    };
    let mut violations = enforce_velocity(laws, limits, before, &mut vel);
    let wanted = vel * dt + body.carry;
    let moved = (wanted / UNIT).round() * UNIT;
    if body
        .pos
        .translate_metres([moved.x, moved.y, moved.z])
        .is_ok()
    {
        body.carry = wanted - moved;
    } else {
        vel = DVec3::ZERO;
        body.carry = DVec3::ZERO;
        violations.push(Violation::OutOfRange);
    }
    body.vel = vel;
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    #[test]
    fn space_keeps_momentum() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        b.vel = DVec3::new(3.0, 0.0, 0.0);
        for _ in 0..600 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert!((b.vel.x - 3.0).abs() < 1e-9);
        let x = b.pos.offset_from(&WorldPos::ORIGIN)[0];
        assert!((x - 30.0).abs() < 0.01, "{x}");
    }

    #[test]
    fn huge_thrust_never_breaks_the_speed_limit() {
        let laws = Laws::arcade_2d();
        let mut b = Body::at(WorldPos::ORIGIN);
        for _ in 0..1000 {
            step(
                &mut b,
                &laws,
                &HardLimits::default(),
                DVec3::new(1e12, 0.0, 0.0),
                DT,
            );
            assert!(b.vel.length() <= laws.speed_limit + 1e-9);
        }
    }

    #[test]
    fn nan_input_is_contained() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        let v = step(
            &mut b,
            &laws,
            &HardLimits::default(),
            DVec3::splat(f64::NAN),
            DT,
        );
        assert!(v.contains(&Violation::NonFinite));
        assert!(b.vel.is_finite());
        assert_eq!(b.pos, WorldPos::ORIGIN);
    }

    #[test]
    fn platformer_gravity_pulls_down() {
        let laws = Laws::platformer();
        let mut b = Body::at(WorldPos::ORIGIN);
        for _ in 0..30 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert!(b.vel.y < 0.0);
    }
}
