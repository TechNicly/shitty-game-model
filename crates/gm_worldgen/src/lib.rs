//! Procedural worlds from recipes.
//!
//! A world's solid content is never stored: it's a [`Recipe`] (which generator, which seed)
//! that regenerates exactly the same content anywhere. That's the plan's compression idea in
//! its simplest form: a whole block world is eight bytes, and a visitor rebuilds it locally
//! from the recipe instead of downloading it.
//!
//! Generated [`Content`] is renderer-agnostic: it provides collision (as a
//! [`gm_physics::Collider`]), a face list for 3D views, and a side-on slice for 2D views.
//! Coordinates are metres from the origin with z up.

pub mod noise;

use glam::DVec3;
use gm_physics::{Collider, Contact};
use noise::{fbm, Rng};

/// Which generator builds a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    /// Nothing but the laws.
    #[default]
    Empty,
    /// Columns of blocks over rolling terrain.
    Blocks,
    /// Smooth procedural hills and valleys.
    Hills,
    /// A field of floating asteroids.
    Asteroids,
    /// A grid of buildings around a central plaza.
    City,
}

impl Kind {
    /// Every generator.
    pub const ALL: [Kind; 5] = [
        Kind::Empty,
        Kind::Blocks,
        Kind::Hills,
        Kind::Asteroids,
        Kind::City,
    ];

    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Empty => "empty",
            Kind::Blocks => "block world",
            Kind::Hills => "rolling hills",
            Kind::Asteroids => "asteroid field",
            Kind::City => "city",
        }
    }

    /// One plain sentence about what you get.
    pub fn hint(self) -> &'static str {
        match self {
            Kind::Empty => "an empty world: just the laws and some floating rocks",
            Kind::Blocks => "stacked blocks over rolling ground you can land on and bump into",
            Kind::Hills => "smooth hills and valleys made from noise",
            Kind::Asteroids => "big floating rocks to weave between",
            Kind::City => "streets and towers around a central plaza",
        }
    }

    /// Wire id.
    pub fn id(self) -> u8 {
        match self {
            Kind::Empty => 0,
            Kind::Blocks => 1,
            Kind::Hills => 2,
            Kind::Asteroids => 3,
            Kind::City => 4,
        }
    }

    /// From a wire id; unknown ids become [`Kind::Empty`].
    pub fn from_id(id: u8) -> Kind {
        Kind::ALL
            .into_iter()
            .find(|k| k.id() == id)
            .unwrap_or_default()
    }

    /// Traits that suit this generator, used when a description doesn't say otherwise.
    pub fn suggested_traits(self) -> &'static [&'static str] {
        match self {
            Kind::Empty => &[],
            Kind::Blocks => &["3d", "gravity", "arcade", "sticky"],
            Kind::Hills => &["3d", "low-g", "drifty"],
            Kind::Asteroids => &["3d", "zero-g", "drifty", "fast"],
            Kind::City => &["3d", "gravity", "arcade", "fast"],
        }
    }
}

/// Everything needed to rebuild a world's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Recipe {
    /// Which generator.
    pub kind: Kind,
    /// Which variation.
    pub seed: u32,
}

/// One face of the world mesh, for 3D views. Triangles repeat their last vertex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    /// Corners in order, metres from the origin.
    pub v: [DVec3; 4],
    /// Outward normal.
    pub normal: DVec3,
    /// Base colour.
    pub color: [u8; 3],
}

/// A shape in the side-on slice (x right, height up) used by 2D views.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape2D {
    /// A convex quad.
    Quad([[f64; 2]; 4], [u8; 3]),
    /// A circle: centre, radius, colour.
    Circle([f64; 2], f64, [u8; 3]),
}

#[derive(Clone, Debug)]
struct Heightfield {
    origin: [f64; 2],
    spacing: f64,
    n: usize,
    heights: Vec<f64>,
}

impl Heightfield {
    fn at(&self, i: usize, j: usize) -> f64 {
        self.heights[j * self.n + i]
    }

    fn point(&self, i: usize, j: usize) -> DVec3 {
        DVec3::new(
            self.origin[0] + i as f64 * self.spacing,
            self.origin[1] + j as f64 * self.spacing,
            self.at(i, j),
        )
    }

