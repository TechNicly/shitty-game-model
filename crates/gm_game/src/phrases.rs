//! Fallback dialogue for when a game has no line of the right kind. Shitty on purpose.
//! `{name}` is the speaker, `{quest}` the quest they're on about.

use crate::lang::LineType;

const GREET: &[&str] = &[
    "oh. it's you. hi i guess",
    "welcome to the worst place you've ever been",
    "hey. don't touch anything",
    "i'm {name}. i've been standing here for a while",
    "finally, someone with legs",
];
const HINT: &[&str] = &[
    "the trick is to not die",
    "go where the things aren't. or are. one of those",
    "i heard if you keep moving nothing can catch you. i heard wrong once",
    "pick stuff up. it helps. probably",
];
const OFFER: &[&str] = &[
    "do me a favour: {quest}. i'd do it myself but i'm busy standing here",
    "you look bored. {quest}, then come back",
    "i'll make it worth your while. {quest}",
    "there's a job going: {quest}. pay is bad",
];
const THANKS: &[&str] = &[
    "you actually did it. huh",
    "nice. i owe you nothing, but nice",
    "thanks. i'll tell everyone it was me",
];
const TAUNT: &[&str] = &[
    "you can't catch me",
    "is that all you've got",
    "slow. so slow",
    "i'm going to get you. eventually",
];
const JOKE: &[&str] = &[
    "why did the cube cross the map? the game told it to",
    "i used to be a box. still am",
    "this whole world was made in like a second. you can tell",
];
const RUMOR: &[&str] = &[
    "they say there's something out past the edge. i've never looked",
    "i heard the last one who came through here won. or lost. it was one of those",
    "word is the boss is just a big box",
];
const WARN: &[&str] = &[
    "careful. they bite",
    "don't go that way. or do, i'm not your mum",
    "it's dangerous out there. take nothing, it doesn't help",
];
const CHEER: &[&str] = &["nice one!", "yes! keep going!", "look at you go"];

/// A fallback line, picked by `n` so it varies.
pub fn line(ty: LineType, name: &str, quest: &str, n: usize) -> String {
    let set = match ty {
        LineType::Greet => GREET,
        LineType::Hint => HINT,
        LineType::Offer => OFFER,
        LineType::Thanks => THANKS,
        LineType::Taunt => TAUNT,
        LineType::Joke => JOKE,
        LineType::Rumor => RUMOR,
        LineType::Warn => WARN,
        LineType::Cheer => CHEER,
    };
    fill(set[n % set.len()], name, quest)
}

/// Puts the speaker and quest into a line.
pub fn fill(text: &str, name: &str, quest: &str) -> String {
    text.replace("{name}", name).replace("{quest}", quest)
}
