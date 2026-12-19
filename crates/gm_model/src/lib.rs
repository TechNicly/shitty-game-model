//! The game model seam.
//!
//! Anything that turns a player's description into a world design implements
//! [`WorldModel`]. Today that's [`KeywordModel`]: fast, offline, forgiving of typos and
//! negations, and honest about what it didn't understand. The plan's local LLM plugs in behind
//! the same trait later, constrained to produce the same [`Design`], so nothing else in the
//! engine changes.

pub mod intent;

use gm_laws::traits::{self, Group, RECIPES, TRAITS};
use gm_worldgen::{Kind, Recipe};

/// What a description asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Design {
    /// Traits to set, at most one per group.
    pub traits: Vec<&'static str>,
    /// Generator to switch to, if one was named.
    pub generator: Option<Kind>,
    /// An explicit seed ("seed 42").
    pub seed: Option<u32>,
    /// "another one", "new", "reroll": pick a new seed.
    pub reroll: bool,
    /// How words were read, for showing the player ("no gravity = zero-g").
    pub notes: Vec<String>,
    /// Words that weren't understood.
    pub unknown: Vec<String>,
}

impl Design {
    /// True if the description asked for nothing.
    pub fn is_empty(&self) -> bool {
        self.traits.is_empty() && self.generator.is_none() && self.seed.is_none() && !self.reroll
    }
}

/// A world's full description: traits plus content recipe.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldSpec {
    /// Traits the laws are built from.
    pub traits: Vec<&'static str>,
    /// What content to generate.
    pub recipe: Recipe,
}

impl WorldSpec {
    /// One readable line, like "block world · seed 7 · 3d, gravity, arcade".
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.recipe.kind != Kind::Empty {
            parts.push(format!(
                "{} · seed {}",
                self.recipe.kind.label(),
                self.recipe.seed
            ));
        }
        if !self.traits.is_empty() {
            parts.push(self.traits.join(", "));
        }
        if parts.is_empty() {
            "an empty world with default laws".into()
        } else {
            parts.join(" · ")
        }
    }
}

/// Anything that can read a description into a design.
pub trait WorldModel {
    /// Display name, shown in the UI.
    fn name(&self) -> &'static str;
    /// Reads a description.
    fn interpret(&self, text: &str) -> Design;
}

/// A repeatable example: a name, the prompt that builds it, and a seed.
pub struct Example {
    /// Button label.
    pub name: &'static str,
    /// The description it types for you.
    pub prompt: &'static str,
    /// Seed, so it's the same world every time.
    pub seed: u32,
}

/// One-click examples. Each is just a prompt plus a seed.
pub static EXAMPLES: &[Example] = &[
    Example {
        name: "block world",
        prompt: "block world with gravity",
        seed: 7,
    },
    Example {
        name: "rolling hills",
        prompt: "rolling hills on the moon, drifty",
        seed: 3,
    },
    Example {
        name: "asteroid field",
        prompt: "asteroid field in deep space",
        seed: 11,
    },
    Example {
        name: "city",
        prompt: "city with earth gravity, arcade, fast",
        seed: 5,
    },
    Example {
        name: "pinball",
        prompt: "bouncy 2d blocks with heavy gravity",
        seed: 2,
    },
    Example {
        name: "platformer",
        prompt: "2d platformer on blocks",
        seed: 4,
    },
    Example {
        name: "underwater",
        prompt: "underwater hills",
        seed: 9,
    },
    Example {
        name: "deep space",
        prompt: "empty deep space",
        seed: 1,
    },
];

/// Applies a design to a world spec. A newly named generator brings its suggested traits
/// for any group the description didn't mention.
pub fn apply(current: &WorldSpec, d: &Design) -> WorldSpec {
    let mut out = current.clone();
    if let Some(kind) = d.generator {
        if kind != out.recipe.kind {
            out.recipe.kind = kind;
            let mentioned: Vec<Group> = d
                .traits
                .iter()
                .filter_map(|k| traits::find(k).map(|t| t.group))
                .collect();
            for s in kind.suggested_traits() {
                if let Some(t) = traits::find(s) {
                    if !mentioned.contains(&t.group) {
                        traits::add(&mut out.traits, s);
                    }
                }
            }
        }
    }
    for t in &d.traits {
        traits::add(&mut out.traits, t);
    }
    if let Some(s) = d.seed {
        out.recipe.seed = s;
    } else if d.reroll {
        out.recipe.seed = next_seed(out.recipe.seed);
    }
    out
}

