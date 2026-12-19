//! Controller support. Reads any gamepad gilrs knows (Xbox, PlayStation, Switch Pro, generic)
//! and maps it through the same control model as the keyboard, so every world's buttons fit
//! that world. Keyboard and controller work at the same time.

use gilrs::{Axis, Button, Gilrs};
use gm_physics::{ControlScheme, Controls};

/// Stick travel ignored around the centre, so worn sticks don't drift.
const DEAD_ZONE: f64 = 0.15;

/// One frame of a controller, already dead-zoned. Sticks are -1..=1 with up and right
/// positive; triggers are 0..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub lx: f64,
    pub ly: f64,
    pub rx: f64,
    pub ry: f64,
    pub lt: f64,
    pub rt: f64,
    /// A on Xbox, cross on PlayStation, B on Switch: the bottom face button.
    pub south: bool,
    /// B on Xbox, circle on PlayStation: the right face button.
    pub east: bool,
    pub lb: bool,
    pub rb: bool,
    /// X on Xbox, square on PlayStation: talk in games.
    pub west: bool,
    /// Y on Xbox, triangle on PlayStation: fire in games.
    pub north: bool,
    /// Start / options: play again.
    pub start: bool,
}

/// Maps a controller frame to controls for a world's scheme.
pub fn controls(p: &PadState, scheme: ControlScheme) -> Controls {
    let b = |v: bool| v as i32 as f64;
    let drive = (p.ly + p.rt - p.lt).clamp(-1.0, 1.0);
    match scheme {
        ControlScheme::Flight3D => Controls {
            thrust: drive,
            yaw: -p.lx,
            pitch: p.ry,
            roll: (p.rx + b(p.rb) - b(p.lb)).clamp(-1.0, 1.0),
            brake: p.south || p.east,
            ..Default::default()
        },
        ControlScheme::Ground3D => Controls {
            thrust: drive,
            yaw: -p.lx,
            pitch: p.ry,
            roll: (p.rx + b(p.rb) - b(p.lb)).clamp(-1.0, 1.0),
            jump: p.south,
            brake: p.east,
            ..Default::default()
        },
        ControlScheme::Flight2D => Controls {
            thrust: drive,
            yaw: -p.lx,
            brake: p.south || p.east,
            ..Default::default()
        },
        ControlScheme::Platformer2D => Controls {
            strafe: p.lx,
            jump: p.south,
            brake: p.east,
            ..Default::default()
        },
    }
}

/// The controller buttons, for the on-screen help.
pub fn help(scheme: ControlScheme) -> &'static str {
    match scheme {
        ControlScheme::Flight3D => {
            "left stick thrust/turn  RT/LT throttle  right stick pitch/roll  A brake"
        }
        ControlScheme::Ground3D => {
            "left stick drive/turn  RT/LT throttle  A jump  right stick pitch (to take off)  B brake"
        }
        ControlScheme::Flight2D => "left stick thrust/turn  RT/LT throttle  A brake",
        ControlScheme::Platformer2D => "left stick run  A jump  B brake",
    }
}

/// Combines keyboard and controller: the stronger push on each axis wins, buttons add up.
pub fn merge(keys: Controls, pad: Controls) -> Controls {
    let pick = |a: f64, b: f64| if b.abs() > a.abs() { b } else { a };
    Controls {
        thrust: pick(keys.thrust, pad.thrust),
        yaw: pick(keys.yaw, pad.yaw),
        pitch: pick(keys.pitch, pad.pitch),
        roll: pick(keys.roll, pad.roll),
        strafe: pick(keys.strafe, pad.strafe),
        brake: keys.brake || pad.brake,
        jump: keys.jump || pad.jump,
    }
}

/// Removes the dead zone from a stick and rescales the rest to the full range.
pub fn dead_zone(x: f64, y: f64) -> (f64, f64) {
    let len = (x * x + y * y).sqrt();
    if !len.is_finite() || len <= DEAD_ZONE {
        return (0.0, 0.0);
    }
    let scaled = ((len - DEAD_ZONE) / (1.0 - DEAD_ZONE)).min(1.0);
    (x / len * scaled, y / len * scaled)
}

