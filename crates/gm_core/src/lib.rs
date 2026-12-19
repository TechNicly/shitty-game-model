//! Core runtime pieces. For now: the fixed-timestep tick clock.
//!
//! Simulation always advances in whole ticks at a fixed rate, whatever the frame rate.
//! Time is counted in integers, so there is no float drift however long a session runs.

pub mod time;

pub use time::{Tick, TickClock};
