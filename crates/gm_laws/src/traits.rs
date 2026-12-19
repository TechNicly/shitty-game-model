//! Traits: stackable, readable building blocks for a world's laws.
//!
//! Instead of picking one preset, a world is described by a short list of traits such as
//! `3d`, `zero-g`, `drifty`. Each trait belongs to a group, and a group holds at most one
//! trait, so adding `2d` replaces `3d`. The laws are always rebuilt from the list, which makes
//! the list itself a readable description of the world (and a pseudo-prompt: typed words map
//! to traits, and the local game model will take over that box later).

use crate::{Dimensions, GravityMode, Laws, PhysicsModel};

/// What part of the laws a trait controls. One trait per group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// 2D or 3D.
    Dimensions,
    /// Gravity and ground.
    Gravity,
    /// How ships respond to controls.
    Handling,
    /// Top speed.
    Speed,
    /// Simulation speed.
    Time,
    /// Drag.
    Medium,
    /// Bounciness.
    Bounce,
}

impl Group {
    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Group::Dimensions => "dimensions",
            Group::Gravity => "gravity",
            Group::Handling => "handling",
            Group::Speed => "speed",
            Group::Time => "time",
            Group::Medium => "medium",
            Group::Bounce => "bounce",
        }
    }

    /// Every group, in display order.
    pub const ALL: [Group; 7] = [
        Group::Dimensions,
        Group::Gravity,
        Group::Handling,
        Group::Speed,
        Group::Time,
        Group::Medium,
        Group::Bounce,
    ];
}

/// One trait.
pub struct Trait {
    /// Stable key, also what's shown on the chip.
    pub key: &'static str,
    /// Which group it belongs to.
    pub group: Group,
    /// One plain sentence: what you'll notice.
    pub hint: &'static str,
    /// Words that pick this trait when typed.
    pub words: &'static [&'static str],
    apply: fn(&mut Laws),
}

impl Trait {
    /// Applies this trait to `laws`.
    pub fn apply(&self, laws: &mut Laws) {
        (self.apply)(laws)
    }
}

fn gravity(l: &mut Laws, g: f64) {
    l.gravity_mode = GravityMode::Uniform;
    l.gravity = g;
    l.ground = true;
}

