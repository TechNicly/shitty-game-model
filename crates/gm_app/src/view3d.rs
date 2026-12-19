//! 3D view for 3D worlds: a chase camera behind the ship with perspective projection.
//!
//! Everything is computed relative to the ship in f64 (camera-relative rendering), so it stays
//! precise however far the ship flies. This is a CPU renderer on top of egui's painter with
//! back-face culling, painter's-algorithm sorting, simple lighting and distance fog. Phase 4
//! replaces it with the wgpu renderer using the same camera maths.

use crate::actors::ACTOR_RADIUS;
use crate::universe::PROP_RADIUS;
use crate::Scene;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke};
use glam::{DQuat, DVec3};
use gm_math::WorldPos;
use gm_worldgen::Kind;

/// Lattice spacing in metres. Divides the cell size exactly, so the lattice never seams.
const LATTICE: f64 = 64.0;
const LATTICE_REACH: i32 = 5;
const NEAR: f64 = 0.5;
/// Faces further than this are skipped.
const DRAW_DISTANCE: f64 = 1100.0;

/// A perspective camera positioned relative to an anchor (the ship).
pub struct Camera {
    eye: DVec3,
    right: DVec3,
    up: DVec3,
    fwd: DVec3,
    focal: f64,
    center: Pos2,
}

impl Camera {
    /// A camera `distance` metres behind and a little above a body with `orientation`.
    pub fn chase(orientation: DQuat, rect: Rect, distance: f64) -> Self {
        let ship_fwd = orientation * DVec3::X;
        let ship_up = orientation * DVec3::Z;
        let eye = -ship_fwd * distance + ship_up * distance * 0.3;
        let target = ship_fwd * distance * 0.6;
        let fwd = (target - eye).normalize();
        let right = fwd.cross(ship_up).normalize();
        let up = right.cross(fwd);
        Self {
            eye,
            right,
            up,
            fwd,
            focal: rect.height() as f64 * 0.9,
            center: rect.center(),
        }
    }

    fn to_camera(&self, p: DVec3) -> DVec3 {
        let q = p - self.eye;
        DVec3::new(q.dot(self.right), q.dot(self.up), q.dot(self.fwd))
    }

    fn screen(&self, c: DVec3) -> Pos2 {
        Pos2::new(
            self.center.x + (c.x / c.z * self.focal) as f32,
            self.center.y - (c.y / c.z * self.focal) as f32,
        )
    }

    /// Projects a point (relative to the anchor). Returns the screen position and depth.
    pub fn project(&self, p: DVec3) -> Option<(Pos2, f64)> {
        let c = self.to_camera(p);
        (c.z > NEAR).then(|| (self.screen(c), c.z))
    }

    /// Projects a direction at infinity, such as a star. Only the camera's rotation matters.
    fn project_direction(&self, d: DVec3) -> Option<Pos2> {
        let c = DVec3::new(d.dot(self.right), d.dot(self.up), d.dot(self.fwd));
        (c.z > 0.01).then(|| self.screen(c))
    }

    /// Draws a 3D line, clipped against the near plane.
    pub fn line(&self, painter: &Painter, a: DVec3, b: DVec3, stroke: Stroke) {
        let mut ca = self.to_camera(a);
        let mut cb = self.to_camera(b);
        if ca.z <= NEAR && cb.z <= NEAR {
            return;
        }
        if ca.z <= NEAR || cb.z <= NEAR {
            let t = (NEAR - ca.z) / (cb.z - ca.z);
            let cut = ca + (cb - ca) * t;
            if ca.z <= NEAR {
                ca = cut;
            } else {
                cb = cut;
            }
        }
        painter.line_segment([self.screen(ca), self.screen(cb)], stroke);
    }
}

fn faded(base: Color32, alpha: f64) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), (a * 255.0) as u8)
}

/// Fixed pseudo-random star directions.
fn stars() -> impl Iterator<Item = (DVec3, f32)> {
    let mut s: u64 = 0x5eed_1234_abcd;
    (0..400).map(move |_| {
        let mut next = || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((s >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
        };
        let raw = DVec3::new(next(), next(), next());
        let d = if raw.length_squared() > 1e-12 {
            raw.normalize()
        } else {
            DVec3::X
        };
        let size = 0.6 + (next() as f32 + 1.0) * 0.6;
        (d, size)
    })
}

/// A polygon waiting to be drawn, sorted far to near.
struct Poly {
    depth: f64,
    pts: Vec<Pos2>,
    fill: Color32,
    outline: Color32,
}

struct Frame<'a> {
    cam: &'a Camera,
    light: DVec3,
    sky: [u8; 3],
    polys: Vec<Poly>,
}

