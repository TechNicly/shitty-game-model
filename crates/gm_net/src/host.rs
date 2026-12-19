//! The host side: listens for visitors, turns their packets into events, sends snapshots.

use crate::protocol::{clean_name, InputState, Msg};
use crate::{MAX_PACKETS_PER_SEC, TIMEOUT_SECS};
use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// Something a visitor did.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// A new visitor joined. The game decides whether there's room; if not, call
    /// [`Host::kick`].
    Joined {
        /// Assigned player id.
        id: u32,
        /// Display name.
        name: String,
        /// World they asked for.
        world: u32,
    },
    /// New controls from a visitor.
    Input {
        /// Player id.
        id: u32,
        /// The controls.
        input: InputState,
    },
    /// A visitor asked to move to another world.
    Switch {
        /// Player id.
        id: u32,
        /// Target world.
        world: u32,
    },
    /// A visitor left or timed out.
    Left {
        /// Player id.
        id: u32,
    },
}

struct Peer {
    id: u32,
    last_seen: Instant,
    window_start: Instant,
    packets_in_window: u32,
    last_seq: Option<u32>,
}

/// A listening host.
pub struct Host {
    socket: UdpSocket,
    peers: HashMap<SocketAddr, Peer>,
    addr_of: HashMap<u32, SocketAddr>,
    next_id: u32,
    max_peers: usize,
    buf: Vec<u8>,
}

impl Host {
    /// Starts listening on `addr`, accepting at most `max_peers` visitors.
    pub fn bind(addr: impl ToSocketAddrs, max_peers: usize) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            peers: HashMap::new(),
            addr_of: HashMap::new(),
            next_id: 1, // 0 is the host's own ship
            max_peers,
            buf: vec![0; 2048],
        })
    }

    /// The port this host is listening on.
    pub fn port(&self) -> u16 {
        self.socket.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// How many visitors are connected.
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// A visitor's address, if connected.
    pub fn peer_addr(&self, id: u32) -> Option<SocketAddr> {
        self.addr_of.get(&id).copied()
    }

    fn send_to(&self, addr: SocketAddr, msg: &Msg) {
        // Lost packets are normal for UDP; there's nothing useful to do on error.
        let _ = self.socket.send_to(&msg.encode(), addr);
    }

    /// Sends a message to one visitor.
    pub fn send(&self, id: u32, msg: &Msg) {
        if let Some(&addr) = self.addr_of.get(&id) {
            self.send_to(addr, msg);
        }
    }

    /// Sends a message to every visitor.
    pub fn broadcast(&self, msg: &Msg) {
        let bytes = msg.encode();
        for addr in self.peers.keys() {
            let _ = self.socket.send_to(&bytes, addr);
        }
    }

    /// Removes a visitor and tells them why. Returns whether they were connected.
    pub fn kick(&mut self, id: u32, reason: &str) -> bool {
        let Some(addr) = self.addr_of.remove(&id) else {
            return false;
        };
        self.peers.remove(&addr);
        self.send_to(
            addr,
            &Msg::Reject {
                reason: reason.to_string(),
            },
        );
        true
    }

    /// Reads every waiting packet and returns what visitors did. Call once per frame.
    pub fn poll(&mut self, now: Instant) -> Vec<HostEvent> {
        let mut events = Vec::new();
        loop {
            let (len, from) = match self.socket.recv_from(&mut self.buf) {
                Ok(x) => x,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                // Windows reports an earlier send to a closed port this way; ignore it.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => break,
            };
            let Some(msg) = Msg::decode(&self.buf[..len]) else {
                continue;
            };
            self.handle(from, msg, now, &mut events);
        }
        // Time out silent visitors.
        let timeout = Duration::from_secs(TIMEOUT_SECS);
        let gone: Vec<SocketAddr> = self
            .peers
            .iter()
            .filter(|(_, p)| now.saturating_duration_since(p.last_seen) > timeout)
            .map(|(a, _)| *a)
            .collect();
        for addr in gone {
            if let Some(p) = self.peers.remove(&addr) {
                self.addr_of.remove(&p.id);
                events.push(HostEvent::Left { id: p.id });
            }
        }
        events
    }

    fn handle(&mut self, from: SocketAddr, msg: Msg, now: Instant, events: &mut Vec<HostEvent>) {
        let Some(peer) = self.peers.get_mut(&from) else {
            // Unknown address: only a Hello is accepted.
            if let Msg::Hello { name, world } = msg {
                if self.peers.len() >= self.max_peers {
                    self.send_to(
                        from,
                        &Msg::Reject {
                            reason: "host is full".into(),
                        },
                    );
                    return;
                }
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1).max(1);
                self.peers.insert(
                    from,
                    Peer {
                        id,
                        last_seen: now,
                        window_start: now,
                        packets_in_window: 0,
                        last_seq: None,
                    },
                );
                self.addr_of.insert(id, from);
                self.send_to(from, &Msg::Welcome { player: id });
                let name = clean_name(&name);
                let name = if name.trim().is_empty() {
                    format!("visitor {id}")
                } else {
                    name
                };
                events.push(HostEvent::Joined { id, name, world });
            }
            return;
        };

        // Rate limit per visitor.
        if now.saturating_duration_since(peer.window_start) >= Duration::from_secs(1) {
            peer.window_start = now;
            peer.packets_in_window = 0;
        }
        peer.packets_in_window += 1;
        if peer.packets_in_window > MAX_PACKETS_PER_SEC {
            return;
        }
        peer.last_seen = now;
        let id = peer.id;
        match msg {
            Msg::Hello { .. } => {
                // Our Welcome was probably lost; send it again.
                self.send_to(from, &Msg::Welcome { player: id });
            }
            Msg::Input { seq, input } => {
                if peer.last_seq.is_some_and(|last| seq <= last) {
                    return; // old or duplicated
                }
                peer.last_seq = Some(seq);
                events.push(HostEvent::Input { id, input });
            }
            Msg::SwitchWorld { world } => events.push(HostEvent::Switch { id, world }),
            Msg::Bye => {
                self.peers.remove(&from);
                self.addr_of.remove(&id);
                events.push(HostEvent::Left { id });
            }
            // Visitors don't get to send host messages.
            Msg::Welcome { .. } | Msg::Reject { .. } | Msg::Worlds(_) | Msg::Snapshot(_) => {}
        }
    }
}