/// Every trait.
pub static TRAITS: &[Trait] = &[
    Trait {
        key: "3d",
        group: Group::Dimensions,
        hint: "full 3D flight with a chase camera",
        words: &["3d", "3-d", "fly", "flight", "sky"],
        apply: |l| l.dimensions = Dimensions::Three,
    },
    Trait {
        key: "2d",
        group: Group::Dimensions,
        hint: "everything lives on a flat plane, seen from above or the side",
        words: &[
            "2d",
            "2-d",
            "flat",
            "topdown",
            "top-down",
            "sidescroller",
            "retro",
        ],
        apply: |l| l.dimensions = Dimensions::Two,
    },
    Trait {
        key: "zero-g",
        group: Group::Gravity,
        hint: "nothing pulls anything down: things drift forever",
        words: &[
            "zero-g",
            "zerog",
            "weightless",
            "float",
            "floating",
            "orbit",
        ],
        apply: |l| {
            l.gravity_mode = GravityMode::Off;
            l.gravity = 0.0;
            l.ground = false;
        },
    },
    Trait {
        key: "low-g",
        group: Group::Gravity,
        hint: "moon gravity: things fall slowly onto the ground",
        words: &["low-g", "lowg", "moon", "lunar", "floaty", "mars"],
        apply: |l| gravity(l, 1.6),
    },
    Trait {
        key: "gravity",
        group: Group::Gravity,
        hint: "earth gravity: everything falls and lands on the ground",
        words: &["gravity", "earth", "ground", "fall", "falling", "planet"],
        apply: |l| gravity(l, 9.8),
    },
    Trait {
        key: "heavy",
        group: Group::Gravity,
        hint: "crushing gravity: things slam into the ground",
        words: &["heavy", "crushing", "jupiter", "dense"],
        apply: |l| gravity(l, 30.0),
    },
    Trait {
        key: "drifty",
        group: Group::Handling,
        hint: "real momentum: you keep moving until you thrust the other way",
        words: &[
            "drifty",
            "drift",
            "realistic",
            "newtonian",
            "momentum",
            "inertia",
        ],
        apply: |l| {
            l.model = PhysicsModel::Realistic;
            l.conserve_momentum = true;
        },
    },
    Trait {
        key: "arcade",
        group: Group::Handling,
        hint: "snappy: you stop when you let go",
        words: &["arcade", "snappy", "tight", "responsive"],
        apply: |l| {
            l.model = PhysicsModel::Arcade;
            l.conserve_momentum = false;
            l.linear_drag = l.linear_drag.max(3.0);
        },
    },
    Trait {
        key: "direct",
        group: Group::Handling,
        hint: "no physics on ships: they go exactly where you point",
        words: &["direct", "rails", "simple", "kinematic"],
        apply: |l| l.model = PhysicsModel::None,
    },
    Trait {
        key: "slow",
        group: Group::Speed,
        hint: "low top speed: easy to control",
        words: &["slow", "gentle", "calm", "easy"],
        apply: |l| l.speed_limit = 25.0,
    },
    Trait {
        key: "fast",
        group: Group::Speed,
        hint: "high top speed",
        words: &["fast", "quick", "speedy", "racing", "race"],
        apply: |l| l.speed_limit = 400.0,
    },
    Trait {
        key: "insane",
        group: Group::Speed,
        hint: "almost no speed limit: cross the world in seconds",
        words: &[
            "insane",
            "lightspeed",
            "warp",
            "hyperspace",
            "ludicrous",
            "crazy",
            "chaotic",
            "chaos",
        ],
        apply: |l| l.speed_limit = 50_000.0,
    },
    Trait {
        key: "slow-mo",
        group: Group::Time,
        hint: "time runs at a third of normal speed",
        words: &["slow-mo", "slowmo", "slowmotion", "bullet-time", "matrix"],
        apply: |l| l.time_scale = 0.33,
    },
    Trait {
        key: "fast-forward",
        group: Group::Time,
        hint: "time runs three times faster",
        words: &["fast-forward", "fastforward", "timelapse", "hyper"],
        apply: |l| l.time_scale = 3.0,
    },
    Trait {
        key: "thick",
        group: Group::Medium,
        hint: "thick air or water: everything slows down on its own",
        words: &[
            "thick",
            "water",
            "underwater",
            "swim",
            "swimming",
            "air",
            "fog",
            "mud",
        ],
        apply: |l| l.linear_drag = 1.5,
    },
    Trait {
        key: "vacuum",
        group: Group::Medium,
        hint: "no drag at all",
        words: &["vacuum", "void", "airless"],
        apply: |l| l.linear_drag = 0.0,
    },
    Trait {
        key: "bouncy",
        group: Group::Bounce,
        hint: "things bounce off the ground almost forever",
        words: &["bouncy", "bounce", "rubber", "pinball", "trampoline"],
        apply: |l| l.restitution = 0.92,
    },
    Trait {
        key: "sticky",
        group: Group::Bounce,
        hint: "no bounce: things land and stay",
        words: &["sticky", "dead", "thud"],
        apply: |l| l.restitution = 0.0,
    },
];

/// Example starting points, shown as one-click suggestions and understood as words.
pub static RECIPES: &[(&str, &[&str])] = &[
    ("deep space", &["3d", "zero-g", "drifty", "fast"]),
    ("arcade shooter", &["2d", "zero-g", "arcade", "slow"]),
    ("platformer", &["2d", "gravity", "arcade", "sticky"]),
    ("moon base", &["3d", "low-g", "drifty", "slow"]),
    ("pinball", &["2d", "heavy", "drifty", "bouncy"]),
    ("underwater", &["3d", "low-g", "thick", "slow"]),
    ("racing", &["3d", "gravity", "arcade", "insane"]),
];

/// Looks up a trait by key.
pub fn find(key: &str) -> Option<&'static Trait> {
    TRAITS.iter().find(|t| t.key == key)
}

/// The laws a world has with no traits at all.
pub fn base() -> Laws {
    Laws {
        model: PhysicsModel::Realistic,
        dimensions: Dimensions::Three,
        gravity_mode: GravityMode::Off,
        gravity: 0.0,
        time_scale: 1.0,
        speed_limit: 1_000.0,
        linear_drag: 0.0,
        restitution: 0.5,
        collisions: true,
        conserve_momentum: true,
        ground: false,
    }
}

