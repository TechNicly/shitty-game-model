//! Dispersed multiplayer in the app: host your own universe, visit someone else's, or both.
//!
//! Hosting runs visitors' ships in your worlds under your laws. Visiting sends your controls to
//! the other host and shows what they send back. Your own universe keeps running for its
//! visitors while you're away.

use crate::universe::{Universe, WorldId};
use crate::ShipView;
use eframe::egui;
use glam::{DQuat, DVec3};
use gm_math::WorldPos;
use gm_net::{
    Host, HostEvent, InputState, Msg, ShipState, Snapshot, VisitStatus, Visitor, WorldEntry,
    DEFAULT_PORT, MAX_SHIPS,
};
use gm_physics::{Body, Controls};
use gm_worldgen::{generate, Content, Kind, Recipe};
use std::sync::Arc;
use std::time::Instant;

/// Most visitors one host accepts.
const MAX_VISITORS: usize = 8;
/// Send snapshots every this many ticks (60 Hz / 2 = 30 snapshots a second).
const SNAPSHOT_EVERY: u64 = 2;
/// Send the world list every this many ticks.
const WORLDS_EVERY: u64 = 60;

pub struct Multiplayer {
    pub name: String,
    host: Option<Host>,
    port_text: String,
    visit: Option<Visitor>,
    visit_addr: String,
    message: String,
    lan_ip: Option<String>,
    last_snapshot_tick: u64,
    last_worlds_tick: u64,
    /// The host world's content, rebuilt locally from the recipe in its snapshots.
    remote_content: Option<Arc<Content>>,
}

fn body_to_state(id: u32, name: &str, b: &Body) -> ShipState {
    let q = b.orientation;
    ShipState {
        id,
        name: name.to_string(),
        cell: b.pos.cell,
        local: b.pos.local,
        vel: [b.vel.x as f32, b.vel.y as f32, b.vel.z as f32],
        orientation: [q.x as f32, q.y as f32, q.z as f32, q.w as f32],
    }
}

fn state_to_view(s: &ShipState) -> ShipView {
    let mut body = Body::at(WorldPos {
        cell: s.cell,
        local: s.local,
    });
    body.vel = DVec3::new(s.vel[0] as f64, s.vel[1] as f64, s.vel[2] as f64);
    let q = DQuat::from_xyzw(
        s.orientation[0] as f64,
        s.orientation[1] as f64,
        s.orientation[2] as f64,
        s.orientation[3] as f64,
    );
    body.orientation = if q.length_squared() > 1e-6 {
        q.normalize()
    } else {
        DQuat::IDENTITY
    };
    ShipView {
        body,
        name: s.name.clone(),
    }
}

fn controls_to_wire(c: &Controls) -> InputState {
    InputState {
        thrust: InputState::axis_to_wire(c.thrust),
        yaw: InputState::axis_to_wire(c.yaw),
        pitch: InputState::axis_to_wire(c.pitch),
        roll: InputState::axis_to_wire(c.roll),
        brake: c.brake,
        strafe: InputState::axis_to_wire(c.strafe),
        jump: c.jump,
    }
}

fn controls_from_wire(i: &InputState) -> Controls {
    Controls {
        thrust: InputState::axis_from_wire(i.thrust),
        yaw: InputState::axis_from_wire(i.yaw),
        pitch: InputState::axis_from_wire(i.pitch),
        roll: InputState::axis_from_wire(i.roll),
        brake: i.brake,
        strafe: InputState::axis_from_wire(i.strafe),
        jump: i.jump,
    }
}

/// What the local player sees while visiting.
pub struct RemoteView<'a> {
    pub snapshot: &'a Snapshot,
    pub content: Arc<Content>,
    pub me: ShipView,
    pub others: Vec<ShipView>,
    pub host: String,
}

impl Multiplayer {
    pub fn new() -> Self {
        Self {
            name: "pilot".into(),
            host: None,
            port_text: DEFAULT_PORT.to_string(),
            visit: None,
            visit_addr: String::new(),
            message: String::new(),
            lan_ip: gm_net::lan_ip().map(|ip| ip.to_string()),
            last_snapshot_tick: 0,
            last_worlds_tick: 0,
            remote_content: None,
        }
    }

    pub fn is_hosting(&self) -> bool {
        self.host.is_some()
    }

    /// True once we're inside someone else's world.
    pub fn is_visiting(&self) -> bool {
        self.visit
            .as_ref()
            .is_some_and(|v| v.status() == &VisitStatus::Connected && v.snapshot().is_some())
    }

