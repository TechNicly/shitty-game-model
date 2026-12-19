//! shitty game model: starter sandbox.
//!
//! A tiny playable slice of the plan: a ship flying through precise world space, a laws panel
//! with dials for each world, and a universe tree where every world is paid for out of its
//! parent's budget. Only the selected world simulates; the rest stay frozen, which is the
//! simplest form of the plan's world states.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod universe;

use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Sense, Stroke, Vec2};
use glam::DVec3;
use gm_core::TickClock;
use gm_laws::{Dimensions, GravityMode, Laws, PhysicsModel};
use std::time::Instant;
use universe::{Universe, WorldId};

const THRUST: f64 = 30.0; // m/s^2
const TURN_RATE: f64 = 3.0; // rad/s
const GRID_METRES: f64 = 64.0; // divides the cell size exactly, so the grid never seams

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_title("shitty game model"),
        ..Default::default()
    };
    eframe::run_native(
        "shitty game model",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}

struct App {
    universe: Universe,
    selected: WorldId,
    clock: TickClock,
    last_frame: Instant,
    zoom: f32,
    status: String,
}

impl App {
    fn new() -> Self {
        let universe = Universe::new();
        let selected = universe.root();
        Self {
            universe,
            selected,
            clock: TickClock::new(60),
            last_frame: Instant::now(),
            zoom: 6.0,
            status: String::new(),
        }
    }

    fn simulate(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_nanos() as u64;
        self.last_frame = now;
        let steps = self.clock.advance(elapsed);

        let typing = ctx.wants_keyboard_input();
        let (fwd, back, left, right, brake) = ctx.input(|i| {
            (
                i.key_down(Key::W) || i.key_down(Key::ArrowUp),
                i.key_down(Key::S) || i.key_down(Key::ArrowDown),
                i.key_down(Key::A) || i.key_down(Key::ArrowLeft),
                i.key_down(Key::D) || i.key_down(Key::ArrowRight),
                i.key_down(Key::Space),
            )
        });
        let dt = self.clock.dt_seconds();
        if let Some(world) = self.universe.world_mut(self.selected) {
            for _ in 0..steps {
                let mut input = DVec3::ZERO;
                if !typing {
                    if left {
                        world.heading += TURN_RATE * dt;
                    }
                    if right {
                        world.heading -= TURN_RATE * dt;
                    }
                    let facing = DVec3::new(world.heading.cos(), world.heading.sin(), 0.0);
                    if fwd {
                        input += facing * THRUST;
                    }
                    if back {
                        input -= facing * THRUST * 0.5;
                    }
                    if brake {
                        input -= world.ship.vel.normalize_or_zero() * THRUST;
                    }
                }
                let v = gm_physics::step(&mut world.ship, &world.laws, &world.limits, input, dt);
                for violation in v {
                    *world.violations.entry(violation).or_insert(0) += 1;
                }
            }
        }
    }

