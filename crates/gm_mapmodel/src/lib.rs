//! The map model: a small transformer trained on tens of thousands of real level layouts
//! (platformers, dungeons, shooters, puzzles) that writes new maps cell by cell.
//!
//! The layouts are training data only. They're all translated into one alphabet of what a
//! cell does (`#` solid, `.` open, `o` pickup, `e` enemy, `G` goal ...) and the network learns
//! how levels are built: floors under platforms, rooms joined by doors, corridors that go
//! somewhere. A new map is sampled under hard rules (walls round the edge, one start), then
//! checked: in top-down maps the start must reach the goal, in side views a jump-aware search
//! must. Maps that fail are repaired or re-drawn. Finally the map's cells are bound to the
//! game's own kinds by role: pickups where the map has pickups, enemies where it has enemies.

pub mod net;
pub mod tagspace;

use std::collections::{HashMap, VecDeque};
use std::path::Path;

use candle_core::{DType, Device, Tensor};
use candle_nn::{Optimizer, VarBuilder, VarMap};

use gm_game::lang::{Game, Role};
use gm_game::maze::Map;
use net::{Cache, Config, MapNet, PREFIX, SEQ};

/// Map height and width in cells.
pub const H: usize = 16;
pub const W: usize = 24;

/// Map styles in the corpus (`tools/mapcorpus/build_corpus.py`).
pub const STYLES: &[&str] = &[
    "arcade",
    "climber",
    "dungeon",
    "ladders",
    "library",
    "platformer",
    "puzzle",
    "shooter",
];

/// What a cell does.
pub const CELLS: [char; 11] = ['#', '.', '~', 'o', 'e', 'D', 'L', 'P', 'G', 'B', 'T'];

pub type Result<T> = std::result::Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Side view (gravity pulls down the screen) or top-down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Side,
    Top,
}

impl View {
    pub fn word(self) -> &'static str {
        match self {
            View::Side => "side",
            View::Top => "top",
        }
    }
}

/// Token list: `<bos>`, views, styles, then cells.
#[derive(Clone, Debug)]
pub struct Vocab {
    pub tokens: Vec<String>,
    index: HashMap<String, u32>,
}

impl Vocab {
    pub fn new(styles: &[String]) -> Self {
        let mut t = vec!["<bos>".to_string(), "v:side".into(), "v:top".into()];
        let mut s = styles.to_vec();
        s.sort();
        s.dedup();
        t.extend(s.into_iter().map(|s| format!("s:{s}")));
        t.extend(CELLS.iter().map(|c| format!("c:{c}")));
        Self::from_tokens(t)
    }

    pub fn from_tokens(tokens: Vec<String>) -> Self {
        let index = tokens
            .iter()
            .enumerate()
            .map(|(i, t)| (t.clone(), i as u32))
            .collect();
        Self { tokens, index }
    }

    pub fn id(&self, t: &str) -> Option<u32> {
        self.index.get(t).copied()
    }

    pub fn cell(&self, c: char) -> u32 {
        self.id(&format!("c:{c}"))
            .expect("every cell is in the vocabulary")
    }

    pub fn styles(&self) -> Vec<String> {
        self.tokens
            .iter()
            .filter_map(|t| t.strip_prefix("s:").map(String::from))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

/// One training map.
#[derive(Clone, Debug)]
pub struct Sample {
    pub view: View,
    pub style: String,
    pub cells: Vec<char>,
}

/// Reads `data/maps/corpus.txt` (written by `tools/mapcorpus/build_corpus.py`).
pub fn read_corpus(text: &str) -> Vec<Sample> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut lines = block.lines();
        let Some(head) = lines.next() else { continue };
        let mut h = head.split_whitespace();
        let view = match h.next() {
            Some("side") => View::Side,
            Some("top") => View::Top,
            _ => continue,
        };
        let Some(style) = h.next() else { continue };
        let cells: Vec<char> = lines.flat_map(|l| l.chars()).collect();
        if cells.len() == H * W && cells.iter().all(|c| CELLS.contains(c)) {
            out.push(Sample {
                view,
                style: style.to_string(),
                cells,
            });
        }
    }
    out
}

fn encode(v: &Vocab, s: &Sample) -> Vec<u32> {
    let mut ids = vec![0, v.id(&format!("v:{}", s.view.word())).unwrap_or(1)];
    ids.push(v.id(&format!("s:{}", s.style)).unwrap_or(0));
    ids.extend(s.cells.iter().map(|c| v.cell(*c)));
    ids
}

