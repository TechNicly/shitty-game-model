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

mod actors;
mod game_ui;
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
use gm_model::intent::{self, Action};
use gm_model::{KeywordModel, WorldModel, WorldSpec, EXAMPLES};
use gm_physics::{Body, ControlScheme, Controls};

/// Placeholder in a reply while the local model reads the world part.
const THINKING: &str = "the local model is reading the world part...";
use gm_worldgen::stream::{Quality, Streamer, TIERS};
use gm_worldgen::{Content, Face, Kind};
use multiplayer::Multiplayer;
use std::sync::{mpsc, Arc};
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
    pub actors: &'a [actors::Actor],
    /// A game's things, walls and trail.
    pub things: &'a [game_ui::Thing],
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
    /// Quality ceiling, 0 (shitty) to 3 (best). Also how hard the sub-models iterate.
    quality: u8,
    /// Per-sub-model iterations from the advanced panel, overriding the quality tier's.
    effort: Option<gm_gamemodel::Effort>,
    /// The conversation so far: what you typed and what happened.
    log: Vec<(String, String)>,
    /// The log line waiting for the local model's reading, and the placeholder in it.
    pending: Option<usize>,
    /// World states before each request, newest last, for undo.
    history: Vec<universe::WorldState>,
    /// Whether the local model may load. Separate from quality.
    model_on: bool,
    /// Connected controllers.
    pads: pad::Pads,
    /// The controller in use, if any, for the on-screen help.
    pad_name: Option<String>,
    /// The game model, loaded from the library at start.
    gamemodel: Option<Arc<gm_gamemodel::GameModel>>,
    /// A game being written in the background: the log line to fill in, and the result.
    game_job: Option<(usize, mpsc::Receiver<(gm_gamemodel::Made, f32)>)>,
    /// How the current game was made, for the panel.
    game_info: Option<GameInfo>,
    /// Retraining the game model in a separate low-priority process.
    trainer: Option<(std::process::Child, Instant)>,
    /// Controller face buttons last frame, for presses.
    pad_was: (bool, bool, bool),
}

/// How a game was made.
struct GameInfo {
    prompt: String,
    by_model: bool,
    depth: String,
    closest: String,
    novelty: f64,
    seconds: f32,
    saved: Option<String>,
}

const WRITING: &str = "the game model is writing a game...";

