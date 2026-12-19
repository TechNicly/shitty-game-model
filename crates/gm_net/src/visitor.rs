//! The visitor side: connects to a host, sends controls, keeps the latest snapshot.

use crate::protocol::{InputState, Msg, Snapshot, WorldEntry};
use crate::{DEFAULT_PORT, TIMEOUT_SECS};
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// Where a visit stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisitStatus {
    /// Waiting for the host to answer.
    Connecting,
    /// In the host's world.
    Connected,
    /// The host refused or removed us.
    Rejected(String),
    /// The host stopped answering.
    Lost,
}

/// A connection to someone else's host.
pub struct Visitor {
    socket: UdpSocket,
    host: SocketAddr,
    name: String,
    world: u32,
    status: VisitStatus,
    player: Option<u32>,
    last_heard: Instant,
    last_hello: Instant,
    seq: u32,
    snapshot: Option<Snapshot>,
    worlds: Vec<WorldEntry>,
    buf: Vec<u8>,
}

/// Turns "host", "host:port", "1.2.3.4" or "1.2.3.4:port" into an address.
pub fn resolve(addr: &str) -> io::Result<SocketAddr> {
    let addr = addr.trim();
    let with_port = if addr.parse::<SocketAddr>().is_ok() || addr.rsplit_once(':').is_some() {
        addr.to_string()
    } else {
        format!("{addr}:{DEFAULT_PORT}")
    };
    with_port
        .to_socket_addrs()?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no IPv4 address for that host"))
}

impl Visitor {
    /// Starts a visit to the host at `addr`, asking for `world` (0 = their root world).
    pub fn connect(addr: &str, name: &str, world: u32, now: Instant) -> io::Result<Self> {
        let host = resolve(addr)?;
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_nonblocking(true)?;
        let v = Self {
            socket,
            host,
            name: name.to_string(),
            world,
            status: VisitStatus::Connecting,
            player: None,
            last_heard: now,
            last_hello: now,
            seq: 0,
            snapshot: None,
            worlds: Vec::new(),
            buf: vec![0; 2048],
        };
        v.send(&Msg::Hello {
            name: v.name.clone(),
            world,
        });
        Ok(v)
    }

    fn send(&self, msg: &Msg) {
        let _ = self.socket.send_to(&msg.encode(), self.host);
    }

    /// The host's address.
    pub fn host_addr(&self) -> SocketAddr {
        self.host
    }

    /// Where the visit stands.
    pub fn status(&self) -> &VisitStatus {
        &self.status
    }

    /// Our player id once welcomed.
    pub fn player(&self) -> Option<u32> {
        self.player
    }

    /// The latest snapshot of our world.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// The host's worlds.
    pub fn worlds(&self) -> &[WorldEntry] {
        &self.worlds
    }

    /// Sends this tick's controls.
    pub fn send_input(&mut self, input: InputState) {
        if self.status != VisitStatus::Connected {
            return;
        }
        self.seq = self.seq.wrapping_add(1);
        self.send(&Msg::Input {
            seq: self.seq,
            input,
        });
    }

    /// Asks the host to move us to another of its worlds.
    pub fn switch_world(&mut self, world: u32) {
        self.world = world;
        self.send(&Msg::SwitchWorld { world });
    }

    /// Says goodbye. The visitor should be dropped afterwards.
    pub fn leave(&mut self) {
        self.send(&Msg::Bye);
        self.status = VisitStatus::Lost;
    }

    /// Reads waiting packets. Call once per frame.
    pub fn poll(&mut self, now: Instant) {
        loop {
            let (len, from) = match self.socket.recv_from(&mut self.buf) {
                Ok(x) => x,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => break,
            };
            if from != self.host {
                continue; // only our host may talk to us
            }
            let Some(msg) = Msg::decode(&self.buf[..len]) else {
                continue;
            };
            self.last_heard = now;
            match msg {
                Msg::Welcome { player } => {
                    self.player = Some(player);
                    if self.status == VisitStatus::Connecting {
                        self.status = VisitStatus::Connected;
                    }
                }
                Msg::Reject { reason } => self.status = VisitStatus::Rejected(reason),
                Msg::Snapshot(s) => {
                    let newer = self.snapshot.as_ref().is_none_or(|old| s.tick >= old.tick);
                    if newer && Some(s.you) == self.player {
                        self.snapshot = Some(s);
                    }
                }
                Msg::Worlds(list) => self.worlds = list,
                Msg::Bye => self.status = VisitStatus::Rejected("the host left".into()),
                Msg::Hello { .. } | Msg::Input { .. } | Msg::SwitchWorld { .. } => {}
            }
        }
        match self.status {
            VisitStatus::Connecting => {
                if now.saturating_duration_since(self.last_hello) > Duration::from_millis(500) {
                    self.last_hello = now;
                    self.send(&Msg::Hello {
                        name: self.name.clone(),
                        world: self.world,
                    });
                }
                if now.saturating_duration_since(self.last_heard)
                    > Duration::from_secs(TIMEOUT_SECS)
                {
                    self.status = VisitStatus::Lost;
                }
            }
            VisitStatus::Connected => {
                if now.saturating_duration_since(self.last_heard)
                    > Duration::from_secs(TIMEOUT_SECS)
                {
                    self.status = VisitStatus::Lost;
                }
            }
            VisitStatus::Rejected(_) | VisitStatus::Lost => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Host, HostEvent};
    use crate::protocol::{ShipState, Snapshot};

    fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            if let Some(v) = f() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out");
    }

