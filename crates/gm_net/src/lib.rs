//! Dispersed multiplayer. There are no servers, only hosts.
//!
//! Every player can host their own universe, and visitors connect straight to the host whose
//! world they want to be in. The host is the authority for its worlds: it runs the simulation
//! under its own laws, visitors only send stick and button states, and the host sends back
//! snapshots. A visitor can never push a position, a force or a law change into someone
//! else's world.
//!
//! Transport is plain UDP with a small versioned binary protocol, so it works on a LAN, or over
//! the internet with a forwarded port. The plan's phase 7 swaps in QUIC and Steam relay behind
//! the same host/visitor shape.

pub mod host;
pub mod protocol;
pub mod visitor;

pub use host::{Host, HostEvent};
pub use protocol::{InputState, Msg, ShipState, Snapshot, WorldEntry, MAX_NAME, MAX_SHIPS};
pub use visitor::{VisitStatus, Visitor};

/// Default port a host listens on.
pub const DEFAULT_PORT: u16 = 47800;

/// Seconds of silence before a peer is considered gone.
pub const TIMEOUT_SECS: u64 = 5;

/// Most packets per second accepted from one visitor; the rest are dropped.
pub const MAX_PACKETS_PER_SEC: u32 = 240;

/// The address other machines on the local network can reach this one at, if it can be
/// worked out. No packets are sent: connecting a UDP socket only picks a route.
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}
