//! 3D view for 3D worlds: a chase camera behind the ship with perspective projection.
//!
//! Everything is computed relative to the ship in f64 (camera-relative rendering), so it stays
//! precise however far the ship flies. This is a CPU renderer on top of egui's painter, enough
//! for the starter; phase 4 replaces it with the wgpu renderer using the same camera maths.

use crate::ShipView;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke};
use glam::{DQuat, DVec3};
use gm_math::WorldPos;
use gm_physics::Body;

/// Lattice spacing in metres. Divides the cell size exactly, so the lattice never seams.
const LATTICE: f64 = 64.0;
const LATTICE_REACH: i32 = 5;
const NEAR: f64 = 0.5;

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

/// Draws a 3D world from a chase camera behind `ship`, with other players' ships.
/// `distance` is the camera distance in metres.
pub fn draw(painter: &Painter, rect: Rect, ship: &Body, others: &[ShipView], distance: f64) {
    let cam = Camera::chase(ship.orientation, rect, distance);

    // Stars: infinitely far, so they only move when the ship turns.
    for (d, size) in stars() {
        if let Some(p) = cam.project_direction(d) {
            if rect.contains(p) {
                painter.circle_filled(p, size, Color32::from_rgb(150, 155, 175));
            }
        }
    }

    let ship_world = ship.pos.offset_from(&WorldPos::ORIGIN);

    // The z = 0 reference plane as a grid, if it's close enough to matter.
    let plane_z = -ship_world[2];
    if plane_z.abs() < 4000.0 {
        let local = ship.pos.local_metres();
        let ox = local[0].rem_euclid(LATTICE);
        let oy = local[1].rem_euclid(LATTICE);
        let n: i32 = 12;
        let span = n as f64 * LATTICE;
        let grid = Color32::from_rgb(40, 70, 110);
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

    // A lattice of points all around the ship, so movement in every direction is visible.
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

    // Origin axes: x red, y green, z blue.
    let origin = DVec3::new(-ship_world[0], -ship_world[1], -ship_world[2]);
    if origin.length() < 6000.0 {
        let len = 40.0;
        for (axis, color) in [
            (DVec3::X, Color32::from_rgb(220, 80, 80)),
            (DVec3::Y, Color32::from_rgb(80, 200, 110)),
            (DVec3::Z, Color32::from_rgb(90, 140, 240)),
        ] {
            cam.line(
                painter,
                origin,
                origin + axis * len,
                Stroke::new(2.0_f32, color),
            );
        }
    }

    // Velocity vector.
    cam.line(
        painter,
        DVec3::ZERO,
        ship.vel * 0.5,
        Stroke::new(1.5_f32, Color32::from_rgb(120, 170, 255)),
    );

    // Other players' ships, far ones first so near ones draw on top.
    let mut placed: Vec<(f64, DVec3, &ShipView)> = others
        .iter()
        .map(|o| {
            let d = o.body.pos.offset_from(&ship.pos);
            let at = DVec3::new(d[0], d[1], d[2]);
            ((at - cam.eye).length(), at, o)
        })
        .collect();
    placed.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, at, other) in placed {
        draw_ship(
            painter,
            &cam,
            at,
            other.body.orientation,
            Color32::from_rgb(90, 210, 230),
        );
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

    draw_ship(
        painter,
        &cam,
        DVec3::ZERO,
        ship.orientation,
        Color32::from_rgb(230, 200, 90),
    );
}

/// A small shaded ship mesh. Local axes: x forward, y left, z up.
fn draw_ship(painter: &Painter, cam: &Camera, at: DVec3, orientation: DQuat, base: Color32) {
    let v = [
        DVec3::new(6.0, 0.0, 0.0),   // 0 nose
        DVec3::new(-4.0, 4.5, 0.0),  // 1 left wing tip
        DVec3::new(-4.0, -4.5, 0.0), // 2 right wing tip
        DVec3::new(-3.0, 0.0, 1.8),  // 3 top fin
        DVec3::new(-3.0, 0.0, -0.9), // 4 belly
    ];
    let faces = [
        [0, 1, 3],
        [0, 3, 2],
        [0, 4, 1],
        [0, 2, 4],
        [1, 4, 3],
        [2, 3, 4],
    ];
    let world: Vec<DVec3> = v.iter().map(|p| at + orientation * *p).collect();
    let light = DVec3::new(0.4, 0.3, 1.0).normalize();
    let mut tris: Vec<(f64, Vec<Pos2>, Color32)> = Vec::new();
    for f in faces {
        let (a, b, c) = (world[f[0]], world[f[1]], world[f[2]]);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let mut pts = Vec::with_capacity(3);
        let mut depth = 0.0;
        for p in [a, b, c] {
            match cam.project(p) {
                Some((s, d)) => {
                    pts.push(s);
                    depth += d;
                }
                None => break,
            }
        }
        if pts.len() < 3 {
            continue;
        }
        let shade = 0.35 + 0.65 * normal.dot(light).abs();
        let color = Color32::from_rgb(
            (base.r() as f64 * shade) as u8,
            (base.g() as f64 * shade) as u8,
            (base.b() as f64 * shade) as u8,
        );
        tris.push((depth, pts, color));
    }
    // Painter's algorithm: far faces first.
    tris.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, pts, color) in tris {
        painter.add(egui::Shape::convex_polygon(
            pts,
            color,
            Stroke::new(0.8_f32, Color32::from_rgb(255, 245, 210)),
        ));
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
}
