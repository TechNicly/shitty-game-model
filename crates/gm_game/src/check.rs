//! The story checker: reads a game's quests, talk rules and dialogue as a graph and proves,
//! without playing, that every quest can start and finish, every npc can be talked to and
//! answers, and that some chain of events ends in a win.
//!
//! This is the "god" view: it doesn't walk anywhere. The bot (`bot.rs`) is the walker that
//! then confirms the player can physically get to everything. Generated games are checked
//! here first because it's instant, and only games that pass get played.

use crate::lang::{Actor, Effect, Event, Game, Goal, LineType, Role};

/// What the checker found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Story {
    /// Things that make a quest or the win impossible.
    pub broken: Vec<String>,
    /// Things that work but read badly (an npc with nothing to say).
    pub rough: Vec<String>,
    pub quests: usize,
    /// Quests that can both start and finish.
    pub quests_ok: usize,
    pub npcs: usize,
    /// Npcs the player can talk to and that answer with words.
    pub npcs_talk: usize,
    /// Whether some chain of events can end in a win.
    pub winnable: bool,
}

impl Story {
    pub fn ok(&self) -> bool {
        self.broken.is_empty() && self.winnable
    }
}

/// Can things of kind `k` exist during play (placed at the start or spawned by a rule)?
fn exists(g: &Game, k: usize) -> bool {
    g.kinds.get(k).is_some_and(|x| x.count > 0)
        || g.rules.iter().any(|r| {
            r.effects.iter().any(|e| {
                matches!(e, Effect::Spawn(x, n, _) if *x == k && *n > 0)
                    || matches!(e, Effect::Shoot(x) if *x == k)
            })
        })
}

/// Can things of kind `k` be removed by something the player does or causes?
fn removable(g: &Game, k: usize) -> bool {
    g.rules.iter().any(|r| match r.event {
        Event::Touch(a, b) => {
            let first = a == Actor::Kind(k) && r.effects.contains(&Effect::Remove(false));
            let second = b == Actor::Kind(k) && r.effects.contains(&Effect::Remove(true));
            first || second
        }
        _ => false,
    })
}

/// Can the player ever get `n` points? Points from a removable or respawning source repeat;
/// one-off rules add up once.
fn score_reachable(g: &Game, need: u32, fires: &[bool]) -> bool {
    let mut total: u64 = 0;
    for (i, r) in g.rules.iter().enumerate() {
        if !fires[i] {
            continue;
        }
        let pts: u64 = r
            .effects
            .iter()
            .map(|e| match e {
                Effect::Add(crate::lang::Stat::Score, n) => *n as u64,
                _ => 0,
            })
            .sum();
        if pts == 0 {
            continue;
        }
        let repeats = match r.event {
            Event::Every(_) | Event::Fire => true,
            Event::Touch(a, b) => {
                // A side that isn't removed can be touched again for more points.
                let mut side = |x: Actor, removed: bool| -> Option<bool> {
                    let Actor::Kind(k) = x else { return None };
                    let spawned = g.rules.iter().any(|x| {
                        x.effects
                            .iter()
                            .any(|e| matches!(e, Effect::Spawn(s, _, _) if *s == k))
                    });
                    total += pts * g.kinds[k].count as u64;
                    Some(spawned || !r.effects.contains(&Effect::Remove(removed)))
                };
                let first = side(a, false);
                let second = side(b, true);
                match (first, second) {
                    (Some(x), Some(y)) => x || y,
                    (Some(x), None) | (None, Some(x)) => x,
                    (None, None) => true,
                }
            }
            _ => false,
        };
        if repeats {
            return true;
        }
        if !matches!(r.event, Event::Touch(..)) {
            total += pts;
        }
    }
    total >= need as u64
}