/// A new, readable seed (under 1000) different from `s`.
pub fn next_seed(s: u32) -> u32 {
    let n = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223) % 1000;
    if n == s {
        (n + 1) % 1000
    } else {
        n
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Meaning {
    Trait(&'static str),
    Generator(Kind),
    TraitRecipe(usize),
    Reroll,
    Space,
}

const GENERATOR_WORDS: &[(&str, Kind)] = &[
    ("block", Kind::Blocks),
    ("blocks", Kind::Blocks),
    ("blocky", Kind::Blocks),
    ("voxel", Kind::Blocks),
    ("voxels", Kind::Blocks),
    ("cube", Kind::Blocks),
    ("cubes", Kind::Blocks),
    ("bricks", Kind::Blocks),
    ("hills", Kind::Hills),
    ("hilly", Kind::Hills),
    ("terrain", Kind::Hills),
    ("mountain", Kind::Hills),
    ("mountains", Kind::Hills),
    ("valley", Kind::Hills),
    ("valleys", Kind::Hills),
    ("landscape", Kind::Hills),
    ("procedural", Kind::Hills),
    ("asteroid", Kind::Asteroids),
    ("asteroids", Kind::Asteroids),
    ("rocks", Kind::Asteroids),
    ("debris", Kind::Asteroids),
    ("belt", Kind::Asteroids),
    ("city", Kind::City),
    ("town", Kind::City),
    ("buildings", Kind::City),
    ("towers", Kind::City),
    ("skyscrapers", Kind::City),
    ("urban", Kind::City),
    ("empty", Kind::Empty),
    ("blank", Kind::Empty),
    ("nothing", Kind::Empty),
];

const GENERATOR_PHRASES: &[(&str, Kind)] = &[
    ("block world", Kind::Blocks),
    ("rolling hills", Kind::Hills),
    ("asteroid field", Kind::Asteroids),
];

/// Two-word phrases that mean one trait.
const TRAIT_PHRASES: &[(&str, &str)] = &[
    ("low gravity", "low-g"),
    ("light gravity", "low-g"),
    ("weak gravity", "low-g"),
    ("moon gravity", "low-g"),
    ("high gravity", "heavy"),
    ("strong gravity", "heavy"),
    ("heavy gravity", "heavy"),
    ("earth gravity", "gravity"),
    ("normal gravity", "gravity"),
    ("slow motion", "slow-mo"),
    ("fast forward", "fast-forward"),
    ("top down", "2d"),
    ("side scroller", "2d"),
    ("thick air", "thick"),
];

const REROLL_WORDS: &[&str] = &[
    "another",
    "new",
    "different",
    "reroll",
    "again",
    "random",
    "shuffle",
];

const NEGATIONS: &[&str] = &["no", "without", "not", "non", "zero", "less"];

/// What "no <word>" means.
const NEGATED: &[(&str, &str)] = &[
    ("gravity", "zero-g"),
    ("ground", "zero-g"),
    ("weight", "zero-g"),
    ("falling", "zero-g"),
    ("g", "zero-g"),
    ("drag", "vacuum"),
    ("air", "vacuum"),
    ("friction", "vacuum"),
    ("bounce", "sticky"),
    ("bouncy", "sticky"),
    ("bouncing", "sticky"),
    ("momentum", "arcade"),
    ("inertia", "arcade"),
    ("drift", "arcade"),
    ("drifting", "arcade"),
    ("physics", "direct"),
];

const FILLER: &[&str] = &[
    "a", "an", "the", "with", "and", "in", "of", "on", "at", "to", "very", "really", "world",
    "game", "mode", "style", "like", "some", "lots", "lot", "make", "me", "i", "want", "where",
    "is", "it", "please", "lets", "let", "us", "that", "this", "kind", "sort", "feel", "feels",
    "more", "much", "little", "bit", "full", "field", "one", "pls", "plz", "give", "build",
];

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Words that name a generator outright (not loose associations like "town" or "rocks").
const EXPLICIT_GENERATORS: &[(&str, Kind)] = &[
    ("blocks", Kind::Blocks),
    ("hills", Kind::Hills),
    ("asteroids", Kind::Asteroids),
    ("city", Kind::City),
    ("empty", Kind::Empty),
];

/// Reads only what a description states outright: exact engine words (`2d`, `low-g`,
/// `city`, `block world`), fixed phrases (`low gravity`), negations (`no gravity`), seeds and
/// rerolls. No loose associations and no typo guesses. When a language model reads the same
/// text, these explicit words are the ones allowed to override it.
pub fn read_explicit(text: &str) -> Design {
    let mut d = Design::default();
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut i = 0;
    while i < words.len() {
        let (w, next) = (words[i], words.get(i + 1).copied());
        if let Some(n) = next {
            let pair = format!("{w} {n}");
            if w == "seed" {
                if let Ok(s) = n.parse::<u32>() {
                    d.seed = Some(s);
                    i += 2;
                    continue;
                }
            }
            if let Some(k) = Kind::ALL.into_iter().find(|k| k.label() == pair) {
                d.generator = Some(k);
                i += 2;
                continue;
            }
            if let Some((_, k)) = TRAIT_PHRASES.iter().find(|(p, _)| *p == pair) {
                traits::add(&mut d.traits, k);
                i += 2;
                continue;
            }
            if NEGATIONS.contains(&w) {
                if let Some((_, k)) = NEGATED.iter().find(|(word, _)| *word == n) {
                    traits::add(&mut d.traits, k);
                    d.notes.push(format!("{w} {n} = {k}"));
                    i += 2;
                    continue;
                }
            }
        }
        if let Some(t) = TRAITS.iter().find(|t| t.key == w) {
            traits::add(&mut d.traits, t.key);
        } else if let Some((_, k)) = EXPLICIT_GENERATORS.iter().find(|(g, _)| *g == w) {
            d.generator = Some(*k);
        } else if REROLL_WORDS.contains(&w) {
            d.reroll = true;
        }
        i += 1;
    }
    d
}

/// The built-in model: keyword reading with typo tolerance and negation.
pub struct KeywordModel;

impl KeywordModel {
    /// True if `word` means something to the keyword reader on its own (exactly, not by typo).
    pub fn knows(word: &str) -> bool {
        Self::lookup(word).is_some()
    }

    fn lookup(word: &str) -> Option<Meaning> {
        if let Some(t) = TRAITS
            .iter()
            .find(|t| t.key == word || t.words.contains(&word))
        {
            return Some(Meaning::Trait(t.key));
        }
        if let Some((_, k)) = GENERATOR_WORDS.iter().find(|(w, _)| *w == word) {
            return Some(Meaning::Generator(*k));
        }
        if let Some(i) = RECIPES.iter().position(|(name, _)| *name == word) {
            return Some(Meaning::TraitRecipe(i));
        }
        if REROLL_WORDS.contains(&word) {
            return Some(Meaning::Reroll);
        }
        if word == "space" {
            return Some(Meaning::Space);
        }
        None
    }

    /// The closest known word within a small typo budget.
    fn closest(word: &str) -> Option<&'static str> {
        let len = word.chars().count();
        let budget = match len {
            0..=3 => return None,
            4..=6 => 1,
            _ => 2,
        };
        let vocab = TRAITS
            .iter()
            .flat_map(|t| std::iter::once(t.key).chain(t.words.iter().copied()))
            .chain(GENERATOR_WORDS.iter().map(|(w, _)| *w))
            .chain(REROLL_WORDS.iter().copied())
            .chain(std::iter::once("space"));
        let first = word.chars().next();
        vocab
            .map(|v| (edit_distance(word, v), v))
            // Real typos rarely hit the first letter; this stops "night" becoming "tight".
            .filter(|(d, v)| *d <= budget && v.chars().count() >= 3 && v.chars().next() == first)
            .min_by_key(|(d, _)| *d)
            .map(|(_, v)| v)
    }

    fn take(d: &mut Design, m: Meaning) {
        match m {
            Meaning::Trait(k) => {
                traits::add(&mut d.traits, k);
            }
            Meaning::Generator(k) => d.generator = Some(k),
            Meaning::TraitRecipe(i) => {
                for k in RECIPES[i].1 {
                    traits::add(&mut d.traits, k);
                }
            }
            Meaning::Reroll => d.reroll = true,
            Meaning::Space => {
                traits::add(&mut d.traits, "zero-g");
            }
        }
    }
}

impl WorldModel for KeywordModel {
    fn name(&self) -> &'static str {
        "keyword model (built in)"
    }

    fn interpret(&self, text: &str) -> Design {
        self.read(text, 0)
    }
}

