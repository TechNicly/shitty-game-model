//! The network: a small decoder-only transformer over map cells.
//!
//! A map is read row by row after a three-token prefix `<bos> view style`. Each position gets
//! the embedding of what it holds plus a row and column embedding of the cell it must predict
//! next, so the network knows *where* in the grid it's writing: what's above, what's below,
//! how close the edge is. Sampling keeps a key/value cache, so writing a map costs one small
//! forward pass per cell.

use candle_core::{DType, Device, Module, Tensor, D};
use candle_nn::{embedding, linear, Embedding, Linear, VarBuilder, VarMap};

use crate::{H, W};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub vocab: usize,
    pub dim: usize,
    pub heads: usize,
    pub layers: usize,
}

impl Config {
    pub fn small(vocab: usize) -> Self {
        Self {
            vocab,
            dim: 96,
            heads: 4,
            layers: 4,
        }
    }

    pub fn to_text(self) -> String {
        format!(
            "vocab {}\ndim {}\nheads {}\nlayers {}\n",
            self.vocab, self.dim, self.heads, self.layers
        )
    }

    pub fn from_text(s: &str) -> Option<Self> {
        let get = |k: &str| -> Option<usize> {
            s.lines()
                .find_map(|l| l.strip_prefix(k)?.trim().parse().ok())
        };
        Some(Self {
            vocab: get("vocab ")?,
            dim: get("dim ")?,
            heads: get("heads ")?,
            layers: get("layers ")?,
        })
    }
}

/// Tokens before the first cell.
pub const PREFIX: usize = 3;
/// Full sequence length: prefix plus every cell.
pub const SEQ: usize = PREFIX + H * W;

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

/// Keys and values seen so far, per layer, while sampling.
#[derive(Default)]
pub struct Cache {
    kv: Vec<Option<(Tensor, Tensor)>>,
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

    fn forward(
        &self,
        x: &Tensor,
        mask: Option<&Tensor>,
        cache: Option<&mut Option<(Tensor, Tensor)>>,
    ) -> candle_core::Result<Tensor> {
        let (b, t, d) = x.dims3()?;
        let h = self.heads;
        let hd = d / h;
        let qkv = self.qkv.forward(&self.n1.forward(x)?)?;
        let qkv = qkv.reshape((b, t, 3, h, hd))?.permute((2, 0, 3, 1, 4))?;
        let q = qkv.get(0)?.contiguous()?;
        let mut k = qkv.get(1)?.contiguous()?;
        let mut v = qkv.get(2)?.contiguous()?;
        if let Some(slot) = cache {
            if let Some((pk, pv)) = slot.as_ref() {
                k = Tensor::cat(&[pk, &k], 2)?;
                v = Tensor::cat(&[pv, &v], 2)?;
            }
            *slot = Some((k.clone(), v.clone()));
        }
        let mut att = (q.matmul(&k.t()?)? / (hd as f64).sqrt())?;
        if let Some(m) = mask {
            att = att.broadcast_add(m)?;
        }
        let att = candle_nn::ops::softmax(&att, D::Minus1)?;
        let y = att.matmul(&v)?.transpose(1, 2)?.reshape((b, t, d))?;
        let x = (x + self.proj.forward(&y)?)?;
        let m = self
            .down
            .forward(&self.up.forward(&self.n2.forward(&x)?)?.gelu()?)?;
        x + m
    }
}

pub struct MapNet {
    pub cfg: Config,
    tok: Embedding,
    prefix_pos: Embedding,
    row: Embedding,
    col: Embedding,
    blocks: Vec<Block>,
    norm: Norm,
    head: Linear,
    device: Device,
}

/// The row and column of the cell predicted at sequence position `p`, or `None` past the end.
fn target_cell(p: usize) -> Option<(u32, u32)> {
    let i = (p + 1).checked_sub(PREFIX)?;
    (i < H * W).then(|| ((i / W) as u32, (i % W) as u32))
}