    fn universe_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("universe");
        ui.label("every world is carved out of its parent's budget");
        ui.separator();
        let mut action: Option<(WorldId, bool)> = None; // (world, true = add child, false = delete)
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 80.0)
            .show(ui, |ui| {
                for (id, depth) in self.universe.walk() {
                    let Some(name) = self.universe.name(id) else {
                        continue;
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        let label = format!("{} {}", if depth == 0 { "◉" } else { "└" }, name);
                        if ui.selectable_label(id == self.selected, label).clicked() {
                            self.selected = id;
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text("add a child world")
                            .clicked()
                        {
                            action = Some((id, true));
                        }
                        if depth > 0
                            && ui
                                .small_button("x")
                                .on_hover_text("delete this world and everything inside it")
                                .clicked()
                        {
                            action = Some((id, false));
                        }
                    });
                    if let Some(frac) = self.universe.slots_used_fraction(id) {
                        ui.horizontal(|ui| {
                            ui.add_space(depth as f32 * 14.0 + 16.0);
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_width(140.0)
                                    .text("child slots used"),
                            );
                        });
                    }
                }
            });
        match action {
            Some((id, true)) => match self.universe.add_child(id) {
                Ok(child) => {
                    self.status = "created a child world".into();
                    self.selected = child;
                }
                Err(e) => self.status = format!("refused: {e}"),
            },
            Some((id, false)) => match self.universe.remove(id) {
                Ok(n) => {
                    self.status = format!("deleted {n} world(s), budget returned to parent");
                    if !self.universe.exists(self.selected) {
                        self.selected = self.universe.root();
                    }
                }
                Err(e) => self.status = format!("refused: {e}"),
            },
            None => {}
        }
        ui.separator();
        ui.label(&self.status);
    }

    fn laws_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("laws");
        let Some(world) = self.universe.world_mut(self.selected) else {
            return;
        };
        ui.label("presets");
        ui.horizontal_wrapped(|ui| {
            for (name, preset) in Laws::presets() {
                if ui.button(name).clicked() {
                    world.laws = preset;
                    world.laws.clamp_to(&world.ranges);
                }
            }
        });
        ui.separator();
        let r = world.ranges;
        let l = &mut world.laws;
        ui.label("physics model");
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.model, PhysicsModel::Realistic, "realistic");
            ui.radio_value(&mut l.model, PhysicsModel::Arcade, "arcade");
            ui.radio_value(&mut l.model, PhysicsModel::None, "none");
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.dimensions, Dimensions::Two, "2d");
            ui.radio_value(&mut l.dimensions, Dimensions::Three, "3d");
        });
        ui.label("gravity");
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.gravity_mode, GravityMode::Off, "off");
            ui.radio_value(&mut l.gravity_mode, GravityMode::Uniform, "uniform");
        });
        ui.add(egui::Slider::new(&mut l.gravity, r.gravity.min..=r.gravity.max).text("m/s^2"));
        ui.add(
            egui::Slider::new(&mut l.speed_limit, r.speed_limit.min..=r.speed_limit.max)
                .logarithmic(true)
                .text("speed limit m/s"),
        );
        ui.add(
            egui::Slider::new(&mut l.time_scale, r.time_scale.min..=r.time_scale.max)
                .logarithmic(true)
                .text("time scale"),
        );
        ui.add(
            egui::Slider::new(&mut l.linear_drag, r.linear_drag.min..=r.linear_drag.max)
                .text("drag"),
        );
        ui.checkbox(&mut l.conserve_momentum, "conserve momentum");
        l.clamp_to(&r);
        ui.small(format!(
            "this world's speed limit can't go above its parent's: max {:.0} m/s",
            r.speed_limit.max
        ));

        ui.separator();
        ui.heading("hard laws");
        ui.small("always enforced by the host, no dials");
        if world.violations.is_empty() {
            ui.label("no violations");
        }
        let mut list: Vec<_> = world.violations.iter().collect();
        list.sort_by_key(|(v, _)| format!("{v:?}"));
        for (v, n) in list {
            ui.label(format!("{v:?}: corrected {n} times"));
        }

        ui.separator();
        ui.heading("view");
        ui.add(
            egui::Slider::new(&mut self.zoom, 0.5..=40.0)
                .logarithmic(true)
                .text("zoom"),
        );
    }

    fn world_view(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(10, 12, 20));
        let Some(world) = self.universe.world(self.selected) else {
            return;
        };
        let center = rect.center();
        let px = self.zoom;

        // Grid that scrolls with the ship. Computed from the in-cell offset, so it stays
        // precise however far the ship flies.
        let local = world.ship.pos.local_metres();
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
        let o = gm_math::WorldPos::ORIGIN.camera_relative_f32(&world.ship.pos);
        let origin = center + Vec2::new(o[0] * px, -o[1] * px);
        if rect.expand(20.0).contains(origin) {
            painter.circle_stroke(
                origin,
                8.0,
                Stroke::new(1.5_f32, Color32::from_rgb(90, 200, 140)),
            );
            painter.text(
                origin + Vec2::new(10.0, -10.0),
                Align2::LEFT_BOTTOM,
                "origin",
                FontId::proportional(12.0),
                Color32::from_rgb(90, 200, 140),
            );
        }

        // The ship.
        let h = world.heading as f32;
        let dir = Vec2::new(h.cos(), -h.sin());
        let side = Vec2::new(-dir.y, dir.x);
        let size = 14.0;
        let ship = vec![
            center + dir * size,
            center - dir * size * 0.7 + side * size * 0.6,
            center - dir * size * 0.4,
            center - dir * size * 0.7 - side * size * 0.6,
        ];
        painter.add(egui::Shape::convex_polygon(
            ship,
            Color32::from_rgb(230, 200, 90),
            Stroke::new(1.0_f32, Color32::WHITE),
        ));
        let v = world.ship.vel;
        let vel_end = center + Vec2::new(v.x as f32, -(v.y as f32)) * px * 0.5;
        painter.line_segment(
            [center, vel_end],
            Stroke::new(1.0_f32, Color32::from_rgb(120, 170, 255)),
        );

        // Readout.
        let off = world.ship.pos.offset_from(&gm_math::WorldPos::ORIGIN);
        let text = format!(
            "world: {}\nspeed: {:.2} m/s (limit {:.0})\ndistance from origin: {:.1} km\ncell: {:?}\ntick: {}\n\nW/S thrust  A/D turn  space brake",
            world.name,
            world.ship.vel.length(),
            world.laws.speed_limit,
            (off[0].hypot(off[1])) / 1000.0,
            world.ship.pos.cell,
            self.clock.tick().0,
        );
        painter.text(
            rect.left_top() + Vec2::new(12.0, 10.0),
            Align2::LEFT_TOP,
            text,
            FontId::monospace(13.0),
            Color32::from_rgb(200, 205, 220),
        );
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.simulate(ctx);
        egui::SidePanel::left("universe")
            .default_width(260.0)
            .show(ctx, |ui| self.universe_panel(ui));
        egui::SidePanel::right("laws")
            .default_width(280.0)
            .show(ctx, |ui| self.laws_panel(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.world_view(ui));
        ctx.request_repaint();
    }
}