impl KeywordModel {
    fn read(&self, text: &str, depth: u8) -> Design {
        let mut d = Design::default();
        let lower = text.to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !(c.is_alphanumeric() || c == '-'))
            .filter(|w| !w.is_empty())
            .collect();
        let mut i = 0;
        while i < words.len() {
            let w = words[i];
            let next = words.get(i + 1).copied();

            // "seed 42"
            if w == "seed" {
                if let Some(n) = next.and_then(|n| n.parse::<u32>().ok()) {
                    d.seed = Some(n);
                    i += 2;
                    continue;
                }
            }
            // Two-word phrases: generator phrases, trait recipes, then example names.
            if let Some(n) = next {
                let pair = format!("{w} {n}");
                if let Some((_, k)) = GENERATOR_PHRASES.iter().find(|(p, _)| *p == pair) {
                    d.generator = Some(*k);
                    i += 2;
                    continue;
                }
                if let Some((_, k)) = TRAIT_PHRASES.iter().find(|(p, _)| *p == pair) {
                    traits::add(&mut d.traits, k);
                    i += 2;
                    continue;
                }
                if let Some(r) = RECIPES.iter().position(|(name, _)| *name == pair) {
                    Self::take(&mut d, Meaning::TraitRecipe(r));
                    i += 2;
                    continue;
                }
                // Example names expand to their prompt, one level deep only.
                if depth == 0 {
                    if let Some(ex) = EXAMPLES.iter().find(|e| e.name == pair) {
                        let inner = self.read(ex.prompt, depth + 1);
                        for t in inner.traits {
                            traits::add(&mut d.traits, t);
                        }
                        d.generator = inner.generator.or(d.generator);
                        i += 2;
                        continue;
                    }
                }
                // Negation: "no gravity", "without drag", "zero gravity".
                if NEGATIONS.contains(&w) {
                    if let Some((_, k)) = NEGATED.iter().find(|(word, _)| *word == n) {
                        traits::add(&mut d.traits, k);
                        d.notes.push(format!("{w} {n} = {k}"));
                        i += 2;
                        continue;
                    }
                }
            }
            if let Some(m) = Self::lookup(w) {
                Self::take(&mut d, m);
            } else if w.parse::<u32>().is_ok() || FILLER.contains(&w) || NEGATIONS.contains(&w) {
                // Numbers on their own and filler words carry no meaning here.
            } else if let Some(fixed) = Self::closest(w) {
                if let Some(m) = Self::lookup(fixed) {
                    Self::take(&mut d, m);
                    d.notes.push(format!("{w} = {fixed}"));
                }
            } else {
                d.unknown.push(w.to_string());
            }
            i += 1;
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Design {
        KeywordModel.interpret(s)
    }

    #[test]
    fn generators_and_traits() {
        let d = read("blocky hills");
        assert_eq!(d.generator, Some(Kind::Hills), "last generator named wins");
        let d = read("a city with low gravity");
        assert_eq!(d.generator, Some(Kind::City));
        assert_eq!(d.traits, vec!["low-g"]);
        assert!(d.unknown.is_empty());
    }

    #[test]
    fn negation() {
        let d = read("no gravity, without drag, not bouncy");
        assert!(d.traits.contains(&"zero-g"));
        assert!(d.traits.contains(&"vacuum"));
        assert!(d.traits.contains(&"sticky"));
        assert_eq!(d.notes.len(), 3);
        assert_eq!(read("zero gravity").traits, vec!["zero-g"]);
    }

    #[test]
    fn typos_are_forgiven_and_reported() {
        let d = read("bouncey asteriods with gravty");
        assert!(d.traits.contains(&"bouncy"));
        assert!(d.traits.contains(&"gravity"));
        assert_eq!(d.generator, Some(Kind::Asteroids));
        assert_eq!(d.notes.len(), 3);
    }

    #[test]
    fn seeds_and_rerolls() {
        assert_eq!(read("hills seed 42").seed, Some(42));
        assert!(read("another one").reroll);
        let spec = WorldSpec {
            traits: vec![],
            recipe: Recipe {
                kind: Kind::Hills,
                seed: 5,
            },
        };
        let next = apply(&spec, &read("another"));
        assert_ne!(next.recipe.seed, 5);
        assert!(next.recipe.seed < 1000);
    }

    #[test]
    fn unknown_words_are_reported_not_dropped() {
        let d = read("purple elephant hills");
        assert_eq!(
            d.unknown,
            vec!["purple".to_string(), "elephant".to_string()]
        );
        assert_eq!(d.generator, Some(Kind::Hills));
    }

    #[test]
    fn a_new_generator_brings_suggested_traits_unless_told_otherwise() {
        let blank = WorldSpec::default();
        let spec = apply(&blank, &read("block world"));
        assert_eq!(spec.recipe.kind, Kind::Blocks);
        assert!(spec.traits.contains(&"gravity"));
        let spec = apply(&blank, &read("block world with no gravity"));
        assert!(spec.traits.contains(&"zero-g"));
        assert!(!spec.traits.contains(&"gravity"));
    }

    #[test]
    fn typed_words_adjust_the_current_world() {
        let start = apply(&WorldSpec::default(), &read("city"));
        let next = apply(&start, &read("slow-mo"));
        assert_eq!(next.recipe, start.recipe);
        assert!(next.traits.contains(&"slow-mo"));
        assert!(next.traits.contains(&"gravity"));
    }

    #[test]
    fn every_example_reads_cleanly_and_builds_a_world() {
        for ex in EXAMPLES {
            let d = read(ex.prompt);
            assert!(d.unknown.is_empty(), "{} left {:?}", ex.name, d.unknown);
            assert!(!d.is_empty(), "{}", ex.name);
            let spec = apply(&WorldSpec::default(), &d);
            assert!(
                !spec.traits.is_empty() || spec.recipe.kind != Kind::Empty,
                "{}",
                ex.name
            );
        }
        // Example names work as words too.
        assert_eq!(read("rolling hills").generator, Some(Kind::Hills));
    }

    #[test]
    fn summaries_round_trip_exactly() {
        // The text a world shows about itself reads back as that same world, so language and
        // engine can never drift apart.
        for ex in EXAMPLES {
            let mut spec = apply(&WorldSpec::default(), &read(ex.prompt));
            spec.recipe.seed = ex.seed;
            let back = apply(&WorldSpec::default(), &read(&spec.summary()));
            let mut expect = spec.clone();
            if expect.recipe.kind == Kind::Empty {
                expect.recipe.seed = back.recipe.seed; // empty worlds have nothing to seed
            }
            assert_eq!(back, expect, "{}: {}", ex.name, spec.summary());
        }
    }

    #[test]
    fn every_trait_word_reads_as_itself() {
        for t in TRAITS {
            assert_eq!(read(t.key).traits, vec![t.key], "{}", t.key);
        }
        for k in Kind::ALL {
            assert_eq!(read(k.label()).generator, Some(k), "{}", k.label());
        }
    }

    #[test]
    fn explicit_reading_only_takes_stated_words() {
        let d = read_explicit("a 2d city on a red planet, low gravity, no drag, seed 9, another");
        assert_eq!(d.generator, Some(Kind::City));
        assert!(d.traits.contains(&"2d"));
        assert!(d.traits.contains(&"low-g"));
        assert!(d.traits.contains(&"vacuum"));
        assert!(
            !d.traits.contains(&"gravity"),
            "\"planet\" is an association, not explicit"
        );
        assert_eq!(d.seed, Some(9));
        assert!(d.reroll);
        assert!(read_explicit("downtown at night").is_empty());
        assert!(read_explicit("floating rocks in a town").is_empty());
    }

    #[test]
    fn typo_fixes_keep_the_first_letter() {
        assert!(read("downtown at night").notes.is_empty());
        assert!(read("gravty").traits.contains(&"gravity"));
    }

    #[test]
    fn edit_distance_works() {
        assert_eq!(edit_distance("gravty", "gravity"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("same", "same"), 0);
    }
}
