//! shitty game model: the app.
//!
//! Describe a world in plain words, or click an example, and the engine builds it: laws from
//! traits, solid content from a seeded generator (block world, hills, asteroids, city), loose
//! rocks that obey the laws, and a ship to fly. Every world is paid for out of its parent's
//! budget, 2D and 3D come from the same world, and multiplayer is hosts-only.
//!
//! Worlds stream in around you and keep refining while you play, up to the quality ceiling.
//!
//! Launch options: `--example <name>`, `--seed <n>`, `--prompt "<description>"`,
//! `--quality <0-3>`, plus the
//! multiplayer options `--host`, `--host-local`, `--visit <address>`, `--name`, `--port`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod llm;
mod multiplayer;
mod pad;
mod universe;
mod view2d;
mod view3d;

use eframe::egui::{self, Align2, Color32, FontId, Key, RichText, Sense, Vec2};
use gm_core::TickClock;
use gm_laws::traits::{self, Group, TRAITS};
use gm_laws::{Dimensions, GravityMode, PhysicsModel};
use gm_math::WorldPos;
use gm_model::{KeywordModel, WorldModel, WorldSpec, EXAMPLES};
use gm_physics::{Body, ControlScheme, Controls};
use gm_worldgen::stream::{Quality, Streamer, TIERS};
use gm_worldgen::{Content, Face, Kind};
use multiplayer::Multiplayer;
use std::sync::Arc;
use std::time::{Duration, Instant};
use universe::{Universe, WorldId};

/// Another player's ship, ready to draw.
pub struct ShipView {
    pub body: Body,
    pub name: String,
}

/// Everything a view needs to draw one frame.
pub struct Scene<'a> {
    pub ship: &'a Body,
    pub others: &'a [ShipView],
    pub props: &'a [Body],
    pub content: &'a Content,
    /// Streamed chunk meshes around the ship (3D).
    pub chunks: &'a [Arc<Vec<Face>>],
    pub ground: bool,
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 800.0])
        .with_title("shitty game model");
    // For automated captures: open without taking focus, off to the side.
    if args.iter().any(|a| a == "--test-window") {
        viewport = viewport.with_active(false).with_position([-2600.0, 60.0]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "shitty game model",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(&args)))),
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
    model: Box<dyn WorldModel>,
    prompt: String,
    toast: Option<(String, Instant)>,
    /// The local language model, if installed. Reads descriptions on a background thread.
    llm: llm::Llm,
    /// A description typed while the model was loading, to refine once it's ready.
    queued: Option<String>,
    /// The description the model is reading right now.
    asked: Option<String>,
    /// The model's last reading: what was asked, what it built, and when. Changing chips soon
    /// after counts as a correction the model learns from.
    last_reading: Option<(String, WorldSpec, Instant)>,
    /// Streams the visible world in around the ship and keeps refining it.
    stream: Option<Streamer>,
    /// Quality ceiling, 0 (shitty) to 3 (best).
    quality: u8,
    /// Connected controllers.
    pads: pad::Pads,
    /// The controller in use, if any, for the on-screen help.
    pad_name: Option<String>,
}

