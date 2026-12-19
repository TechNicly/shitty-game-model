//! Laws of physics for each world.
//!
//! Soft laws are the dials an editor exposes (gravity, speed limit, drag and so on). A child
//! world can only set them inside the ranges its parent allows. Hard laws are checked by the
//! host on every tick in every world, whatever the dials say; a violation is corrected and
//! reported, never a crash.

use glam::DVec3;

pub mod jump;
pub mod traits;

/// How a world moves things.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsModel {
    /// Forces, momentum and drag.
    Realistic,
    /// Snappy game movement: strong damping, no drifting.
    Arcade,
    /// No physics: things move exactly where input says.
    None,
}

/// 2D worlds lock the third axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimensions {
    /// Movement on the x/y plane only.
    Two,
    /// Full 3D movement.
    Three,
}

/// How gravity works in a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GravityMode {
    /// No gravity.
    Off,
    /// Constant pull downward (-z in 3D worlds, -y in 2D worlds), like standing on a planet.
    Uniform,
    /// Bodies attract each other. Not simulated in the starter yet.
    NBody,
}

/// The soft laws of one world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laws {
    /// Physics model.
    pub model: PhysicsModel,
    /// 2D or 3D.
    pub dimensions: Dimensions,
    /// Gravity mode.
    pub gravity_mode: GravityMode,
    /// Gravity strength in m/s^2 for uniform gravity.
    pub gravity: f64,
    /// Simulation speed multiplier.
    pub time_scale: f64,
    /// Nothing may move faster than this, in m/s.
    pub speed_limit: f64,
    /// Fraction of velocity lost per second.
    pub linear_drag: f64,
    /// Bounciness from 0 (none) to 1 (perfect).
    pub restitution: f64,
    /// Whether things collide.
    pub collisions: bool,
    /// Whether momentum is kept when no force acts.
    pub conserve_momentum: bool,
    /// Whether there's solid ground at height 0 that things land and bounce on.
    pub ground: bool,
}

impl Laws {
    /// Newtonian space: no gravity well, no drag, momentum kept.
    pub fn realistic_space() -> Self {
        Self {
            model: PhysicsModel::Realistic,
            dimensions: Dimensions::Three,
            gravity_mode: GravityMode::Off,
            gravity: 0.0,
            time_scale: 1.0,
            speed_limit: 10_000.0,
            linear_drag: 0.0,
            restitution: 0.5,
            collisions: true,
            conserve_momentum: true,
            ground: false,
        }
    }

    /// A classic arcade feel: 2D, no gravity, fixed top speed, stops when you let go.
    pub fn arcade_2d() -> Self {
        Self {
            model: PhysicsModel::Arcade,
            dimensions: Dimensions::Two,
            gravity_mode: GravityMode::Off,
            gravity: 0.0,
            time_scale: 1.0,
            speed_limit: 40.0,
            linear_drag: 6.0,
            restitution: 0.0,
            collisions: true,
            conserve_momentum: false,
            ground: false,
        }
    }

    /// Side-on platformer: arcade movement with strong gravity.
    pub fn platformer() -> Self {
        Self {
            model: PhysicsModel::Arcade,
            dimensions: Dimensions::Two,
            gravity_mode: GravityMode::Uniform,
            gravity: 25.0,
            time_scale: 1.0,
            speed_limit: 60.0,
            linear_drag: 2.0,
            restitution: 0.0,
            collisions: true,
            conserve_momentum: false,
            ground: true,
        }
    }

    /// Floating: no gravity, a little drag, low speed limit.
    pub fn zero_gravity() -> Self {
        Self {
            model: PhysicsModel::Realistic,
            dimensions: Dimensions::Three,
            gravity_mode: GravityMode::Off,
            gravity: 0.0,
            time_scale: 1.0,
            speed_limit: 30.0,
            linear_drag: 0.2,
            restitution: 0.8,
            collisions: true,
            conserve_momentum: true,
            ground: false,
        }
    }

    /// The named presets, for editor buttons.
    pub fn presets() -> [(&'static str, Laws); 4] {
        [
            ("realistic space", Self::realistic_space()),
            ("arcade 2d", Self::arcade_2d()),
            ("platformer", Self::platformer()),
            ("zero gravity", Self::zero_gravity()),
        ]
    }

    /// Clamps every dial into `ranges`. Returns true if anything changed.
    pub fn clamp_to(&mut self, ranges: &LawRanges) -> bool {
        let before = *self;
        self.gravity = ranges.gravity.clamp(self.gravity);
        self.time_scale = ranges.time_scale.clamp(self.time_scale);
        self.speed_limit = ranges.speed_limit.clamp(self.speed_limit);
        self.linear_drag = ranges.linear_drag.clamp(self.linear_drag);
        self.restitution = ranges.restitution.clamp(self.restitution);
        *self != before
    }

    /// Whether every dial is inside `ranges`.
    pub fn is_within(&self, ranges: &LawRanges) -> bool {
        let mut copy = *self;
        !copy.clamp_to(ranges)
    }
}

impl Default for Laws {
    fn default() -> Self {
        Self::realistic_space()
    }
}

/// An inclusive range for one dial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    /// Smallest allowed value.
    pub min: f64,
    /// Largest allowed value.
    pub max: f64,
}

impl Range {
    /// Builds a range, swapping the ends if needed.
    pub fn new(a: f64, b: f64) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Clamps a value into the range. Non-finite values become `min`.
    pub fn clamp(&self, v: f64) -> f64 {
        if v.is_finite() {
            v.clamp(self.min, self.max)
        } else {
            self.min
        }
    }

