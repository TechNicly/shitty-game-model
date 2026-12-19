//! The wire protocol: small, versioned, little-endian messages.
//!
//! Every packet starts with the 4-byte magic `SGM2` (the 2 is the protocol version) and a
//! message type byte. Decoding never panics: anything malformed decodes to `None` and is
//! dropped.

/// Packet prefix; the last byte is the protocol version.
pub const MAGIC: [u8; 4] = *b"SGM2";
/// Longest name in bytes. Longer names are cut at a character boundary.
pub const MAX_NAME: usize = 16;
/// Most ships in one snapshot, which keeps packets under a safe UDP size.
pub const MAX_SHIPS: usize = 10;
/// Most worlds in one world list.
pub const MAX_WORLDS: usize = 40;

/// What a visitor's controls are doing. Axes are -127..=127 and map to -1..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputState {
    /// Forward (+) or reverse (-) thrust.
    pub thrust: i8,
    /// Turn left (+) or right (-).
    pub yaw: i8,
    /// Nose up (+) or down (-).
    pub pitch: i8,
    /// Roll right (+) or left (-).
    pub roll: i8,
    /// Brake button.
    pub brake: bool,
    /// Run right (+) or left (-), for platformers.
    pub strafe: i8,
    /// Jump button. The host decides whether the player is standing on something.
    pub jump: bool,
}

impl InputState {
    /// Converts an axis from -1..=1 to the wire range.
    pub fn axis_to_wire(v: f64) -> i8 {
        if v.is_finite() {
            (v.clamp(-1.0, 1.0) * 127.0).round() as i8
        } else {
            0
        }
    }

    /// Converts a wire axis back to -1..=1.
    pub fn axis_from_wire(v: i8) -> f64 {
        (v as f64 / 127.0).clamp(-1.0, 1.0)
    }
}

/// One ship in a snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct ShipState {
    /// Player id; the host's own ship is 0.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// World position cell.
    pub cell: [i32; 3],
    /// World position offset inside the cell (1/1024 m units).
    pub local: [i64; 3],
    /// Velocity in m/s.
    pub vel: [f32; 3],
    /// Orientation quaternion (x, y, z, w).
    pub orientation: [f32; 4],
}

/// What a visitor sees: every ship in their current world.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// Host tick the snapshot was taken on.
    pub tick: u64,
    /// The world's network id.
    pub world: u32,
    /// The world's name.
    pub world_name: String,
    /// Whether the world is 3D (otherwise 2D).
    pub three_d: bool,
    /// Whether the world has solid ground at height 0.
    pub ground: bool,
    /// Which generator builds the world's content (see gm_worldgen); visitors rebuild it.
    pub generator: u8,
    /// The generator's seed.
    pub seed: u32,
    /// The world's speed limit in m/s.
    pub speed_limit: f32,
    /// The recipient's own player id.
    pub you: u32,
    /// Ships in the world, recipient first.
    pub ships: Vec<ShipState>,
}

/// One entry in a host's list of worlds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEntry {
    /// Network id.
    pub id: u32,
    /// Name.
    pub name: String,
    /// Nesting depth, for drawing the tree.
    pub depth: u8,
}

/// Every message in the protocol.
#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    /// Visitor asks to join `world` under `name`.
    Hello {
        /// Display name.
        name: String,
        /// World to join (0 = the host's root world).
        world: u32,
    },
    /// Host accepts and assigns a player id.
    Welcome {
        /// The visitor's player id.
        player: u32,
    },
    /// Host refuses or removes a visitor.
    Reject {
        /// Why.
        reason: String,
    },
    /// Visitor controls for this tick.
    Input {
        /// Increasing sequence number; older inputs are ignored.
        seq: u32,
        /// The controls.
        input: InputState,
    },
    /// Visitor asks to move to another of the host's worlds.
    SwitchWorld {
        /// Target world's network id.
        world: u32,
    },
    /// Host's list of worlds.
    Worlds(Vec<WorldEntry>),
    /// Host's view of the visitor's world.
    Snapshot(Snapshot),
    /// Either side is leaving.
    Bye,
}

const T_HELLO: u8 = 1;
const T_WELCOME: u8 = 2;
const T_REJECT: u8 = 3;
const T_INPUT: u8 = 4;
const T_SWITCH: u8 = 5;
const T_WORLDS: u8 = 6;
const T_SNAPSHOT: u8 = 7;
const T_BYE: u8 = 8;