/// A trained map model.
pub struct MapModel {
    pub vocab: Vocab,
    pub net: MapNet,
    pub varmap: VarMap,
}

pub struct Progress {
    pub step: usize,
    pub steps: usize,
    pub loss: f32,
    pub held_out: Option<f32>,
}

/// Simple deterministic random numbers.
#[derive(Clone, Copy)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let mut x = self.0;
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^ (x >> 33)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl MapModel {
    /// Trains a fresh network for `steps` batches.
    /// Trains a fresh network for `steps` batches. Style tokens start at their directions in
    /// the shared tag space over `universe` (see [`tagspace`]).
    pub fn train(
        samples: &[Sample],
        steps: usize,
        seed: u64,
        universe: &[String],
        mut report: impl FnMut(&Progress),
    ) -> Result<Self> {
        let styles: Vec<String> = samples.iter().map(|s| s.style.clone()).collect();
        let vocab = Vocab::new(&styles);
        let cfg = Config::small(vocab.len());
        let (net, varmap) = net::fresh(cfg).map_err(err)?;
        tagspace::init_embedding(&varmap, "tok.weight", &vocab.tokens, "s:", universe)
            .map_err(err)?;
        let mut seqs: Vec<Vec<u32>> = samples.iter().map(|s| encode(&vocab, s)).collect();
        let mut rng = Rng(seed);
        for i in (1..seqs.len()).rev() {
            seqs.swap(i, rng.below(i + 1));
        }
        let held = (seqs.len() / 50).clamp(1, 256);
        let test: Vec<Vec<u32>> = seqs
            .drain(..held.min(seqs.len().saturating_sub(1)))
            .collect();
        let mut opt = candle_nn::AdamW::new(
            varmap.all_vars(),
            candle_nn::ParamsAdamW {
                lr: 1.5e-3,
                weight_decay: 0.01,
                ..Default::default()
            },
        )
        .map_err(err)?;
        let batch = 12;
        let device = Device::Cpu;
        let loss_of = |net: &MapNet, chunk: &[&Vec<u32>]| -> Result<Tensor> {
            let flat: Vec<u32> = chunk
                .iter()
                .flat_map(|s| s[..SEQ - 1].iter().copied())
                .collect();
            let ids = Tensor::from_vec(flat, (chunk.len(), SEQ - 1), &device).map_err(err)?;
            let logits = net.forward(&ids).map_err(err)?;
            // Learn the cells only: positions PREFIX-1.. predict cell 0..
            let logits = logits
                .narrow(1, PREFIX - 1, SEQ - PREFIX)
                .map_err(err)?
                .reshape((chunk.len() * (SEQ - PREFIX), net.cfg.vocab))
                .map_err(err)?;
            let target: Vec<u32> = chunk
                .iter()
                .flat_map(|s| s[PREFIX..].iter().copied())
                .collect();
            let target = Tensor::new(target.as_slice(), &device).map_err(err)?;
            candle_nn::loss::cross_entropy(&logits, &target).map_err(err)
        };
        let mut cursor = 0;
        for step in 0..steps {
            let frac = step as f64 / steps.max(1) as f64;
            let lr = if step < 100 {
                1.5e-3 * (step + 1) as f64 / 100.0
            } else {
                1.5e-3 * (0.05 + 0.95 * 0.5 * (1.0 + (std::f64::consts::PI * frac).cos()))
            };
            opt.set_learning_rate(lr);
            if cursor + batch > seqs.len() {
                cursor = 0;
                for i in (1..seqs.len()).rev() {
                    seqs.swap(i, rng.below(i + 1));
                }
            }
            let chunk: Vec<&Vec<u32>> = seqs[cursor..cursor + batch].iter().collect();
            cursor += batch;
            let loss = loss_of(&net, &chunk)?;
            opt.backward_step(&loss).map_err(err)?;
            if (step + 1) % 25 == 0 || step + 1 == steps {
                let held_out = if (step + 1) % 250 == 0 || step + 1 == steps {
                    let mut tot = 0.0;
                    let mut n = 0;
                    for c in test.chunks(batch) {
                        let refs: Vec<&Vec<u32>> = c.iter().collect();
                        tot += loss_of(&net, &refs)?.to_scalar::<f32>().map_err(err)?;
                        n += 1;
                    }
                    Some(tot / n.max(1) as f32)
                } else {
                    None
                };
                report(&Progress {
                    step: step + 1,
                    steps,
                    loss: loss.to_scalar::<f32>().map_err(err)?,
                    held_out,
                });
            }
        }
        Ok(Self { vocab, net, varmap })
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).map_err(err)?;
        self.varmap
            .save(dir.join("mapmodel.safetensors"))
            .map_err(err)?;
        std::fs::write(dir.join("vocab.txt"), self.vocab.tokens.join("\n")).map_err(err)?;
        std::fs::write(dir.join("config.txt"), self.net.cfg.to_text()).map_err(err)?;
        Ok(())
    }

    pub fn load(dir: &Path) -> Result<Self> {
        let tokens = std::fs::read_to_string(dir.join("vocab.txt"))
            .map_err(err)?
            .lines()
            .map(String::from)
            .collect();
        let vocab = Vocab::from_tokens(tokens);
        let cfg = Config::from_text(&std::fs::read_to_string(dir.join("config.txt")).map_err(err)?)
            .ok_or("bad config.txt")?;
        let mut varmap = VarMap::new();
        let vb = VarBuilder::from_varmap(&varmap, DType::F32, &Device::Cpu);
        let net = MapNet::new(cfg, vb).map_err(err)?;
        varmap.load(dir.join("mapmodel.safetensors")).map_err(err)?;
        Ok(Self { vocab, net, varmap })
    }

    /// Writes one raw map, cell by cell, under the hard rules. No repair yet.
    pub fn sample_raw(&self, view: View, style: &str, temp: f32, rng: &mut Rng) -> Result<Grid> {
        let v = &self.vocab;
        let style_id = v
            .id(&format!("s:{style}"))
            .or_else(|| v.styles().first().and_then(|s| v.id(&format!("s:{s}"))))
            .ok_or("no styles")?;
        let prefix = [
            0,
            v.id(&format!("v:{}", view.word())).unwrap_or(1),
            style_id,
        ];
        let mut cache = Cache::default();
        let mut logits = self.net.step(&prefix, 0, &mut cache).map_err(err)?;
        let mut cells = Vec::with_capacity(H * W);
        let (mut starts, mut goals, mut enemies, mut pickups) = (0, 0, 0, 0);
        let puzzle = style == "puzzle";
        for i in 0..H * W {
            let (y, x) = (i / W, i % W);
            let border = x == 0 || x == W - 1 || y == H - 1 || (y == 0 && view == View::Top);
            let allowed = |c: char| -> bool {
                if border {
                    return c == '#';
                }
                match c {
                    'P' => starts == 0,
                    'G' => goals < 2,
                    'e' => enemies < 10,
                    'o' => pickups < 24,
                    // The engine has no ladders, and boxes only mean something in puzzles.
                    'L' => false,
                    'B' | 'T' => puzzle,
                    'D' => view == View::Top,
                    _ => true,
                }
            };
            let mut weights: Vec<(char, f64)> = CELLS
                .iter()
                .filter(|c| allowed(**c))
                .map(|c| {
                    let l = logits[v.cell(*c) as usize] / temp.max(0.05);
                    (*c, l as f64)
                })
                .collect();
            let top = weights.iter().map(|w| w.1).fold(f64::MIN, f64::max);
            for w in &mut weights {
                w.1 = (w.1 - top).exp();
            }
            let total: f64 = weights.iter().map(|w| w.1).sum();
            let mut r = rng.unit() * total;
            let mut pick = weights[0].0;
            for (c, w) in &weights {
                if r < *w {
                    pick = *c;
                    break;
                }
                r -= w;
            }
            match pick {
                'P' => starts += 1,
                'G' => goals += 1,
                'e' => enemies += 1,
                'o' => pickups += 1,
                _ => {}
            }
            cells.push(pick);
            if i + 1 < H * W {
                logits = self
                    .net
                    .step(&[v.cell(pick)], PREFIX + i, &mut cache)
                    .map_err(err)?;
            }
        }
        Ok(Grid {
            view,
            cells,
            jump: (1, 3),
        })
    }

    /// A playable map: sampled, checked, repaired, and re-drawn if it can't be saved.
    pub fn make(
        &self,
        view: View,
        style: &str,
        jump: (usize, usize),
        tries: u32,
        seed: u64,
    ) -> Option<(Grid, Report)> {
        let mut rng = Rng(seed ^ 0x6d61_7073);
        let mut best: Option<(Grid, Report)> = None;
        for attempt in 0..tries.max(1) as usize {
            let temp = 0.85 + 0.05 * attempt as f32;
            let Ok(raw) = self.sample_raw(view, style, temp, &mut rng) else {
                return None;
            };
            let mut g = raw;
            g.jump = jump;
            let rep = g.repair(&mut rng);
            let better = best.as_ref().map_or(true, |(_, b)| rep.score() > b.score());
            if rep.ok() {
                return Some((
                    g,
                    Report {
                        attempts: attempt + 1,
                        ..rep
                    },
                ));
            }
            if better {
                best = Some((
                    g,
                    Report {
                        attempts: attempt + 1,
                        ..rep
                    },
                ));
            }
        }
        best.filter(|(_, r)| r.reachable > 0)
    }
}