impl Frame<'_> {
    /// Adds a lit, fogged polygon if it faces the camera and is fully in front of it.
    fn face(&mut self, v: &[DVec3], normal: DVec3, color: [u8; 3], outline: Color32) {
        let center = v.iter().copied().sum::<DVec3>() / v.len() as f64;
        let to_face = center - self.cam.eye;
        let dist = to_face.length();
        if dist > DRAW_DISTANCE || normal.dot(to_face) >= 0.0 {
            return;
        }
        // Clip against the near plane (Sutherland-Hodgman), so faces that pass beside or
        // under the camera are cut instead of vanishing.
        let cam: Vec<DVec3> = v.iter().map(|p| self.cam.to_camera(*p)).collect();
        let mut clipped = Vec::with_capacity(cam.len() + 2);
        for i in 0..cam.len() {
            let (a, b) = (cam[i], cam[(i + 1) % cam.len()]);
            let (a_in, b_in) = (a.z > NEAR, b.z > NEAR);
            if a_in {
                clipped.push(a);
            }
            if a_in != b_in {
                let t = (NEAR - a.z) / (b.z - a.z);
                clipped.push(a + (b - a) * t);
            }
        }
        if clipped.len() < 3 {
            return;
        }
        let depth = clipped.iter().map(|c| c.z).sum::<f64>();
        let count = clipped.len() as f64;
        let mut pts: Vec<Pos2> = clipped
            .iter()
            .map(|c| self.cam.screen(DVec3::new(c.x, c.y, c.z.max(NEAR))))
            .collect();
        pts.dedup();
        if pts.len() < 3 {
            return;
        }
        let lit = 0.45 + 0.55 * normal.dot(self.light).max(0.0);
        let fog = (dist / DRAW_DISTANCE).powf(1.5).clamp(0.0, 0.9);
        let mix = |c: u8, s: u8| ((c as f64 * lit) * (1.0 - fog) + s as f64 * fog) as u8;
        let fill = Color32::from_rgb(
            mix(color[0], self.sky[0]),
            mix(color[1], self.sky[1]),
            mix(color[2], self.sky[2]),
        );
        self.polys.push(Poly {
            depth: depth / count,
            pts,
            fill,
            outline,
        });
    }

    /// Adds a triangle mesh at `at` with `orientation`.
    fn mesh(
        &mut self,
        verts: &[DVec3],
        tris: &[[usize; 3]],
        at: DVec3,
        orientation: DQuat,
        color: [u8; 3],
        outline: Color32,
    ) {
        let w: Vec<DVec3> = verts.iter().map(|p| at + orientation * *p).collect();
        for t in tris {
            let (a, b, c) = (w[t[0]], w[t[1]], w[t[2]]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            self.face(&[a, b, c], n, color, outline);
        }
    }
}

const SHIP_VERTS: [DVec3; 5] = [
    DVec3::new(6.0, 0.0, 0.0),
    DVec3::new(-4.0, 4.5, 0.0),
    DVec3::new(-4.0, -4.5, 0.0),
    DVec3::new(-3.0, 0.0, 1.8),
    DVec3::new(-3.0, 0.0, -0.9),
];
const SHIP_TRIS: [[usize; 3]; 6] = [
    [0, 1, 3],
    [0, 3, 2],
    [0, 4, 1],
    [0, 2, 4],
    [1, 4, 3],
    [2, 3, 4],
];

const R: f64 = PROP_RADIUS;
const ROCK_VERTS: [DVec3; 6] = [
    DVec3::new(R, 0.0, 0.0),
    DVec3::new(-R, 0.0, 0.0),
    DVec3::new(0.0, R, 0.0),
    DVec3::new(0.0, -R, 0.0),
    DVec3::new(0.0, 0.0, R),
    DVec3::new(0.0, 0.0, -R),
];
const ROCK_TRIS: [[usize; 3]; 8] = [
    [0, 2, 4],
    [2, 1, 4],
    [1, 3, 4],
    [3, 0, 4],
    [2, 0, 5],
    [1, 2, 5],
    [3, 1, 5],
    [0, 3, 5],
];

