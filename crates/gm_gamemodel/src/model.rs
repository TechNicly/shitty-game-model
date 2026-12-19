//! The transformer: a small decoder-only network over game tokens, trained on this PC.
//!
//! Input: `<bos> t:tag t:tag ... d:depth <sep>` then the program, one token at a time. It
//! learns to predict each next program token. Writing a game is sampling one token at a time
//! with the grammar masking out anything that wouldn't run.

use std::collections::HashMap;
use std::path::Path;

use candle_core::{DType, Device, Module, Tensor, D};
use candle_nn::{embedding, linear, Embedding, Linear, Optimizer, VarBuilder, VarMap};

use crate::data::{Depth, Example, Rng};

pub type Result<T> = std::result::Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Every token the network knows: specials, depths, program words and tags.
#[derive(Clone, Debug, PartialEq)]
pub struct Vocab {
    pub tokens: Vec<String>,
    index: HashMap<String, u32>,
}

pub const PAD: u32 = 0;
pub const BOS: u32 = 1;
pub const SEP: u32 = 2;

impl Vocab {
    /// Specials, depths, the language's words, then a `t:` token per tag.
    pub fn new(tags: impl IntoIterator<Item = String>) -> Self {
        let mut tokens: Vec<String> = vec!["<pad>".into(), "<bos>".into(), "<sep>".into()];
        tokens.extend(Depth::ALL.iter().map(|d| d.token().to_string()));
        tokens.extend(gm_game::lang::vocabulary());
        let mut tags: Vec<String> = tags.into_iter().collect();
        tags.sort();
        tags.dedup();
        tokens.extend(tags.into_iter().map(|t| format!("t:{t}")));
        Self::from_tokens(tokens)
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

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.index.contains_key(&format!("t:{tag}"))
    }

    /// The conditioning prefix for some tags and a depth.
    pub fn prefix(&self, tags: &[String], depth: Depth) -> Vec<u32> {
        let mut ids = vec![BOS];
        ids.extend(tags.iter().filter_map(|t| self.id(&format!("t:{t}"))));
        ids.push(self.id(depth.token()).expect("depth tokens"));
        ids.push(SEP);
        ids
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub vocab: usize,
    pub ctx: usize,
    pub dim: usize,
    pub heads: usize,
    pub layers: usize,
}

impl Config {
    pub fn small(vocab: usize) -> Self {
        Self {
            vocab,
            ctx: 448,
            dim: 96,
            heads: 4,
            layers: 3,
        }
    }

    fn to_text(self) -> String {
        format!(
            "vocab {}\nctx {}\ndim {}\nheads {}\nlayers {}\n",
            self.vocab, self.ctx, self.dim, self.heads, self.layers
        )
    }

    fn from_text(s: &str) -> Option<Self> {
        let get = |k: &str| -> Option<usize> {
            s.lines()
                .find_map(|l| l.strip_prefix(k)?.trim().parse().ok())
        };
        Some(Self {
            vocab: get("vocab ")?,
            ctx: get("ctx ")?,
            dim: get("dim ")?,
            heads: get("heads ")?,
            layers: get("layers ")?,
        })
    }
}

/// Layer norm from plain tensor ops, so gradients flow through it.
struct Norm {
    w: Tensor,
    b: Tensor,
}

impl Norm {
    fn new(dim: usize, vb: VarBuilder) -> candle_core::Result<Self> {
        Ok(Self {
            w: vb.get_with_hints(dim, "w", candle_nn::Init::Const(1.0))?,
            b: vb.get_with_hints(dim, "b", candle_nn::Init::Const(0.0))?,
        })
    }

    fn forward(&self, x: &Tensor) -> candle_core::Result<Tensor> {
        let mean = x.mean_keepdim(D::Minus1)?;
        let x = x.broadcast_sub(&mean)?;
        let var = x.sqr()?.mean_keepdim(D::Minus1)?;
        let x = x.broadcast_div(&(var + 1e-5)?.sqrt()?)?;
        x.broadcast_mul(&self.w)?.broadcast_add(&self.b)
    }
}

struct Block {
    n1: Norm,
    qkv: Linear,
    proj: Linear,
    n2: Norm,
    up: Linear,
    down: Linear,
    heads: usize,
}

impl Block {
    fn new(dim: usize, heads: usize, vb: VarBuilder) -> candle_core::Result<Self> {
        Ok(Self {
            n1: Norm::new(dim, vb.pp("n1"))?,
            qkv: linear(dim, 3 * dim, vb.pp("qkv"))?,
            proj: linear(dim, dim, vb.pp("proj"))?,
            n2: Norm::new(dim, vb.pp("n2"))?,
            up: linear(dim, 4 * dim, vb.pp("up"))?,
            down: linear(4 * dim, dim, vb.pp("down"))?,
            heads,
        })
    }