/// Cuts a name to `MAX_NAME` bytes on a character boundary and drops control characters.
pub fn clean_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        out.push(c);
    }
    out
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn i8(&mut self, v: i8) {
        self.0.push(v as u8);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        let s = clean_name(s);
        self.u8(s.len() as u8);
        self.0.extend_from_slice(s.as_bytes());
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        if self.0.len() < N {
            return None;
        }
        let (head, rest) = self.0.split_at(N);
        self.0 = rest;
        head.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn i8(&mut self) -> Option<i8> {
        self.u8().map(|b| b as i8)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn i64(&mut self) -> Option<i64> {
        self.take().map(i64::from_le_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.take()
            .map(f32::from_le_bytes)
            .filter(|v| v.is_finite())
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u8()? as usize;
        if len > MAX_NAME || self.0.len() < len {
            return None;
        }
        let (head, rest) = self.0.split_at(len);
        self.0 = rest;
        let s = String::from_utf8(head.to_vec()).ok()?;
        (s == clean_name(&s)).then_some(s)
    }
}

impl Msg {
    /// Encodes the message into a packet.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer(Vec::with_capacity(64));
        w.0.extend_from_slice(&MAGIC);
        match self {
            Msg::Hello { name, world } => {
                w.u8(T_HELLO);
                w.str(name);
                w.u32(*world);
            }
            Msg::Welcome { player } => {
                w.u8(T_WELCOME);
                w.u32(*player);
            }
            Msg::Reject { reason } => {
                w.u8(T_REJECT);
                // Reasons can be longer than names: up to 255 bytes, cut on a char boundary.
                let mut r = String::new();
                for c in reason.chars().filter(|c| !c.is_control()) {
                    if r.len() + c.len_utf8() > 255 {
                        break;
                    }
                    r.push(c);
                }
                w.u8(r.len() as u8);
                w.0.extend_from_slice(r.as_bytes());
            }
            Msg::Input { seq, input } => {
                w.u8(T_INPUT);
                w.u32(*seq);
                w.i8(input.thrust);
                w.i8(input.yaw);
                w.i8(input.pitch);
                w.i8(input.roll);
                w.i8(input.strafe);
                w.u8(input.brake as u8 | (input.jump as u8) << 1);
            }
            Msg::SwitchWorld { world } => {
                w.u8(T_SWITCH);
                w.u32(*world);
            }
            Msg::Worlds(list) => {
                w.u8(T_WORLDS);
                let list = &list[..list.len().min(MAX_WORLDS)];
                w.u8(list.len() as u8);
                for e in list {
                    w.u32(e.id);
                    w.str(&e.name);
                    w.u8(e.depth);
                }
            }
            Msg::Snapshot(s) => {
                w.u8(T_SNAPSHOT);
                w.u64(s.tick);
                w.u32(s.world);
                w.str(&s.world_name);
                w.u8(s.three_d as u8 | (s.ground as u8) << 1);
                w.u8(s.generator);
                w.u32(s.seed);
                w.f32(s.speed_limit);
                w.u32(s.you);
                let ships = &s.ships[..s.ships.len().min(MAX_SHIPS)];
                w.u8(ships.len() as u8);
                for ship in ships {
                    w.u32(ship.id);
                    w.str(&ship.name);
                    for c in ship.cell {
                        w.i32(c);
                    }
                    for l in ship.local {
                        w.i64(l);
                    }
                    for v in ship.vel {
                        w.f32(v);
                    }
                    for q in ship.orientation {
                        w.f32(q);
                    }
                }
            }
            Msg::Bye => w.u8(T_BYE),
        }
        w.0
    }

    /// Decodes a packet. Returns `None` for anything malformed, truncated or from another
    /// protocol version.
    pub fn decode(bytes: &[u8]) -> Option<Msg> {
        let mut r = Reader(bytes);
        if r.take::<4>()? != MAGIC {
            return None;
        }
        let msg = match r.u8()? {
            T_HELLO => Msg::Hello {
                name: r.str()?,
                world: r.u32()?,
            },
            T_WELCOME => Msg::Welcome { player: r.u32()? },
            T_REJECT => {
                let len = r.u8()? as usize;
                if r.0.len() < len {
                    return None;
                }
                let reason = String::from_utf8(r.0[..len].to_vec()).ok()?;
                r.0 = &r.0[len..];
                Msg::Reject { reason }
            }
            T_INPUT => Msg::Input {
                seq: r.u32()?,
                input: InputState {
                    thrust: r.i8()?,
                    yaw: r.i8()?,
                    pitch: r.i8()?,
                    roll: r.i8()?,
                    strafe: r.i8()?,
                    ..{
                        let b = r.u8()?;
                        InputState {
                            brake: b & 1 != 0,
                            jump: b & 2 != 0,
                            ..Default::default()
                        }
                    }
                },
            },
            T_SWITCH => Msg::SwitchWorld { world: r.u32()? },
            T_WORLDS => {
                let n = r.u8()? as usize;
                if n > MAX_WORLDS {
                    return None;
                }
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push(WorldEntry {
                        id: r.u32()?,
                        name: r.str()?,
                        depth: r.u8()?,
                    });
                }
                Msg::Worlds(list)
            }
            T_SNAPSHOT => {
                let tick = r.u64()?;
                let world = r.u32()?;
                let world_name = r.str()?;
                let flags = r.u8()?;
                if flags > 3 {
                    return None;
                }
                let (three_d, ground) = (flags & 1 != 0, flags & 2 != 0);
                let generator = r.u8()?;
                let seed = r.u32()?;
                let speed_limit = r.f32()?;
                let you = r.u32()?;
                let n = r.u8()? as usize;
                if n > MAX_SHIPS {
                    return None;
                }
                let mut ships = Vec::with_capacity(n);
                for _ in 0..n {
                    let id = r.u32()?;
                    let name = r.str()?;
                    let cell = [r.i32()?, r.i32()?, r.i32()?];
                    let local = [r.i64()?, r.i64()?, r.i64()?];
                    let vel = [r.f32()?, r.f32()?, r.f32()?];
                    let orientation = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
                    ships.push(ShipState {
                        id,
                        name,
                        cell,
                        local,
                        vel,
                        orientation,
                    });
                }
                Msg::Snapshot(Snapshot {
                    tick,
                    world,
                    world_name,
                    three_d,
                    ground,
                    generator,
                    seed,
                    speed_limit,
                    you,
                    ships,
                })
            }
            T_BYE => Msg::Bye,
            _ => return None,
        };
        // Trailing bytes mean the packet isn't what it claims to be.
        r.0.is_empty().then_some(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ship(id: u32) -> ShipState {
        ShipState {
            id,
            name: format!("pilot{id}"),
            cell: [1, -2, 3],
            local: [123_456, -7, 1 << 40],
            vel: [1.5, -2.0, 30.0],
            orientation: [0.0, 0.0, 0.6, 0.8],
        }
    }

    fn all_messages() -> Vec<Msg> {
        vec![
            Msg::Hello {
                name: "nic".into(),
                world: 3,
            },
            Msg::Welcome { player: 7 },
            Msg::Reject {
                reason: "host is full".into(),
            },
            Msg::Input {
                seq: 99,
                input: InputState {
                    thrust: 127,
                    yaw: -127,
                    pitch: 5,
                    roll: 0,
                    brake: true,
                    strafe: -40,
                    jump: true,
                },
            },
            Msg::SwitchWorld { world: 2 },
            Msg::Worlds(vec![
                WorldEntry {
                    id: 0,
                    name: "universe".into(),
                    depth: 0,
                },
                WorldEntry {
                    id: 4,
                    name: "world 4".into(),
                    depth: 1,
                },
            ]),
            Msg::Snapshot(Snapshot {
                tick: 1234,
                world: 0,
                world_name: "universe".into(),
                three_d: true,
                ground: true,
                generator: 1,
                seed: 77,
                speed_limit: 10_000.0,
                you: 2,
                ships: (0..MAX_SHIPS as u32).map(ship).collect(),
            }),
            Msg::Bye,
        ]
    }

    #[test]
    fn every_message_round_trips() {
        for m in all_messages() {
            let bytes = m.encode();
            assert_eq!(Msg::decode(&bytes), Some(m.clone()), "{m:?}");
        }
    }

    #[test]
    fn full_snapshots_fit_in_a_safe_udp_packet() {
        let bytes = all_messages()[6].encode();
        assert!(bytes.len() <= 1200, "{} bytes", bytes.len());
    }

    #[test]
    fn truncated_packets_are_rejected() {
        for m in all_messages() {
            let bytes = m.encode();
            for cut in 0..bytes.len() {
                assert_eq!(Msg::decode(&bytes[..cut]), None, "{m:?} cut at {cut}");
            }
        }
    }

    #[test]
    fn garbage_and_other_versions_are_rejected() {
        assert_eq!(Msg::decode(b""), None);
        assert_eq!(Msg::decode(b"SGM1\x08"), None);
        assert_eq!(Msg::decode(b"SGM2\xff"), None);
        let mut extra = Msg::Bye.encode();
        extra.push(0);
        assert_eq!(Msg::decode(&extra), None);
        // Pseudo-random junk never panics.
        let mut s: u32 = 1;
        for len in 0..300 {
            let junk: Vec<u8> = (0..len)
                .map(|_| {
                    s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (s >> 16) as u8
                })
                .collect();
            let _ = Msg::decode(&junk);
        }
    }

    #[test]
    fn names_are_cleaned_and_capped() {
        assert_eq!(clean_name("a\u{7}b\nc"), "abc");
        let long = "ééééééééééééééééééé";
        let c = clean_name(long);
        assert!(c.len() <= MAX_NAME);
        assert!(long.starts_with(&c));
        let m = Msg::Hello {
            name: long.into(),
            world: 0,
        };
        match Msg::decode(&m.encode()) {
            Some(Msg::Hello { name, .. }) => assert_eq!(name, c),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn non_finite_floats_are_rejected() {
        let mut s = match &all_messages()[6] {
            Msg::Snapshot(s) => s.clone(),
            _ => unreachable!(),
        };
        s.ships[0].vel[0] = f32::NAN;
        assert_eq!(Msg::decode(&Msg::Snapshot(s).encode()), None);
    }

    #[test]
    fn axes_convert_safely() {
        assert_eq!(InputState::axis_to_wire(1.0), 127);
        assert_eq!(InputState::axis_to_wire(-5.0), -127);
        assert_eq!(InputState::axis_to_wire(f64::NAN), 0);
        assert_eq!(InputState::axis_from_wire(-128), -1.0);
    }
}
