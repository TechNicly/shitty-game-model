//! Fixed-timestep clock with exact integer accounting.

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// A simulation tick number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tick(pub u64);

/// Turns real elapsed time into a whole number of fixed simulation ticks.
///
/// Elapsed nanoseconds are multiplied by the tick rate before dividing, so rates such as
/// 60 Hz (which is not a whole number of nanoseconds) never drift.
#[derive(Clone, Debug)]
pub struct TickClock {
    hz: u32,
    /// Elapsed nanoseconds times `hz` that have not yet become ticks.
    scaled_accumulator: u128,
    tick: u64,
    max_steps_per_advance: u32,
}

impl TickClock {
    /// A clock at `hz` ticks per second that runs at most 5 catch-up ticks per frame.
    pub fn new(hz: u32) -> Self {
        Self::with_max_steps(hz, 5)
    }

    /// A clock with a custom limit on catch-up ticks per call to [`TickClock::advance`].
    pub fn with_max_steps(hz: u32, max_steps_per_advance: u32) -> Self {
        Self {
            hz: hz.max(1),
            scaled_accumulator: 0,
            tick: 0,
            max_steps_per_advance: max_steps_per_advance.max(1),
        }
    }

    /// Feeds real elapsed time and returns how many ticks to simulate now.
    /// If the game fell far behind, the excess time is dropped instead of spiralling.
    pub fn advance(&mut self, elapsed_nanos: u64) -> u32 {
        self.scaled_accumulator += elapsed_nanos as u128 * self.hz as u128;
        let due = self.scaled_accumulator / NANOS_PER_SECOND;
        let steps = due.min(self.max_steps_per_advance as u128);
        self.scaled_accumulator -= steps * NANOS_PER_SECOND;
        if due > steps {
            // Too far behind: drop the backlog instead of trying to catch up forever.
            self.scaled_accumulator = 0;
        }
        self.tick += steps as u64;
        steps as u32
    }

    /// How far between the last tick and the next one, from 0 to 1, for smooth rendering.
    pub fn alpha(&self) -> f32 {
        (self.scaled_accumulator as f64 / NANOS_PER_SECOND as f64) as f32
    }

    /// Length of one tick in seconds.
    pub fn dt_seconds(&self) -> f64 {
        1.0 / self.hz as f64
    }

    /// The current tick.
    pub fn tick(&self) -> Tick {
        Tick(self.tick)
    }

    /// Ticks per second.
    pub fn hz(&self) -> u32 {
        self.hz
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixty_ticks_per_second_exactly() {
        let mut c = TickClock::with_max_steps(60, 1000);
        let mut ticks = 0;
        for _ in 0..1000 {
            ticks += c.advance(1_000_000); // 1 ms frames
        }
        assert_eq!(ticks, 60);
        assert_eq!(c.tick(), Tick(60));
    }

    #[test]
    fn ten_years_without_drift() {
        let mut c = TickClock::with_max_steps(60, u32::MAX);
        let day_nanos = 86_400u64 * 1_000_000_000;
        for _ in 0..3650 {
            c.advance(day_nanos);
        }
        assert_eq!(c.tick(), Tick(60 * 86_400 * 3650));
        assert_eq!(c.alpha(), 0.0);
    }

    #[test]
    fn falling_behind_does_not_spiral() {
        let mut c = TickClock::new(60);
        let steps = c.advance(10_000_000_000); // a 10 second hitch
        assert_eq!(steps, 5);
        assert_eq!(c.alpha(), 0.0);
        assert_eq!(c.advance(0), 0);
    }
}