    fn forward(&self, x: &Tensor, mask: &Tensor) -> candle_core::Result<Tensor> {
        let (b, t, d) = x.dims3()?;
        let h = self.heads;
        let hd = d / h;
        let qkv = self.qkv.forward(&self.n1.forward(x)?)?;
        let qkv = qkv.reshape((b, t, 3, h, hd))?.permute((2, 0, 3, 1, 4))?;
        let q = qkv.get(0)?.contiguous()?;
        let k = qkv.get(1)?.contiguous()?;
        let v = qkv.get(2)?.contiguous()?;
        let att = (q.matmul(&k.t()?)? / (hd as f64).sqrt())?;
        let att = att.broadcast_add(mask)?;
        let att = candle_nn::ops::softmax(&att, D::Minus1)?;
        let y = att.matmul(&v)?.transpose(1, 2)?.reshape((b, t, d))?;
        let x = (x + self.proj.forward(&y)?)?;
        let m = self
            .down
            .forward(&self.up.forward(&self.n2.forward(&x)?)?.gelu()?)?;
        x + m
    }
}

/// The network.
pub struct GameNet {
    pub cfg: Config,
    tok: Embedding,
    pos: Embedding,
    blocks: Vec<Block>,
    norm: Norm,
    head: Linear,
    device: Device,
}

impl GameNet {
    pub fn new(cfg: Config, vb: VarBuilder) -> candle_core::Result<Self> {
        let device = vb.device().clone();
        Ok(Self {
            tok: embedding(cfg.vocab, cfg.dim, vb.pp("tok"))?,
            pos: embedding(cfg.ctx, cfg.dim, vb.pp("pos"))?,
            blocks: (0..cfg.layers)
                .map(|i| Block::new(cfg.dim, cfg.heads, vb.pp(format!("b{i}"))))
                .collect::<candle_core::Result<_>>()?,
            norm: Norm::new(cfg.dim, vb.pp("norm"))?,
            head: linear(cfg.dim, cfg.vocab, vb.pp("head"))?,
            cfg,
            device,
        })
    }

    fn mask(&self, t: usize) -> candle_core::Result<Tensor> {
        let m: Vec<f32> = (0..t)
            .flat_map(|i| (0..t).map(move |j| if j > i { -1e9 } else { 0.0 }))
            .collect();
        Tensor::from_vec(m, (t, t), &self.device)
    }

    /// Logits for every position: [batch, time, vocab].
    pub fn forward(&self, ids: &Tensor) -> candle_core::Result<Tensor> {
        let (_, t) = ids.dims2()?;
        let positions = Tensor::arange(0u32, t as u32, &self.device)?;
        let mut x = self
            .tok
            .forward(ids)?
            .broadcast_add(&self.pos.forward(&positions)?)?;
        let mask = self.mask(t)?;
        for b in &self.blocks {
            x = b.forward(&x, &mask)?;
        }
        self.head.forward(&self.norm.forward(&x)?)
    }

    /// Logits for the next token after `ids`.
    pub fn next_logits(&self, ids: &[u32]) -> candle_core::Result<Vec<f32>> {
        let start = ids.len().saturating_sub(self.cfg.ctx);
        let input = Tensor::new(&ids[start..], &self.device)?.unsqueeze(0)?;
        let logits = self.forward(&input)?;
        let t = logits.dim(1)?;
        logits.get(0)?.get(t - 1)?.to_vec1::<f32>()
    }
}

/// A trained model and its vocabulary.
pub struct Trained {
    pub vocab: Vocab,
    pub net: GameNet,
    pub varmap: VarMap,
}

impl Trained {
    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).map_err(err)?;
        self.varmap
            .save(dir.join("gamemodel.safetensors"))
            .map_err(err)?;
        std::fs::write(dir.join("vocab.txt"), self.vocab.tokens.join("\n")).map_err(err)?;
        std::fs::write(dir.join("config.txt"), self.net.cfg.to_text()).map_err(err)?;
        Ok(())
    }

    pub fn load(dir: &Path) -> Result<Self> {
        let tokens: Vec<String> = std::fs::read_to_string(dir.join("vocab.txt"))
            .map_err(err)?
            .lines()
            .map(String::from)
            .collect();
        let vocab = Vocab::from_tokens(tokens);
        let cfg = Config::from_text(&std::fs::read_to_string(dir.join("config.txt")).map_err(err)?)
            .ok_or("bad config.txt")?;
        let mut varmap = VarMap::new();
        let vb = VarBuilder::from_varmap(&varmap, DType::F32, &Device::Cpu);
        let net = GameNet::new(cfg, vb).map_err(err)?;
        varmap
            .load(dir.join("gamemodel.safetensors"))
            .map_err(err)?;
        Ok(Self { vocab, net, varmap })
    }
}

