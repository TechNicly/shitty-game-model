//! Maps: walled arenas drawn in text. `#` wall, `.` floor, `P` start, `0`-`7` where kinds go.
//! Library maps live in `library/maps/*.txt`; without one, a maze is carved from a seed.

use glam::DVec3;

/// Metres per map cell.
pub const CELL: f64 = 8.0;
/// Wall height in metres.
pub const WALL_HEIGHT: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub rows: Vec<Vec<char>>,
}

impl Map {
    /// Reads a text map. Rows are padded to the widest; anything unknown is floor.
    pub fn parse(text: &str) -> Option<Self> {
        let rows: Vec<Vec<char>> = text
            .lines()
            .map(|l| l.trim_end())
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .map(|l| l.chars().collect())
            .collect();
        if rows.len() < 3 {
            return None;
        }
        let w = rows.iter().map(|r| r.len()).max()?;
        if !(3..=200).contains(&w) || rows.len() > 200 {
            return None;
        }
        let rows = rows
            .into_iter()
            .map(|mut r| {
                r.resize(w, '.');
                r
            })
            .collect();
        Some(Self { rows })
    }

    /// A maze carved from `seed`: corridors two cells wide with some loops, walled round.
    pub fn carve(seed: u64, cells: usize) -> Self {
        let n = cells.clamp(5, 25) | 1; // odd so walls and passages alternate
        let mut rows = vec![vec!['#'; n]; n];
        let mut rng = seed ^ 0x5eed;
        let mut next = move |m: usize| {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((rng >> 33) as usize) % m.max(1)
        };
        let mut stack = vec![(1usize, 1usize)];
        rows[1][1] = '.';
        while let Some(&(x, y)) = stack.last() {
            let mut dirs: Vec<(isize, isize)> = vec![(2, 0), (-2, 0), (0, 2), (0, -2)];
            for i in (1..dirs.len()).rev() {
                dirs.swap(i, next(i + 1));
            }
            let mut moved = false;
            for (dx, dy) in dirs {
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if nx > 0 && ny > 0 && (nx as usize) < n - 1 && (ny as usize) < n - 1 {
                    let (nx, ny) = (nx as usize, ny as usize);
                    if rows[ny][nx] == '#' {
                        rows[(y + ny) / 2][(x + nx) / 2] = '.';
                        rows[ny][nx] = '.';
                        stack.push((nx, ny));
                        moved = true;
                        break;
                    }
                }
            }
            if !moved {
                stack.pop();
            }
        }
        // Knock out some walls so it isn't a perfect maze: loops make chases survivable.
        for _ in 0..n {
            let (x, y) = (1 + next(n - 2), 1 + next(n - 2));
            rows[y][x] = '.';
        }
        rows[1][1] = 'P';
        Self { rows }
    }

    pub fn width(&self) -> usize {
        self.rows.first().map_or(0, |r| r.len())
    }

    /// Centre of a cell in metres, with the map centred on the origin.
    pub fn centre(&self, x: usize, y: usize) -> DVec3 {
        let ox = self.width() as f64 * CELL / 2.0;
        let oy = self.rows.len() as f64 * CELL / 2.0;
        DVec3::new(
            x as f64 * CELL - ox + CELL / 2.0,
            y as f64 * CELL - oy + CELL / 2.0,
            0.0,
        )
    }

    pub fn walls(&self) -> Vec<DVec3> {
        self.cells(|c| c == '#')
    }

    pub fn floors(&self) -> Vec<DVec3> {
        self.cells(|c| c != '#')
    }

    pub fn start(&self) -> Option<DVec3> {
        self.cells(|c| c == 'P').first().copied()
    }

    /// Cells marked for kind `k`.
    pub fn marks(&self, k: usize) -> Vec<DVec3> {
        let want = char::from_digit(k as u32, 10).unwrap_or('?');
        self.cells(|c| c == want)
    }

    fn cells(&self, f: impl Fn(char) -> bool) -> Vec<DVec3> {
        let mut out = Vec::new();
        for (y, row) in self.rows.iter().enumerate() {
            for (x, c) in row.iter().enumerate() {
                if f(*c) {
                    out.push(self.centre(x, y));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_carved_maze_is_walled_and_connected() {
        let m = Map::carve(7, 11);
        assert!(m.rows[0].iter().all(|c| *c == '#'));
        assert!(m.start().is_some());
        // Flood fill from the start reaches every floor cell.
        let (w, h) = (m.width(), m.rows.len());
        let mut seen = vec![vec![false; w]; h];
        let mut todo = vec![(1usize, 1usize)];
        while let Some((x, y)) = todo.pop() {
            if seen[y][x] || m.rows[y][x] == '#' {
                continue;
            }
            seen[y][x] = true;
            todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        for (y, row) in m.rows.iter().enumerate() {
            for (x, c) in row.iter().enumerate() {
                assert!(*c == '#' || seen[y][x], "unreachable floor at {x},{y}");
            }
        }
    }

    #[test]
    fn text_maps_read_marks() {
        let m = Map::parse("#####\n#P.0#\n#.1.#\n#####").unwrap();
        assert_eq!(m.marks(0).len(), 1);
        assert_eq!(m.marks(1).len(), 1);
        assert_eq!(m.walls().len(), 14);
    }
}