    fn height(&self, x: f64, y: f64) -> Option<f64> {
        let fx = (x - self.origin[0]) / self.spacing;
        let fy = (y - self.origin[1]) / self.spacing;
        let max = (self.n - 1) as f64;
        if !(0.0..max).contains(&fx) || !(0.0..max).contains(&fy) {
            return None;
        }
        let (i, j) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - i as f64, fy - j as f64);
        let a = self.at(i, j) + (self.at(i + 1, j) - self.at(i, j)) * tx;
        let b = self.at(i, j + 1) + (self.at(i + 1, j + 1) - self.at(i, j + 1)) * tx;
        Some(a + (b - a) * ty)
    }

    fn normal(&self, x: f64, y: f64) -> DVec3 {
        let e = self.spacing * 0.5;
        let h = |dx: f64, dy: f64| self.height(x + dx, y + dy).unwrap_or(0.0);
        DVec3::new(h(-e, 0.0) - h(e, 0.0), h(0.0, -e) - h(0.0, e), 2.0 * e).normalize()
    }
}

#[derive(Clone, Debug)]
struct Columns {
    origin: [f64; 2],
    cell: f64,
    block: f64,
    n: usize,
    heights: Vec<u8>,
}

impl Columns {
    fn h(&self, i: isize, j: isize) -> u8 {
        if i < 0 || j < 0 || i >= self.n as isize || j >= self.n as isize {
            0
        } else {
            self.heights[j as usize * self.n + i as usize]
        }
    }

    fn top(&self, i: isize, j: isize) -> f64 {
        self.h(i, j) as f64 * self.block
    }

