//! 2D view: the side-on slice of the world (x right, height up), centred on the ship.
//! A 2D world is the same 3D world constrained to the y = 0 plane, so this draws that slice.

use crate::actors::ACTOR_RADIUS;
use crate::universe::{PROP_RADIUS, SHIP_RADIUS};
use crate::Scene;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use gm_math::WorldPos;
use gm_physics::Body;
use gm_worldgen::Shape2D;

/// Grid spacing in metres. Divides the cell size exactly, so the grid never seams.
pub const GRID_METRES: f64 = 64.0;

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Draws a 2D world centred on the scene's ship. `zoom` is pixels per metre.
pub fn draw(painter: &Painter, rect: Rect, scene: &Scene, zoom: f32) {
    let ship = scene.ship;
    let center = rect.center();
    let px = zoom;
    painter.rect_filled(rect, 0.0, Color32::from_rgb(12, 15, 26));
    let me = ship.pos.offset_from(&WorldPos::ORIGIN);
    let to_screen =
        |x: f64, h: f64| center + Vec2::new(((x - me[0]) as f32) * px, -((h - me[1]) as f32) * px);

    // Grid that scrolls with the ship, computed from the in-cell offset so it stays precise.
    let local = ship.pos.local_metres();
    let ox = local[0].rem_euclid(GRID_METRES) as f32 * px;
    let oy = local[1].rem_euclid(GRID_METRES) as f32 * px;
    let step = GRID_METRES as f32 * px;
    if step > 6.0 {
        let grid = Stroke::new(1.0_f32, Color32::from_rgb(28, 34, 52));
        let mut x = center.x - ox;
        while x > rect.left() {
            x -= step;
        }
        while x < rect.right() {
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                grid,
            );
            x += step;
        }
        let mut y = center.y + oy;
        while y > rect.top() {
            y -= step;
        }
        while y < rect.bottom() {
            painter.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                grid,
            );
            y += step;
        }
    }

    // Flat ground at height 0.
    if scene.ground {
        let gy = to_screen(me[0], 0.0).y;
        if gy < rect.bottom() {
            let top = gy.max(rect.top());
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(rect.left(), top), rect.max),
                0.0,
                Color32::from_rgb(30, 52, 36),
            );
            painter.line_segment(
                [Pos2::new(rect.left(), gy), Pos2::new(rect.right(), gy)],
                Stroke::new(2.0_f32, Color32::from_rgb(90, 170, 100)),
            );
        }
    }

    // The world's solid content, sliced at y = 0.
    let half = (rect.width() / 2.0 / px) as f64 + 10.0;
    for shape in &scene.content.slice(me[0] - half, me[0] + half) {
        match *shape {
            Shape2D::Quad(pts, color) => {
                let screen: Vec<Pos2> = pts.iter().map(|p| to_screen(p[0], p[1])).collect();
                let bounds = Rect::from_points(&screen);
                if bounds.intersects(rect) {
                    painter.add(egui::Shape::convex_polygon(
                        screen,
                        rgb(color),
                        Stroke::new(0.5_f32, Color32::from_black_alpha(80)),
                    ));
                }
            }
            Shape2D::Circle(c, r, color) => {
                let at = to_screen(c[0], c[1]);
                let radius = (r as f32 * px).max(1.0);
                if rect.expand(radius).contains(at) {
                    painter.circle_filled(at, radius, rgb(color));
                }
            }
        }
    }

    // Named things, labelled.
    let actor_r = (ACTOR_RADIUS as f32 * px).max(3.0);
    for a in scene.actors {
        let o = a.body.pos.offset_from(&WorldPos::ORIGIN);
        let at = to_screen(o[0], o[1]);
        if rect.expand(actor_r).contains(at) {
            let [r, g, b] = a.color;
            painter.rect_filled(
                egui::Rect::from_center_size(at, Vec2::splat(actor_r * 2.0)),
                2.0,
                Color32::from_rgb(r, g, b),
            );
            painter.text(
                at - Vec2::new(0.0, actor_r + 2.0),
                Align2::CENTER_BOTTOM,
                &a.kind,
                FontId::proportional(11.0),
                Color32::from_rgb(230, 230, 240),
            );
        }
    }

    // A game's things, walls and trail.
    for t in scene.things {
        let at = to_screen(t.at.x, t.at.y);
        let r = (t.radius as f32 * px).max(2.0);
        if rect.expand(r).contains(at) {
            let [cr, cg, cb] = t.color;
            painter.rect_filled(
                egui::Rect::from_center_size(at, Vec2::splat(r * 2.0)),
                2.0,
                Color32::from_rgb(cr, cg, cb),
            );
            if let Some(name) = &t.label {
                painter.text(
                    at - Vec2::new(0.0, r + 2.0),
                    Align2::CENTER_BOTTOM,
                    name,
                    FontId::proportional(11.0),
                    Color32::from_rgb(230, 230, 240),
                );
            }
        }
    }

    // Loose rocks.
    let rock_r = (PROP_RADIUS as f32 * px).max(2.0);
    for p in scene.props {
        let o = p.pos.offset_from(&WorldPos::ORIGIN);
        let at = to_screen(o[0], o[1]);
        if rect.expand(rock_r).contains(at) {
            painter.circle_filled(at, rock_r, Color32::from_rgb(150, 132, 110));
            painter.circle_stroke(
                at,
                rock_r,
                Stroke::new(1.0_f32, Color32::from_rgb(90, 78, 64)),
            );
        }
    }

    // Origin marker.
    let origin = to_screen(0.0, 0.0);
    if rect.expand(20.0).contains(origin) {
        let green = Color32::from_rgb(90, 200, 140);
        painter.circle_stroke(origin, 8.0, Stroke::new(1.5_f32, green));
        painter.text(
            origin + Vec2::new(10.0, -10.0),
            Align2::LEFT_BOTTOM,
            "origin",
            FontId::proportional(12.0),
            green,
        );
    }

    let size = (SHIP_RADIUS as f32 * px * 1.3).clamp(8.0, 70.0);
    for other in scene.others {
        let o = other.body.pos.offset_from(&WorldPos::ORIGIN);
        let at = to_screen(o[0], o[1]);
        if !rect.expand(40.0).contains(at) {
            continue;
        }
        draw_hull(
            painter,
            at,
            &other.body,
            size,
            Color32::from_rgb(90, 210, 230),
        );
        painter.text(
            at + Vec2::new(0.0, -size - 4.0),
            Align2::CENTER_BOTTOM,
            &other.name,
            FontId::proportional(12.0),
            Color32::from_rgb(170, 230, 240),
        );
    }

    draw_hull(painter, center, ship, size, Color32::from_rgb(230, 200, 90));
    let v = ship.vel;
    let vel_end = center + Vec2::new(v.x as f32, -(v.y as f32)) * px * 0.5;
    painter.line_segment(
        [center, vel_end],
        Stroke::new(1.0_f32, Color32::from_rgb(120, 170, 255)),
    );
}

fn draw_hull(painter: &Painter, at: Pos2, body: &Body, size: f32, color: Color32) {
    let f = body.forward();
    let dir = Vec2::new(f.x as f32, -(f.y as f32)).normalized();
    let side = Vec2::new(-dir.y, dir.x);
    let hull = vec![
        at + dir * size,
        at - dir * size * 0.7 + side * size * 0.6,
        at - dir * size * 0.4,
        at - dir * size * 0.7 - side * size * 0.6,
    ];
    painter.add(egui::Shape::convex_polygon(
        hull,
        color,
        Stroke::new(1.0_f32, Color32::WHITE),
    ));
}