/// Adds a trait to a list, replacing any other trait from the same group. Returns the key it
/// replaced, if any.
pub fn add(list: &mut Vec<&'static str>, key: &str) -> Option<&'static str> {
    let t = find(key)?;
    let replaced = list
        .iter()
        .position(|k| find(k).is_some_and(|o| o.group == t.group))
        .map(|i| list.remove(i));
    list.push(t.key);
    list.sort_by_key(|k| find(k).map(|t| t.group));
    replaced.filter(|r| *r != t.key)
}

/// Builds laws from a list of traits, in group order so the result never depends on the order
/// they were added.
pub fn compose(list: &[&str]) -> Laws {
    let mut laws = base();
    let mut traits: Vec<&Trait> = list.iter().filter_map(|k| find(k)).collect();
    traits.sort_by_key(|t| t.group);
    for t in traits {
        t.apply(&mut laws);
    }
    laws
}

/// What came out of reading a typed description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Traits found, one per group (later words win).
    pub traits: Vec<&'static str>,
    /// Words that weren't understood (short filler words are skipped).
    pub unknown: Vec<String>,
}

const FILLER: &[&str] = &[
    "a", "an", "the", "with", "and", "in", "of", "on", "very", "really", "world", "game", "mode",
    "style", "like", "some", "lots", "lot", "make", "me", "i", "want", "where", "is", "it",
];

/// Reads a typed description such as "bouncy 2d pinball with heavy gravity" into traits.
/// Recipe names expand into their traits; words name traits directly.
pub fn read(text: &str) -> Reading {
    let mut out = Reading::default();
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == ',' || c == '.' || c == ';')
        .filter(|w| !w.is_empty())
        .collect();
    let mut i = 0;
    while i < words.len() {
        // Two-word recipes first ("deep space", "moon base").
        if i + 1 < words.len() {
            let pair = format!("{} {}", words[i], words[i + 1]);
            if let Some((_, keys)) = RECIPES.iter().find(|(name, _)| *name == pair) {
                for k in *keys {
                    add(&mut out.traits, k);
                }
                i += 2;
                continue;
            }
        }
        let w = words[i];
        if let Some((_, keys)) = RECIPES.iter().find(|(name, _)| *name == w) {
            for k in *keys {
                add(&mut out.traits, k);
            }
        } else if let Some(t) = TRAITS.iter().find(|t| t.key == w || t.words.contains(&w)) {
            add(&mut out.traits, t.key);
        } else if w == "space" {
            add(&mut out.traits, "zero-g");
        } else if !FILLER.contains(&w) && w.chars().any(|c| c.is_alphanumeric()) {
            out.unknown.push(w.to_string());
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trait_has_a_unique_key_and_a_hint() {
        for (i, a) in TRAITS.iter().enumerate() {
            assert!(!a.hint.is_empty());
            for b in &TRAITS[i + 1..] {
                assert_ne!(a.key, b.key);
            }
        }
        for (_, keys) in RECIPES {
            for k in *keys {
                assert!(find(k).is_some(), "recipe uses unknown trait {k}");
            }
        }
    }

    #[test]
    fn one_trait_per_group() {
        let mut list = vec![];
        add(&mut list, "3d");
        add(&mut list, "zero-g");
        assert_eq!(add(&mut list, "2d"), Some("3d"));
        assert_eq!(add(&mut list, "heavy"), Some("zero-g"));
        assert_eq!(list, vec!["2d", "heavy"]);
    }

    #[test]
    fn order_of_adding_does_not_matter() {
        assert_eq!(
            compose(&["arcade", "thick", "2d"]),
            compose(&["2d", "thick", "arcade"])
        );
    }

    #[test]
    fn traits_change_the_laws_they_say_they_change() {
        let l = compose(&["2d", "heavy", "bouncy"]);
        assert_eq!(l.dimensions, Dimensions::Two);
        assert_eq!(l.gravity_mode, GravityMode::Uniform);
        assert!(l.ground);
        assert!(l.restitution > 0.9);
        assert_eq!(compose(&[]), base());
    }

    #[test]
    fn reading_a_description() {
        let r = read("A bouncy 2D pinball with heavy gravity, please");
        assert!(r.traits.contains(&"2d"));
        assert!(r.traits.contains(&"heavy") || r.traits.contains(&"gravity"));
        assert!(r.traits.contains(&"bouncy"));
        assert_eq!(r.unknown, vec!["please".to_string()]);

        let r = read("deep space");
        assert_eq!(compose(&r.traits).dimensions, Dimensions::Three);
        assert_eq!(compose(&r.traits).gravity_mode, GravityMode::Off);

        let r = read("fast underwater racing");
        // "racing" comes last, so its speed wins over "underwater"'s slow.
        assert!(r.traits.contains(&"insane"));
        assert!(r.traits.contains(&"thick") || r.traits.contains(&"gravity"));
    }

    #[test]
    fn nonsense_reads_as_nothing() {
        let r = read("purple elephant");
        assert!(r.traits.is_empty());
        assert_eq!(r.unknown.len(), 2);
        assert_eq!(read("").traits.len(), 0);
    }
}