    fn narrow(&self, other: &Range) -> Range {
        let min = self.min.max(other.min);
        let max = self.max.min(other.max).max(min);
        Range { min, max }
    }
}

/// The ranges a world's dials must stay inside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LawRanges {
    /// Gravity strength in m/s^2.
    pub gravity: Range,
    /// Time scale.
    pub time_scale: Range,
    /// Speed limit in m/s.
    pub speed_limit: Range,
    /// Linear drag per second.
    pub linear_drag: Range,
    /// Restitution.
    pub restitution: Range,
}

impl LawRanges {
    /// The widest ranges, used for the root world.
    pub fn everything() -> Self {
        Self {
            gravity: Range::new(0.0, 100.0),
            time_scale: Range::new(0.05, 10.0),
            speed_limit: Range::new(1.0, 299_792_458.0),
            linear_drag: Range::new(0.0, 20.0),
            restitution: Range::new(0.0, 1.0),
        }
    }

    /// Ranges for a child of a world with these ranges and these laws. A child can never be
    /// faster than its parent's speed limit or run its clock faster than its parent's.
    pub fn for_child(&self, parent_laws: &Laws) -> Self {
        Self {
            speed_limit: self
                .speed_limit
                .narrow(&Range::new(self.speed_limit.min, parent_laws.speed_limit)),
            time_scale: self.time_scale.narrow(&Range::new(
                self.time_scale.min,
                parent_laws.time_scale.max(1.0),
            )),
            ..*self
        }
    }
}

/// Hard limits that come from the host and the budget, not from dials.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardLimits {
    /// Largest change in velocity allowed in one tick, in m/s. Caps the energy any script can
    /// add per tick.
    pub max_delta_v_per_tick: f64,
}

impl Default for HardLimits {
    fn default() -> Self {
        Self {
            max_delta_v_per_tick: 500.0,
        }
    }
}

/// A hard law that had to be enforced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Violation {
    /// A velocity or force was NaN or infinite.
    NonFinite,
    /// Something tried to go faster than the speed limit.
    SpeedLimit,
    /// Something tried to change speed too fast in one tick.
    EnergyCap,
    /// Something tried to leave the world's coordinate range.
    OutOfRange,
}

/// Enforces the hard laws on one velocity update. `before` is the last good velocity and
/// `after` the proposed one, which is corrected in place. Returns what had to be enforced.
pub fn enforce_velocity(
    laws: &Laws,
    limits: &HardLimits,
    before: DVec3,
    after: &mut DVec3,
) -> Vec<Violation> {
    let mut v = Vec::new();
    let before = if before.is_finite() {
        before
    } else {
        DVec3::ZERO
    };
    if !after.is_finite() {
        *after = before;
        v.push(Violation::NonFinite);
    }
    if laws.dimensions == Dimensions::Two {
        after.z = 0.0;
    }
    let dv = *after - before;
    let max_dv = limits.max_delta_v_per_tick.max(0.0);
    if dv.length() > max_dv {
        *after = before + dv.normalize_or_zero() * max_dv;
        v.push(Violation::EnergyCap);
    }
    let limit = if laws.speed_limit.is_finite() {
        laws.speed_limit.max(0.0)
    } else {
        0.0
    };
    if after.length() > limit {
        *after = after.normalize_or_zero() * limit;
        v.push(Violation::SpeedLimit);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_is_replaced_by_the_last_good_velocity() {
        let laws = Laws::realistic_space();
        let mut after = DVec3::new(f64::NAN, 1.0, 0.0);
        let v = enforce_velocity(&laws, &HardLimits::default(), DVec3::X, &mut after);
        assert_eq!(after, DVec3::X);
        assert!(v.contains(&Violation::NonFinite));
    }

    #[test]
    fn speed_never_exceeds_the_limit() {
        let laws = Laws::arcade_2d();
        let limits = HardLimits {
            max_delta_v_per_tick: 1e9,
        };
        let mut after = DVec3::new(1e6, 1e6, 0.0);
        let v = enforce_velocity(&laws, &limits, DVec3::ZERO, &mut after);
        assert!(after.length() <= laws.speed_limit + 1e-9);
        assert!(v.contains(&Violation::SpeedLimit));
    }

    #[test]
    fn energy_per_tick_is_capped() {
        let laws = Laws::realistic_space();
        let limits = HardLimits {
            max_delta_v_per_tick: 10.0,
        };
        let mut after = DVec3::new(5_000.0, 0.0, 0.0);
        let v = enforce_velocity(&laws, &limits, DVec3::ZERO, &mut after);
        assert!((after.length() - 10.0).abs() < 1e-9);
        assert!(v.contains(&Violation::EnergyCap));
    }

    #[test]
    fn two_d_worlds_lock_the_z_axis() {
        let laws = Laws::arcade_2d();
        let mut after = DVec3::new(1.0, 1.0, 5.0);
        enforce_velocity(&laws, &HardLimits::default(), DVec3::ZERO, &mut after);
        assert_eq!(after.z, 0.0);
    }

    #[test]
    fn a_child_cannot_be_faster_than_its_parent() {
        let parent = Laws::arcade_2d();
        let ranges = LawRanges::everything().for_child(&parent);
        let mut child = Laws::realistic_space();
        assert!(!child.is_within(&ranges));
        child.clamp_to(&ranges);
        assert!(child.speed_limit <= parent.speed_limit);
        assert!(child.is_within(&ranges));
    }

    #[test]
    fn non_finite_dials_are_clamped() {
        let mut laws = Laws::realistic_space();
        laws.gravity = f64::NAN;
        laws.clamp_to(&LawRanges::everything());
        assert!(laws.gravity.is_finite());
    }
}