/// A map in the shared alphabet.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub view: View,
    pub cells: Vec<char>,
    /// How far a jump reaches in side views, in cells (up, across): from
    /// `gm_laws::jump::reach_cells`, so it matches the physics the game will run.
    pub jump: (usize, usize),
}

/// What the checker found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    /// Cells the player can get to from the start.
    pub reachable: usize,
    /// Open cells in all.
    pub open: usize,
    pub goal_reachable: bool,
    pub pickups: usize,
    pub enemies: usize,
    pub attempts: usize,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.goal_reachable && self.reachable >= 30
    }

    fn score(&self) -> f64 {
        self.reachable as f64 + if self.goal_reachable { 1000.0 } else { 0.0 }
    }
}

impl Grid {
    pub fn at(&self, x: usize, y: usize) -> char {
        self.cells[y * W + x]
    }

    fn set(&mut self, x: usize, y: usize, c: char) {
        self.cells[y * W + x] = c;
    }

    fn solid(&self, x: usize, y: usize) -> bool {
        matches!(self.at(x, y), '#' | 'B')
    }

    fn passable(&self, x: usize, y: usize) -> bool {
        !self.solid(x, y) && self.at(x, y) != '~'
    }

    pub fn to_text(&self) -> String {
        self.cells
            .chunks(W)
            .map(|r| r.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn count(&self, c: char) -> usize {
        self.cells.iter().filter(|x| **x == c).count()
    }

    fn find(&self, c: char) -> Option<(usize, usize)> {
        let i = self.cells.iter().position(|x| *x == c)?;
        Some((i % W, i / W))
    }

    /// Where the player can get to from `from`, with distances. Top-down: four-way steps.
    /// Side view: walk, fall, and jump up to 4 cells high and 4 across with head room.
    pub fn reach(&self, from: (usize, usize)) -> Vec<Option<u32>> {
        let mut dist = vec![None; H * W];
        let mut todo = VecDeque::new();
        let start = match self.view {
            View::Top => from,
            View::Side => self.land(from.0, from.1),
        };
        dist[start.1 * W + start.0] = Some(0);
        let mut queued = vec![false; H * W];
        queued[start.1 * W + start.0] = true;
        todo.push_back(start);
        while let Some((x, y)) = todo.pop_front() {
            let d = dist[y * W + x].unwrap_or(0);
            fn push(
                p: (usize, usize),
                d: u32,
                dist: &mut [Option<u32>],
                todo: &mut VecDeque<(usize, usize)>,
            ) {
                if dist[p.1 * W + p.0].is_none() {
                    dist[p.1 * W + p.0] = Some(d + 1);
                    todo.push_back(p);
                }
            }
            match self.view {
                View::Top => {
                    for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0
                            && ny >= 0
                            && (nx as usize) < W
                            && (ny as usize) < H
                            && self.passable(nx as usize, ny as usize)
                        {
                            push((nx as usize, ny as usize), d, &mut dist, &mut todo);
                        }
                    }
                }
                View::Side => {
                    // Everything the arc passes through counts as reached (for pickups),
                    // but only landing spots are expanded.
                    let (max_up, max_across) = self.jump;
                    for up in 0..=max_up {
                        if up > y || (1..=up).any(|k| !self.passable(x, y - k)) {
                            break;
                        }
                        let top = y - up;
                        for dir in [-1i32, 1] {
                            for across in 0..=max_across as i32 {
                                let nx = x as i32 + dir * across;
                                if nx < 0 || nx as usize >= W {
                                    break;
                                }
                                let nx = nx as usize;
                                if !self.passable(nx, top) {
                                    break;
                                }
                                let landing = self.land(nx, top);
                                if !queued[landing.1 * W + landing.0] {
                                    queued[landing.1 * W + landing.0] = true;
                                    dist[landing.1 * W + landing.0] = Some(d + 1);
                                    todo.push_back(landing);
                                }
                                if dist[top * W + nx].is_none() {
                                    dist[top * W + nx] = Some(d + 1);
                                }
                            }
                        }
                    }
                }
            }
        }
        dist
    }

    /// Falls from (x, y) to the first cell with something solid underneath.
    fn land(&self, x: usize, mut y: usize) -> (usize, usize) {
        while y + 1 < H && !self.solid(x, y + 1) && self.passable(x, y + 1) {
            y += 1;
        }
        (x, y)
    }

    /// Makes the map playable: a start, a reachable goal, nothing stranded. Returns what it
    /// found after repairing.
    pub fn repair(&mut self, rng: &mut Rng) -> Report {
        // Keep one start.
        let starts: Vec<usize> = (0..H * W).filter(|&i| self.cells[i] == 'P').collect();
        for &i in starts.iter().skip(1) {
            self.cells[i] = '.';
        }
        let start = match self.find('P') {
            Some(p) => p,
            None => {
                // The most open spot near the left (side) or anywhere (top).
                let mut cands: Vec<(usize, usize)> = (1..H - 1)
                    .flat_map(|y| (1..W - 1).map(move |x| (x, y)))
                    .filter(|&(x, y)| self.at(x, y) == '.')
                    .filter(|&(x, y)| self.view == View::Top || (y + 1 < H && self.solid(x, y + 1)))
                    .collect();
                if cands.is_empty() {
                    return Report::default();
                }
                if self.view == View::Side {
                    cands.sort_by_key(|p| p.0);
                    cands.truncate(4);
                }
                // Prefer the spot that reaches the most.
                let pick = cands
                    .iter()
                    .take(16)
                    .copied()
                    .max_by_key(|&p| self.reach(p).iter().filter(|d| d.is_some()).count())
                    .unwrap_or(cands[rng.below(cands.len())]);
                self.set(pick.0, pick.1, 'P');
                pick
            }
        };
        let dist = self.reach(start);
        let reached = |x: usize, y: usize| dist[y * W + x].is_some();
        // Things nobody can get to go; so do goals.
        let mut goal_ok = false;
        for y in 0..H {
            for x in 0..W {
                match self.at(x, y) {
                    'o' | 'e' | 'B' | 'T' if !reached(x, y) => self.set(x, y, '.'),
                    'G' if reached(x, y) => goal_ok = true,
                    'G' => self.set(x, y, '.'),
                    _ => {}
                }
            }
        }
        // No reachable goal: put one at the far end of what can be reached.
        if !goal_ok {
            let far = (0..H * W)
                .filter(|&i| dist[i].is_some() && self.cells[i] == '.')
                .filter(|&i| {
                    self.view == View::Top || (i / W + 1 < H && self.solid(i % W, i / W + 1))
                })
                .max_by_key(|&i| dist[i].unwrap_or(0));
            if let Some(i) = far {
                if dist[i].unwrap_or(0) >= 6 {
                    self.cells[i] = 'G';
                    goal_ok = true;
                }
            }
        }
        // Top-down: wall off pockets the player can never see, so the arena reads clearly.
        if self.view == View::Top {
            for i in 0..H * W {
                if dist[i].is_none() && self.cells[i] != '#' {
                    self.cells[i] = '#';
                }
            }
        }
        Report {
            reachable: dist.iter().filter(|d| d.is_some()).count(),
            open: self
                .cells
                .iter()
                .filter(|c| !matches!(c, '#' | 'B'))
                .count(),
            goal_reachable: goal_ok,
            pickups: self.count('o'),
            enemies: self.count('e'),
            attempts: 0,
        }
    }

    /// The game's map: cells bound to the game's kinds by role. Pickup cells become the
    /// game's pickups, enemy and hazard cells its enemies, the goal its goal.
    pub fn bind(&self, game: &Game) -> Map {
        let of = |r: Role| -> Vec<usize> {
            game.kinds
                .iter()
                .enumerate()
                .filter(|(_, k)| k.role == r)
                .map(|(i, _)| i)
                .filter(|i| *i < 10)
                .collect()
        };
        let (pick, foe, goal) = (of(Role::Pickup), of(Role::Enemy), of(Role::Goal));
        let digit = |list: &[usize], n: usize| -> char {
            list.get(n % list.len().max(1))
                .and_then(|k| char::from_digit(*k as u32, 10))
                .unwrap_or('.')
        };
        let (mut np, mut nf) = (0, 0);
        let rows = self
            .cells
            .chunks(W)
            .map(|r| {
                r.iter()
                    .map(|c| match c {
                        '#' | 'B' => '#',
                        'P' => 'P',
                        'o' if !pick.is_empty() => {
                            np += 1;
                            digit(&pick, np - 1)
                        }
                        'e' | '~' if !foe.is_empty() => {
                            nf += 1;
                            digit(&foe, nf - 1)
                        }
                        'G' if !goal.is_empty() => digit(&goal, 0),
                        _ => '.',
                    })
                    .collect()
            })
            .collect();
        Map { rows }
    }
}

/// Which kind of map fits a game: side view for 2D games, and a style from its tags.
pub fn fit(game: &Game, tags: &[String]) -> (View, &'static str) {
    let has = |words: &[&str]| tags.iter().any(|t| words.contains(&t.as_str()));
    if game.world.dims == gm_game::lang::Dims::Two {
        let style = if has(&["cave", "tower", "climb", "climber", "vertical", "mountain"]) {
            "climber"
        } else {
            "platformer"
        };
        (View::Side, style)
    } else if has(&[
        "shooter", "zombie", "fps", "doom", "war", "robot", "robots", "soldier", "guns", "base",
        "station",
    ]) {
        (View::Top, "shooter")
    } else if has(&["puzzle", "sokoban", "boxes", "warehouse"]) {
        (View::Top, "puzzle")
    } else {
        (View::Top, "dungeon")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(view: View, rows: &[&str]) -> Grid {
        let mut cells = Vec::new();
        for y in 0..H {
            let r: Vec<char> = rows
                .get(y)
                .map_or(String::new(), |s| s.to_string())
                .chars()
                .collect();
            for x in 0..W {
                cells.push(*r.get(x).unwrap_or(&'#'));
            }
        }
        Grid {
            view,
            cells,
            jump: (4, 4),
        }
    }

    #[test]
    fn corpus_blocks_parse() {
        let mut text = String::from("top dungeon\n");
        for _ in 0..H {
            text.push_str(&".".repeat(W));
            text.push('\n');
        }
        let s = read_corpus(&text);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].view, View::Top);
        assert_eq!(s[0].cells.len(), H * W);
    }

