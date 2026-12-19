//! shitty game model: starter sandbox.
//!
//! A tiny playable slice of the plan: a ship flying through precise world space, a laws panel
//! with dials for each world, and a universe tree where every world is paid for out of its
//! parent's budget. Only the selected world simulates; the rest stay frozen, which is the
//! simplest form of the plan's world states.
//!
//! The world's dimensions law drives everything: a 3D world gets a chase camera and full 3D
//! flight, a 2D world gets a top-down view with the ship held on the plane.
//!
//! Multiplayer is dispersed: you can host your own universe for visitors and visit someone
//! else's at the same time. There are no servers, only hosts.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod multiplayer;
mod universe;
mod view2d;
mod view3d;

use eframe::egui::{self, Align2, Color32, FontId, Key, Sense, Vec2};
use gm_core::TickClock;
use gm_laws::{Dimensions, GravityMode, Laws, PhysicsModel};
use gm_physics::{Body, Controls, Handling};
use multiplayer::Multiplayer;
use std::time::Instant;
use universe::{Universe, WorldId};

/// Another player's ship, ready to draw.
pub struct ShipView {
    pub body: Body,
    pub name: String,
}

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
    net: Multiplayer,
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
            net: {
                let mut net = Multiplayer::new();
                let args: Vec<String> = std::env::args().skip(1).collect();
                net.apply_args(&args, Instant::now());
                net
            },
        }
    }

    fn simulate(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_nanos() as u64;
        self.last_frame = now;
        let steps = self.clock.advance(elapsed);
        let dt = self.clock.dt_seconds();
        let typing = ctx.wants_keyboard_input();

        // While visiting, the controls fly our ship in the other host's world, so read them
        // with that world's dimensions. Our own ship stays parked at home.
        let visiting = self.net.is_visiting();
        let dims = match self.net.remote_view() {
            Some(r) if r.snapshot.three_d => Dimensions::Three,
            Some(_) => Dimensions::Two,
            None => self
                .universe
                .world(self.selected)
                .map(|w| w.laws.dimensions)
                .unwrap_or(Dimensions::Three),
        };
        let controls = if typing {
            Controls::default()
        } else {
            ctx.input(|i| read_controls(i, dims))
        };
        let own_controls = if visiting {
            Controls::default()
        } else {
            controls
        };

        if let Some(world) = self.universe.world_mut(self.selected) {
            for _ in 0..steps {
                let input = gm_physics::pilot(
                    &mut world.ship,
                    &world.laws,
                    &own_controls,
                    &Handling::default(),
                    dt,
                );
                let v = gm_physics::step(&mut world.ship, &world.laws, &world.limits, input, dt);
                for violation in v {
                    *world.violations.entry(violation).or_insert(0) += 1;
                }
            }
        }
        // Visitors fly in our worlds under our laws, whatever world we're looking at.
        for _ in 0..steps {
            self.universe.step_visitors(dt);
        }
        let tick = self.clock.tick().0;
        self.net
            .host_frame(&mut self.universe, self.selected, tick, now);
        self.net.visit_frame(&controls, steps > 0, now);
    }

    fn universe_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("universe");
        ui.label("every world is carved out of its parent's budget");
        ui.separator();
        let mut action: Option<(WorldId, bool)> = None; // (world, true = add child, false = delete)
        egui::ScrollArea::vertical()
            .id_salt("worlds")
            .max_height(ui.available_height() * 0.4)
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
        if !self.status.is_empty() {
            ui.small(&self.status);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("multiplayer")
            .show(ui, |ui| {
                self.net.panel(ui, &mut self.universe, Instant::now());
            });
    }

    fn laws_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("laws");
        if self.net.is_visiting() {
            ui.colored_label(
                Color32::from_rgb(90, 170, 200),
                "you're visiting another universe: its laws belong to its host. \
                 these dials change your own world.",
            );
        }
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

        // Visiting: draw the other host's world from its snapshot.
        if let Some(remote) = self.net.remote_view() {
            let dims = if remote.snapshot.three_d {
                Dimensions::Three
            } else {
                Dimensions::Two
            };
            let title = format!("visiting {}: {}", remote.host, remote.snapshot.world_name);
            let line = format!(
                "speed: {:.2} m/s (their limit {:.0})\nplayers here: {}",
                remote.me.body.vel.length(),
                remote.snapshot.speed_limit,
                remote.others.len() + 1
            );
            self.draw_scene(
                &painter,
                rect,
                dims,
                &remote.me.body,
                &remote.others,
                &title,
                &line,
            );
            return;
        }

        let Some(world) = self.universe.world(self.selected) else {
            return;
        };
        let others: Vec<ShipView> = world
            .visitors
            .values()
            .map(|v| ShipView {
                body: v.ship,
                name: v.name.clone(),
            })
            .collect();
        let title = format!("world: {}", world.name);
        let mut line = format!(
            "speed: {:.2} m/s (limit {:.0})",
            world.ship.vel.length(),
            world.laws.speed_limit
        );
        if self.net.is_hosting() {
            line.push_str(&format!("\nhosting: {} visitor(s) here", others.len()));
        }
        let (dims, ship) = (world.laws.dimensions, world.ship);
        self.draw_scene(&painter, rect, dims, &ship, &others, &title, &line);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scene(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        dims: Dimensions,
        ship: &Body,
        others: &[ShipView],
        title: &str,
        line: &str,
    ) {
        let painter = painter.clone();
        let off = ship.pos.offset_from(&gm_math::WorldPos::ORIGIN);
        let (mode, controls, place) = match dims {
            Dimensions::Two => {
                view2d::draw(&painter, rect, ship, others, self.zoom);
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
                view3d::draw(&painter, rect, ship, others, distance);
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
            "{title} ({mode})\n{line}\n{place}\ncell: {:?}\ntick: {}\n\n{controls}",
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