impl MapNet {
    pub fn new(cfg: Config, vb: VarBuilder) -> candle_core::Result<Self> {
        let device = vb.device().clone();
        Ok(Self {
            tok: embedding(cfg.vocab, cfg.dim, vb.pp("tok"))?,
            prefix_pos: embedding(PREFIX, cfg.dim, vb.pp("ppos"))?,
            row: embedding(H + 1, cfg.dim, vb.pp("row"))?,
            col: embedding(W + 1, cfg.dim, vb.pp("col"))?,
            blocks: (0..cfg.layers)
                .map(|i| Block::new(cfg.dim, cfg.heads, vb.pp(format!("b{i}"))))
                .collect::<candle_core::Result<_>>()?,
            norm: Norm::new(cfg.dim, vb.pp("norm"))?,
            head: linear(cfg.dim, cfg.vocab, vb.pp("head"))?,
            cfg,
            device,
        })
    }

    /// Position embeddings for sequence positions `from..from+t`.
    fn positions(&self, from: usize, t: usize) -> candle_core::Result<Tensor> {
        let mut rows = Vec::with_capacity(t);
        let mut cols = Vec::with_capacity(t);
        let mut pre = Vec::with_capacity(t);
        for p in from..from + t {
            let (r, c) = target_cell(p).unwrap_or((H as u32, W as u32));
            rows.push(r);
            cols.push(c);
            pre.push(p.min(PREFIX - 1) as u32);
        }
        let r = self.row.forward(&Tensor::new(rows, &self.device)?)?;
        let c = self.col.forward(&Tensor::new(cols, &self.device)?)?;
        let p = self.prefix_pos.forward(&Tensor::new(pre, &self.device)?)?;
        (r + c)? + p
    }

    fn mask(&self, t: usize) -> candle_core::Result<Tensor> {
        let m: Vec<f32> = (0..t)
            .flat_map(|i| (0..t).map(move |j| if j > i { -1e9 } else { 0.0 }))
            .collect();
        Tensor::from_vec(m, (t, t), &self.device)
    }

    /// Logits for every position of full sequences: [batch, time, vocab].
    pub fn forward(&self, ids: &Tensor) -> candle_core::Result<Tensor> {
        let (_, t) = ids.dims2()?;
        let mut x = self
            .tok
            .forward(ids)?
            .broadcast_add(&self.positions(0, t)?)?;
        let mask = self.mask(t)?;
        for b in &self.blocks {
            x = b.forward(&x, Some(&mask), None)?;
        }
        self.head.forward(&self.norm.forward(&x)?)
    }

    /// Feeds `ids` (starting at sequence position `from`) through the cache and returns the
    /// logits after the last one.
    pub fn step(
        &self,
        ids: &[u32],
        from: usize,
        cache: &mut Cache,
    ) -> candle_core::Result<Vec<f32>> {
        if cache.kv.len() != self.blocks.len() {
            cache.kv = (0..self.blocks.len()).map(|_| None).collect();
        }
        let t = ids.len();
        let input = Tensor::new(ids, &self.device)?.unsqueeze(0)?;
        let mut x = self
            .tok
            .forward(&input)?
            .broadcast_add(&self.positions(from, t)?)?;
        // Within this chunk positions are causal; everything cached is in the past.
        let mask = if t > 1 {
            let m: Vec<f32> = (0..t)
                .flat_map(|i| (0..from + t).map(move |j| if j > from + i { -1e9 } else { 0.0 }))
                .collect();
            Some(Tensor::from_vec(m, (t, from + t), &self.device)?)
        } else {
            None
        };
        for (b, slot) in self.blocks.iter().zip(cache.kv.iter_mut()) {
            x = b.forward(&x, mask.as_ref(), Some(slot))?;
        }
        let logits = self.head.forward(&self.norm.forward(&x)?)?;
        logits.get(0)?.get(t - 1)?.to_vec1::<f32>()
    }
}

pub fn fresh(cfg: Config) -> candle_core::Result<(MapNet, VarMap)> {
    let varmap = VarMap::new();
    let vb = VarBuilder::from_varmap(&varmap, DType::F32, &Device::Cpu);
    let net = MapNet::new(cfg, vb)?;
    Ok((net, varmap))
}