    #[test]
    fn top_down_repair_finds_a_goal_and_walls_off_pockets() {
        let mut g = grid(
            View::Top,
            &[
                "########################",
                "#P.........#..........##",
                "#..........#....o.....##",
                "#..........############",
                "#.......o..............#",
                "########################",
            ],
        );
        let r = g.repair(&mut Rng(1));
        assert!(r.goal_reachable);
        assert_eq!(g.count('G'), 1);
        // The pickup in the sealed room is gone; the reachable one stays.
        assert_eq!(g.count('o'), 1);
        assert_eq!(g.at(13, 1), '#', "unreachable room is walled off");
    }

    #[test]
    fn side_view_needs_jumps_that_fit() {
        // With a 4-cell jump: a ledge 3 high is reachable; one 7 high isn't.
        let mut rows = vec!["........................"; H];
        rows[8] = "............#####.......";
        rows[12] = "......#####.............";
        rows[15] = "########################";
        let g = grid(View::Side, &rows);
        let d = g.reach((1, 14));
        assert!(d[11 * W + 7].is_some(), "the low ledge");
        assert!(d[7 * W + 13].is_some(), "reachable from the low ledge");
        let mut rows2 = vec!["........................"; H];
        rows2[7] = "......#####.............";
        rows2[15] = "########################";
        let g2 = grid(View::Side, &rows2);
        let d2 = g2.reach((1, 14));
        assert!(d2[6 * W + 7].is_none(), "too high to jump to");
        // Under heavier gravity the same low ledge is out of reach.
        let mut heavy = g.clone();
        heavy.jump = (2, 3);
        assert!(
            heavy.reach((1, 14))[11 * W + 7].is_none(),
            "a 3-cell ledge needs a 3-cell jump"
        );
    }
}
