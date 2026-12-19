//! The scale model: how deep a kind of game should go.
//!
//! Ridge regression from tags to depth, fitted to the library: each library game's tags are
//! the features and its measured depth (statements, npcs, quests, dialogue) is the target. So
//! "rpg" and "quests" pull depth up and "arcade" and "tiny" pull it down, by however much the
//! library says. Adding deep games about pirates makes "pirates" deeper.

use std::collections::BTreeMap;

use gm_game::Game;

use crate::data::Depth;

pub struct ScaleModel {
    /// Tag -> column.
    index: BTreeMap<String, usize>,
    weights: Vec<f64>,
    bias: f64,
}

impl ScaleModel {
    /// Fits the model to the library. `lambda` is the ridge penalty.
    pub fn fit(games: &[Game], lambda: f64) -> Self {
        let mut index = BTreeMap::new();
        for g in games {
            for t in &g.tags {
                let n = index.len();
                index.entry(t.clone()).or_insert(n);
            }
        }
        let n = index.len();
        let ys: Vec<f64> = games.iter().map(|g| g.depth_score().ln()).collect();
        let bias = ys.iter().sum::<f64>() / ys.len().max(1) as f64;
        // Normal equations: (XᵀX + λI) w = Xᵀ(y - bias).
        let mut a = vec![vec![0.0; n]; n];
        let mut b = vec![0.0; n];
        for (g, y) in games.iter().zip(&ys) {
            let cols: Vec<usize> = g
                .tags
                .iter()
                .filter_map(|t| index.get(t).copied())
                .collect();
            for &i in &cols {
                b[i] += y - bias;
                for &j in &cols {
                    a[i][j] += 1.0;
                }
            }
        }
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += lambda;
        }
        let weights = solve(a, b);
        Self {
            index,
            weights,
            bias,
        }
    }

    /// Predicted depth score for some tags (unknown tags count for nothing).
    pub fn score(&self, tags: &[String]) -> f64 {
        let s: f64 = tags
            .iter()
            .filter_map(|t| self.index.get(t))
            .map(|&i| self.weights[i])
            .sum();
        (self.bias + s).exp()
    }

    pub fn depth(&self, tags: &[String]) -> Depth {
        Depth::of_score(self.score(tags))
    }

    /// The tags it knows, for matching prompts.
    pub fn tags(&self) -> impl Iterator<Item = &String> {
        self.index.keys()
    }

    /// How much one tag pushes depth: above 1 deeper, below 1 shallower.
    pub fn pull(&self, tag: &str) -> Option<f64> {
        self.index.get(tag).map(|&i| self.weights[i].exp())
    }
}

/// Gaussian elimination with partial pivoting. The ridge term keeps the system well posed.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for col in 0..n {
        let piv = (col..n)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap_or(col);
        a.swap(col, piv);
        b.swap(col, piv);
        let d = a[col][col];
        if d.abs() < 1e-12 {
            continue;
        }
        for row in col + 1..n {
            let f = a[row][col] / d;
            if f == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let s: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = if a[row][row].abs() < 1e-12 {
            0.0
        } else {
            (b[row] - s) / a[row][row]
        };
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Vec<Game> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
        gm_game::library::Library::load(&dir)
            .games
            .into_iter()
            .map(|(_, g)| g)
            .collect()
    }

    #[test]
    fn rpgs_come_out_deeper_than_snake() {
        let m = ScaleModel::fit(&lib(), 1.0);
        let t = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let snake = m.score(&t("snake arcade"));
        let rpg = m.score(&t("rpg quests dialogue"));
        assert!(rpg > snake * 1.8, "rpg {rpg:.1} vs snake {snake:.1}");
        assert!(m.depth(&t("rpg wasteland quests dialogue npcs")) >= Depth::Medium);
        assert!(m.depth(&t("snake arcade tiny")) <= Depth::Small);
        assert!(m.pull("quests").unwrap() > 1.0);
        assert!(m.pull("arcade").unwrap() < 1.0);
    }

    #[test]
    fn solving_a_small_system() {
        let x = solve(vec![vec![2.0, 1.0], vec![1.0, 3.0]], vec![3.0, 5.0]);
        assert!((x[0] - 0.8).abs() < 1e-9 && (x[1] - 1.4).abs() < 1e-9);
    }
}
