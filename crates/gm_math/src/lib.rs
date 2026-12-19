//! World positions that stay precise across huge distances.
//!
//! A position is a 32-bit cell per axis plus a 64-bit fixed-point offset inside that cell.
//! Local units are 1/1024 m (about 1 mm) and one cell spans 2^52 units, so the full range is
//! roughly a million light years at millimetre precision. Floats only appear when converting
//! a nearby offset for physics or rendering.

/// Local units per metre (1/1024 m, about 1 mm).
pub const UNITS_PER_METRE: i64 = 1024;
/// Local units spanned by one cell (2^52).
pub const CELL_UNITS: i64 = 1 << 52;
const HALF_CELL: i64 = CELL_UNITS / 2;

/// A precise position anywhere in a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct WorldPos {
    /// Cell index per axis.
    pub cell: [i32; 3],
    /// Offset inside the cell per axis, kept in `[-2^51, 2^51)` units.
    pub local: [i64; 3],
}

/// Errors from world-space arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathError {
    /// The result would leave the representable world, or the input was not finite.
    OutOfRange,
}

impl std::fmt::Display for MathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MathError::OutOfRange => write!(f, "position would leave the world range"),
        }
    }
}

impl std::error::Error for MathError {}

impl WorldPos {
    /// The world origin.
    pub const ORIGIN: WorldPos = WorldPos {
        cell: [0; 3],
        local: [0; 3],
    };

    /// Builds a position from metres measured from the origin.
    pub fn from_metres(m: [f64; 3]) -> Result<Self, MathError> {
        let mut p = Self::ORIGIN;
        p.translate_metres(m)?;
        Ok(p)
    }

    /// Moves the position by a distance in metres. Leaves `self` unchanged on error.
    pub fn translate_metres(&mut self, d: [f64; 3]) -> Result<(), MathError> {
        let mut out = *self;
        for (axis, &metres) in d.iter().enumerate() {
            let units = (metres * UNITS_PER_METRE as f64).round();
            if !units.is_finite() || units.abs() > 9.0e18 {
                return Err(MathError::OutOfRange);
            }
            let total = out.local[axis] as i128 + units as i128;
            let (cell, local) = normalize_axis(out.cell[axis] as i128, total)?;
            out.cell[axis] = cell;
            out.local[axis] = local;
        }
        *self = out;
        Ok(())
    }

    /// Offset from `other` to `self` in metres. Exact in integers, then converted to f64,
    /// so it is precise whenever the two points are reasonably close.
    pub fn offset_from(&self, other: &WorldPos) -> [f64; 3] {
        let mut r = [0.0; 3];
        for (axis, out) in r.iter_mut().enumerate() {
            let cells = self.cell[axis] as i128 - other.cell[axis] as i128;
            let units =
                cells * CELL_UNITS as i128 + (self.local[axis] as i128 - other.local[axis] as i128);
            *out = units as f64 / UNITS_PER_METRE as f64;
        }
        r
    }

    /// Position relative to a camera as f32, for rendering. Precise near the camera.
    pub fn camera_relative_f32(&self, camera: &WorldPos) -> [f32; 3] {
        let o = self.offset_from(camera);
        [o[0] as f32, o[1] as f32, o[2] as f32]
    }

    /// Offset inside the current cell in metres, useful for repeating patterns such as grids.
    pub fn local_metres(&self) -> [f64; 3] {
        [
            self.local[0] as f64 / UNITS_PER_METRE as f64,
            self.local[1] as f64 / UNITS_PER_METRE as f64,
            self.local[2] as f64 / UNITS_PER_METRE as f64,
        ]
    }
}

fn normalize_axis(cell: i128, local: i128) -> Result<(i32, i64), MathError> {
    let shifted = local + HALF_CELL as i128;
    let carry = shifted.div_euclid(CELL_UNITS as i128);
    let rem = shifted.rem_euclid(CELL_UNITS as i128) - HALF_CELL as i128;
    let cell = i32::try_from(cell + carry).map_err(|_| MathError::OutOfRange)?;
    Ok((cell, rem as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT_YEAR: f64 = 9.4607e15;

    #[test]
    fn round_trip_near_origin() {
        let p = WorldPos::from_metres([12.5, -3.25, 1000.0]).unwrap();
        let o = p.offset_from(&WorldPos::ORIGIN);
        assert!((o[0] - 12.5).abs() < 1e-3);
        assert!((o[1] + 3.25).abs() < 1e-3);
        assert!((o[2] - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn millimetre_precision_a_hundred_thousand_light_years_out() {
        let mut far = WorldPos::ORIGIN;
        // Travel in half-light-year steps; a single step is limited to about 0.9 light years.
        for _ in 0..200_000 {
            far.translate_metres([0.5 * LIGHT_YEAR, 0.0, 0.0]).unwrap();
        }
        assert!(far.cell[0] > 10_000);
        assert!(far.translate_metres([10.0 * LIGHT_YEAR, 0.0, 0.0]).is_err());
        let mut nudged = far;
        nudged.translate_metres([0.004, -0.002, 0.0]).unwrap();
        let o = nudged.offset_from(&far);
        assert!((o[0] - 0.004).abs() <= 0.001, "{o:?}");
        assert!((o[1] + 0.002).abs() <= 0.001, "{o:?}");
    }

    #[test]
    fn crossing_cell_boundaries_is_seamless() {
        let edge = (HALF_CELL as f64 - 10.0) / UNITS_PER_METRE as f64;
        let mut p = WorldPos::from_metres([edge, 0.0, 0.0]).unwrap();
        let start = p;
        p.translate_metres([1.0, 0.0, 0.0]).unwrap();
        assert_eq!(p.cell[0], 1);
        let o = p.offset_from(&start);
        assert!((o[0] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn leaving_the_world_is_an_error_and_changes_nothing() {
        let mut p = WorldPos {
            cell: [i32::MAX, 0, 0],
            local: [HALF_CELL - 1, 0, 0],
        };
        let before = p;
        assert_eq!(
            p.translate_metres([1.0, 0.0, 0.0]),
            Err(MathError::OutOfRange)
        );
        assert_eq!(p, before);
    }

    #[test]
    fn non_finite_input_is_rejected() {
        let mut p = WorldPos::ORIGIN;
        assert!(p.translate_metres([f64::NAN, 0.0, 0.0]).is_err());
        assert!(p.translate_metres([f64::INFINITY, 0.0, 0.0]).is_err());
        assert_eq!(p, WorldPos::ORIGIN);
    }
}
