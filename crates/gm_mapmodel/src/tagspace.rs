//! The shared tag space: one direction per tag, used by both the game model and the map model.
//!
//! Each model has condition tokens ("rpg", "platformer", "dungeon"...). If they start as random
//! vectors, two tags can begin nearly parallel and blur into each other, and the same tag means
//! a different direction in each model. Here every tag gets a fixed direction from its name,
//! and the whole set is made orthonormal with modified Gram-Schmidt (in a fixed, sorted order)
//! before training. So tags start independent of each other, and "dungeon" points the same
//! way in the game model and the map model when they share a width. Training then moves them
//! wherever the data says.

/// Deterministic standard-normal-ish vector for a tag, from its name.
fn seed_vector(tag: &str, dim: usize) -> Vec<f64> {
    // FNV-1a hash of the name seeds a small generator; Box-Muller gives normals.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in tag.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let mut next = move || {
        h ^= h << 13;
        h ^= h >> 7;
        h ^= h << 17;
        ((h >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    (0..dim)
        .map(|_| {
            let (u, v) = (next(), next());
            (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
        })
        .collect()
}

/// Orthonormal directions for `tags` (sorted, deduplicated), each of length `dim`.
/// Past `dim` tags there's no room left to be orthogonal; the extras stay unit-length but only
/// as independent as chance makes them.
pub fn directions(tags: &[String], dim: usize) -> Vec<(String, Vec<f64>)> {
    let mut names: Vec<String> = tags.to_vec();
    names.sort();
    names.dedup();
    let mut basis: Vec<Vec<f64>> = Vec::new();
    let mut out = Vec::new();
    for name in names {
        let mut v = seed_vector(&name, dim);
        if basis.len() < dim {
            // Modified Gram-Schmidt: subtract each projection from the running vector.
            for b in &basis {
                let p: f64 = v.iter().zip(b).map(|(x, y)| x * y).sum();
                for (x, y) in v.iter_mut().zip(b) {
                    *x -= p * y;
                }
            }
        }
        let n = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        v.iter_mut().for_each(|x| *x /= n);
        if basis.len() < dim {
            basis.push(v.clone());
        }
        out.push((name, v));
    }
    out
}

/// Every tag either model conditions on: the library's game tags plus the map styles. Both
/// models orthogonalise this same set, which is what makes the directions shared.
pub fn universe(library: &gm_game::library::Library) -> Vec<String> {
    let mut t: Vec<String> = library
        .games
        .iter()
        .chain(&library.corpus)
        .flat_map(|(_, g)| g.tags.iter().cloned())
        .chain(crate::STYLES.iter().map(|s| s.to_string()))
        .collect();
    t.sort();
    t.dedup();
    t
}

/// Overwrites the rows of an embedding table for the tokens named `prefix + tag` with the
/// shared directions of `universe`, scaled to the table's typical row length.
pub fn init_embedding(
    varmap: &candle_nn::VarMap,
    key: &str,
    tokens: &[String],
    prefix: &str,
    universe: &[String],
) -> candle_core::Result<usize> {
    let data = varmap.data().lock().expect("varmap lock");
    let Some(var) = data.get(key) else {
        return Ok(0);
    };
    let (rows, dim) = var.as_tensor().dims2()?;
    let mut table: Vec<f32> = var.as_tensor().flatten_all()?.to_vec1()?;
    let mut tags: Vec<String> = tokens
        .iter()
        .filter_map(|t| t.strip_prefix(prefix).map(String::from))
        .collect();
    tags.extend(universe.iter().cloned());
    let scale = (dim as f64).sqrt();
    let dirs = directions(&tags, dim);
    let mut set = 0;
    for (i, t) in tokens.iter().enumerate().take(rows) {
        let Some(tag) = t.strip_prefix(prefix) else {
            continue;
        };
        if let Some((_, d)) = dirs.iter().find(|(n, _)| n == tag) {
            for (j, x) in d.iter().enumerate() {
                table[i * dim + j] = (x * scale) as f32;
            }
            set += 1;
        }
    }
    let t = candle_core::Tensor::from_vec(table, (rows, dim), var.as_tensor().device())?;
    var.set(&t)?;
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_start_orthonormal_and_stable() {
        let tags: Vec<String> = ["rpg", "platformer", "dungeon", "shooter", "snake", "horror"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let d = directions(&tags, 96);
        for (i, (_, a)) in d.iter().enumerate() {
            for (j, (_, b)) in d.iter().enumerate() {
                let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
                let want = if i == j { 1.0 } else { 0.0 };
                assert!((dot - want).abs() < 1e-9, "{i},{j}: {dot}");
            }
        }
        // The same tag set gives the same directions, whichever order it arrives in.
        let mut rev = tags.clone();
        rev.reverse();
        assert_eq!(directions(&rev, 96), d);
    }
}
