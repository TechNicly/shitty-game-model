//! Streaming: show something right away, then keep refining while you play.
//!
//! Chunks around the player are built on background threads, nearest first. A missing chunk
//! is built coarse first, then upgraded to full detail if it's close enough. When nothing is
//! left to do, the view distance and the full-detail radius grow, up to the ceiling set by the
//! chosen [`Quality`] and a face budget that keeps the renderer smooth. Everything is computed
//! locally from the recipe; nothing is downloaded.

use crate::{Content, Face, Recipe, CHUNK};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// A quality ceiling: how far, how detailed, and how much to draw at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    /// Highest level of detail (0 coarse, 1 full).
    pub max_lod: u8,
    /// Most chunks of view distance in each direction.
    pub far: i32,
    /// Most chunks of full detail in each direction.
    pub near: i32,
    /// Stop growing once this many faces are loaded.
    pub face_budget: usize,
}

/// Tier names, lowest first.
pub const TIERS: [&str; 4] = ["shitty", "low", "good", "best"];

impl Quality {
    /// The ceiling for tier 0 (shitty) to 3 (best).
    pub fn tier(t: u8) -> Self {
        match t {
            0 => Self {
                max_lod: 0,
                far: 3,
                near: 0,
                face_budget: 2_000,
            },
            1 => Self {
                max_lod: 0,
                far: 6,
                near: 0,
                face_budget: 5_000,
            },
            2 => Self {
                max_lod: 1,
                far: 9,
                near: 1,
                face_budget: 10_000,
            },
            _ => Self {
                max_lod: 1,
                far: 12,
                near: 2,
                face_budget: 16_000,
            },
        }
    }
}

type Key = (i32, i32);
type Job = (Key, u8);

struct Loaded {
    lod: u8,
    faces: Arc<Vec<Face>>,
}

/// Builds and keeps the chunks around the player.
pub struct Streamer {
    recipe: Recipe,
    quality: Quality,
    chunks: HashMap<Key, Loaded>,
    pending: HashSet<Job>,
    jobs: Option<Sender<Job>>,
    results: Receiver<(Job, Vec<Face>)>,
    workers: usize,
    far: i32,
    near: i32,
    faces: usize,
}

fn ring_distance(a: Key, b: Key) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}

impl Streamer {
    /// Starts streaming `content` with `workers` background threads.
    pub fn new(content: Content, workers: usize, quality: Quality) -> Self {
        let workers = workers.max(1);
        let content = Arc::new(content);
        let (job_tx, job_rx) = channel::<Job>();
        let (res_tx, res_rx) = channel::<(Job, Vec<Face>)>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        for n in 0..workers {
            let (c, rx, tx) = (content.clone(), job_rx.clone(), res_tx.clone());
            let _ = std::thread::Builder::new()
                .name(format!("gm-stream-{n}"))
                .spawn(move || loop {
                    let job = match rx.lock() {
                        Ok(guard) => guard.recv(),
                        Err(_) => return,
                    };
                    let Ok(((cx, cy), lod)) = job else {
                        return; // the streamer was dropped
                    };
                    if tx
                        .send((((cx, cy), lod), c.chunk_faces(cx, cy, lod)))
                        .is_err()
                    {
                        return;
                    }
                });
        }
        Self {
            recipe: content.recipe,
            quality,
            chunks: HashMap::new(),
            pending: HashSet::new(),
            jobs: Some(job_tx),
            results: res_rx,
            workers,
            far: 2.min(quality.far),
            near: 0,
            faces: 0,
        }
    }