const A: f64 = ACTOR_RADIUS;
/// A box for named things. Vertex i has x, y, z = bits 0, 1, 2 of i (0 = -, 1 = +).
const BOX_VERTS: [DVec3; 8] = [
    DVec3::new(-A, -A, -A),
    DVec3::new(A, -A, -A),
    DVec3::new(-A, A, -A),
    DVec3::new(A, A, -A),
    DVec3::new(-A, -A, A),
    DVec3::new(A, -A, A),
    DVec3::new(-A, A, A),
    DVec3::new(A, A, A),
];
const BOX_TRIS: [[usize; 3]; 12] = [
    [0, 2, 1],
    [1, 2, 3],
    [4, 5, 6],
    [5, 7, 6],
    [0, 1, 4],
    [1, 5, 4],
    [2, 6, 3],
    [3, 6, 7],
    [0, 4, 2],
    [2, 4, 6],
    [1, 3, 5],
    [3, 7, 5],
];

/// Draws a 3D world from a chase camera behind the scene's ship.
/// `distance` is the camera distance in metres.
pub fn draw(painter: &Painter, rect: Rect, scene: &Scene, distance: f64) {
    let ship = scene.ship;
    let cam = Camera::chase(ship.orientation, rect, distance);
    let has_land = matches!(scene.content.recipe.kind, Kind::Blocks | Kind::Hills);
    let sky = if scene.ground || has_land {
        [24, 32, 52]
    } else {
        [8, 10, 18]
    };
    painter.rect_filled(rect, 0.0, Color32::from_rgb(sky[0], sky[1], sky[2]));

    // Stars: infinitely far, so they only move when the ship turns. With ground below,
    // only the sky half has stars.
    let solid_below = scene.ground || has_land;
    for (d, size) in stars() {
        if solid_below && d.z < 0.02 {
            continue;
        }
        if let Some(p) = cam.project_direction(d) {
            if rect.contains(p) {
                painter.circle_filled(p, size, Color32::from_rgb(150, 155, 175));
            }
        }
    }

    let me = ship.pos.offset_from(&WorldPos::ORIGIN);
    let me = DVec3::new(me[0], me[1], me[2]);

    // The z = 0 plane: solid ground (green) or a faint reference grid in open space. Worlds
    // with their own land draw that instead.
    let plane_z = -me.z;
    if !has_land && plane_z.abs() < 4000.0 {
        let local = ship.pos.local_metres();
        let ox = local[0].rem_euclid(LATTICE);
        let oy = local[1].rem_euclid(LATTICE);
        let n: i32 = 12;
        let span = n as f64 * LATTICE;
        let grid = if scene.ground {
            Color32::from_rgb(70, 160, 90)
        } else {
            Color32::from_rgb(40, 70, 110)
        };
        for i in -n..=n {
            let x = i as f64 * LATTICE - ox;
            let y = i as f64 * LATTICE - oy;
            let alpha = 1.0 - (i.abs() as f64 / n as f64);
            let stroke = Stroke::new(1.0_f32, faded(grid, alpha * 0.9));
            cam.line(
                painter,
                DVec3::new(x, -span - oy, plane_z),
                DVec3::new(x, span - oy, plane_z),
                stroke,
            );
            cam.line(
                painter,
                DVec3::new(-span - ox, y, plane_z),
                DVec3::new(span - ox, y, plane_z),
                stroke,
            );
        }
    }

    // In open space, a lattice of dust shows movement in every direction.
    if !scene.ground && !has_land {
        let local = ship.pos.local_metres();
        let off = DVec3::new(
            local[0].rem_euclid(LATTICE),
            local[1].rem_euclid(LATTICE),
            local[2].rem_euclid(LATTICE),
        );
        let reach = LATTICE_REACH as f64 * LATTICE;
        let dust = Color32::from_rgb(120, 200, 255);
        for i in -LATTICE_REACH..=LATTICE_REACH {
            for j in -LATTICE_REACH..=LATTICE_REACH {
                for k in -LATTICE_REACH..=LATTICE_REACH {
                    let p = DVec3::new(i as f64, j as f64, k as f64) * LATTICE - off;
                    let dist = p.length();
                    if dist > reach {
                        continue;
                    }
                    if let Some((s, depth)) = cam.project(p) {
                        if rect.contains(s) {
                            let alpha = (1.0 - dist / reach).powf(0.6);
                            let r = (90.0 / depth).clamp(1.2, 4.0) as f32;
                            painter.circle_filled(s, r, faded(dust, alpha));
                        }
                    }
                }
            }
        }
    }

    // Origin axes: x red, y green, z blue.
    let origin = -me;
    if origin.length() < 3000.0 {
        for (axis, color) in [
            (DVec3::X, Color32::from_rgb(220, 80, 80)),
            (DVec3::Y, Color32::from_rgb(80, 200, 110)),
            (DVec3::Z, Color32::from_rgb(90, 140, 240)),
        ] {
            cam.line(
                painter,
                origin,
                origin + axis * 20.0,
                Stroke::new(2.0_f32, color),
            );
        }
    }

    // Everything solid goes into one list, sorted far to near.
    let mut frame = Frame {
        cam: &cam,
        light: DVec3::new(0.35, 0.25, 1.0).normalize(),
        sky,
        polys: Vec::new(),
    };
    let edge = Color32::from_black_alpha(60);
    // Solid flat ground: tiles around the ship at height 0, aligned to the world grid.
    if scene.ground && plane_z.abs() < 3000.0 {
        let tile = 64.0;
        let local = ship.pos.local_metres();
        let (ox, oy) = (local[0].rem_euclid(tile), local[1].rem_euclid(tile));
        let color = if scene.content.recipe.kind == Kind::City {
            [66, 70, 78]
        } else {
            [70, 128, 76]
        };
        let z = plane_z - 0.05;
        let n = 12;
        for j in -n..n {
            for i in -n..n {
                let x0 = i as f64 * tile - ox;
                let y0 = j as f64 * tile - oy;
                let shade = if (i + j) % 2 == 0 { 1.0 } else { 0.93 };
                let c = [
                    (color[0] as f64 * shade) as u8,
                    (color[1] as f64 * shade) as u8,
                    (color[2] as f64 * shade) as u8,
                ];
                frame.face(
                    &[
                        DVec3::new(x0, y0, z),
                        DVec3::new(x0 + tile, y0, z),
                        DVec3::new(x0 + tile, y0 + tile, z),
                        DVec3::new(x0, y0 + tile, z),
                    ],
                    DVec3::Z,
                    c,
                    Color32::from_black_alpha(25),
                );
            }
        }
    }
    // The ground is always the lowest thing, so it's drawn first, under everything else.
    let mut ground = std::mem::take(&mut frame.polys);
    ground.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for p in ground {
        painter.add(egui::Shape::convex_polygon(
            p.pts,
            p.fill,
            Stroke::new(0.6_f32, p.outline),
        ));
    }
    for f in scene.chunks.iter().flat_map(|c| c.iter()) {
        let v = [f.v[0] - me, f.v[1] - me, f.v[2] - me, f.v[3] - me];
        let pts: &[DVec3] = if f.v[2] == f.v[3] { &v[..3] } else { &v };
        frame.face(pts, f.normal, f.color, edge);
    }
    for p in scene.props {
        let o = p.pos.offset_from(&WorldPos::ORIGIN);
        let at = DVec3::new(o[0], o[1], o[2]) - me;
        frame.mesh(
            &ROCK_VERTS,
            &ROCK_TRIS,
            at,
            p.orientation,
            [160, 140, 116],
            edge,
        );
    }
    // Named things, with their names over the nearest ones.
    let mut labels: Vec<(f64, DVec3, &str)> = Vec::new();
    for a in scene.actors {
        let at = a.at() - me;
        frame.mesh(&BOX_VERTS, &BOX_TRIS, at, a.body.orientation, a.color, edge);
        let d = at.length();
        if d < 160.0 {
            labels.push((d, at + DVec3::Z * (ACTOR_RADIUS + 1.0), &a.kind));
        }
    }
    // A game's things: boxes sized to each thing, walls included.
    for t in scene.things {
        let at = t.at - me;
        if at.length() > 400.0 {
            continue;
        }
        let k = t.radius / A;
        let verts: Vec<DVec3> = BOX_VERTS.iter().map(|v| *v * k).collect();
        let edge = Color32::from_rgb(
            t.color[0].saturating_add(40),
            t.color[1].saturating_add(40),
            t.color[2].saturating_add(40),
        );
        frame.mesh(&verts, &BOX_TRIS, at, DQuat::IDENTITY, t.color, edge);
        if let Some(name) = &t.label {
            let d = at.length();
            if d < 160.0 {
                labels.push((d, at + DVec3::Z * (t.radius + 1.0), name.as_str()));
            }
        }
    }
    labels.sort_by(|a, b| a.0.total_cmp(&b.0));
    labels.truncate(24);
    for other in scene.others {
        let o = other.body.pos.offset_from(&WorldPos::ORIGIN);
        let at = DVec3::new(o[0], o[1], o[2]) - me;
        frame.mesh(
            &SHIP_VERTS,
            &SHIP_TRIS,
            at,
            other.body.orientation,
            [90, 210, 230],
            Color32::from_rgb(210, 245, 255),
        );
    }
    let mut polys = std::mem::take(&mut frame.polys);
    polys.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for p in polys {
        painter.add(egui::Shape::convex_polygon(
            p.pts,
            p.fill,
            Stroke::new(0.6_f32, p.outline),
        ));
    }

    // Nearest first; a label that would sit on top of one already drawn is skipped, so a
    // crowd reads as a few names instead of a smear.
    let mut placed: Vec<Pos2> = Vec::new();
    for (_, at, name) in labels {
        if let Some((s, _)) = cam.project(at) {
            if placed
                .iter()
                .any(|p| (p.x - s.x).abs() < 46.0 && (p.y - s.y).abs() < 13.0)
            {
                continue;
            }
            placed.push(s);
            painter.text(
                s,
                Align2::CENTER_BOTTOM,
                name,
                FontId::proportional(12.0),
                Color32::from_rgb(235, 235, 245),
            );
        }
    }

    // Shadow under the ship, a strong cue for height, then the ship itself on top.
    let floor = scene
        .content
        .height_at(me.x, me.y)
        .or(scene.ground.then_some(0.0));
    if let Some(h) = floor {
        let below = DVec3::new(0.0, 0.0, h - me.z + 0.2);
        if below.z < 0.0 {
            if let Some((s, depth)) = cam.project(below) {
                let r = (180.0 / depth).clamp(2.0, 40.0) as f32;
                let alpha = (1.0 - (-below.z / 80.0)).clamp(0.15, 0.6);
                painter.circle_filled(s, r, Color32::from_black_alpha((alpha * 255.0) as u8));
            }
        }
    }
    frame.mesh(
        &SHIP_VERTS,
        &SHIP_TRIS,
        DVec3::ZERO,
        ship.orientation,
        [230, 200, 90],
        Color32::from_rgb(255, 245, 210),
    );
    let mut own = frame.polys;
    own.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for p in own {
        painter.add(egui::Shape::convex_polygon(
            p.pts,
            p.fill,
            Stroke::new(0.6_f32, p.outline),
        ));
    }

    // Velocity vector and name labels on top.
    cam.line(
        painter,
        DVec3::ZERO,
        ship.vel * 0.5,
        Stroke::new(1.5_f32, Color32::from_rgb(120, 170, 255)),
    );
    for other in scene.others {
        let o = other.body.pos.offset_from(&WorldPos::ORIGIN);
        let at = DVec3::new(o[0], o[1], o[2]) - me;
        if let Some((label, _)) = cam.project(at + other.body.up() * 5.0) {
            if rect.contains(label) {
                painter.text(
                    label,
                    egui::Align2::CENTER_BOTTOM,
                    &other.name,
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(170, 230, 240),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))
    }

    #[test]
    fn points_ahead_project_to_the_centre_area_and_behind_are_culled() {
        let cam = Camera::chase(DQuat::IDENTITY, rect(), 40.0);
        let (ahead, _) = cam.project(DVec3::new(500.0, 0.0, 0.0)).unwrap();
        assert!((ahead.x - 400.0).abs() < 1.0);
        assert!(cam.project(DVec3::new(-500.0, 0.0, 0.0)).is_none());
    }

    #[test]
    fn left_is_left_and_up_is_up_on_screen() {
        let cam = Camera::chase(DQuat::IDENTITY, rect(), 40.0);
        let (centre, _) = cam.project(DVec3::new(200.0, 0.0, 0.0)).unwrap();
        let (left, _) = cam.project(DVec3::new(200.0, 50.0, 0.0)).unwrap();
        let (up, _) = cam.project(DVec3::new(200.0, 0.0, 50.0)).unwrap();
        assert!(left.x < centre.x, "+y (left) should draw left of centre");
        assert!(up.y < centre.y, "+z (up) should draw above centre");
    }

    #[test]
    fn faces_pointing_away_are_culled() {
        let cam = Camera::chase(DQuat::IDENTITY, rect(), 40.0);
        let mut frame = Frame {
            cam: &cam,
            light: DVec3::Z,
            sky: [0, 0, 0],
            polys: Vec::new(),
        };
        // A wall ahead of the ship facing back toward the camera, and one facing away.
        let wall = [
            DVec3::new(100.0, -10.0, -10.0),
            DVec3::new(100.0, 10.0, -10.0),
            DVec3::new(100.0, 10.0, 10.0),
            DVec3::new(100.0, -10.0, 10.0),
        ];
        frame.face(&wall, DVec3::NEG_X, [200, 200, 200], Color32::BLACK);
        frame.face(&wall, DVec3::X, [200, 200, 200], Color32::BLACK);
        assert_eq!(frame.polys.len(), 1);
    }
}