/// Checks a game's story without playing it.
pub fn story(g: &Game) -> Story {
    let mut s = Story {
        quests: g.quests.len(),
        npcs: g.kinds.iter().filter(|k| k.role == Role::Npc).count(),
        ..Default::default()
    };
    let name = |k: usize| g.name_of(k);
    // Which rules can fire at all, found by spreading from what happens on its own.
    let n = g.rules.len();
    let mut fires = vec![false; n];
    let mut begun = vec![false; g.quests.len()];
    let mut done = vec![false; g.quests.len()];
    loop {
        let mut changed = false;
        for (i, r) in g.rules.iter().enumerate() {
            if fires[i] {
                continue;
            }
            let can = match r.event {
                Event::Start | Event::Every(_) | Event::Time(_) | Event::Fire | Event::Dead => true,
                Event::Talk(k) => exists(g, k) && g.kinds[k].role == Role::Npc,
                Event::Touch(a, b) => {
                    let ok = |x: Actor| match x {
                        Actor::Player => true,
                        Actor::Trail => g.trail.is_some(),
                        Actor::Kind(k) => exists(g, k),
                    };
                    ok(a) && ok(b)
                }
                Event::Cleared(k) => exists(g, k) && removable(g, k),
                Event::Score(need) => score_reachable(g, need, &fires),
                Event::Done(q) => done.get(q).copied().unwrap_or(false),
            };
            if can {
                fires[i] = true;
                changed = true;
                for e in &r.effects {
                    if let Effect::Begin(q) = e {
                        if let Some(b) = begun.get_mut(*q) {
                            *b = true;
                        }
                    }
                }
            }
        }
        // A begun quest finishes if its target can be met.
        for (q, quest) in g.quests.iter().enumerate() {
            if begun[q] && !done[q] {
                let t = quest.target;
                let finishable = match quest.goal {
                    // The engine tops targets up when a quest starts, so existing isn't needed;
                    // being able to remove them is.
                    Goal::Collect | Goal::Defeat => removable(g, t),
                    Goal::Reach => g.kinds.get(t).is_some(),
                    Goal::Talk => {
                        g.kinds.get(t).is_some_and(|k| k.role == Role::Npc) && exists(g, t)
                    }
                };
                if finishable {
                    done[q] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (q, quest) in g.quests.iter().enumerate() {
        let title = g.quest_name(q);
        if !begun[q] {
            s.broken.push(format!(
                "quest \"{title}\" never starts: nothing that can happen begins it (giver {})",
                name(quest.giver)
            ));
        } else if !done[q] {
            s.broken.push(format!(
                "quest \"{title}\" can't be finished: {} can't be {}",
                name(quest.target),
                match quest.goal {
                    Goal::Collect => "collected",
                    Goal::Defeat => "defeated",
                    Goal::Reach => "reached",
                    Goal::Talk => "talked to",
                }
            ));
        } else {
            s.quests_ok += 1;
        }
    }
    // Npcs: can you talk to them, and do they answer with words?
    for (k, kind) in g.kinds.iter().enumerate() {
        if kind.role != Role::Npc {
            continue;
        }
        if !exists(g, k) {
            s.rough.push(format!("{} never appears", name(k)));
            continue;
        }
        let says: Vec<LineType> = g
            .rules
            .iter()
            .filter(|r| r.event == Event::Talk(k))
            .flat_map(|r| r.effects.iter())
            .filter_map(|e| match e {
                Effect::Say(t) => Some(*t),
                _ => None,
            })
            .chain(std::iter::once(LineType::Greet))
            .collect();
        let has_words = says
            .iter()
            .any(|t| g.lines.iter().any(|(who, lt, _)| *who == k && lt == t));
        if has_words || g.lines.is_empty() {
            // No lines at all means text comes later (phrases or the language model).
            s.npcs_talk += 1;
        } else {
            s.rough
                .push(format!("{} has nothing to say when talked to", name(k)));
        }
    }
    s.winnable = g
        .rules
        .iter()
        .enumerate()
        .any(|(i, r)| fires[i] && r.effects.contains(&Effect::Win));
    if !s.winnable {
        s.broken.push("no chain of events reaches a win".into());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::parse_text;

    #[test]
    fn the_wasteland_story_holds_together() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../library/games/wasteland.game"
        ))
        .unwrap();
        let g = parse_text(&text).unwrap();
        let s = story(&g);
        assert!(s.ok(), "{s:#?}");
        assert_eq!(s.quests_ok, 3);
        assert_eq!(s.npcs_talk, 3);
    }

    #[test]
    fn a_quest_nobody_gives_is_caught() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../library/games/wasteland.game"
        ))
        .unwrap();
        // Drop the hermit's talk rule: the vault quest can't start, and its win goes with it.
        let text = text.replace("on talk k2 do say rumor begin q2 ;\n", "");
        let g = parse_text(&text).unwrap();
        let s = story(&g);
        assert!(!s.ok());
        assert!(
            s.broken.iter().any(|b| b.contains("never starts")),
            "{s:#?}"
        );
        assert!(!s.winnable);
    }

    #[test]
    fn every_library_game_has_a_story_that_holds() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library");
        let lib = crate::library::Library::load(std::path::Path::new(dir));
        let bad: Vec<String> = lib
            .games
            .iter()
            .filter_map(|(n, g)| {
                let s = story(g);
                (!s.ok()).then(|| format!("{n}: {:?}", s.broken))
            })
            .collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