    /// A sensible number of background threads for this machine.
    pub fn default_workers() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get().saturating_sub(2).clamp(1, 4))
            .unwrap_or(2)
    }

    /// The recipe being streamed.
    pub fn recipe(&self) -> Recipe {
        self.recipe
    }

    /// The current ceiling.
    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Changes the ceiling. Lowering it drops detail above the new cap straight away.
    pub fn set_quality(&mut self, q: Quality) {
        if q == self.quality {
            return;
        }
        self.quality = q;
        self.far = self.far.min(q.far);
        self.near = self.near.min(q.near);
        let max_lod = q.max_lod;
        let before = self.chunks.len();
        self.chunks.retain(|_, c| c.lod <= max_lod);
        if self.chunks.len() != before {
            self.recount();
        }
    }

    fn recount(&mut self) {
        self.faces = self.chunks.values().map(|c| c.faces.len()).sum();
    }

    fn desired(&self, d: i32) -> Option<u8> {
        if d <= self.near && self.quality.max_lod >= 1 {
            Some(1)
        } else if d <= self.far {
            Some(0)
        } else {
            None
        }
    }

    /// Call once per frame with the player's position (metres from the origin).
    pub fn update(&mut self, x: f64, y: f64) {
        // Collect finished chunks.
        while let Ok(((key, lod), faces)) = self.results.try_recv() {
            self.pending.remove(&(key, lod));
            if lod > self.quality.max_lod {
                continue;
            }
            let better = self.chunks.get(&key).is_none_or(|c| lod >= c.lod);
            if better {
                self.faces += faces.len();
                if let Some(old) = self.chunks.insert(
                    key,
                    Loaded {
                        lod,
                        faces: Arc::new(faces),
                    },
                ) {
                    self.faces -= old.faces.len();
                }
            }
        }

        let center = ((x / CHUNK).floor() as i32, (y / CHUNK).floor() as i32);

        // Forget chunks well outside the view.
        let keep = self.far + 2;
        let before = self.chunks.len();
        self.chunks.retain(|k, _| ring_distance(*k, center) <= keep);
        if self.chunks.len() != before {
            self.recount();
        }

        // Ask for work, nearest ring first: missing chunks coarse first, then upgrades.
        let limit = self.workers * 3;
        let mut satisfied = true;
        'rings: for d in 0..=self.far {
            for key in ring(center, d) {
                let Some(target) = self.desired(d) else {
                    continue;
                };
                let have = self.chunks.get(&key).map(|c| c.lod);
                let want = match have {
                    None => Some(0),
                    Some(l) if l < target => Some(l + 1),
                    _ => None,
                };
                let Some(want) = want else {
                    continue;
                };
                satisfied = false;
                if self.pending.contains(&(key, want)) {
                    continue;
                }
                if self.pending.len() >= limit {
                    break 'rings;
                }
                if let Some(tx) = &self.jobs {
                    if tx.send((key, want)).is_ok() {
                        self.pending.insert((key, want));
                    }
                }
            }
        }

        // Nothing left to do: reach a little further or sharper, up to the ceiling.
        if satisfied && self.pending.is_empty() && self.faces < self.quality.face_budget {
            if self.near < self.quality.near && self.far >= 4 + self.near * 2 {
                self.near += 1;
            } else if self.far < self.quality.far {
                self.far += 1;
            } else if self.near < self.quality.near {
                self.near += 1;
            }
        }
    }

    /// Loaded chunk meshes.
    pub fn chunks(&self) -> Vec<Arc<Vec<Face>>> {
        self.chunks.values().map(|c| c.faces.clone()).collect()
    }

    /// How far refinement has got towards the ceiling, from 0 to 1.
    pub fn progress(&self) -> f32 {
        let q = self.quality;
        let reach = self.far as f32 / q.far.max(1) as f32;
        let sharp = if q.near > 0 {
            self.near as f32 / q.near as f32
        } else {
            1.0
        };
        let budget_hit = self.faces >= q.face_budget;
        if budget_hit && self.pending.is_empty() {
            1.0
        } else {
            (reach * 0.7 + sharp * 0.3).min(if self.pending.is_empty() { 1.0 } else { 0.99 })
        }
    }

    /// True while chunks are being built.
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// One line for the HUD.
    pub fn status(&self) -> String {
        format!(
            "detail {:.0}% · view {} m · sharp within {} m · {} faces{}",
            self.progress() * 100.0,
            ((self.far as f64 + 0.5) * CHUNK) as i64,
            if self.quality.max_lod >= 1 {
                ((self.near as f64 + 0.5) * CHUNK) as i64
            } else {
                0
            },
            self.faces,
            if self.busy() { " · refining" } else { "" }
        )
    }
}

