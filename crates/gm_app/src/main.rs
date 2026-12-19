//! shitty game model: starter sandbox.
//!
//! A tiny playable slice of the plan: a ship flying through precise world space, a laws panel
//! with dials for each world, and a universe tree where every world is paid for out of its
//! parent's budget. Only the selected world simulates; the rest stay frozen, which is the
//! simplest form of the plan's world states.
//!
//! The world's dimensions law drives everything: a 3D world gets a chase camera and full 3D
//! flight, a 2D world gets a top-down view with the ship held on the plane.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod universe;
mod view2d;
mod view3d;

use eframe::egui::{self, Align2, Color32, FontId, Key, Sense, Vec2};
use gm_core::TickClock;
use gm_laws::{Dimensions, GravityMode, Laws, PhysicsModel};
use gm_physics::{Controls, Handling};
use std::time::Instant;
use universe::{Universe, WorldId};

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

/// Reads the keyboard into controls for a world with the given dimensions.
fn read_controls(i: &egui::InputState, dims: Dimensions) -> Controls {
    let axis = |pos: bool, neg: bool| (pos as i32 - neg as i32) as f64;
    match dims {
        Dimensions::Two => Controls {
            thrust: axis(
                i.key_down(Key::W) || i.key_down(Key::ArrowUp),
                i.key_down(Key::S) || i.key_down(Key::ArrowDown),
            ),
            yaw: axis(
                i.key_down(Key::A) || i.key_down(Key::ArrowLeft),
                i.key_down(Key::D) || i.key_down(Key::ArrowRight),
            ),
            brake: i.key_down(Key::Space),
            ..Default::default()
        },
        Dimensions::Three => Controls {
            thrust: axis(i.key_down(Key::W), i.key_down(Key::S)),
            yaw: axis(
                i.key_down(Key::A) || i.key_down(Key::ArrowLeft),
                i.key_down(Key::D) || i.key_down(Key::ArrowRight),
            ),
            pitch: axis(i.key_down(Key::ArrowUp), i.key_down(Key::ArrowDown)),
            roll: axis(i.key_down(Key::E), i.key_down(Key::Q)),
            brake: i.key_down(Key::Space),
        },
    }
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
        let dt = self.clock.dt_seconds();
        let typing = ctx.wants_keyboard_input();
        let Some(world) = self.universe.world_mut(self.selected) else {
            return;
        };
        let controls = if typing {
            Controls::default()
        } else {
            ctx.input(|i| read_controls(i, world.laws.dimensions))
        };
        for _ in 0..steps {
            let input = gm_physics::pilot(
                &mut world.ship,
                &world.laws,
                &controls,
                &Handling::default(),
                dt,
            );
            let v = gm_physics::step(&mut world.ship, &world.laws, &world.limits, input, dt);
            for violation in v {
                *world.violations.entry(violation).or_insert(0) += 1;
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
                    let Some(world) = self.universe.world(id) else {
                        continue;
                    };
                    let dims = match world.laws.dimensions {
                        Dimensions::Two => "2d",
                        Dimensions::Three => "3d",
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        let label = format!(
                            "{} {} ({dims})",
                            if depth == 0 { "◉" } else { "└" },
                            world.name
                        );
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
                                    .text(format!("child slots used {:.0}%", frac * 100.0)),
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
        ui.label("dimensions");
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.dimensions, Dimensions::Two, "2d")
                .on_hover_text("top-down view, ships held on the plane");
            ui.radio_value(&mut l.dimensions, Dimensions::Three, "3d")
                .on_hover_text("chase camera, full 3D flight");
        });
        ui.label("physics model");
        ui.horizontal(|ui| {
            ui.radio_value(&mut l.model, PhysicsModel::Realistic, "realistic");
            ui.radio_value(&mut l.model, PhysicsModel::Arcade, "arcade");
            ui.radio_value(&mut l.model, PhysicsModel::None, "none");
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
        painter.rect_filled(rect, 0.0, Color32::from_rgb(8, 10, 18));
        let Some(world) = self.universe.world(self.selected) else {
            return;
        };
        let ship = &world.ship;
        let off = ship.pos.offset_from(&gm_math::WorldPos::ORIGIN);
        let (mode, controls, place) = match world.laws.dimensions {
            Dimensions::Two => {
                view2d::draw(&painter, rect, ship, self.zoom);
                (
                    "2d top-down",
                    "W/S thrust  A/D turn  space brake",
                    format!(
                        "distance from origin: {:.1} km",
                        off[0].hypot(off[1]) / 1000.0
                    ),
                )
            }
            Dimensions::Three => {
                let distance = (240.0 / self.zoom as f64).clamp(8.0, 400.0);
                view3d::draw(&painter, rect, ship, distance);
                let dist = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
                (
                    "3d chase camera",
                    "W/S thrust  A/D yaw  up/down pitch  Q/E roll  space brake",
                    format!(
                        "distance from origin: {:.1} km\nheight above plane: {:.1} m",
                        dist / 1000.0,
                        off[2]
                    ),
                )
            }
        };
        let text = format!(
            "world: {} ({mode})\nspeed: {:.2} m/s (limit {:.0})\n{place}\ncell: {:?}\ntick: {}\n\n{controls}",
            world.name,
            ship.vel.length(),
            world.laws.speed_limit,
            ship.pos.cell,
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
