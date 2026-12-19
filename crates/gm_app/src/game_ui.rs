//! Games on screen: their things, the heads-up display, and the panel that shows how a game
//! was made and lets you play again, save it or retrain the game model.

use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Vec2};
use glam::DVec3;
use gm_game::lang::Role;
use gm_game::maze;
use gm_game::play::{radius, Outcome};

use crate::universe::GameRun;

/// Something to draw for a game.
#[derive(Clone, Debug)]
pub struct Thing {
    pub at: DVec3,
    pub radius: f64,
    pub color: [u8; 3],
    pub label: Option<String>,
}

fn role_color(role: Role, k: usize) -> [u8; 3] {
    let base = match role {
        Role::Pickup => [235, 200, 60],
        Role::Enemy => [220, 60, 60],
        Role::Hazard => [240, 130, 40],
        Role::Npc => [80, 170, 240],
        Role::Goal => [80, 220, 110],
        Role::Prop => [150, 150, 160],
        Role::Wall => [120, 110, 100],
        Role::Shot => [255, 250, 200],
    };
    // Kinds sharing a role differ a little.
    let shift = (k as i32 * 23) % 40 - 20;
    base.map(|c: u8| (i32::from(c) + shift).clamp(0, 255) as u8)
}

/// Everything a game has on screen: its living things, its walls and its trail.
pub fn things(run: &GameRun) -> Vec<Thing> {
    let p = &run.play;
    let g = &p.game;
    let mut out: Vec<Thing> = p
        .ents
        .iter()
        .filter(|e| e.alive)
        .map(|e| {
            let kind = g.kinds[e.kind];
            Thing {
                at: e.pos,
                radius: radius(kind.size),
                color: role_color(kind.role, e.kind),
                label: (kind.role != Role::Shot).then(|| g.name_of(e.kind)),
            }
        })
        .collect();
    out.extend(p.walls.iter().map(|w| Thing {
        at: *w,
        radius: maze::CELL / 2.0,
        color: [95, 90, 105],
        label: None,
    }));
    let deadly = g.trail.is_some_and(|t| t.deadly);
    out.extend(p.trail.iter().skip(2).step_by(2).map(|t| Thing {
        at: *t,
        radius: 0.7,
        color: if deadly {
            [200, 90, 200]
        } else {
            [120, 200, 200]
        },
        label: None,
    }));
    out
}

/// The heads-up display: what to do, score, lives, time, quests, what was just said, and the
/// result when it's over.
pub fn hud(painter: &Painter, rect: Rect, run: &GameRun, near_npc: Option<String>) {
    let p = &run.play;
    let g = &p.game;
    let mut lines = vec![
        g.title.to_string(),
        format!("goal: {}", p.objective()),
        format!(
            "score {}   lives {}   time {:.0}s",
            p.score,
            p.lives.max(0),
            p.time
        ),
    ];
    for (q, st) in p.quests.iter().enumerate() {
        if st.active {
            lines.push(format!("quest: {}", g.quest_name(q)));
        }
    }
    let text = lines.join("\n");
    let galley = painter.layout(
        text,
        FontId::proportional(15.0),
        Color32::WHITE,
        rect.width() * 0.5,
    );
    let size = galley.size() + Vec2::new(24.0, 14.0);
    let top = egui::Rect::from_center_size(
        rect.center_top() + Vec2::new(0.0, 14.0 + size.y / 2.0),
        size,
    );
    painter.rect_filled(top, 8.0, Color32::from_black_alpha(170));
    painter.galley(top.min + Vec2::new(12.0, 7.0), galley, Color32::WHITE);

    // What was said and done lately, newest at the bottom.
    let recent: Vec<&String> = p.log.iter().rev().take(4).collect();
    if !recent.is_empty() {
        let text = recent
            .into_iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let galley = painter.layout(
            text,
            FontId::proportional(14.0),
            Color32::from_rgb(235, 235, 210),
            rect.width() * 0.6,
        );
        let size = galley.size() + Vec2::new(24.0, 14.0);
        let at = rect.center_bottom() - Vec2::new(0.0, 110.0 + size.y / 2.0);
        let bg = egui::Rect::from_center_size(at, size);
        painter.rect_filled(bg, 8.0, Color32::from_black_alpha(150));
        painter.galley(bg.min + Vec2::new(12.0, 7.0), galley, Color32::WHITE);
    }
    if let Some(name) = near_npc {
        painter.text(
            rect.center() + Vec2::new(0.0, 70.0),
            Align2::CENTER_CENTER,
            format!("press E (or X on a controller) to talk to {name}"),
            FontId::proportional(16.0),
            Color32::from_rgb(140, 210, 255),
        );
    }
    let over = match p.outcome {
        Outcome::Won => Some(("you win!", Color32::from_rgb(120, 240, 140))),
        Outcome::Lost => Some(("you lose", Color32::from_rgb(250, 110, 110))),
        Outcome::Playing => None,
    };
    if let Some((word, color)) = over {
        let bg = egui::Rect::from_center_size(rect.center(), Vec2::new(420.0, 120.0));
        painter.rect_filled(bg, 12.0, Color32::from_black_alpha(200));
        painter.text(
            rect.center() - Vec2::new(0.0, 18.0),
            Align2::CENTER_CENTER,
            word,
            FontId::proportional(40.0),
            color,
        );
        painter.text(
            rect.center() + Vec2::new(0.0, 30.0),
            Align2::CENTER_CENTER,
            format!("score {} · press R to play again", p.score),
            FontId::proportional(16.0),
            Color32::WHITE,
        );
    }
}
