//! Jumping, the same law everywhere: the app's physics, the game engine's headless physics,
//! the bot, the map model's reach check and multiplayer hosts all read it from here.
//!
//! Legs push the same in every world, so the take-off speed is fixed and the height follows
//! gravity: `h = v^2 / (2g)`, air time `2v / g`. A jump that clears 10 m on Earth clears about
//! 61 m on the moon and about 3 m under crushing gravity. Nothing rescales it per world.

use crate::{GravityMode, Laws};

/// Earth gravity in m/s^2, the reference the take-off speed is set against.
pub const EARTH_G: f64 = 9.8;
/// How high a jump goes under Earth gravity, in metres. Cartoon legs: a map cell is 8 m.
pub const HEIGHT_AT_EARTH: f64 = 10.0;

/// Take-off speed in m/s, the same in every world.
pub fn takeoff_speed() -> f64 {
    (2.0 * EARTH_G * HEIGHT_AT_EARTH).sqrt()
}

/// Gravity in m/s^2 that pulls a jumper back down under these laws (0 for none).
pub fn gravity_of(laws: &Laws) -> f64 {
    if laws.gravity_mode == GravityMode::Uniform {
        laws.gravity.max(0.0)
    } else {
        0.0
    }
}

/// Peak height of a jump under gravity `g`, in metres. Infinite with no gravity.
pub fn height(g: f64) -> f64 {
    if g <= 0.0 {
        f64::INFINITY
    } else {
        takeoff_speed().powi(2) / (2.0 * g)
    }
}

/// Time from take-off to landing back at the same height, in seconds.
pub fn air_time(g: f64) -> f64 {
    if g <= 0.0 {
        f64::INFINITY
    } else {
        2.0 * takeoff_speed() / g
    }
}

/// How far a jump reaches on a grid of `cell`-metre cells, running at `speed` m/s:
/// whole cells up, and cells across at the peak's height.
pub fn reach_cells(g: f64, speed: f64, cell: f64) -> (usize, usize) {
    let up = (height(g) / cell).floor().clamp(0.0, 12.0) as usize;
    let across = (speed.max(0.0) * air_time(g).min(30.0) / cell)
        .floor()
        .clamp(1.0, 12.0) as usize;
    (up, across)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_follows_gravity() {
        assert!((height(EARTH_G) - HEIGHT_AT_EARTH).abs() < 1e-9);
        // Moon jumps are about six times higher, heavy ones about a third.
        assert!((height(1.6) / height(9.8) - 9.8 / 1.6).abs() < 1e-9);
        assert!(height(30.0) < 4.0);
        assert!(height(0.0).is_infinite());
    }

    #[test]
    fn energy_is_conserved_through_the_arc() {
        // Kinetic energy at take-off equals potential energy at the peak, per unit mass.
        for g in [1.6, 9.8, 25.0, 100.0] {
            let ke = 0.5 * takeoff_speed().powi(2);
            let pe = g * height(g);
            assert!((ke - pe).abs() < 1e-9, "g = {g}");
        }
    }

    #[test]
    fn take_off_fits_under_the_energy_cap() {
        assert!(takeoff_speed() < crate::HardLimits::default().max_delta_v_per_tick);
    }

    #[test]
    fn reach_on_a_map() {
        // Earth: one 8 m cell up; heavy: none; moon: lots.
        assert_eq!(reach_cells(9.8, 8.0, 8.0).0, 1);
        assert_eq!(reach_cells(30.0, 8.0, 8.0).0, 0);
        assert!(reach_cells(1.6, 8.0, 8.0).0 >= 6);
    }
}