/// Connected controllers. Missing controller support (no driver, no device) just means
/// keyboard only.
pub struct Pads {
    gilrs: Option<Gilrs>,
}

impl Pads {
    pub fn new() -> Self {
        Self {
            gilrs: Gilrs::new().ok(),
        }
    }

    /// Reads the first connected controller, or `None` if there isn't one.
    pub fn read(&mut self) -> Option<(String, PadState)> {
        let g = self.gilrs.as_mut()?;
        while g.next_event().is_some() {}
        let (_, gp) = g.gamepads().find(|(_, gp)| gp.is_connected())?;
        let axis = |a: Axis| gp.value(a) as f64;
        let trigger = |b: Button| gp.button_data(b).map(|d| d.value() as f64).unwrap_or(0.0);
        let dpad = |pos: Button, neg: Button| gp.is_pressed(pos) as i32 - gp.is_pressed(neg) as i32;
        let (mut lx, mut ly) = dead_zone(axis(Axis::LeftStickX), axis(Axis::LeftStickY));
        if lx == 0.0 && ly == 0.0 {
            lx = dpad(Button::DPadRight, Button::DPadLeft) as f64;
            ly = dpad(Button::DPadUp, Button::DPadDown) as f64;
        }
        let (rx, ry) = dead_zone(axis(Axis::RightStickX), axis(Axis::RightStickY));
        let state = PadState {
            lx,
            ly,
            rx,
            ry,
            lt: trigger(Button::LeftTrigger2),
            rt: trigger(Button::RightTrigger2),
            south: gp.is_pressed(Button::South),
            east: gp.is_pressed(Button::East),
            lb: gp.is_pressed(Button::LeftTrigger),
            rb: gp.is_pressed(Button::RightTrigger),
            west: gp.is_pressed(Button::West),
            north: gp.is_pressed(Button::North),
            start: gp.is_pressed(Button::Start),
        };
        Some((gp.name().to_string(), state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jumps_where_there_is_ground_and_brakes_in_space() {
        let a = PadState {
            south: true,
            ..Default::default()
        };
        assert!(controls(&a, ControlScheme::Ground3D).jump);
        assert!(!controls(&a, ControlScheme::Ground3D).brake);
        assert!(controls(&a, ControlScheme::Flight3D).brake);
        assert!(!controls(&a, ControlScheme::Flight3D).jump);
        assert!(controls(&a, ControlScheme::Platformer2D).jump);
    }

    #[test]
    fn sticks_steer_like_the_keyboard() {
        // Left stick pushed left turns left, like the A key (yaw +).
        let left = PadState {
            lx: -1.0,
            ..Default::default()
        };
        assert_eq!(controls(&left, ControlScheme::Flight3D).yaw, 1.0);
        // In a platformer it runs left instead.
        assert_eq!(controls(&left, ControlScheme::Platformer2D).strafe, -1.0);
        // Right trigger is throttle.
        let rt = PadState {
            rt: 1.0,
            ..Default::default()
        };
        assert_eq!(controls(&rt, ControlScheme::Ground3D).thrust, 1.0);
    }

    #[test]
    fn small_stick_drift_is_ignored_and_full_tilt_stays_full() {
        assert_eq!(dead_zone(0.1, -0.05), (0.0, 0.0));
        let (x, _) = dead_zone(1.0, 0.0);
        assert!((x - 1.0).abs() < 1e-9);
        assert_eq!(dead_zone(f64::NAN, 0.0), (0.0, 0.0));
    }

    #[test]
    fn keyboard_and_controller_work_together() {
        let keys = Controls {
            thrust: 1.0,
            ..Default::default()
        };
        let pad = Controls {
            yaw: -0.5,
            jump: true,
            ..Default::default()
        };
        let m = merge(keys, pad);
        assert_eq!((m.thrust, m.yaw, m.jump), (1.0, -0.5, true));
    }
}