/// The chunks exactly `d` rings away from `c`.
fn ring(c: Key, d: i32) -> Vec<Key> {
    if d == 0 {
        return vec![c];
    }
    let mut out = Vec::with_capacity((8 * d) as usize);
    for i in -d..=d {
        out.push((c.0 + i, c.1 - d));
        out.push((c.0 + i, c.1 + d));
    }
    for j in -d + 1..d {
        out.push((c.0 - d, c.1 + j));
        out.push((c.0 + d, c.1 + j));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{generate, Kind};
    use std::time::{Duration, Instant};

    fn run_until_settled(s: &mut Streamer, x: f64, y: f64) {
        let end = Instant::now() + Duration::from_secs(20);
        let mut stable = 0;
        while Instant::now() < end {
            let before = (s.far, s.near, s.chunks.len(), s.pending.len());
            s.update(x, y);
            std::thread::sleep(Duration::from_millis(2));
            if before == (s.far, s.near, s.chunks.len(), s.pending.len()) && !s.busy() {
                stable += 1;
                if stable > 50 {
                    return;
                }
            } else {
                stable = 0;
            }
        }
        panic!("streamer never settled");
    }

    #[test]
    fn rings_cover_each_square_once() {
        let mut all = HashSet::new();
        for d in 0..5 {
            let r = ring((3, -2), d);
            assert_eq!(r.len(), if d == 0 { 1 } else { 8 * d as usize });
            for k in r {
                assert!(all.insert(k));
            }
        }
        assert_eq!(all.len(), 81);
    }

    #[test]
    fn it_refines_up_to_the_ceiling_and_stops() {
        let content = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let q = Quality::tier(2);
        let mut s = Streamer::new(content, 2, q);
        run_until_settled(&mut s, 10.0, 10.0);
        assert_eq!(s.far, q.far, "view distance should grow to the cap");
        assert_eq!(s.near, q.near);
        assert_eq!(
            s.chunks[&(0, 0)].lod,
            1,
            "the chunk you're in is full detail"
        );
        assert_eq!(s.chunks[&(5, 5)].lod, 0, "far chunks stay coarse");
        assert!((s.progress() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_face_budget_caps_dense_worlds() {
        let content = generate(Recipe {
            kind: Kind::Blocks,
            seed: 7,
        });
        let q = Quality::tier(3);
        let mut s = Streamer::new(content, 2, q);
        run_until_settled(&mut s, 0.0, 0.0);
        assert!(
            s.far < q.far,
            "dense block worlds stop growing at the face budget"
        );
        assert!(s.faces < q.face_budget * 2);
    }

    #[test]
    fn lowering_quality_drops_detail() {
        let content = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let mut s = Streamer::new(content, 2, Quality::tier(3));
        run_until_settled(&mut s, 0.0, 0.0);
        s.set_quality(Quality::tier(0));
        run_until_settled(&mut s, 0.0, 0.0);
        assert!(s.chunks.values().all(|c| c.lod == 0));
        assert!(s.far <= Quality::tier(0).far);
    }

    #[test]
    fn moving_far_away_forgets_old_chunks() {
        let content = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let mut s = Streamer::new(content, 2, Quality::tier(1));
        run_until_settled(&mut s, 0.0, 0.0);
        run_until_settled(&mut s, 50_000.0, 0.0);
        assert!(s
            .chunks
            .keys()
            .all(|k| ring_distance(*k, (781, 0)) <= s.far + 2));
    }
}