/// Reads the keyboard into controls for a world with the given dimensions.
fn read_controls(i: &egui::InputState, scheme: ControlScheme) -> Controls {
    let axis = |pos: bool, neg: bool| (pos as i32 - neg as i32) as f64;
    let left = i.key_down(Key::A) || i.key_down(Key::ArrowLeft);
    let right = i.key_down(Key::D) || i.key_down(Key::ArrowRight);
    let space = i.key_down(Key::Space);
    let shift = i.modifiers.shift;
    match scheme {
        ControlScheme::Flight2D => Controls {
            thrust: axis(
                i.key_down(Key::W) || i.key_down(Key::ArrowUp),
                i.key_down(Key::S) || i.key_down(Key::ArrowDown),
            ),
            yaw: axis(left, right),
            brake: space,
            ..Default::default()
        },
        ControlScheme::Platformer2D => Controls {
            strafe: axis(right, left),
            jump: space || i.key_down(Key::W) || i.key_down(Key::ArrowUp),
            brake: shift,
            ..Default::default()
        },
        ControlScheme::Flight3D => Controls {
            thrust: axis(i.key_down(Key::W), i.key_down(Key::S)),
            yaw: axis(left, right),
            pitch: axis(i.key_down(Key::ArrowUp), i.key_down(Key::ArrowDown)),
            roll: axis(i.key_down(Key::E), i.key_down(Key::Q)),
            brake: space,
            ..Default::default()
        },
        ControlScheme::Ground3D => Controls {
            thrust: axis(i.key_down(Key::W), i.key_down(Key::S)),
            yaw: axis(left, right),
            pitch: axis(i.key_down(Key::ArrowUp), i.key_down(Key::ArrowDown)),
            roll: axis(i.key_down(Key::E), i.key_down(Key::Q)),
            jump: space,
            brake: shift,
            ..Default::default()
        },
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

impl App {
    fn new(args: &[String]) -> Self {
        let universe = Universe::new();
        let selected = universe.root();
        let mut app = Self {
            universe,
            selected,
            clock: TickClock::new(60),
            last_frame: Instant::now(),
            zoom: 6.0,
            status: String::new(),
            net: {
                let mut net = Multiplayer::new();
                net.apply_args(args, Instant::now());
                net
            },
            model: Box::new(KeywordModel),
            prompt: EXAMPLES[0].prompt.to_string(),
            llm: llm::Llm::off(),
            queued: None,
            asked: None,
            last_reading: None,
            stream: None,
            pads: pad::Pads::new(),
            pad_name: None,
            quality: 2,
            toast: Some((
                "welcome! this is a block world. describe your own world in the panel on the right"
                    .into(),
                Instant::now(),
            )),
        };
        if let Some(q) = arg_value(args, "--quality").and_then(|s| s.parse::<u8>().ok()) {
            app.quality = q.min(3);
        }
        app.llm.set_enabled(app.quality >= 2);
        // Repeatable starting points from the command line.
        if let Some(name) = arg_value(args, "--example") {
            let wanted = name.replace('-', " ").to_lowercase();
            if let Some(i) = EXAMPLES.iter().position(|e| e.name == wanted) {
                app.load_example(i);
            }
        }
        if let Some(text) = arg_value(args, "--prompt") {
            app.prompt = text;
            app.make_it();
        }
        if let Some(seed) = arg_value(args, "--seed").and_then(|s| s.parse::<u32>().ok()) {
            if let Some(w) = app.universe.world(app.selected) {
                let mut spec = w.spec.clone();
                spec.recipe.seed = seed;
                app.set_spec(spec, format!("seed {seed}"));
            }
        }
        app
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// Applies a world description to the selected world and says what happened.
    fn set_spec(&mut self, spec: WorldSpec, what: String) {
        let applied = self.universe.apply_spec(self.selected, spec);
        let mut msg = what;
        if applied.regenerated {
            if let Some(w) = self.universe.world(self.selected) {
                msg.push_str(&format!(" · built {}", w.content.describe()));
            }
        }
        if applied.capped {
            msg.push_str(" · some values were capped by the parent world");
        }
        self.say(msg);
    }

    fn load_example(&mut self, i: usize) {
        let ex = &EXAMPLES[i];
        self.prompt = ex.prompt.to_string();
        let mut spec = gm_model::apply(&WorldSpec::default(), &self.model.interpret(ex.prompt));
        spec.recipe.seed = ex.seed;
        self.set_spec(spec, format!("example: {}", ex.name));
    }

    /// Applies the describe box to the selected world. With a local model loaded, the model
    /// reads it on a background thread and the result lands in a moment; otherwise the
    /// keyword model reads it right away.
    fn make_it(&mut self) {
        if self.llm.ready() && !self.prompt.trim().is_empty() && self.llm.submit(&self.prompt) {
            self.asked = Some(self.prompt.clone());
            self.say("the local model is reading that...");
            return;
        }
        if self.llm.loading() && !self.prompt.trim().is_empty() {
            // Answer instantly with keywords now; the model refines it when it's ready.
            self.queued = Some(self.prompt.clone());
        }
        let Some(w) = self.universe.world(self.selected) else {
            return;
        };
        let design = self.model.interpret(&self.prompt);
        if design.is_empty() {
            self.say("nothing in that description matched anything yet; try an example");
            return;
        }
        let spec = gm_model::apply(&w.spec, &design);
        let summary = spec.summary();
        self.set_spec(spec, summary);
    }

    /// Applies a finished reading from the local model.
    fn take_llm_result(&mut self) {
        if self.llm.ready() {
            if let Some(text) = self.queued.take() {
                if self.llm.submit(&text) {
                    self.asked = Some(text);
                    self.say("the local model is ready and is refining your last description...");
                }
            }
        }
        let Some((design, took)) = self.llm.poll() else {
            return;
        };
        let Some(w) = self.universe.world(self.selected) else {
            return;
        };
        if design.is_empty() {
            self.say(format!(
                "the local model found nothing to change ({:.1}s)",
                took.as_secs_f32()
            ));
            return;
        }
        let spec = gm_model::apply(&w.spec, &design);
        let note = design.notes.join(" · ");
        let when = if took.is_zero() {
            String::new()
        } else {
            format!(" · {:.1}s", took.as_secs_f32())
        };
        let msg = format!("{} · {note}{when}", spec.summary());
        self.set_spec(spec, msg);
        if let (Some(text), Some(w)) = (self.asked.take(), self.universe.world(self.selected)) {
            self.last_reading = Some((text, w.spec.clone(), Instant::now()));
        }
    }

    /// If the player changes chips soon after the model built a world, that's a correction:
    /// the model learns that the description meant the corrected world.
    fn maybe_learn(&mut self, before: &WorldSpec) {
        let Some((text, built, when)) = self.last_reading.clone() else {
            return;
        };
        if when.elapsed() > Duration::from_secs(120) || &built != before {
            return;
        }
        let Some(w) = self.universe.world(self.selected) else {
            return;
        };
        let now = w.spec.clone();
        let mut words = vec![now.recipe.kind.label().to_string()];
        words.extend(now.traits.iter().map(|t| t.to_string()));
        let answer = words.join(", ");
        if self.llm.learn(&text, &answer) {
            self.say(format!("learned: next time \"{text}\" means {answer}"));
            self.last_reading = Some((text, now, Instant::now()));
        }
    }

    /// Keeps the streamed chunks around the ship up to date. 2D worlds draw their slice
    /// directly, so they don't need it.
    fn refresh_stream(&mut self) {
        let (content, pos, three_d) = if let Some(r) = self.net.remote_view() {
            (r.content.clone(), r.me.body.pos, r.snapshot.three_d)
        } else if let Some(w) = self.universe.world(self.selected) {
            (
                w.content.clone(),
                w.ship.pos,
                w.laws.dimensions == Dimensions::Three,
            )
        } else {
            return;
        };
        let q = Quality::tier(self.quality);
        if self.stream.as_ref().map(|s| s.recipe()) != Some(content.recipe) {
            self.stream = Some(Streamer::new(
                (*content).clone(),
                Streamer::default_workers(),
                q,
            ));
        }
        if let (Some(s), true) = (&mut self.stream, three_d) {
            s.set_quality(q);
            let o = pos.offset_from(&WorldPos::ORIGIN);
            s.update(o[0], o[1]);
        }
    }

    fn simulate(&mut self, ctx: &egui::Context) {
        self.take_llm_result();
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_nanos() as u64;
        self.last_frame = now;
        let steps = self.clock.advance(elapsed);
        let dt = self.clock.dt_seconds();
        let typing = ctx.wants_keyboard_input();

        // While visiting, the controls fly our ship in the other host's world, so read them
        // with that world's control scheme. Our own ship stays parked at home.
        let visiting = self.net.is_visiting();
        let scheme = self.current_scheme();
        let keys = if typing {
            Controls::default()
        } else {
            ctx.input(|i| read_controls(i, scheme))
        };
        let pad = self.pads.read();
        self.pad_name = pad.as_ref().map(|(name, _)| name.clone());
        let controls = match pad {
            Some((_, state)) => pad::merge(keys, pad::controls(&state, scheme)),
            None => keys,
        };
        let own = if visiting {
            Controls::default()
        } else {
            controls
        };
        for _ in 0..steps {
            self.universe.tick(self.selected, &own, dt);
        }
        let tick = self.clock.tick().0;
        self.net
            .host_frame(&mut self.universe, self.selected, tick, now);
        self.net.visit_frame(&controls, steps > 0, now);
    }

    fn universe_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("universe");
        ui.small("worlds inside worlds. each one is paid for by its parent.");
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
                    let kind = world.spec.recipe.kind;
                    let tag = if kind == Kind::Empty {
                        String::new()
                    } else {
                        format!(" · {}", kind.label())
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        let label =
                            format!("{} {}{tag}", if depth == 0 { "" } else { "· " }, world.name);
                        if ui
                            .selectable_label(id == self.selected, label)
                            .on_hover_text(world.spec.summary())
                            .clicked()
                        {
                            self.selected = id;
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text("make a world inside this one")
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
                }
            });
        match action {
            Some((id, true)) => match self.universe.add_child(id) {
                Ok(child) => {
                    self.selected = child;
                    self.say("made a world inside it: same traits, new seed");
                }
                Err(e) => self.say(format!("can't: {e}")),
            },
            Some((id, false)) => match self.universe.remove(id) {
                Ok(n) => {
                    self.say(format!(
                        "deleted {n} world(s); the budget went back to the parent"
                    ));
                    if !self.universe.exists(self.selected) {
                        self.selected = self.universe.root();
                    }
                }
                Err(e) => self.say(format!("can't: {e}")),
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

    fn world_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("world");
        if self.net.is_visiting() {
            ui.colored_label(
                Color32::from_rgb(90, 170, 200),
                "you're visiting someone else's universe. this panel edits your own.",
            );
        }
        let Some(world) = self.universe.world(self.selected) else {
            return;
        };
        let current = world.spec.clone();
        let custom = world.custom;
        ui.label(RichText::new(current.summary()).strong());

        // The quality ceiling: how good it may get. Refinement keeps working up to it.
        let mut q = self.quality;
        ui.horizontal(|ui| {
            ui.label("quality");
            ui.add(
                egui::Slider::new(&mut q, 0..=3)
                    .custom_formatter(|v, _| TIERS[v as usize].to_string())
                    .custom_parser(|s| TIERS.iter().position(|t| *t == s).map(|i| i as f64)),
            );
        });
        ui.small(match q {
            0 => "chunky and close; the instant keyword reader handles descriptions",
            1 => "see further, still chunky; keyword reader",
            2 => {
                "sharp nearby, refining further while you play; the local model reads descriptions"
            }
            _ => "sharpest and furthest; the local model reads descriptions",
        });
        if q != self.quality {
            self.quality = q;
            self.llm.set_enabled(q >= 2);
            self.say(format!(
                "quality: {} (the world refines up to this)",
                TIERS[q as usize]
            ));
        }
        ui.add_space(6.0);

        // The describe box, with a live preview of what it will do.
        let mut make = false;
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.prompt)
                .hint_text("describe a world, e.g. \"blocky hills with low gravity\"")
                .desired_width(f32::INFINITY),
        );
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            make = true;
        }
        let design = self.model.interpret(&self.prompt);
        let preview = gm_model::apply(&current, &design);
        let model_on = self.llm.loaded();
        let thinking = self.llm.busy();
        ui.horizontal(|ui| {
            let can = if model_on {
                !thinking && !self.prompt.trim().is_empty()
            } else {
                preview != current
            };
            if ui
                .add_enabled(can, egui::Button::new("make it"))
                .on_hover_text("or press enter")
                .clicked()
            {
                make = true;
            }
            if thinking {
                ui.add(egui::Spinner::new());
                ui.small("thinking...");
            } else if preview != current {
                let lead = if model_on {
                    "quick preview"
                } else {
                    "will become"
                };
                ui.small(format!("{lead}: {}", preview.summary()));
            } else if !self.prompt.trim().is_empty() && !model_on {
                ui.small("that's already this world");
            }
        });
        if model_on && !thinking {
            ui.small("press enter and the local model reads it properly");
        }
        if !design.notes.is_empty() {
            ui.small(format!("read as: {}", design.notes.join(", ")));
        }
        if !design.unknown.is_empty() && !model_on {
            ui.small(
                RichText::new(format!("didn't understand: {}", design.unknown.join(", ")))
                    .color(Color32::from_rgb(200, 150, 90)),
            );
        }
        ui.small(RichText::new(format!("read by: {}", self.llm.status_text())).weak());

        // Examples: each is just a prompt plus a seed.
        ui.separator();
        ui.label("examples");
        ui.small("click one, then change the words and press enter");
        let mut load = None;
        ui.horizontal_wrapped(|ui| {
            for (i, ex) in EXAMPLES.iter().enumerate() {
                if ui.button(ex.name).on_hover_text(ex.prompt).clicked() {
                    load = Some(i);
                }
            }
        });

        // What this world is made of: content and traits, each removable.
        ui.separator();
        ui.label("this world");
        let mut next: Option<(WorldSpec, String)> = None;
        ui.horizontal_wrapped(|ui| {
            let kind = current.recipe.kind;
            if kind != Kind::Empty {
                if ui
                    .button(format!("{} ×", kind.label()))
                    .on_hover_text(format!("{}\nclick to remove", kind.hint()))
                    .clicked()
                {
                    let mut s = current.clone();
                    s.recipe.kind = Kind::Empty;
                    next = Some((s, format!("removed {}", kind.label())));
                }
                if ui
                    .button("new seed")
                    .on_hover_text("same kind of world, different layout")
                    .clicked()
                {
                    let mut s = current.clone();
                    s.recipe.seed = gm_model::next_seed(s.recipe.seed);
                    next = Some((s, "new seed".into()));
                }
            }
            ui.menu_button("+ content", |ui| {
                for k in Kind::ALL.into_iter().filter(|k| *k != Kind::Empty) {
                    if ui
                        .add_enabled(k != kind, egui::Button::new(k.label()))
                        .on_hover_text(k.hint())
                        .clicked()
                    {
                        let mut s = current.clone();
                        s.recipe.kind = k;
                        next = Some((s, format!("{}: {}", k.label(), k.hint())));
                        ui.close_menu();
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            for key in &current.traits {
                let hint = traits::find(key).map(|t| t.hint).unwrap_or("");
                if ui
                    .button(format!("{key} ×"))
                    .on_hover_text(format!("{hint}\nclick to remove"))
                    .clicked()
                {
                    let mut s = current.clone();
                    s.traits.retain(|k| k != key);
                    next = Some((s, format!("removed {key}")));
                }
            }
            if custom
                && ui
                    .button("hand tweaks ×")
                    .on_hover_text("you changed the sliders below; click to go back to the traits")
                    .clicked()
            {
                next = Some((current.clone(), "back to the traits".into()));
            }
            ui.menu_button("+ trait", |ui| {
                for g in Group::ALL {
                    ui.label(RichText::new(g.label()).weak());
                    for t in TRAITS.iter().filter(|t| t.group == g) {
                        let active = current.traits.contains(&t.key);
                        if ui
                            .add_enabled(!active, egui::Button::new(t.key))
                            .on_hover_text(t.hint)
                            .clicked()
                        {
                            let mut s = current.clone();
                            traits::add(&mut s.traits, t.key);
                            next = Some((s, format!("{}: {}", t.key, t.hint)));
                            ui.close_menu();
                        }
                    }
                }
            });
        });

        // Fine-tuning and the safety net, tucked away.
        ui.separator();
        let mut tweaked = false;
        if let Some(world) = self.universe.world_mut(self.selected) {
            let r = world.ranges;
            egui::CollapsingHeader::new("fine-tune")
                .default_open(false)
                .show(ui, |ui| {
                    let l = &mut world.laws;
                    let before = *l;
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut l.dimensions, Dimensions::Two, "2d");
                        ui.radio_value(&mut l.dimensions, Dimensions::Three, "3d");
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut l.model, PhysicsModel::Realistic, "drifty");
                        ui.radio_value(&mut l.model, PhysicsModel::Arcade, "arcade");
                        ui.radio_value(&mut l.model, PhysicsModel::None, "direct");
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut l.gravity_mode, GravityMode::Off, "no gravity");
                        ui.radio_value(&mut l.gravity_mode, GravityMode::Uniform, "gravity");
                        ui.checkbox(&mut l.ground, "ground");
                    });
                    ui.add(
                        egui::Slider::new(&mut l.gravity, r.gravity.min..=r.gravity.max)
                            .text("gravity m/s²"),
                    );
                    ui.add(
                        egui::Slider::new(
                            &mut l.speed_limit,
                            r.speed_limit.min..=r.speed_limit.max,
                        )
                        .logarithmic(true)
                        .text("speed limit m/s"),
                    );
                    ui.add(
                        egui::Slider::new(&mut l.time_scale, r.time_scale.min..=r.time_scale.max)
                            .logarithmic(true)
                            .text("time scale"),
                    );
                    ui.add(
                        egui::Slider::new(
                            &mut l.linear_drag,
                            r.linear_drag.min..=r.linear_drag.max,
                        )
                        .text("drag"),
                    );
                    ui.add(
                        egui::Slider::new(
                            &mut l.restitution,
                            r.restitution.min..=r.restitution.max,
                        )
                        .text("bounce"),
                    );
                    l.clamp_to(&r);
                    tweaked = *l != before;
                    ui.small(format!(
                        "limits come from the parent world: top speed {:.0} m/s",
                        r.speed_limit.max
                    ));
                });
            if tweaked {
                world.custom = true;
            }
            egui::CollapsingHeader::new("safety net")
                .default_open(false)
                .show(ui, |ui| {
                    ui.small("hard laws the engine enforces every tick, whatever the dials say");
                    if world.violations.is_empty() {
                        ui.label("nothing needed correcting");
                    }
                    let mut list: Vec<_> = world.violations.iter().collect();
                    list.sort_by_key(|(v, _)| format!("{v:?}"));
                    for (v, n) in list {
                        ui.label(format!("{v:?}: corrected {n} times"));
                    }
                });
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.5..=40.0)
                    .logarithmic(true)
                    .text("zoom"),
            );
        });
        let reset = ui
            .button("reset ship and rocks")
            .on_hover_text("put everything back where it started")
            .clicked();

        if let Some(i) = load {
            self.load_example(i);
        } else if make {
            self.make_it();
        } else if let Some((s, what)) = next {
            self.set_spec(s, what);
            self.maybe_learn(&current);
        }
        if reset {
            self.universe.reset_world(self.selected);
            self.say("reset");
        }
    }

    fn world_view(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let painter = ui.painter_at(rect);

        // Visiting: draw the other host's world from its snapshot and recipe.
        if let Some(remote) = self.net.remote_view() {
            let dims = if remote.snapshot.three_d {
                Dimensions::Three
            } else {
                Dimensions::Two
            };
            let chunks = self.stream.as_ref().map(|s| s.chunks()).unwrap_or_default();
            let scene = Scene {
                ship: &remote.me.body,
                others: &remote.others,
                props: &[],
                content: &remote.content,
                chunks: &chunks,
                ground: remote.snapshot.ground,
            };
            let title = format!("visiting {}: {}", remote.host, remote.snapshot.world_name);
            let line = format!(
                "{} · speed {:.1} m/s · players here: {}",
                remote.content.describe(),
                remote.me.body.vel.length(),
                remote.others.len() + 1
            );
            self.draw_scene(&painter, rect, dims, &scene, &title, &line);
        } else if let Some(world) = self.universe.world(self.selected) {
            let others: Vec<ShipView> = world
                .visitors
                .values()
                .map(|v| ShipView {
                    body: v.ship,
                    name: v.name.clone(),
                })
                .collect();
            let chunks = self.stream.as_ref().map(|s| s.chunks()).unwrap_or_default();
            let scene = Scene {
                ship: &world.ship,
                others: &others,
                props: &world.props,
                content: &world.content,
                chunks: &chunks,
                ground: world.laws.ground,
            };
            let title = format!("{}: {}", world.name, world.content.describe());
            let mut line = format!(
                "speed {:.1} m/s (limit {:.0})",
                world.ship.vel.length(),
                world.laws.speed_limit
            );
            if self.net.is_hosting() {
                line.push_str(&format!(" · hosting: {} visitor(s) here", others.len()));
            }
            self.draw_scene(&painter, rect, world.laws.dimensions, &scene, &title, &line);
        }

        // A short message about whatever just changed.
        if let Some((text, at)) = &self.toast {
            let age = at.elapsed();
            if age < Duration::from_secs(5) {
                let alpha = if age > Duration::from_secs(4) {
                    1.0 - (age.as_secs_f32() - 4.0)
                } else {
                    1.0
                };
                let pos = rect.center_bottom() - Vec2::new(0.0, 60.0);
                let galley = painter.layout(
                    text.clone(),
                    FontId::proportional(15.0),
                    Color32::from_white_alpha((alpha * 255.0) as u8),
                    rect.width() * 0.7,
                );
                let size = galley.size() + Vec2::new(24.0, 14.0);
                let bg = egui::Rect::from_center_size(pos, size);
                painter.rect_filled(bg, 8.0, Color32::from_black_alpha((alpha * 180.0) as u8));
                painter.galley(bg.min + Vec2::new(12.0, 7.0), galley, Color32::WHITE);
            } else {
                self.toast = None;
            }
        }
    }

    /// The control model's choice for whatever world is on screen.
    fn current_scheme(&self) -> ControlScheme {
        if let Some(r) = self.net.remote_view() {
            // Visiting: the snapshot says whether the host's world is 3D and has ground.
            return match (r.snapshot.three_d, r.snapshot.ground) {
                (true, false) => ControlScheme::Flight3D,
                (true, true) => ControlScheme::Ground3D,
                (false, false) => ControlScheme::Flight2D,
                (false, true) => ControlScheme::Platformer2D,
            };
        }
        self.universe
            .world(self.selected)
            .map(|w| ControlScheme::for_laws(&w.laws))
            .unwrap_or(ControlScheme::Flight3D)
    }

    fn draw_scene(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        dims: Dimensions,
        scene: &Scene,
        title: &str,
        line: &str,
    ) {
        let mode = match dims {
            Dimensions::Two => {
                view2d::draw(painter, rect, scene, self.zoom);
                "2d"
            }
            Dimensions::Three => {
                let distance = (240.0 / self.zoom as f64).clamp(8.0, 400.0);
                view3d::draw(painter, rect, scene, distance);
                "3d"
            }
        };
        let scheme = self.current_scheme();
        let controls = match &self.pad_name {
            Some(name) => format!(
                "{} controls:  {}\n{name}:  {}",
                scheme.label(),
                scheme.help(),
                pad::help(scheme)
            ),
            None => format!("{} controls:  {}", scheme.label(), scheme.help()),
        };
        let detail = match (&self.stream, dims) {
            (Some(s), Dimensions::Three) => format!(
                "\n{} · quality {}",
                s.status(),
                TIERS[self.quality as usize]
            ),
            _ => String::new(),
        };
        let text = format!("{title} ({mode})\n{line}{detail}\n\n{controls}");
        painter.text(
            rect.left_top() + Vec2::new(12.0, 10.0),
            Align2::LEFT_TOP,
            text,
            FontId::monospace(13.0),
            Color32::from_rgb(210, 215, 230),
        );
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.simulate(ctx);
        self.refresh_stream();
        egui::SidePanel::left("universe")
            .default_width(250.0)
            .show(ctx, |ui| self.universe_panel(ui));
        egui::SidePanel::right("world")
            .default_width(320.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("world-panel")
                    .show(ui, |ui| self.world_panel(ui));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.world_view(ui));
        ctx.request_repaint();
    }
}
