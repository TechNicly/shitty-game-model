//! Procedural worlds from recipes, endless and streamed.
//!
//! A world's solid content is never stored: it's a [`Recipe`] (which generator, which seed)
//! that regenerates exactly the same content anywhere. Every generator is an endless,
//! deterministic function of position, so:
//!
//! - collision and heights are computed exactly, on demand, from the very first frame;
//! - visuals are built in [`CHUNK`]-sized pieces at two levels of detail, on background threads,
//!   nearest first (see [`stream`]), and get better the longer you stay;
//! - multiplayer visitors receive the eight-byte recipe and rebuild everything locally.
//!
//! Coordinates are metres from the origin with z up. 2D worlds are the slice at y = 0.

pub mod noise;
pub mod stream;

use glam::DVec3;
use gm_physics::{Collider, Contact};
use noise::{fbm, Rng};

/// Side of one streamed chunk in metres.
pub const CHUNK: f64 = 64.0;
/// Detail levels: 0 is coarse and quick, 1 is full detail.
pub const MAX_LOD: u8 = 1;

/// Which generator builds a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    /// Nothing but the laws.
    #[default]
    Empty,
    /// Columns of blocks over rolling ground.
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
            Kind::Blocks => "endless stacked blocks you can land on and bump into",
            Kind::Hills => "endless smooth hills and valleys made from noise",
            Kind::Asteroids => "an endless field of big floating rocks to weave between",
            Kind::City => "endless streets and towers around a central plaza",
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

/// One face of a world mesh, for 3D views. Triangles repeat their last vertex.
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct Building {
    min: DVec3,
    max: DVec3,
    shade: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rock {
    center: DVec3,
    radius: f64,
}

const BLOCK: f64 = 4.0;
const LOT: f64 = 36.0;
const ROCK_CELL: f64 = 160.0;
const ROCK_LAYERS: std::ops::RangeInclusive<i64> = -2..=1;
const HILL_MAX: f64 = 100.0;

/// A world's content: an endless, deterministic function of its recipe.
#[derive(Clone, Debug)]
pub struct Content {
    /// The recipe this came from.
    pub recipe: Recipe,
    /// Where a ship should appear.
    pub spawn: DVec3,
}

/// Pushes a sphere out of a box standing on the ground. Returns the new centre and normal.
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
    // Centre inside: climb out of the top. That never pushes anything underground or
    // ping-pongs between neighbouring blocks.
    Some((DVec3::new(p.x, p.y, max.z + r), DVec3::Z))
}