    /// The remote world to draw, if visiting.
    pub fn remote_view(&self) -> Option<RemoteView<'_>> {
        let v = self.visit.as_ref()?;
        if v.status() != &VisitStatus::Connected {
            return None;
        }
        let snapshot = v.snapshot()?;
        let mut me = None;
        let mut others = Vec::new();
        for s in &snapshot.ships {
            if s.id == snapshot.you {
                me = Some(state_to_view(s));
            } else {
                others.push(state_to_view(s));
            }
        }
        Some(RemoteView {
            snapshot,
            content: self.remote_content.clone()?,
            me: me?,
            others,
            host: v.host_addr().to_string(),
        })
    }

    /// Applies launch options: `--name <name>`, `--port <port>`, `--host` (reachable from the
    /// network), `--host-local` (this PC only, for testing two copies side by side) and
    /// `--visit <address>`.
    pub fn apply_args(&mut self, args: &[String], now: Instant) {
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        if let Some(n) = value("--name") {
            self.name = gm_net::protocol::clean_name(&n);
        }
        if let Some(p) = value("--port") {
            self.port_text = p;
        }
        if args.iter().any(|a| a == "--host") {
            self.start_hosting_on("0.0.0.0");
        } else if args.iter().any(|a| a == "--host-local") {
            self.start_hosting_on("127.0.0.1");
        }
        if let Some(addr) = value("--visit") {
            self.visit_addr = addr;
            self.start_visit(now);
        }
    }

    fn start_hosting(&mut self) {
        self.start_hosting_on("0.0.0.0");
    }

    fn start_hosting_on(&mut self, ip: &str) {
        let port = self.port_text.trim().parse::<u16>().unwrap_or(DEFAULT_PORT);
        match Host::bind((ip, port), MAX_VISITORS) {
            Ok(h) => {
                self.message = format!("hosting on port {}", h.port());
                self.host = Some(h);
            }
            Err(e) => self.message = format!("couldn't host on port {port}: {e}"),
        }
    }

    fn stop_hosting(&mut self, universe: &mut Universe) {
        if let Some(h) = self.host.take() {
            h.broadcast(&Msg::Bye);
        }
        let ids: Vec<u32> = universe
            .walk()
            .iter()
            .filter_map(|(w, _)| universe.world(*w))
            .flat_map(|w| w.visitors.keys().copied().collect::<Vec<_>>())
            .collect();
        for id in ids {
            universe.remove_visitor(id);
        }
        self.message = "stopped hosting".into();
    }

    fn start_visit(&mut self, now: Instant) {
        match Visitor::connect(&self.visit_addr, &self.name, 0, now) {
            Ok(v) => {
                self.message = format!("connecting to {}", v.host_addr());
                self.visit = Some(v);
            }
            Err(e) => self.message = format!("can't reach {}: {e}", self.visit_addr.trim()),
        }
    }

    fn leave(&mut self) {
        if let Some(mut v) = self.visit.take() {
            v.leave();
        }
        self.message = "back home".into();
    }

    /// Host side, once per frame: handle visitors, then send snapshots and the world list.
    pub fn host_frame(
        &mut self,
        universe: &mut Universe,
        own_world: WorldId,
        tick: u64,
        now: Instant,
    ) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        for event in host.poll(now) {
            match event {
                HostEvent::Joined { id, name, world } => {
                    let target = universe.by_net_id(world).unwrap_or(universe.root());
                    match universe.add_visitor(target, id, name.clone()) {
                        Ok(()) => self.message = format!("{name} arrived"),
                        Err(e) => {
                            host.kick(id, &format!("no room in that world: {e}"));
                        }
                    }
                }
                HostEvent::Input { id, input } => {
                    universe.set_visitor_controls(id, controls_from_wire(&input));
                }
                HostEvent::Switch { id, world } => {
                    // If the target world is gone or full, the visitor simply stays put.
                    if let Some(target) = universe.by_net_id(world) {
                        let _ = universe.move_visitor(id, target);
                    }
                }
                HostEvent::Left { id } => {
                    universe.remove_visitor(id);
                }
            }
        }

        if tick >= self.last_worlds_tick + WORLDS_EVERY {
            self.last_worlds_tick = tick;
            let list: Vec<WorldEntry> = universe
                .walk()
                .into_iter()
                .filter_map(|(id, depth)| {
                    universe.world(id).map(|w| WorldEntry {
                        id: w.net_id,
                        name: w.name.clone(),
                        depth: depth.min(255) as u8,
                    })
                })
                .collect();
            host.broadcast(&Msg::Worlds(list));
        }

        if tick < self.last_snapshot_tick + SNAPSHOT_EVERY {
            return;
        }
        self.last_snapshot_tick = tick;
        let visiting_elsewhere = self.visit.is_some();
        for (wid, _) in universe.walk() {
            let Some(world) = universe.world(wid) else {
                continue;
            };
            if world.visitors.is_empty() {
                continue;
            }
            let mut everyone: Vec<ShipState> = world
                .visitors
                .iter()
                .map(|(id, v)| body_to_state(*id, &v.name, &v.ship))
                .collect();
            if wid == own_world && !visiting_elsewhere {
                everyone.push(body_to_state(0, &self.name, &world.ship));
            }
            for &recipient in world.visitors.keys() {
                // Recipient first, then everyone else, capped to what fits in one packet.
                let mut ships: Vec<ShipState> = everyone
                    .iter()
                    .filter(|s| s.id == recipient)
                    .cloned()
                    .collect();
                ships.extend(everyone.iter().filter(|s| s.id != recipient).cloned());
                ships.truncate(MAX_SHIPS);
                host.send(
                    recipient,
                    &Msg::Snapshot(Snapshot {
                        tick,
                        world: world.net_id,
                        world_name: world.name.clone(),
                        three_d: world.laws.dimensions == gm_laws::Dimensions::Three,
                        ground: world.laws.ground,
                        generator: world.spec.recipe.kind.id(),
                        seed: world.spec.recipe.seed,
                        speed_limit: world.laws.speed_limit as f32,
                        you: recipient,
                        ships,
                    }),
                );
            }
        }
    }

    /// Visitor side, once per frame: send controls (if any ticks ran) and read snapshots.
    pub fn visit_frame(&mut self, controls: &Controls, ticks_ran: bool, now: Instant) {
        let Some(v) = self.visit.as_mut() else {
            return;
        };
        if ticks_ran {
            v.send_input(controls_to_wire(controls));
        }
        v.poll(now);
        match v.status().clone() {
            VisitStatus::Rejected(reason) => {
                self.message = format!("host said: {reason}");
                self.visit = None;
            }
            VisitStatus::Lost => {
                self.message = "lost the host".into();
                self.visit = None;
            }
            VisitStatus::Connected => {
                if self.message.starts_with("connecting") {
                    self.message.clear();
                }
                // Rebuild the host's world locally whenever its recipe changes: eight bytes
                // on the wire instead of the whole world.
                if let Some(s) = v.snapshot() {
                    let recipe = Recipe {
                        kind: Kind::from_id(s.generator),
                        seed: s.seed,
                    };
                    if self.remote_content.as_ref().map(|c| c.recipe) != Some(recipe) {
                        self.remote_content = Some(Arc::new(generate(recipe)));
                    }
                }
            }
            VisitStatus::Connecting => {}
        }
    }

    /// The multiplayer panel.
    pub fn panel(&mut self, ui: &mut egui::Ui, universe: &mut Universe, now: Instant) {
        ui.heading("multiplayer");
        ui.small("no servers: every player hosts their own universe");
        ui.horizontal(|ui| {
            ui.label("name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(140.0));
        });
        self.name = gm_net::protocol::clean_name(&self.name);

        ui.separator();
        let mut hosting = self.host.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut hosting, "host my universe").changed() {
                if hosting {
                    self.start_hosting();
                } else {
                    self.stop_hosting(universe);
                }
            }
            if self.host.is_none() {
                ui.label("port");
                ui.add(egui::TextEdit::singleline(&mut self.port_text).desired_width(56.0));
            }
        });
        if let Some(h) = &self.host {
            let ip = self.lan_ip.as_deref().unwrap_or("your-ip");
            ui.label(format!("others join at {ip}:{}", h.port()));
            ui.small("first time: allow gm_app in the Windows firewall prompt");
            let mut kick = None;
            for (wid, _) in universe.walk() {
                let Some(w) = universe.world(wid) else {
                    continue;
                };
                for (id, v) in &w.visitors {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} in {}", v.name, w.name));
                        if ui.small_button("kick").clicked() {
                            kick = Some(*id);
                        }
                    });
                }
            }
            if universe.visitor_count() == 0 {
                ui.small("no visitors yet");
            }
            if let Some(id) = kick {
                if let Some(h) = self.host.as_mut() {
                    h.kick(id, "kicked by host");
                }
                universe.remove_visitor(id);
            }
        }

        ui.separator();
        match &self.visit {
            None => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.visit_addr)
                            .hint_text("ip or ip:port")
                            .desired_width(140.0),
                    );
                    if ui
                        .add_enabled(
                            !self.visit_addr.trim().is_empty(),
                            egui::Button::new("visit"),
                        )
                        .clicked()
                    {
                        self.start_visit(now);
                    }
                });
            }
            Some(v) => {
                let status = match v.status() {
                    VisitStatus::Connecting => "connecting...".to_string(),
                    VisitStatus::Connected => format!("visiting {}", v.host_addr()),
                    VisitStatus::Rejected(r) => format!("refused: {r}"),
                    VisitStatus::Lost => "lost".to_string(),
                };
                ui.label(status);
                let current = v.snapshot().map(|s| s.world);
                let mut switch_to = None;
                if !v.worlds().is_empty() {
                    ui.small("their worlds");
                    for w in v.worlds() {
                        ui.horizontal(|ui| {
                            ui.add_space(w.depth as f32 * 12.0);
                            if ui
                                .selectable_label(current == Some(w.id), &w.name)
                                .clicked()
                            {
                                switch_to = Some(w.id);
                            }
                        });
                    }
                }
                let leave = ui.button("leave").clicked();
                if let (Some(w), Some(v)) = (switch_to, self.visit.as_mut()) {
                    v.switch_world(w);
                }
                if leave {
                    self.leave();
                }
            }
        }
        if !self.message.is_empty() {
            ui.small(&self.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_survive_the_wire() {
        let c = Controls {
            thrust: 1.0,
            yaw: -1.0,
            pitch: 0.5,
            roll: 0.0,
            brake: true,
            strafe: -1.0,
            jump: true,
        };
        let back = controls_from_wire(&controls_to_wire(&c));
        assert_eq!(back.thrust, 1.0);
        assert_eq!(back.yaw, -1.0);
        assert!((back.pitch - 0.5).abs() < 0.01);
        assert!(back.brake);
        assert_eq!(back.strafe, -1.0);
        assert!(back.jump);
    }

    #[test]
    fn ship_state_round_trips_position_and_orientation() {
        let mut b = Body::at(WorldPos::from_metres([1234.5, -6.0, 7.0]).unwrap());
        b.orientation = DQuat::from_rotation_z(1.0) * DQuat::from_rotation_y(0.3);
        let v = state_to_view(&body_to_state(4, "x", &b));
        assert_eq!(v.body.pos, b.pos);
        assert!(v.body.forward().distance(b.forward()) < 1e-5);
    }

    #[test]
    fn garbage_orientation_becomes_identity() {
        let mut s = body_to_state(1, "x", &Body::at(WorldPos::ORIGIN));
        s.orientation = [0.0; 4];
        assert_eq!(state_to_view(&s).body.orientation, DQuat::IDENTITY);
    }

    #[test]
    fn two_apps_meet_over_loopback() {
        // Host side: a universe and a host on a loopback port.
        let mut universe = Universe::new();
        let root = universe.root();
        let mut host_side = Multiplayer::new();
        host_side.host = Some(Host::bind("127.0.0.1:0", MAX_VISITORS).unwrap());
        let port = host_side.host.as_ref().unwrap().port();

        // Visitor side.
        let mut guest = Multiplayer::new();
        guest.name = "guest".into();
        guest.visit_addr = format!("127.0.0.1:{port}");
        guest.start_visit(Instant::now());

        let mut tick = 0;
        let thrust = Controls {
            thrust: 1.0,
            ..Default::default()
        };
        let start = Instant::now();
        while start.elapsed().as_secs() < 3 {
            tick += 1;
            universe.tick(root, &Controls::default(), 1.0 / 60.0);
            host_side.host_frame(&mut universe, root, tick, Instant::now());
            guest.visit_frame(&thrust, true, Instant::now());
            if guest.is_visiting() && universe.visitor_count() == 1 && tick > 120 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(universe.visitor_count(), 1);
        let view = guest
            .remote_view()
            .expect("guest should see the host world");
        assert_eq!(view.snapshot.world_name, "universe");
        // The host's own ship is in the snapshot too.
        assert!(view.others.iter().any(|s| s.name == "pilot"));
        // The guest's thrust moved its ship on the host.
        let v = &universe.world(root).unwrap().visitors;
        let ship = v.values().next().unwrap();
        assert!(ship.ship.vel.length() > 1.0, "{:?}", ship.ship.vel);
    }
}