    fn local_host(max: usize) -> (Host, String) {
        let host = Host::bind("127.0.0.1:0", max).unwrap();
        let addr = format!("127.0.0.1:{}", host.port());
        (host, addr)
    }

    #[test]
    fn resolve_adds_the_default_port() {
        assert_eq!(resolve("127.0.0.1").unwrap().port(), DEFAULT_PORT);
        assert_eq!(resolve("127.0.0.1:9000").unwrap().port(), 9000);
    }

    #[test]
    fn join_send_input_and_receive_a_snapshot() {
        let (mut host, addr) = local_host(4);
        let mut v = Visitor::connect(&addr, "visitor", 0, Instant::now()).unwrap();

        let id = wait_for(|| {
            host.poll(Instant::now()).into_iter().find_map(|e| match e {
                HostEvent::Joined { id, name, world } => {
                    assert_eq!(name, "visitor");
                    assert_eq!(world, 0);
                    Some(id)
                }
                _ => None,
            })
        });
        wait_for(|| {
            v.poll(Instant::now());
            (v.status() == &VisitStatus::Connected).then_some(())
        });
        assert_eq!(v.player(), Some(id));

        v.send_input(InputState {
            thrust: 127,
            ..Default::default()
        });
        let got = wait_for(|| {
            host.poll(Instant::now()).into_iter().find_map(|e| match e {
                HostEvent::Input { id: i, input } if i == id => Some(input),
                _ => None,
            })
        });
        assert_eq!(got.thrust, 127);

        host.send(
            id,
            &Msg::Snapshot(Snapshot {
                tick: 5,
                world: 0,
                world_name: "universe".into(),
                three_d: true,
                ground: false,
                generator: 0,
                seed: 0,
                speed_limit: 100.0,
                you: id,
                ships: vec![ShipState {
                    id,
                    name: "visitor".into(),
                    cell: [0; 3],
                    local: [10, 20, 30],
                    vel: [0.0; 3],
                    orientation: [0.0, 0.0, 0.0, 1.0],
                }],
            }),
        );
        let snap = wait_for(|| {
            v.poll(Instant::now());
            v.snapshot().cloned()
        });
        assert_eq!(snap.ships[0].local, [10, 20, 30]);

        v.leave();
        wait_for(|| {
            host.poll(Instant::now())
                .into_iter()
                .find(|e| *e == HostEvent::Left { id })
        });
        assert_eq!(host.peer_count(), 0);
    }

    #[test]
    fn a_full_host_rejects_new_visitors() {
        let (mut host, addr) = local_host(1);
        let _first = Visitor::connect(&addr, "one", 0, Instant::now()).unwrap();
        wait_for(|| {
            host.poll(Instant::now())
                .into_iter()
                .find(|e| matches!(e, HostEvent::Joined { .. }))
        });
        let mut second = Visitor::connect(&addr, "two", 0, Instant::now()).unwrap();
        wait_for(|| {
            host.poll(Instant::now());
            second.poll(Instant::now());
            matches!(second.status(), VisitStatus::Rejected(_)).then_some(())
        });
        assert_eq!(host.peer_count(), 1);
    }

    #[test]
    fn kicked_visitors_hear_why() {
        let (mut host, addr) = local_host(4);
        let mut v = Visitor::connect(&addr, "rude", 0, Instant::now()).unwrap();
        let id = wait_for(|| {
            host.poll(Instant::now()).into_iter().find_map(|e| match e {
                HostEvent::Joined { id, .. } => Some(id),
                _ => None,
            })
        });
        assert!(host.kick(id, "kicked by host"));
        wait_for(|| {
            v.poll(Instant::now());
            (v.status() == &VisitStatus::Rejected("kicked by host".into())).then_some(())
        });
    }

    #[test]
    fn silent_visitors_time_out() {
        let (mut host, addr) = local_host(4);
        let _v = Visitor::connect(&addr, "quiet", 0, Instant::now()).unwrap();
        let id = wait_for(|| {
            host.poll(Instant::now()).into_iter().find_map(|e| match e {
                HostEvent::Joined { id, .. } => Some(id),
                _ => None,
            })
        });
        let later = Instant::now() + Duration::from_secs(TIMEOUT_SECS + 1);
        assert!(host.poll(later).contains(&HostEvent::Left { id }));
    }

    #[test]
    fn old_inputs_are_ignored() {
        let (mut host, addr) = local_host(4);
        let mut v = Visitor::connect(&addr, "lag", 0, Instant::now()).unwrap();
        wait_for(|| {
            host.poll(Instant::now())
                .into_iter()
                .find(|e| matches!(e, HostEvent::Joined { .. }))
        });
        wait_for(|| {
            v.poll(Instant::now());
            (v.status() == &VisitStatus::Connected).then_some(())
        });
        // Send seq 1 and 2, then replay seq 1 by hand: the replay must not produce an event.
        v.send_input(InputState::default());
        v.send_input(InputState {
            yaw: 1,
            ..Default::default()
        });
        let _ = v.socket.send_to(
            &Msg::Input {
                seq: 1,
                input: InputState {
                    yaw: 99,
                    ..Default::default()
                },
            }
            .encode(),
            v.host,
        );
        std::thread::sleep(Duration::from_millis(100));
        let inputs: Vec<InputState> = host
            .poll(Instant::now())
            .into_iter()
            .filter_map(|e| match e {
                HostEvent::Input { input, .. } => Some(input),
                _ => None,
            })
            .collect();
        assert!(inputs.iter().all(|i| i.yaw != 99), "{inputs:?}");
    }
}