/// A seed for placing a made game's things.
fn spec_seed(made: &gm_gamemodel::Made) -> u64 {
    made.game
        .tokens()
        .iter()
        .fold(1469598103934665603u64, |h, t| {
            t.bytes()
                .fold(h, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
        })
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
            prompt: String::new(),
            log: Vec::new(),
            pending: None,
            history: Vec::new(),
            model_on: true,
            llm: llm::Llm::off(),
            queued: None,
            asked: None,
            last_reading: None,
            stream: None,
            pads: pad::Pads::new(),
            pad_name: None,
            gamemodel: gm_game::library::find_dir()
                .map(|d| Arc::new(gm_gamemodel::GameModel::load(&d))),
            game_job: None,
            game_info: None,
            trainer: None,
            pad_was: (false, false, false),
            quality: 2,
            effort: None,
            toast: Some((
                "welcome! type anything in the box on the right: a world, things to add, or where to go"
                    .into(),
                Instant::now(),
            )),
        };
        if let Some(q) = arg_value(args, "--quality").and_then(|s| s.parse::<u8>().ok()) {
            app.quality = q.min(3);
        }
        if args.iter().any(|a| a == "--no-model") {
            app.model_on = false;
        }
        app.llm.set_enabled(app.model_on);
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

    /// Handles a line from the prompt box: actions happen at once, named things appear, and
    /// the world part goes to the local model (or the keyword reader). Every line gets a reply.
    fn make_it(&mut self) {
        let text = self.prompt.trim().to_string();
        if text.is_empty() {
            return;
        }
        let req = intent::read(&text);
        // A line that undoes doesn't save a state first, or undo would just undo itself.
        if !req.actions.contains(&Action::Undo) {
            if let Some(state) = self.universe.save_state(self.selected) {
                self.history.push(state);
                if self.history.len() > 30 {
                    self.history.remove(0);
                }
            }
        }
        let mut said: Vec<String> = Vec::new();
        for a in &req.actions {
            said.push(self.act(a));
        }
        // The world part. A line with nothing recognisable still goes to the local model,
        // which may read more into it than the keywords did.
        let design_text = if req.design.is_empty() && req.actions.is_empty() {
            text.clone()
        } else {
            req.design.clone()
        };
        if !design_text.is_empty() {
            if self.llm.ready() && self.llm.submit(&design_text) {
                self.asked = Some(design_text);
                self.pending = Some(self.log.len());
                said.insert(0, THINKING.to_string());
            } else {
                if self.llm.loading() {
                    // Answer with keywords now; the model refines it when it's ready.
                    self.queued = Some(design_text.clone());
                }
                let design = self.model.interpret(&design_text);
                if let Some(w) = self.universe.world(self.selected) {
                    if !design.is_empty() {
                        let spec = gm_model::apply(&w.spec, &design);
                        let summary = spec.summary();
                        self.set_spec(spec, summary.clone());
                        said.insert(0, summary);
                    } else if req.actions.is_empty() {
                        said.push(
                            "i couldn't find a world, a thing or a place in that. try \"a city with robots\", \"add 3 dragons\" or \"teleport me into the sky\""
                                .into(),
                        );
                    }
                }
            }
        }
        let reply = said.join(" · ");
        self.say(reply.clone());
        self.log.push((text, reply));
        if let Some(job) = &mut self.game_job {
            if job.0 == usize::MAX {
                job.0 = self.log.len() - 1;
            }
        }
        if self.log.len() > 50 {
            self.log.remove(0);
            self.pending = self.pending.and_then(|i| i.checked_sub(1));
        }
        self.prompt.clear();
    }

    /// Does one action now and says what happened.
    fn act(&mut self, a: &Action) -> String {
        let id = self.selected;
        match a {
            Action::Undo => match self.history.pop() {
                Some(state) => {
                    self.universe.restore_state(id, state);
                    "undone".into()
                }
                None => "nothing to undo".into(),
            },
            Action::Teleport(place) => match self.universe.teleport(id, *place) {
                Ok(()) => intent::describe_action(a).replace("teleport", "teleported"),
                Err(why) => why.into(),
            },
            Action::Spawn { thing, count } => match self.universe.spawn(id, thing, *count) {
                0 => format!(
                    "no room for more things ({} max); try \"clear everything\"",
                    actors::MAX_ACTORS
                ),
                n => format!("added {n} {}", intent::plural(thing, n as u32)),
            },
            Action::Clear(thing) => match (self.universe.clear(id, thing.as_deref()), thing) {
                (0, Some(t)) => format!("there weren't any {} here", intent::plural(t, 2)),
                (0, None) => "there was nothing to remove".into(),
                (n, _) => format!("removed {n}"),
            },
            Action::Stop => {
                self.universe.stop(id);
                "stopped".into()
            }
            Action::Fly(true) => {
                self.universe.set_fly(id, true);
                "you can fly now: gravity doesn't pull you (say \"stop flying\" to walk)".into()
            }
            Action::Fly(false) => {
                self.universe.set_fly(id, false);
                "walking again".into()
            }
            Action::Restart => {
                self.universe.reset_world(id);
                "reset: you're back at the start".into()
            }
            Action::Game(text) => self.write_game(text),
            Action::Unsupported(why) => why.clone(),
        }
    }

    /// Starts the game model writing a game on a background thread.
    fn write_game(&mut self, prompt: &str) -> String {
        let Some(model) = self.gamemodel.clone() else {
            return "the game model can't find its library folder (library/games)".into();
        };
        if self.game_job.is_some() {
            return "the game model is still writing the last one".into();
        }
        let (tx, rx) = mpsc::channel();
        let prompt = prompt.to_string();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        // The quality slider is also how hard the sub-models iterate.
        let effort = self
            .effort
            .unwrap_or_else(|| gm_gamemodel::Effort::tier(self.quality));
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let made = model.make_with(&prompt, seed, effort);
            let _ = tx.send((made, t0.elapsed().as_secs_f32()));
        });
        self.game_job = Some((usize::MAX, rx));
        WRITING.into()
    }

    /// Picks up a finished game and starts it.
    fn take_game(&mut self) {
        let Some((line, rx)) = &self.game_job else {
            return;
        };
        let Ok((made, secs)) = rx.try_recv() else {
            return;
        };
        let line = *line;
        self.game_job = None;
        let g = made.game.clone();
        let design = gm_game::play::world_design(&g.world);
        let mut spec = gm_model::apply(&WorldSpec::default(), &self.model.interpret(&design));
        spec.recipe.seed = (made.novelty * 1e6) as u32 ^ secs.to_bits();
        self.set_spec(spec, format!("made \"{}\"", g.title));
        let map = made.map.clone();
        self.universe
            .start_game(self.selected, g.clone(), map, spec_seed(&made));
        let objective = self
            .universe
            .world(self.selected)
            .and_then(|w| w.game.as_ref())
            .map(|r| r.play.objective())
            .unwrap_or_default();
        let how = if made.by_model {
            format!(
                "written by the game model in {secs:.1}s · depth {} · closest library game: {} ({:.0}% different)",
                made.depth.word(),
                made.closest,
                made.novelty * 100.0
            )
        } else {
            "the game model isn't trained yet, so this is a library game, mutated".to_string()
        };
        let reply = format!("made \"{}\". goal: {objective}. {how}", g.title);
        if let Some((_, r)) = self.log.get_mut(line) {
            *r = r.replacen(WRITING, &reply, 1);
        }
        self.say(reply);
        self.game_info = Some(GameInfo {
            prompt: self.log.get(line).map(|l| l.0.clone()).unwrap_or_default(),
            by_model: made.by_model,
            depth: made.depth.word().into(),
            closest: made.closest.clone(),
            novelty: made.novelty,
            seconds: secs,
            saved: None,
        });
    }

    /// The game section of the panel: how it was made, play again, stop, save, the code.
    fn game_panel(&mut self, ui: &mut egui::Ui) {
        let run = self
            .universe
            .world(self.selected)
            .and_then(|w| w.game.clone());
        if let Some(run) = run {
            ui.separator();
            ui.label(RichText::new(format!("game: {}", run.source.title)).strong());
            if let Some(info) = &self.game_info {
                let how = if info.by_model {
                    format!(
                        "written by the local game model in {:.1}s · depth {} · closest library game \"{}\", {:.0}% different",
                        info.seconds,
                        info.depth,
                        info.closest,
                        info.novelty * 100.0
                    )
                } else {
                    "not trained yet: a library game, mutated".into()
                };
                ui.small(format!("you asked: \"{}\"", info.prompt));
                ui.small(how);
            }
            ui.horizontal(|ui| {
                if ui.button("play again").clicked() {
                    self.universe.restart_game(self.selected);
                }
                if ui.button("stop game").clicked() {
                    self.universe.stop_game(self.selected);
                }
                if ui
                    .button("save to library")
                    .on_hover_text("adds it to library/games so the game model learns from it next time it's trained")
                    .clicked()
                {
                    self.save_game(&run.source);
                }
            });
            if let Some(saved) = self.game_info.as_ref().and_then(|i| i.saved.clone()) {
                ui.small(format!("saved as {saved}"));
            }
            egui::CollapsingHeader::new("the code")
                .id_salt("game-code")
                .show(ui, |ui| {
                    ui.small("the program the model wrote; the engine runs exactly this");
                    let mut text = run.source.to_text();
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .id_salt("game-code-scroll")
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        });
                });
        }
        self.trainer_panel(ui);
    }

    fn save_game(&mut self, g: &gm_game::Game) {
        let Some(dir) = gm_game::library::find_dir() else {
            self.say("can't find the library folder");
            return;
        };
        let mut lib = gm_game::library::Library {
            dir,
            ..Default::default()
        };
        match lib.save(g) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.say(format!(
                    "saved {name} to the library; retrain the game model to learn from it"
                ));
                if let Some(info) = &mut self.game_info {
                    info.saved = Some(name);
                }
            }
            Err(e) => self.say(format!("couldn't save: {e}")),
        }
    }

    /// Retraining: runs the game model's trainer as a separate low-priority program.
    fn trainer_panel(&mut self, ui: &mut egui::Ui) {
        let Some(model) = self.gamemodel.clone() else {
            return;
        };
        ui.separator();
        ui.label(RichText::new("game model").strong());
        let lib = &model.library;
        ui.small(format!(
            "{} games and {} maps in the library · {}",
            lib.games.len(),
            lib.maps.len(),
            if model.ready() {
                "trained"
            } else {
                "not trained yet"
            }
        ));
        if let Some((child, started)) = &mut self.trainer {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let ok = status.success();
                    self.trainer = None;
                    if ok {
                        if let Some(d) = gm_game::library::find_dir() {
                            self.gamemodel = Some(Arc::new(gm_gamemodel::GameModel::load(&d)));
                        }
                        self.say("the game model finished training and reloaded");
                    } else {
                        self.say("training stopped with an error");
                    }
                }
                _ => {
                    ui.small(format!(
                        "training on this pc... {:.0} min so far (it runs at low priority)",
                        started.elapsed().as_secs_f32() / 60.0
                    ));
                }
            }
        } else if ui
            .button("retrain on the library")
            .on_hover_text("about 15 minutes at low priority; the game keeps running")
            .clicked()
        {
            self.start_trainer();
        }
    }

    fn start_trainer(&mut self) {
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("gm_gamemodel.exe")))
            .filter(|p| p.exists());
        let Some(exe) = exe else {
            self.say("the trainer (gm_gamemodel.exe) isn't next to the game; build it with cargo build --release -p gm_gamemodel");
            return;
        };
        let dir = gm_game::library::find_dir()
            .and_then(|d| d.parent().map(|p| p.to_path_buf()))
            .unwrap_or_default();
        let mut cmd = std::process::Command::new(exe);
        cmd.args(["train", "8", "80"])
            .current_dir(dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Below normal priority, no console window.
            cmd.creation_flags(0x0000_4000 | 0x0800_0000);
        }
        match cmd.spawn() {
            Ok(child) => {
                self.trainer = Some((child, Instant::now()));
                self.say("training the game model on the library at low priority...");
            }
            Err(e) => self.say(format!("couldn't start training: {e}")),
        }
    }

    /// Puts the selected world back how it was before the last request.
    fn undo(&mut self) {
        let reply = self.act(&Action::Undo);
        self.say(reply.clone());
        self.log.push(("undo".into(), reply));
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
            let msg = format!(
                "the local model found nothing to change in the world ({:.1}s)",
                took.as_secs_f32()
            );
            self.fill_pending(&msg);
            self.say(msg);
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
        self.fill_pending(&spec.summary());
        self.set_spec(spec, msg);
        if let (Some(text), Some(w)) = (self.asked.take(), self.universe.world(self.selected)) {
            self.last_reading = Some((text, w.spec.clone(), Instant::now()));
        }
    }

    /// Replaces the "reading..." placeholder in the waiting log line with the model's answer.
    fn fill_pending(&mut self, answer: &str) {
        if let Some((_, reply)) = self.pending.take().and_then(|i| self.log.get_mut(i)) {
            *reply = reply.replacen(THINKING, answer, 1);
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
        self.take_game();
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
        // Game buttons: E or T talks, F fires, R plays again; X, Y and Start on a controller.
        let (talk, fire, again) = if typing {
            (false, false, false)
        } else {
            ctx.input(|i| {
                (
                    i.key_pressed(Key::E) || i.key_pressed(Key::T),
                    i.key_pressed(Key::F),
                    i.key_pressed(Key::R),
                )
            })
        };
        let now_pad = pad
            .as_ref()
            .map_or((false, false, false), |(_, s)| (s.west, s.north, s.start));
        let pressed = |now: bool, was: bool| now && !was;
        let talk = talk || pressed(now_pad.0, self.pad_was.0);
        let fire = fire || pressed(now_pad.1, self.pad_was.1);
        let again = again || pressed(now_pad.2, self.pad_was.2);
        self.pad_was = now_pad;
        if !visiting {
            self.universe.game_input(
                self.selected,
                gm_game::Input {
                    fire,
                    interact: talk,
                    jump: false,
                },
            );
            let over = self
                .universe
                .world(self.selected)
                .and_then(|w| w.game.as_ref())
                .is_some_and(|g| g.play.outcome != gm_game::Outcome::Playing);
            if again && over {
                self.universe.restart_game(self.selected);
            }
        }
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
        self.game_panel(ui);
        if self.universe.world(self.selected).is_none() {
            return;
        }

        // The conversation: what you asked and what happened, newest at the bottom.
        if self.log.is_empty() {
            ui.small(
                RichText::new("type anything: a game, a world, things to add, or where to go")
                    .weak(),
            );
            for tip in [
                "make shitty fallout",
                "a snake game in a city with cops",
                "a zombie shooter on the moon",
                "a city with robots",
                "teleport me into the sky",
            ] {
                if ui
                    .small_button(format!("\"{tip}\""))
                    .on_hover_text("click to try it")
                    .clicked()
                {
                    self.prompt = tip.to_string();
                    self.make_it();
                }
            }
        } else {
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for (you, reply) in &self.log {
                        ui.label(
                            RichText::new(format!("> {you}"))
                                .color(Color32::from_rgb(170, 200, 255)),
                        );
                        ui.label(RichText::new(reply).color(Color32::from_rgb(200, 200, 200)));
                        ui.add_space(4.0);
                    }
                });
        }

        // The prompt box, with a live preview of what it will do.
        let mut make = false;
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.prompt)
                .hint_text("a world, things to add, or where to go...")
                .desired_width(f32::INFINITY),
        );
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            make = true;
            edit.request_focus();
        }
        let thinking = self.llm.busy();
        let mut undo = false;
        ui.horizontal(|ui| {
            let can = !thinking && !self.prompt.trim().is_empty();
            if ui
                .add_enabled(can, egui::Button::new("go"))
                .on_hover_text("or press enter")
                .clicked()
            {
                make = true;
            }
            if ui
                .add_enabled(!self.history.is_empty(), egui::Button::new("undo"))
                .on_hover_text("put the world back how it was before your last line")
                .clicked()
            {
                undo = true;
            }
            if thinking {
                ui.add(egui::Spinner::new());
                ui.small("thinking...");
            }
        });
        if !self.prompt.trim().is_empty() {
            let req = intent::read(&self.prompt);
            let mut plan = Vec::new();
            if !req.design.is_empty() {
                let d = self.model.interpret(&req.design);
                let preview = gm_model::apply(&current, &d);
                if preview != current {
                    plan.push(preview.summary());
                } else if self.llm.loaded() {
                    plan.push("the local model reads the world part".into());
                }
            }
            plan.extend(req.describe());
            let line = if plan.is_empty() {
                if self.llm.loaded() {
                    "the local model will try to read this".to_string()
                } else {
                    "not sure yet; press enter and i'll say what i found".to_string()
                }
            } else {
                format!("will: {}", plan.join(" · "))
            };
            ui.small(line);
        }
        let mut on = self.model_on;
        ui.horizontal(|ui| {
            ui.checkbox(&mut on, "local model")
                .on_hover_text("reads worlds more cleverly; runs on your pc and uses about 1 gb of memory. off = instant keyword reader");
            ui.small(RichText::new(self.llm.status_text()).weak());
        });
        if on != self.model_on {
            self.model_on = on;
            self.llm.set_enabled(on);
        }

        // The quality ceiling: how good the world may get. Refinement keeps working up to it.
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
            0 => "chunky and close",
            1 => "see further, still chunky",
            2 => "sharp nearby, refining further while you play",
            _ => "sharpest and furthest",
        });
        if q != self.quality {
            self.quality = q;
            self.say(format!(
                "quality: {} (the world refines up to this, and games get more tries)",
                TIERS[q as usize]
            ));
        }
        // Advanced: how many times each sub-model generates and gets checked.
        egui::CollapsingHeader::new("advanced: iterations per sub-model")
            .default_open(false)
            .show(ui, |ui| {
                let tier = gm_gamemodel::Effort::tier(self.quality);
                let mut e = self.effort.unwrap_or(tier);
                ui.small("each try is generated, then checked; the first that passes is kept");
                ui.add(
                    egui::Slider::new(&mut e.game_tries, 1..=16)
                        .text("game model: write + story check"),
                );
                ui.add(
                    egui::Slider::new(&mut e.map_tries, 1..=16)
                        .text("map model: draw + reach check"),
                );
                ui.small("behaviour, engine and ui models: not built yet");
                if e != self.effort.unwrap_or(tier) {
                    self.effort = Some(e);
                }
                if self.effort.is_some() && ui.small_button("back to the quality slider").clicked()
                {
                    self.effort = None;
                }
            });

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
                    // The same jump law the physics, the bot, the map model and hosts use.
                    if l.gravity_mode == gm_laws::GravityMode::Uniform && l.gravity > 0.0 {
                        ui.weak(format!(
                            "jump {:.1} m high, {:.1} s in the air (same legs, this gravity)",
                            gm_laws::jump::height(l.gravity),
                            gm_laws::jump::air_time(l.gravity)
                        ));
                    }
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

        // Examples and chip edits can be undone too.
        if load.is_some() || next.is_some() {
            if let Some(state) = self.universe.save_state(self.selected) {
                self.history.push(state);
            }
        }
        if undo {
            self.undo();
        } else if let Some(i) = load {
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
                actors: &[],
                things: &[],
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
            let things = world.game.as_ref().map(game_ui::things).unwrap_or_default();
            let scene = Scene {
                ship: &world.ship,
                others: &others,
                props: &world.props,
                actors: &world.actors,
                things: &things,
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
            if let Some(run) = &world.game {
                let me = universe::player_view(&world.ship).pos;
                let near = run
                    .play
                    .npc_in_range(me)
                    .map(|i| run.play.game.name_of(run.play.ents[i].kind));
                game_ui::hud(&painter, rect, run, near);
            }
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
            .map(|w| {
                let mut laws = w.laws;
                if w.fly {
                    laws.gravity_mode = gm_laws::GravityMode::Off;
                }
                ControlScheme::for_laws(&laws)
            })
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