    fn bounds(&self, i: isize, j: isize) -> (DVec3, DVec3) {
        let x = self.origin[0] + i as f64 * self.cell;
        let y = self.origin[1] + j as f64 * self.cell;
        (
            DVec3::new(x, y, 0.0),
            DVec3::new(x + self.cell, y + self.cell, self.top(i, j)),
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Building {
    min: DVec3,
    max: DVec3,
    shade: u8,
}

#[derive(Clone, Copy, Debug)]
struct Rock {
    center: DVec3,
    radius: f64,
}

/// A generated world's solid content.
#[derive(Clone, Debug)]
pub struct Content {
    /// The recipe this came from.
    pub recipe: Recipe,
    /// Where a ship should appear.
    pub spawn: DVec3,
    /// Mesh for 3D views.
    pub faces: Vec<Face>,
    /// Side-on slice at y = 0 for 2D views.
    pub slice: Vec<Shape2D>,
    terrain: Option<Heightfield>,
    columns: Option<Columns>,
    buildings: Vec<Building>,
    rocks: Vec<Rock>,
}

/// Pushes a sphere out of a box. Returns the new centre and the surface normal.
fn push_box(p: DVec3, r: f64, min: DVec3, max: DVec3) -> Option<(DVec3, DVec3)> {
    let c = p.clamp(min, max);
    let d = p - c;
    let dist = d.length();
    if dist >= r {
        return None;
    }
    if dist > 1e-9 {
        let n = d / dist;
        return Some((c + n * r, n));
    }
    // Centre inside: everything here stands on the ground, so climb out of the top. That
    // never pushes anything underground or ping-pongs between neighbouring blocks.
    Some((DVec3::new(p.x, p.y, max.z + r), DVec3::Z))
}

impl Collider for Content {
    fn resolve(&self, p0: DVec3, r: f64) -> Option<Contact> {
        if !p0.is_finite() {
            return None;
        }
        let mut p = p0;
        let mut normal = None;
        // A few passes settle corners where two shapes meet.
        for _ in 0..3 {
            let mut moved = false;
            if let Some(t) = &self.terrain {
                if let Some(h) = t.height(p.x, p.y) {
                    if p.z - r < h {
                        p.z = h + r;
                        normal = Some(t.normal(p.x, p.y));
                        moved = true;
                    }
                }
            }
            if let Some(c) = &self.columns {
                let lo = |v: f64, o: f64| ((v - r - o) / c.cell).floor() as isize;
                let hi = |v: f64, o: f64| ((v + r - o) / c.cell).floor() as isize;
                for j in lo(p.y, c.origin[1])..=hi(p.y, c.origin[1]) {
                    for i in lo(p.x, c.origin[0])..=hi(p.x, c.origin[0]) {
                        if c.h(i, j) == 0 {
                            continue;
                        }
                        let (min, max) = c.bounds(i, j);
                        if let Some((np, n)) = push_box(p, r, min, max) {
                            p = np;
                            normal = Some(n);
                            moved = true;
                        }
                    }
                }
            }
            for b in &self.buildings {
                if let Some((np, n)) = push_box(p, r, b.min, b.max) {
                    p = np;
                    normal = Some(n);
                    moved = true;
                }
            }
            for rock in &self.rocks {
                let d = p - rock.center;
                let reach = rock.radius + r;
                if d.length_squared() < reach * reach {
                    let n = if d.length() > 1e-9 {
                        d.normalize()
                    } else {
                        DVec3::Z
                    };
                    p = rock.center + n * reach;
                    normal = Some(n);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        normal.map(|n| Contact {
            position: p,
            normal: n,
        })
    }
}

impl Content {
    /// Height of the highest solid surface under (x, y), if any.
    pub fn height_at(&self, x: f64, y: f64) -> Option<f64> {
        let mut best: Option<f64> = None;
        let mut take = |h: f64| best = Some(best.map_or(h, |b: f64| b.max(h)));
        if let Some(t) = &self.terrain {
            if let Some(h) = t.height(x, y) {
                take(h);
            }
        }
        if let Some(c) = &self.columns {
            let i = ((x - c.origin[0]) / c.cell).floor() as isize;
            let j = ((y - c.origin[1]) / c.cell).floor() as isize;
            if c.h(i, j) > 0 {
                take(c.top(i, j));
            }
        }
        for b in &self.buildings {
            if (b.min.x..=b.max.x).contains(&x) && (b.min.y..=b.max.y).contains(&y) {
                take(b.max.z);
            }
        }
        best
    }

    /// A short description, such as "block world · seed 7".
    pub fn describe(&self) -> String {
        if self.recipe.kind == Kind::Empty {
            "empty".to_string()
        } else {
            format!("{} · seed {}", self.recipe.kind.label(), self.recipe.seed)
        }
    }
}

fn shade(c: [u8; 3], f: f64) -> [u8; 3] {
    [
        (c[0] as f64 * f).clamp(0.0, 255.0) as u8,
        (c[1] as f64 * f).clamp(0.0, 255.0) as u8,
        (c[2] as f64 * f).clamp(0.0, 255.0) as u8,
    ]
}

fn quad(v: [DVec3; 4], color: [u8; 3]) -> Face {
    let normal = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
    Face { v, normal, color }
}

const GRASS: [u8; 3] = [86, 150, 70];
const DIRT: [u8; 3] = [125, 90, 58];
const STONE: [u8; 3] = [128, 124, 118];
const SNOW: [u8; 3] = [232, 236, 240];

fn ground_color(h: f64, max: f64) -> [u8; 3] {
    let t = h / max.max(1.0);
    if t > 0.85 {
        SNOW
    } else if t > 0.6 {
        STONE
    } else {
        shade(GRASS, 0.85 + t * 0.4)
    }
}

/// Builds the content for a recipe. Same recipe, same content, on every machine.
pub fn generate(recipe: Recipe) -> Content {
    let mut c = Content {
        recipe,
        spawn: DVec3::new(0.0, 0.0, 6.0),
        faces: Vec::new(),
        slice: Vec::new(),
        terrain: None,
        columns: None,
        buildings: Vec::new(),
        rocks: Vec::new(),
    };
    let seed = recipe.seed;
    match recipe.kind {
        Kind::Empty => {}
        Kind::Blocks => {
            let (n, cell, block) = (48usize, 4.0, 4.0);
            let origin = [-(n as f64) * cell / 2.0, -(n as f64) * cell / 2.0];
            let mut heights = vec![0u8; n * n];
            for j in 0..n {
                for i in 0..n {
                    let x = origin[0] + (i as f64 + 0.5) * cell;
                    let y = origin[1] + (j as f64 + 0.5) * cell;
                    let v = fbm(seed, x * 0.018, y * 0.018, 4);
                    let mut h = 1 + ((v - 0.25).max(0.0) * 18.0) as u8;
                    // A flat landing pad around the origin.
                    if x.hypot(y) < 10.0 {
                        h = 2;
                    }
                    heights[j * n + i] = h.min(14);
                }
            }
            c.columns = Some(Columns {
                origin,
                cell,
                block,
                n,
                heights,
            });
        }
        Kind::Hills => {
            let (n, spacing) = (97usize, 8.0);
            let origin = [
                -(n as f64 - 1.0) * spacing / 2.0,
                -(n as f64 - 1.0) * spacing / 2.0,
            ];
            let mut heights = Vec::with_capacity(n * n);
            for j in 0..n {
                for i in 0..n {
                    let x = origin[0] + i as f64 * spacing;
                    let y = origin[1] + j as f64 * spacing;
                    let base = fbm(seed, x * 0.004, y * 0.004, 5);
                    let ridge =
                        1.0 - (fbm(seed ^ 0xA5A5, x * 0.008, y * 0.008, 3) * 2.0 - 1.0).abs();
                    let mut h = (base * 0.75 + ridge * 0.25 - 0.3).max(0.0) * 140.0;
                    // Ease the land down near the origin so ships start in a valley.
                    let d = x.hypot(y);
                    if d < 60.0 {
                        h *= d / 60.0;
                    }
                    heights.push(h);
                }
            }
            c.terrain = Some(Heightfield {
                origin,
                spacing,
                n,
                heights,
            });
        }
        Kind::Asteroids => {
            let mut rng = Rng::new(seed, 3);
            while c.rocks.len() < 90 {
                let center = DVec3::new(
                    rng.range(-700.0, 700.0),
                    rng.range(-700.0, 700.0),
                    rng.range(-250.0, 250.0),
                );
                let radius = 3.0 + rng.unit().powi(3) * 30.0;
                if center.length() < 40.0 + radius {
                    continue;
                }
                c.rocks.push(Rock { center, radius });
            }
        }
        Kind::City => {
            let mut rng = Rng::new(seed, 4);
            let (lots, spacing) = (12i32, 36.0);
            for gj in -lots / 2..lots / 2 {
                for gi in -lots / 2..lots / 2 {
                    let cx = (gi as f64 + 0.5) * spacing;
                    let cy = (gj as f64 + 0.5) * spacing;
                    if cx.hypot(cy) < 45.0 {
                        continue; // central plaza
                    }
                    let w = rng.range(14.0, 26.0);
                    let d = rng.range(14.0, 26.0);
                    let tall = fbm(seed, cx * 0.01, cy * 0.01, 3);
                    let h = 8.0 + tall.powi(2) * 150.0 * rng.range(0.6, 1.0);
                    c.buildings.push(Building {
                        min: DVec3::new(cx - w / 2.0, cy - d / 2.0, 0.0),
                        max: DVec3::new(cx + w / 2.0, cy + d / 2.0, h),
                        shade: (rng.unit() * 60.0) as u8,
                    });
                }
            }
        }
    }
    c.spawn.z = c.height_at(0.0, 0.0).unwrap_or(0.0) + 6.0;
    build_faces(&mut c);
    build_slice(&mut c);
    c
}

fn build_faces(c: &mut Content) {
    let mut faces = Vec::new();
    if let Some(t) = &c.terrain {
        let max = t.heights.iter().cloned().fold(1.0, f64::max);
        let stride = 2;
        let mut j = 0;
        while j + stride < t.n {
            let mut i = 0;
            while i + stride < t.n {
                let v = [
                    t.point(i, j),
                    t.point(i + stride, j),
                    t.point(i + stride, j + stride),
                    t.point(i, j + stride),
                ];
                let avg = v.iter().map(|p| p.z).sum::<f64>() / 4.0;
                faces.push(quad(v, ground_color(avg, max)));
                i += stride;
            }
            j += stride;
        }
    }
    if let Some(col) = &c.columns {
        let n = col.n as isize;
        for j in 0..n {
            for i in 0..n {
                let h = col.h(i, j);
                if h == 0 {
                    continue;
                }
                let (min, max) = col.bounds(i, j);
                let top_color = if h >= 11 {
                    SNOW
                } else if h >= 8 {
                    STONE
                } else {
                    GRASS
                };
                let z = max.z;
                faces.push(quad(
                    [
                        DVec3::new(min.x, min.y, z),
                        DVec3::new(max.x, min.y, z),
                        DVec3::new(max.x, max.y, z),
                        DVec3::new(min.x, max.y, z),
                    ],
                    shade(top_color, 0.92 + (h % 2) as f64 * 0.08),
                ));
                let side_color = if h >= 8 { STONE } else { DIRT };
                // Sides only where the neighbour is lower: one quad per exposed span.
                let sides = [
                    (
                        i,
                        j - 1,
                        [DVec3::new(min.x, min.y, 0.0), DVec3::new(max.x, min.y, 0.0)],
                    ),
                    (
                        i + 1,
                        j,
                        [DVec3::new(max.x, min.y, 0.0), DVec3::new(max.x, max.y, 0.0)],
                    ),
                    (
                        i,
                        j + 1,
                        [DVec3::new(max.x, max.y, 0.0), DVec3::new(min.x, max.y, 0.0)],
                    ),
                    (
                        i - 1,
                        j,
                        [DVec3::new(min.x, max.y, 0.0), DVec3::new(min.x, min.y, 0.0)],
                    ),
                ];
                for (ni, nj, [a, b]) in sides {
                    let low = col.top(ni, nj);
                    if low >= z {
                        continue;
                    }
                    faces.push(quad(
                        [
                            DVec3::new(a.x, a.y, low),
                            DVec3::new(b.x, b.y, low),
                            DVec3::new(b.x, b.y, z),
                            DVec3::new(a.x, a.y, z),
                        ],
                        side_color,
                    ));
                }
            }
        }
    }
    for b in &c.buildings {
        let base = [120 + b.shade, 124 + b.shade, 132 + b.shade];
        let (lo, hi) = (b.min, b.max);
        let corners = [
            DVec3::new(lo.x, lo.y, 0.0),
            DVec3::new(hi.x, lo.y, 0.0),
            DVec3::new(hi.x, hi.y, 0.0),
            DVec3::new(lo.x, hi.y, 0.0),
        ];
        for k in 0..4 {
            let a = corners[k];
            let bb = corners[(k + 1) % 4];
            faces.push(quad(
                [
                    a,
                    bb,
                    DVec3::new(bb.x, bb.y, hi.z),
                    DVec3::new(a.x, a.y, hi.z),
                ],
                base,
            ));
        }
        faces.push(quad(
            [
                DVec3::new(lo.x, lo.y, hi.z),
                DVec3::new(hi.x, lo.y, hi.z),
                DVec3::new(hi.x, hi.y, hi.z),
                DVec3::new(lo.x, hi.y, hi.z),
            ],
            shade(base, 0.8),
        ));
    }
    for r in &c.rocks {
        let p = |d: DVec3| r.center + d * r.radius;
        let (px, nx, py, ny, pz, nz) = (
            p(DVec3::X),
            p(DVec3::NEG_X),
            p(DVec3::Y),
            p(DVec3::NEG_Y),
            p(DVec3::Z),
            p(DVec3::NEG_Z),
        );
        let color = [118, 104, 92];
        for (a, b, top) in [
            (px, py, pz),
            (py, nx, pz),
            (nx, ny, pz),
            (ny, px, pz),
            (py, px, nz),
            (nx, py, nz),
            (ny, nx, nz),
            (px, ny, nz),
        ] {
            faces.push(quad([a, b, top, top], color));
        }
    }
    c.faces = faces;
}

fn build_slice(c: &mut Content) {
    let mut s = Vec::new();
    let bottom = -60.0;
    if let Some(t) = &c.terrain {
        let x0 = t.origin[0];
        let x1 = x0 + (t.n - 1) as f64 * t.spacing;
        let max = t.heights.iter().cloned().fold(1.0, f64::max);
        let step = t.spacing;
        let mut x = x0;
        while x + step < x1 {
            let (h0, h1) = (
                t.height(x, 0.0).unwrap_or(0.0),
                t.height(x + step, 0.0).unwrap_or(0.0),
            );
            s.push(Shape2D::Quad(
                [[x, h0], [x + step, h1], [x + step, bottom], [x, bottom]],
                ground_color((h0 + h1) / 2.0, max),
            ));
            x += step;
        }
    }
    if let Some(col) = &c.columns {
        let j = ((0.0 - col.origin[1]) / col.cell).floor() as isize;
        for i in 0..col.n as isize {
            let h = col.h(i, j);
            if h == 0 {
                continue;
            }
            let (min, max) = col.bounds(i, j);
            let color = if h >= 8 { STONE } else { GRASS };
            s.push(Shape2D::Quad(
                [
                    [min.x, max.z],
                    [max.x, max.z],
                    [max.x, bottom],
                    [min.x, bottom],
                ],
                color,
            ));
        }
    }
    for b in &c.buildings {
        if b.min.y <= 0.0 && b.max.y >= 0.0 {
            s.push(Shape2D::Quad(
                [
                    [b.min.x, b.max.z],
                    [b.max.x, b.max.z],
                    [b.max.x, 0.0],
                    [b.min.x, 0.0],
                ],
                [120 + b.shade, 124 + b.shade, 132 + b.shade],
            ));
        }
    }
    for r in &c.rocks {
        if r.center.y.abs() < r.radius {
            let rr = (r.radius * r.radius - r.center.y * r.center.y).sqrt();
            s.push(Shape2D::Circle(
                [r.center.x, r.center.z],
                rr,
                [118, 104, 92],
            ));
        }
    }
    c.slice = s;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_recipes() -> Vec<Recipe> {
        Kind::ALL
            .into_iter()
            .flat_map(|kind| [1, 2, 99].map(|seed| Recipe { kind, seed }))
            .collect()
    }

    #[test]
    fn same_recipe_same_world() {
        for r in all_recipes() {
            let (a, b) = (generate(r), generate(r));
            assert_eq!(a.faces, b.faces, "{r:?}");
            assert_eq!(a.slice, b.slice, "{r:?}");
            assert_eq!(a.spawn, b.spawn);
        }
        let a = generate(Recipe {
            kind: Kind::Blocks,
            seed: 1,
        });
        let b = generate(Recipe {
            kind: Kind::Blocks,
            seed: 2,
        });
        assert_ne!(a.faces, b.faces, "different seeds should differ");
    }

    #[test]
    fn every_generator_makes_something_except_empty() {
        for kind in Kind::ALL {
            let c = generate(Recipe { kind, seed: 5 });
            assert_eq!(c.faces.is_empty(), kind == Kind::Empty, "{kind:?}");
            assert!(
                c.faces.len() < 12_000,
                "{kind:?} has {} faces",
                c.faces.len()
            );
            assert!(c.spawn.is_finite());
        }
    }

    #[test]
    fn spawn_is_clear_of_solid_geometry() {
        for r in all_recipes() {
            let c = generate(r);
            assert!(
                c.resolve(c.spawn, 3.0).is_none(),
                "{r:?} spawns inside something"
            );
        }
    }

    #[test]
    fn spheres_get_pushed_out() {
        let c = generate(Recipe {
            kind: Kind::Blocks,
            seed: 1,
        });
        // Deep inside the ground at the origin pad.
        let contact = c.resolve(DVec3::new(0.0, 0.0, 1.0), 2.0).unwrap();
        assert!(contact.position.z >= 8.0 + 2.0 - 1e-6, "{contact:?}");
        assert!(c.resolve(contact.position, 2.0).is_none());

        let city = generate(Recipe {
            kind: Kind::City,
            seed: 1,
        });
        let tower = city.buildings[0];
        let inside = (tower.min + tower.max) / 2.0;
        let out = city.resolve(inside, 2.0).unwrap();
        assert!(city.resolve(out.position, 1.9).is_none());
    }

    #[test]
    fn wire_ids_round_trip() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_id(k.id()), k);
        }
        assert_eq!(Kind::from_id(200), Kind::Empty);
    }

    #[test]
    fn two_d_slice_matches_collision() {
        let c = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        assert!(!c.slice.is_empty());
        let h = c.height_at(100.0, 0.0).unwrap();
        // A sphere just below the surface at y = 0 is pushed up to it.
        let contact = c.resolve(DVec3::new(100.0, 0.0, h - 1.0), 2.0).unwrap();
        assert!(contact.position.z > h);
    }
}