fn lot_stream(i: i64, j: i64) -> u64 {
    (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
}

impl Content {
    fn seed(&self) -> u32 {
        self.recipe.seed
    }

    /// Height of the block column with index (i, j), in blocks.
    fn column(&self, i: i64, j: i64) -> u8 {
        let x = (i as f64 + 0.5) * BLOCK;
        let y = (j as f64 + 0.5) * BLOCK;
        if x.hypot(y) < 10.0 {
            return 2; // a flat landing pad at the origin
        }
        let v = fbm(self.seed(), x * 0.018, y * 0.018, 4);
        (1 + ((v - 0.25).max(0.0) * 18.0) as u8).min(14)
    }

    fn column_bounds(&self, i: i64, j: i64) -> (DVec3, DVec3) {
        let (x, y) = (i as f64 * BLOCK, j as f64 * BLOCK);
        (
            DVec3::new(x, y, 0.0),
            DVec3::new(x + BLOCK, y + BLOCK, self.column(i, j) as f64 * BLOCK),
        )
    }

    /// Hill height at (x, y).
    fn hill(&self, x: f64, y: f64) -> f64 {
        let s = self.seed();
        let base = fbm(s, x * 0.004, y * 0.004, 5);
        let ridge = 1.0 - (fbm(s ^ 0xA5A5, x * 0.008, y * 0.008, 3) * 2.0 - 1.0).abs();
        let mut h = (base * 0.75 + ridge * 0.25 - 0.3).max(0.0) * 140.0;
        let d = x.hypot(y);
        if d < 60.0 {
            h *= d / 60.0; // start in a valley
        }
        h
    }

    fn hill_normal(&self, x: f64, y: f64) -> DVec3 {
        let e = 2.0;
        DVec3::new(
            self.hill(x - e, y) - self.hill(x + e, y),
            self.hill(x, y - e) - self.hill(x, y + e),
            2.0 * e,
        )
        .normalize()
    }

    /// The building on lot (i, j), if there is one.
    fn building(&self, i: i64, j: i64) -> Option<Building> {
        let cx = (i as f64 + 0.5) * LOT;
        let cy = (j as f64 + 0.5) * LOT;
        if cx.hypot(cy) < 45.0 {
            return None; // central plaza
        }
        let mut rng = Rng::new(self.seed(), lot_stream(i, j));
        if rng.unit() < 0.08 {
            return None; // a small park
        }
        let w = rng.range(14.0, 26.0);
        let d = rng.range(14.0, 26.0);
        let tall = fbm(self.seed(), cx * 0.01, cy * 0.01, 3);
        let h = 8.0 + tall.powi(2) * 150.0 * rng.range(0.6, 1.0);
        Some(Building {
            min: DVec3::new(cx - w / 2.0, cy - d / 2.0, 0.0),
            max: DVec3::new(cx + w / 2.0, cy + d / 2.0, h),
            shade: (rng.unit() * 60.0) as u8,
        })
    }

    /// The rocks whose centres fall in 3D cell (i, j, k).
    fn rocks_in(&self, i: i64, j: i64, k: i64) -> Vec<Rock> {
        if !ROCK_LAYERS.contains(&k) {
            return Vec::new();
        }
        let mut rng = Rng::new(
            self.seed(),
            lot_stream(i, j) ^ (k as u64).wrapping_mul(0x5851_F42D),
        );
        let count = (rng.unit() * 3.2) as usize;
        let origin = DVec3::new(i as f64, j as f64, k as f64) * ROCK_CELL;
        (0..count)
            .filter_map(|_| {
                let center = origin + DVec3::new(rng.unit(), rng.unit(), rng.unit()) * ROCK_CELL;
                let radius = 3.0 + rng.unit().powi(3) * 30.0;
                (center.length() >= 40.0 + radius).then_some(Rock { center, radius })
            })
            .collect()
    }

    fn cell(v: f64, size: f64) -> i64 {
        (v / size).floor() as i64
    }

    /// Height of the highest solid surface under (x, y), if any.
    pub fn height_at(&self, x: f64, y: f64) -> Option<f64> {
        match self.recipe.kind {
            Kind::Empty | Kind::Asteroids => None,
            Kind::Hills => Some(self.hill(x, y)),
            Kind::Blocks => {
                let (i, j) = (Self::cell(x, BLOCK), Self::cell(y, BLOCK));
                Some(self.column(i, j) as f64 * BLOCK)
            }
            Kind::City => {
                let (i, j) = (Self::cell(x, LOT), Self::cell(y, LOT));
                let b = self.building(i, j)?;
                ((b.min.x..=b.max.x).contains(&x) && (b.min.y..=b.max.y).contains(&y))
                    .then_some(b.max.z)
            }
        }
    }

    /// A short description, such as "block world · seed 7".
    pub fn describe(&self) -> String {
        if self.recipe.kind == Kind::Empty {
            "empty".to_string()
        } else {
            format!("{} · seed {}", self.recipe.kind.label(), self.recipe.seed)
        }
    }

    /// The mesh for chunk (cx, cy) at a level of detail (0 coarse, 1 full).
    pub fn chunk_faces(&self, cx: i32, cy: i32, lod: u8) -> Vec<Face> {
        let x0 = cx as f64 * CHUNK;
        let y0 = cy as f64 * CHUNK;
        let mut faces = Vec::new();
        match self.recipe.kind {
            Kind::Empty => {}
            Kind::Hills => {
                let step = if lod >= 1 { 8.0 } else { 32.0 };
                let n = (CHUNK / step) as i32;
                let p = |i: i32, j: i32| {
                    let (x, y) = (x0 + i as f64 * step, y0 + j as f64 * step);
                    DVec3::new(x, y, self.hill(x, y))
                };
                for j in 0..n {
                    for i in 0..n {
                        let v = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
                        let avg = v.iter().map(|q| q.z).sum::<f64>() / 4.0;
                        faces.push(quad(v, ground_color(avg, HILL_MAX)));
                    }
                }
            }
            Kind::Blocks => {
                // Full detail: every 4 m column. Coarse: 16 m columns at the tallest height.
                let group: i64 = if lod >= 1 { 1 } else { 4 };
                let size = BLOCK * group as f64;
                let base_i = Self::cell(x0, BLOCK);
                let base_j = Self::cell(y0, BLOCK);
                let n = (CHUNK / size) as i64;
                let top = |gi: i64, gj: i64| -> u8 {
                    let mut h = 0;
                    for dj in 0..group {
                        for di in 0..group {
                            h = h.max(self.column(gi * group + di, gj * group + dj));
                        }
                    }
                    h
                };
                let (gi0, gj0) = (base_i / group, base_j / group);
                for gj in gj0..gj0 + n {
                    for gi in gi0..gi0 + n {
                        let h = top(gi, gj);
                        column_faces(
                            &mut faces,
                            gi as f64 * size,
                            gj as f64 * size,
                            size,
                            h,
                            [
                                top(gi, gj - 1),
                                top(gi + 1, gj),
                                top(gi, gj + 1),
                                top(gi - 1, gj),
                            ],
                        );
                    }
                }
            }
            Kind::City => {
                for j in Self::cell(y0, LOT)..=Self::cell(y0 + CHUNK, LOT) {
                    for i in Self::cell(x0, LOT)..=Self::cell(x0 + CHUNK, LOT) {
                        let center = ((i as f64 + 0.5) * LOT, (j as f64 + 0.5) * LOT);
                        let mine = (x0..x0 + CHUNK).contains(&center.0)
                            && (y0..y0 + CHUNK).contains(&center.1);
                        if let (true, Some(b)) = (mine, self.building(i, j)) {
                            building_faces(&mut faces, &b);
                        }
                    }
                }
            }
            Kind::Asteroids => {
                for k in ROCK_LAYERS {
                    for j in Self::cell(y0, ROCK_CELL)..=Self::cell(y0 + CHUNK, ROCK_CELL) {
                        for i in Self::cell(x0, ROCK_CELL)..=Self::cell(x0 + CHUNK, ROCK_CELL) {
                            for r in self.rocks_in(i, j, k) {
                                if (x0..x0 + CHUNK).contains(&r.center.x)
                                    && (y0..y0 + CHUNK).contains(&r.center.y)
                                {
                                    rock_faces(&mut faces, &r, lod);
                                }
                            }
                        }
                    }
                }
            }
        }
        faces
    }

    /// The side-on slice at y = 0 between x0 and x1, for 2D views.
    pub fn slice(&self, x0: f64, x1: f64) -> Vec<Shape2D> {
        let mut s = Vec::new();
        let bottom = -60.0;
        match self.recipe.kind {
            Kind::Empty => {}
            Kind::Hills => {
                let step = 4.0;
                let mut x = (x0 / step).floor() * step;
                while x < x1 {
                    let (h0, h1) = (self.hill(x, 0.0), self.hill(x + step, 0.0));
                    s.push(Shape2D::Quad(
                        [[x, h0], [x + step, h1], [x + step, bottom], [x, bottom]],
                        ground_color((h0 + h1) / 2.0, HILL_MAX),
                    ));
                    x += step;
                }
            }
            Kind::Blocks => {
                for i in Self::cell(x0, BLOCK)..=Self::cell(x1, BLOCK) {
                    let h = self.column(i, 0);
                    let (min, max) = self.column_bounds(i, 0);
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
            Kind::City => {
                for j in [-1, 0] {
                    for i in Self::cell(x0, LOT)..=Self::cell(x1, LOT) {
                        if let Some(b) = self.building(i, j) {
                            if b.min.y <= 0.0 && b.max.y >= 0.0 {
                                s.push(Shape2D::Quad(
                                    [
                                        [b.min.x, b.max.z],
                                        [b.max.x, b.max.z],
                                        [b.max.x, 0.0],
                                        [b.min.x, 0.0],
                                    ],
                                    building_color(&b),
                                ));
                            }
                        }
                    }
                }
            }
            Kind::Asteroids => {
                for k in ROCK_LAYERS {
                    for j in [-1, 0] {
                        for i in Self::cell(x0, ROCK_CELL)..=Self::cell(x1, ROCK_CELL) {
                            for r in self.rocks_in(i, j, k) {
                                if r.center.y.abs() < r.radius {
                                    let rr = (r.radius * r.radius - r.center.y * r.center.y).sqrt();
                                    s.push(Shape2D::Circle([r.center.x, r.center.z], rr, ROCK));
                                }
                            }
                        }
                    }
                }
            }
        }
        s
    }
}

impl Collider for Content {
    fn resolve(&self, p0: DVec3, r: f64) -> Option<Contact> {
        if !p0.is_finite() {
            return None;
        }
        let mut p = p0;
        let mut normal = None;
        for _ in 0..3 {
            let mut moved = false;
            match self.recipe.kind {
                Kind::Empty => {}
                Kind::Hills => {
                    let h = self.hill(p.x, p.y);
                    if p.z - r < h {
                        p.z = h + r;
                        normal = Some(self.hill_normal(p.x, p.y));
                        moved = true;
                    }
                }
                Kind::Blocks => {
                    for j in Self::cell(p.y - r, BLOCK)..=Self::cell(p.y + r, BLOCK) {
                        for i in Self::cell(p.x - r, BLOCK)..=Self::cell(p.x + r, BLOCK) {
                            let (min, max) = self.column_bounds(i, j);
                            if let Some((np, n)) = push_box(p, r, min, max) {
                                p = np;
                                normal = Some(n);
                                moved = true;
                            }
                        }
                    }
                }
                Kind::City => {
                    for j in Self::cell(p.y, LOT) - 1..=Self::cell(p.y, LOT) + 1 {
                        for i in Self::cell(p.x, LOT) - 1..=Self::cell(p.x, LOT) + 1 {
                            if let Some(b) = self.building(i, j) {
                                if let Some((np, n)) = push_box(p, r, b.min, b.max) {
                                    p = np;
                                    normal = Some(n);
                                    moved = true;
                                }
                            }
                        }
                    }
                }
                Kind::Asteroids => {
                    let (ci, cj, ck) = (
                        Self::cell(p.x, ROCK_CELL),
                        Self::cell(p.y, ROCK_CELL),
                        Self::cell(p.z, ROCK_CELL),
                    );
                    for k in ck - 1..=ck + 1 {
                        for j in cj - 1..=cj + 1 {
                            for i in ci - 1..=ci + 1 {
                                for rock in self.rocks_in(i, j, k) {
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
                            }
                        }
                    }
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

/// Builds a world's content. Same recipe, same world, on every machine. Cheap: the content is
/// computed lazily wherever it's needed.
pub fn generate(recipe: Recipe) -> Content {
    let mut c = Content {
        recipe,
        spawn: DVec3::ZERO,
    };
    c.spawn = DVec3::new(0.0, 0.0, c.height_at(0.0, 0.0).unwrap_or(0.0) + 6.0);
    c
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
const ROCK: [u8; 3] = [118, 104, 92];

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

fn building_color(b: &Building) -> [u8; 3] {
    [120 + b.shade, 124 + b.shade, 132 + b.shade]
}

/// A column of `h` blocks at (x, y) of width `size`, with sides only where neighbours
/// (south, east, north, west) are lower.
fn column_faces(faces: &mut Vec<Face>, x: f64, y: f64, size: f64, h: u8, nb: [u8; 4]) {
    if h == 0 {
        return;
    }
    let z = h as f64 * BLOCK;
    let (x1, y1) = (x + size, y + size);
    let top_color = if h >= 11 {
        SNOW
    } else if h >= 8 {
        STONE
    } else {
        GRASS
    };
    faces.push(quad(
        [
            DVec3::new(x, y, z),
            DVec3::new(x1, y, z),
            DVec3::new(x1, y1, z),
            DVec3::new(x, y1, z),
        ],
        shade(top_color, 0.92 + (h % 2) as f64 * 0.08),
    ));
    let side = if h >= 8 { STONE } else { DIRT };
    let edges = [
        ((x, y), (x1, y)),
        ((x1, y), (x1, y1)),
        ((x1, y1), (x, y1)),
        ((x, y1), (x, y)),
    ];
    for (k, ((ax, ay), (bx, by))) in edges.into_iter().enumerate() {
        let low = nb[k] as f64 * BLOCK;
        if low >= z {
            continue;
        }
        faces.push(quad(
            [
                DVec3::new(ax, ay, low),
                DVec3::new(bx, by, low),
                DVec3::new(bx, by, z),
                DVec3::new(ax, ay, z),
            ],
            side,
        ));
    }
}

fn building_faces(faces: &mut Vec<Face>, b: &Building) {
    let base = building_color(b);
    let (lo, hi) = (b.min, b.max);
    let c = [
        DVec3::new(lo.x, lo.y, 0.0),
        DVec3::new(hi.x, lo.y, 0.0),
        DVec3::new(hi.x, hi.y, 0.0),
        DVec3::new(lo.x, hi.y, 0.0),
    ];
    for k in 0..4 {
        let (a, bb) = (c[k], c[(k + 1) % 4]);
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

/// A rock: an octahedron when coarse, a bumpy subdivided one at full detail.
fn rock_faces(faces: &mut Vec<Face>, r: &Rock, lod: u8) {
    let axes = [DVec3::X, DVec3::Y, DVec3::NEG_X, DVec3::NEG_Y];
    let mut tris: Vec<[DVec3; 3]> = Vec::new();
    for k in 0..4 {
        let (a, b) = (axes[k], axes[(k + 1) % 4]);
        tris.push([a, b, DVec3::Z]);
        tris.push([b, a, DVec3::NEG_Z]);
    }
    if lod >= 1 {
        let mut finer = Vec::with_capacity(tris.len() * 4);
        for [a, b, c] in tris {
            let (ab, bc, ca) = (
                (a + b).normalize(),
                (b + c).normalize(),
                (c + a).normalize(),
            );
            finer.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        tris = finer;
    }
    // Bumps: a fixed function of direction, so the same rock looks the same every time.
    let bump = |d: DVec3| {
        let h = (d.x * 12.9898 + d.y * 78.233 + d.z * 37.719 + r.radius).sin() * 43_758.545;
        0.85 + 0.3 * (h - h.floor())
    };
    for [a, b, c] in tris {
        let s = |d: DVec3| r.center + d * r.radius * if lod >= 1 { bump(d) } else { 1.0 };
        let (pa, pb, pc) = (s(a), s(b), s(c));
        let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
        faces.push(Face {
            v: [pa, pb, pc, pc],
            normal,
            color: ROCK,
        });
    }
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
            assert_eq!(a.spawn, b.spawn);
            for (cx, cy) in [(0, 0), (-3, 2), (40, -17)] {
                for lod in 0..=MAX_LOD {
                    assert_eq!(
                        a.chunk_faces(cx, cy, lod),
                        b.chunk_faces(cx, cy, lod),
                        "{r:?}"
                    );
                }
            }
            assert_eq!(a.slice(-100.0, 100.0), b.slice(-100.0, 100.0));
        }
        let a = generate(Recipe {
            kind: Kind::Blocks,
            seed: 1,
        });
        let b = generate(Recipe {
            kind: Kind::Blocks,
            seed: 2,
        });
        assert_ne!(a.chunk_faces(3, 3, 1), b.chunk_faces(3, 3, 1));
    }

    #[test]
    fn worlds_are_endless() {
        for kind in [Kind::Blocks, Kind::Hills, Kind::City, Kind::Asteroids] {
            let c = generate(Recipe { kind, seed: 4 });
            let far: usize = (0..20)
                .map(|k| c.chunk_faces(1000 + k, -2000, 0).len())
                .sum();
            assert!(far > 0, "{kind:?} has nothing far away");
        }
    }

    #[test]
    fn coarse_chunks_are_cheaper() {
        for kind in [Kind::Blocks, Kind::Hills, Kind::Asteroids] {
            let c = generate(Recipe { kind, seed: 6 });
            let (coarse, fine): (usize, usize) = (0..9).fold((0, 0), |acc, k| {
                (
                    acc.0 + c.chunk_faces(k % 3, k / 3 + 2, 0).len(),
                    acc.1 + c.chunk_faces(k % 3, k / 3 + 2, 1).len(),
                )
            });
            assert!(coarse < fine, "{kind:?}: coarse {coarse} vs fine {fine}");
        }
    }

    #[test]
    fn hill_chunks_meet_without_gaps() {
        let c = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let left = c.chunk_faces(2, 2, 1);
        let right = c.chunk_faces(3, 2, 1);
        let edge = 3.0 * CHUNK;
        let on_edge = |faces: &[Face]| -> Vec<(i64, i64)> {
            let mut pts: Vec<(i64, i64)> = faces
                .iter()
                .flat_map(|f| f.v)
                .filter(|v| (v.x - edge).abs() < 1e-9)
                .map(|v| ((v.y * 1000.0) as i64, (v.z * 1000.0) as i64))
                .collect();
            pts.sort();
            pts.dedup();
            pts
        };
        assert_eq!(on_edge(&left), on_edge(&right));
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
        let contact = c.resolve(DVec3::new(0.0, 0.0, 1.0), 2.0).unwrap();
        assert!(contact.position.z >= 8.0 + 2.0 - 1e-6, "{contact:?}");
        assert!(c.resolve(contact.position, 2.0).is_none());

        let city = generate(Recipe {
            kind: Kind::City,
            seed: 1,
        });
        let b = (2..20)
            .find_map(|i| city.building(i, 3))
            .expect("some building");
        let inside = (b.min + b.max) / 2.0;
        let out = city.resolve(inside, 2.0).unwrap();
        assert!(city.resolve(out.position, 1.9).is_none());
    }

    #[test]
    fn collision_matches_far_away_too() {
        let c = generate(Recipe {
            kind: Kind::Hills,
            seed: 3,
        });
        let (x, y) = (12_345.0, -6_789.0);
        let h = c.height_at(x, y).unwrap();
        let contact = c.resolve(DVec3::new(x, y, h - 1.0), 2.0).unwrap();
        assert!((contact.position.z - (h + 2.0)).abs() < 0.5);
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
        assert!(!c.slice(0.0, 200.0).is_empty());
        let h = c.height_at(100.0, 0.0).unwrap();
        let contact = c.resolve(DVec3::new(100.0, 0.0, h - 1.0), 2.0).unwrap();
        assert!(contact.position.z > h);
    }
}