/// Turns an example into token ids: prefix then program then `end` is already in the program.
pub fn encode(vocab: &Vocab, e: &Example) -> Vec<u32> {
    let mut ids = vocab.prefix(&e.tags, e.depth);
    ids.extend(e.tokens.iter().filter_map(|t| vocab.id(t)));
    ids
}

/// Progress while training.
pub struct Progress {
    pub epoch: usize,
    pub epochs: usize,
    pub step: usize,
    pub steps: usize,
    pub loss: f32,
}

/// Trains a fresh network on `examples`.
/// Trains a fresh network on `examples`. Tag tokens start at their directions in the shared
/// tag space over `universe` (`gm_mapmodel::tagspace`), the same directions the map model's
/// styles start from.
pub fn train(
    examples: &[Example],
    vocab: Vocab,
    epochs: usize,
    seed: u64,
    universe: &[String],
    mut report: impl FnMut(&Progress),
) -> Result<Trained> {
    let device = Device::Cpu;
    let cfg = Config::small(vocab.len());
    let varmap = VarMap::new();
    let vb = VarBuilder::from_varmap(&varmap, DType::F32, &device);
    let net = GameNet::new(cfg, vb).map_err(err)?;
    gm_mapmodel::tagspace::init_embedding(&varmap, "tok.weight", &vocab.tokens, "t:", universe)
        .map_err(err)?;
    let mut opt = candle_nn::AdamW::new(
        varmap.all_vars(),
        candle_nn::ParamsAdamW {
            lr: 2e-3,
            weight_decay: 0.01,
            ..Default::default()
        },
    )
    .map_err(err)?;
    let mut seqs: Vec<Vec<u32>> = examples
        .iter()
        .map(|e| encode(&vocab, e))
        .filter(|s| s.len() <= cfg.ctx + 1)
        .collect();
    let batch = 16;
    let steps_per_epoch = seqs.len().div_ceil(batch);
    let total = steps_per_epoch * epochs;
    let mut rng = Rng(seed);
    let mut step = 0;
    for epoch in 0..epochs {
        // Shuffle, then group by length so batches waste little padding.
        for i in (1..seqs.len()).rev() {
            seqs.swap(i, rng.below(i + 1));
        }
        let mut order: Vec<usize> = (0..seqs.len()).collect();
        order
            .chunks_mut(batch * 8)
            .for_each(|c| c.sort_by_key(|&i| seqs[i].len()));
        for chunk in order.chunks(batch) {
            // Warm up, then decay the learning rate.
            let frac = step as f64 / total.max(1) as f64;
            let lr = if step < 100 {
                2e-3 * (step + 1) as f64 / 100.0
            } else {
                2e-3 * (0.1 + 0.9 * (1.0 - frac))
            };
            opt.set_learning_rate(lr);
            let t = chunk.iter().map(|&i| seqs[i].len() - 1).max().unwrap_or(1);
            let mut input = Vec::with_capacity(chunk.len() * t);
            let mut target = Vec::new();
            let mut keep = Vec::new();
            for (bi, &i) in chunk.iter().enumerate() {
                let s = &seqs[i];
                let sep = s.iter().position(|x| *x == SEP).unwrap_or(0);
                for p in 0..t {
                    input.push(*s.get(p).unwrap_or(&PAD));
                    // Learn only the program, never the prefix or padding.
                    if p + 1 < s.len() && p >= sep {
                        keep.push((bi * t + p) as u32);
                        target.push(s[p + 1]);
                    }
                }
            }
            let ids = Tensor::from_vec(input, (chunk.len(), t), &device).map_err(err)?;
            let logits = net.forward(&ids).map_err(err)?;
            let logits = logits.reshape((chunk.len() * t, cfg.vocab)).map_err(err)?;
            let idx = Tensor::new(keep.as_slice(), &device).map_err(err)?;
            let picked = logits.index_select(&idx, 0).map_err(err)?;
            let target = Tensor::new(target.as_slice(), &device).map_err(err)?;
            let loss = candle_nn::loss::cross_entropy(&picked, &target).map_err(err)?;
            opt.backward_step(&loss).map_err(err)?;
            step += 1;
            if step % 10 == 0 || step == total {
                let loss = loss.to_scalar::<f32>().map_err(err)?;
                report(&Progress {
                    epoch,
                    epochs,
                    step,
                    steps: total,
                    loss,
                });
            }
        }
    }
    Ok(Trained { vocab, net, varmap })
}
