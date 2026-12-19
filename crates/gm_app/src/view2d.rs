//! Top-down view for 2D worlds: the x/y plane seen from above, x right and y up.

use crate::ShipView;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use gm_math::WorldPos;
use gm_physics::Body;

/// Grid spacing in metres. Divides the cell size exactly, so the grid never seams.
pub const GRID_METRES: f64 = 64.0;

/// Draws a 2D world centred on `ship`, with other players' ships. `zoom` is pixels per metre.
pub fn draw(painter: &Painter, rect: Rect, ship: &Body, others: &[ShipView], zoom: f32) {
    let center = rect.center();
    let px = zoom;

    // Grid that scrolls with the ship, computed from the in-cell offset so it stays precise
    // however far the ship flies.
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

    // Origin marker, drawn relative to the camera (the ship).
    let o = WorldPos::ORIGIN.camera_relative_f32(&ship.pos);
    let origin = center + Vec2::new(o[0] * px, -o[1] * px);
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

    // Other players' ships, placed relative to ours.
    for other in others {
        let o = other.body.pos.offset_from(&ship.pos);
        let at = center + Vec2::new(o[0] as f32 * px, -(o[1] as f32) * px);
        if !rect.expand(40.0).contains(at) {
            continue;
        }
        draw_hull(painter, at, &other.body, Color32::from_rgb(90, 210, 230));
        painter.text(
            at + Vec2::new(0.0, -20.0),
            Align2::CENTER_BOTTOM,
            &other.name,
            FontId::proportional(12.0),
            Color32::from_rgb(170, 230, 240),
        );
    }

    // Our ship, facing its forward direction on the plane.
    draw_hull(painter, center, ship, Color32::from_rgb(230, 200, 90));
    let v = ship.vel;
    let vel_end = center + Vec2::new(v.x as f32, -(v.y as f32)) * px * 0.5;
    painter.line_segment(
        [center, vel_end],
        Stroke::new(1.0_f32, Color32::from_rgb(120, 170, 255)),
    );
}

fn draw_hull(painter: &Painter, at: Pos2, body: &Body, color: Color32) {
    let f = body.forward();
    let dir = Vec2::new(f.x as f32, -(f.y as f32)).normalized();
    let side = Vec2::new(-dir.y, dir.x);
    let size = 14.0;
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
