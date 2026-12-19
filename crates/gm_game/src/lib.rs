//! Games as small programs.
//!
//! - [`lang`]: the game language: words, the program a game is, its grammar and text form.
//! - [`play`]: the engine that runs a program: movement, touches, rules, quests, dialogue.
//! - [`bot`]: a bot that plays any program headless, for the benchmark.
//! - [`maze`]: text maps for walled arenas and side-view levels.
//! - [`library`]: reading games and maps from `library/`.

pub mod bot;
pub mod check;
pub mod lang;
pub mod library;
pub mod maze;
pub mod phrases;
pub mod play;

pub use lang::{parse_text, parse_tokens, Game};
pub use play::{Input, Outcome, Play, PlayerView};
