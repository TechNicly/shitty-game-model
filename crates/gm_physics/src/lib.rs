//! Starter physics: moves bodies one tick at a time under a world's laws.
//!
//! Every body is fully 3D: a precise position, a velocity and an orientation. The world's
//! dimensions law decides how much of that is used. In a 3D world bodies move and rotate
//! freely; in a 2D world the host holds them on the z = 0 plane and only lets them turn around
//! the z axis. Every constant comes from [`gm_laws::Laws`], and the hard laws are enforced
//! after every step.
//!
//! Axes: x is forward for an unrotated body, y is left, z is up (right-handed). 2D worlds live
//! on the x/y plane.
//!
//! The full plan replaces this with local-frame islands, rapier collision, Kepler rails and
//! Barnes-Hut gravity, keeping the same "laws in, enforced state out" shape.

use glam::{DQuat, DVec3};
use gm_laws::{
    enforce_velocity, Dimensions, GravityMode, HardLimits, Laws, PhysicsModel, Violation,
};
use gm_math::WorldPos;

/// A moving body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Where it is.
    pub pos: WorldPos,
    /// Velocity in m/s.
    pub vel: DVec3,
    /// Which way it faces. Forward is `orientation * DVec3::X`, up is `orientation * DVec3::Z`.
    pub orientation: DQuat,
    /// Movement smaller than one position unit (1/1024 m) carried over to the next tick, so
    /// slow bodies don't lose distance to rounding.
    carry: DVec3,
}

impl Body {
    /// A body at rest at `pos`, facing +x.
    pub fn at(pos: WorldPos) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
            orientation: DQuat::IDENTITY,
            carry: DVec3::ZERO,
        }
    }

    /// The direction the body faces.
    pub fn forward(&self) -> DVec3 {
        self.orientation * DVec3::X
    }

    /// The body's own up direction.
    pub fn up(&self) -> DVec3 {
        self.orientation * DVec3::Z
    }
}

/// What a pilot asks for this tick. Axes run from -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    /// Forward (+) or reverse (-) thrust.
    pub thrust: f64,
    /// Turn left (+) or right (-) around the body's up axis.
    pub yaw: f64,
    /// Nose up (+) or down (-). Ignored in 2D worlds.
    pub pitch: f64,
    /// Roll right (+) or left (-) around the forward axis. Ignored in 2D worlds.
    pub roll: f64,
    /// Thrust against the current velocity.
    pub brake: bool,
    /// Jump: only acts when standing on something (see [`jump_speed`]).
    pub jump: bool,
    /// Run right (+) or left (-) along the world's x axis. Used by the platformer scheme.
    pub strafe: f64,
}

/// The control model: which way of steering suits a world. It's chosen from the world's laws,
/// so every world, including generated ones, gets controls that make sense for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlScheme {
    /// Free flight in 3D: thrust, turn, pitch, roll, brake.
    Flight3D,
    /// 3D with gravity and ground: drive, turn, jump, pitch up to take off.
    Ground3D,
    /// Free flight on a 2D plane: thrust, turn, brake.
    Flight2D,
    /// 2D with gravity: run left and right, jump.
    Platformer2D,
}

impl ControlScheme {
    /// Picks the scheme for a world.
    pub fn for_laws(laws: &Laws) -> Self {
        let grounded_world = laws.gravity_mode == GravityMode::Uniform && laws.gravity > 0.0;
        match (laws.dimensions, grounded_world) {
            (Dimensions::Three, false) => ControlScheme::Flight3D,
            (Dimensions::Three, true) => ControlScheme::Ground3D,
            (Dimensions::Two, false) => ControlScheme::Flight2D,
            (Dimensions::Two, true) => ControlScheme::Platformer2D,
        }
    }

    /// The keys, for the on-screen help.
    pub fn help(self) -> &'static str {
        match self {
            ControlScheme::Flight3D => "W/S thrust  A/D turn  up/down pitch  Q/E roll  space brake",
            ControlScheme::Ground3D => {
                "W/S drive  A/D turn  space jump  up/down pitch (to take off)  shift brake"
            }
            ControlScheme::Flight2D => "W/S thrust  A/D turn  space brake",
            ControlScheme::Platformer2D => "A/D run  space or W jump  shift brake",
        }
    }

    /// A short name.
    pub fn label(self) -> &'static str {
        match self {
            ControlScheme::Flight3D => "flight",
            ControlScheme::Ground3D => "ground",
            ControlScheme::Flight2D => "flight 2d",
            ControlScheme::Platformer2D => "platformer",
        }
    }
}

/// Take-off speed for a jump: the same in every world (see [`gm_laws::jump`]), so the height
/// follows gravity.
pub fn jump_speed(_laws: &Laws) -> f64 {
    gm_laws::jump::takeoff_speed()
}

/// How strongly a body responds to controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handling {
    /// Thrust acceleration in m/s^2.
    pub accel: f64,
    /// Turn rate in radians per second.
    pub turn_rate: f64,
}

impl Default for Handling {
    fn default() -> Self {
        Self {
            accel: 30.0,
            turn_rate: 2.5,
        }
    }
}

/// Keeps only the rotation around the z axis, so the body lies flat on the x/y plane.
pub fn flatten_to_plane(q: DQuat) -> DQuat {
    let f = q * DVec3::X;
    if f.x.abs() + f.y.abs() < 1e-9 {
        // Pointing straight up or down: fall back to the body's up vector for the heading.
        let u = q * DVec3::Z;
        return DQuat::from_rotation_z((-u.y).atan2(-u.x));
    }
    DQuat::from_rotation_z(f.y.atan2(f.x))
}

/// Turns the body from `controls` and returns the acceleration they ask for (m/s^2).
/// Pass the result to [`step`] as its input.
pub fn pilot(
    body: &mut Body,
    laws: &Laws,
    controls: &Controls,
    handling: &Handling,
    dt: f64,
) -> DVec3 {
    let turn = handling.turn_rate * dt * laws.time_scale.max(0.0);
    let clamp = |v: f64| {
        if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    // Platformer: run along x and face the way you're running.
    if ControlScheme::for_laws(laws) == ControlScheme::Platformer2D {
        let run = clamp(controls.strafe);
        if run != 0.0 {
            body.orientation =
                DQuat::from_rotation_z(if run > 0.0 { 0.0 } else { std::f64::consts::PI });
        }
        let mut accel = DVec3::X * run * handling.accel;
        if controls.brake {
            accel -= DVec3::new(body.vel.x, 0.0, 0.0).normalize_or_zero() * handling.accel;
        }
        return accel;
    }
    let mut q = body.orientation * DQuat::from_rotation_z(clamp(controls.yaw) * turn);
    if laws.dimensions == Dimensions::Three {
        q = q
            * DQuat::from_rotation_y(-clamp(controls.pitch) * turn)
            * DQuat::from_rotation_x(clamp(controls.roll) * turn);
    }
    q = q.normalize();
    if laws.dimensions == Dimensions::Two {
        q = flatten_to_plane(q);
    }
    body.orientation = q;
    let mut accel = q * DVec3::X * clamp(controls.thrust) * handling.accel;
    if controls.brake {
        accel -= body.vel.normalize_or_zero() * handling.accel;
    }
    accel
}

const UNIT: f64 = 1.0 / gm_math::UNITS_PER_METRE as f64;

/// Which way uniform gravity pulls: -y in 2D (side-on view), -z in 3D (z is up).
pub fn gravity_direction(laws: &Laws) -> DVec3 {
    match laws.dimensions {
        Dimensions::Two => DVec3::NEG_Y,
        Dimensions::Three => DVec3::NEG_Z,
    }
}

/// Advances `body` by one tick of `dt` seconds with `input` acceleration (m/s^2).
/// Returns the hard laws that had to be enforced during the step.
pub fn step(
    body: &mut Body,
    laws: &Laws,
    limits: &HardLimits,
    input: DVec3,
    dt: f64,
) -> Vec<Violation> {
    let dt = dt * laws.time_scale.max(0.0);
    let before = body.vel;
    let gravity = match laws.gravity_mode {
        GravityMode::Uniform => gravity_direction(laws) * laws.gravity,
        GravityMode::Off | GravityMode::NBody => DVec3::ZERO,
    };
    let mut vel = match laws.model {
        PhysicsModel::Realistic => {
            let mut v = before + (input + gravity) * dt;
            if !laws.conserve_momentum && input.length_squared() == 0.0 {
                v *= (1.0 - 4.0 * dt).max(0.0);
            }
            v * (1.0 - laws.linear_drag * dt).max(0.0)
        }
        PhysicsModel::Arcade => {
            let v = before + (input + gravity) * dt;
            let damping = if input.length_squared() == 0.0 {
                laws.linear_drag * 2.0
            } else {
                laws.linear_drag
            };
            v * (1.0 - damping * dt).max(0.0)
        }
        PhysicsModel::None => input.normalize_or_zero() * laws.speed_limit * 0.5,
    };
    let mut violations = enforce_velocity(laws, limits, before, &mut vel);
    let wanted = vel * dt + body.carry;
    let moved = (wanted / UNIT).round() * UNIT;
    if body
        .pos
        .translate_metres([moved.x, moved.y, moved.z])
        .is_ok()
    {
        body.carry = wanted - moved;
    } else {
        vel = DVec3::ZERO;
        body.carry = DVec3::ZERO;
        violations.push(Violation::OutOfRange);
    }
    body.vel = vel;
    if laws.dimensions == Dimensions::Two {
        // 2D worlds live on the z = 0 plane, facing along it.
        body.pos.cell[2] = 0;
        body.pos.local[2] = 0;
        body.carry.z = 0.0;
        body.vel.z = 0.0;
        body.orientation = flatten_to_plane(body.orientation);
    }
    if laws.ground {
        land_on_ground(body, laws);
    }
    violations
}

/// Where a body touched solid world geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Corrected centre position (metres from the origin, 3D axes: z up).
    pub position: DVec3,
    /// Surface normal pointing away from the solid.
    pub normal: DVec3,
}

/// Solid world geometry a body can bump into. Coordinates are metres from the origin in 3D
/// axes (x, y horizontal, z up); 2D worlds are a side-on slice at y = 0.
pub trait Collider {
    /// If a sphere at `p` with `radius` overlaps solid geometry, returns where to move it.
    fn resolve(&self, p: DVec3, radius: f64) -> Option<Contact>;
}

/// A world with no solid geometry.
pub struct NoCollider;

impl Collider for NoCollider {
    fn resolve(&self, _p: DVec3, _radius: f64) -> Option<Contact> {
        None
    }
}

/// Pushes a body of `radius` out of solid geometry and bounces it by the world's
/// restitution. Call after [`step`]. Does nothing if the world's collisions are off.
pub fn collide(body: &mut Body, laws: &Laws, world: &dyn Collider, radius: f64) {
    if !laws.collisions {
        return;
    }
    let o = body.pos.offset_from(&WorldPos::ORIGIN);
    // 2D worlds are the side-on slice of the 3D world: (x, height) maps to (x, 0, z).
    let two_d = laws.dimensions == Dimensions::Two;
    let p = if two_d {
        DVec3::new(o[0], 0.0, o[1])
    } else {
        DVec3::new(o[0], o[1], o[2])
    };
    let Some(c) = world.resolve(p, radius) else {
        return;
    };
    let (moved, normal) = if two_d {
        (
            DVec3::new(c.position.x - p.x, c.position.z - p.z, 0.0),
            DVec3::new(c.normal.x, c.normal.z, 0.0).normalize_or_zero(),
        )
    } else {
        (c.position - p, c.normal.normalize_or_zero())
    };
    if !moved.is_finite()
        || body
            .pos
            .translate_metres([moved.x, moved.y, moved.z])
            .is_err()
    {
        return;
    }
    let vn = body.vel.dot(normal);
    if vn < 0.0 {
        let e = laws.restitution.clamp(0.0, 1.0);
        let mut bounce = -vn * e;
        if bounce < 0.3 {
            bounce = 0.0;
        }
        body.vel += normal * (-vn + bounce);
        // A little surface friction.
        let tangent = body.vel - normal * body.vel.dot(normal);
        body.vel -= tangent * 0.02;
    }
}

/// True if a body of `radius` is standing on solid geometry or flat ground: probing a little
/// below it touches something.
pub fn grounded(body: &Body, laws: &Laws, world: &dyn Collider, radius: f64) -> bool {
    let o = body.pos.offset_from(&WorldPos::ORIGIN);
    let axis = up_axis(laws);
    if laws.ground && o[axis] <= radius + 0.5 {
        return true;
    }
    let p = if laws.dimensions == Dimensions::Two {
        DVec3::new(o[0], 0.0, o[1])
    } else {
        DVec3::new(o[0], o[1], o[2])
    };
    world.resolve(p - DVec3::Z * 0.5, radius).is_some()
}

/// Applies a jump if `controls.jump` is held and the body is standing on something.
/// Returns true if it jumped.
pub fn try_jump(
    body: &mut Body,
    laws: &Laws,
    controls: &Controls,
    world: &dyn Collider,
    radius: f64,
) -> bool {
    if !controls.jump || !grounded(body, laws, world, radius) {
        return false;
    }
    let up = -gravity_direction(laws);
    let v = jump_speed(laws);
    if body.vel.dot(up) < v {
        body.vel += up * (v - body.vel.dot(up));
    }
    true
}

/// The axis ground sits on: height is y in 2D (side-on) and z in 3D.
pub fn up_axis(laws: &Laws) -> usize {
    match laws.dimensions {
        Dimensions::Two => 1,
        Dimensions::Three => 2,
    }
}

/// Keeps a body at or above height 0 and bounces it by the world's restitution.
fn land_on_ground(body: &mut Body, laws: &Laws) {
    let axis = up_axis(laws);
    let below = body.pos.cell[axis] < 0 || (body.pos.cell[axis] == 0 && body.pos.local[axis] < 0);
    if !below {
        return;
    }
    body.pos.cell[axis] = 0;
    body.pos.local[axis] = 0;
    body.carry[axis] = 0.0;
    if body.vel[axis] < 0.0 {
        let bounce = -body.vel[axis] * laws.restitution.clamp(0.0, 1.0);
        // Tiny bounces just stop, so resting things don't jitter.
        body.vel[axis] = if bounce < 0.3 { 0.0 } else { bounce };
        // Ground friction on the other axes.
        for a in 0..3 {
            if a != axis {
                body.vel[a] *= 0.98;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn fly(body: &mut Body, laws: &Laws, c: Controls, ticks: usize) {
        for _ in 0..ticks {
            let input = pilot(body, laws, &c, &Handling::default(), DT);
            step(body, laws, &HardLimits::default(), input, DT);
        }
    }

    #[test]
    fn space_keeps_momentum() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        b.vel = DVec3::new(3.0, 0.0, 0.0);
        for _ in 0..600 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert!((b.vel.x - 3.0).abs() < 1e-9);
        let x = b.pos.offset_from(&WorldPos::ORIGIN)[0];
        assert!((x - 30.0).abs() < 0.01, "{x}");
    }

    #[test]
    fn three_d_worlds_fly_in_three_dimensions() {
        let laws = Laws::realistic_space();
        assert_eq!(laws.dimensions, Dimensions::Three);
        let mut b = Body::at(WorldPos::ORIGIN);
        // Pitch the nose up a quarter turn, then thrust: the body should climb along +z.
        let quarter = (std::f64::consts::FRAC_PI_2 / Handling::default().turn_rate / DT) as usize;
        fly(
            &mut b,
            &laws,
            Controls {
                pitch: 1.0,
                ..Default::default()
            },
            quarter,
        );
        assert!(b.forward().z > 0.95, "{:?}", b.forward());
        fly(
            &mut b,
            &laws,
            Controls {
                thrust: 1.0,
                ..Default::default()
            },
            60,
        );
        let z = b.pos.offset_from(&WorldPos::ORIGIN)[2];
        assert!(z > 10.0, "climbed only {z} m");
        assert!(b.vel.z > 20.0);
    }

    #[test]
    fn roll_changes_the_up_axis_in_three_d() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        fly(
            &mut b,
            &laws,
            Controls {
                roll: 1.0,
                ..Default::default()
            },
            20,
        );
        assert!(b.up().z < 0.99);
    }

    #[test]
    fn two_d_worlds_stay_on_the_plane() {
        let laws = Laws::arcade_2d();
        let mut b = Body::at(WorldPos::ORIGIN);
        b.pos.translate_metres([0.0, 0.0, 50.0]).unwrap();
        b.orientation = DQuat::from_rotation_y(-0.7) * DQuat::from_rotation_x(0.4);
        fly(
            &mut b,
            &laws,
            Controls {
                thrust: 1.0,
                pitch: 1.0,
                roll: 1.0,
                yaw: 0.5,
                ..Default::default()
            },
            120,
        );
        assert_eq!(b.pos.offset_from(&WorldPos::ORIGIN)[2], 0.0);
        assert_eq!(b.vel.z, 0.0);
        assert!(b.forward().z.abs() < 1e-9);
        assert!((b.up().z - 1.0).abs() < 1e-9);
    }

    #[test]
    fn yaw_turns_in_both_modes() {
        for laws in [Laws::arcade_2d(), Laws::realistic_space()] {
            let mut b = Body::at(WorldPos::ORIGIN);
            fly(
                &mut b,
                &laws,
                Controls {
                    yaw: 1.0,
                    ..Default::default()
                },
                30,
            );
            assert!(b.forward().y > 0.5, "{:?}", laws.dimensions);
        }
    }

    #[test]
    fn huge_thrust_never_breaks_the_speed_limit() {
        let laws = Laws::arcade_2d();
        let mut b = Body::at(WorldPos::ORIGIN);
        for _ in 0..1000 {
            step(
                &mut b,
                &laws,
                &HardLimits::default(),
                DVec3::new(1e12, 0.0, 0.0),
                DT,
            );
            assert!(b.vel.length() <= laws.speed_limit + 1e-9);
        }
    }

    #[test]
    fn nan_input_is_contained() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        let v = step(
            &mut b,
            &laws,
            &HardLimits::default(),
            DVec3::splat(f64::NAN),
            DT,
        );
        assert!(v.contains(&Violation::NonFinite));
        assert!(b.vel.is_finite());
        assert_eq!(b.pos, WorldPos::ORIGIN);
    }

    #[test]
    fn nan_controls_are_ignored() {
        let laws = Laws::realistic_space();
        let mut b = Body::at(WorldPos::ORIGIN);
        let a = pilot(
            &mut b,
            &laws,
            &Controls {
                thrust: f64::NAN,
                yaw: f64::INFINITY,
                ..Default::default()
            },
            &Handling::default(),
            DT,
        );
        assert!(a.is_finite());
        assert!(b.orientation.is_finite());
    }

    #[test]
    fn things_land_on_the_ground_and_bounce() {
        for dims in [Dimensions::Two, Dimensions::Three] {
            let mut laws = gm_laws::traits::compose(&["gravity", "bouncy"]);
            laws.dimensions = dims;
            let axis = up_axis(&laws);
            let mut start = [0.0; 3];
            start[axis] = 50.0;
            let mut b = Body::at(WorldPos::from_metres(start).unwrap());
            let mut bounced = false;
            let mut lowest = f64::MAX;
            for _ in 0..600 {
                let before = b.vel[axis];
                step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
                if before < 0.0 && b.vel[axis] > 0.0 {
                    bounced = true;
                }
                lowest = lowest.min(b.pos.offset_from(&WorldPos::ORIGIN)[axis]);
            }
            assert!(bounced, "{dims:?} never bounced");
            assert!(
                lowest >= 0.0,
                "{dims:?} fell through the ground to {lowest}"
            );
        }
    }

    /// A solid box from (-10,-10,0) to (10,10,20) for collision tests.
    struct Crate;
    impl Collider for Crate {
        fn resolve(&self, p: DVec3, r: f64) -> Option<Contact> {
            let min = DVec3::new(-10.0, -10.0, 0.0);
            let max = DVec3::new(10.0, 10.0, 20.0);
            let c = p.clamp(min, max);
            let d = p - c;
            (d.length() < r && d.length() > 0.0).then(|| Contact {
                position: c + d.normalize() * r,
                normal: d.normalize(),
            })
        }
    }

    #[test]
    fn bodies_land_on_solid_geometry() {
        let laws = gm_laws::traits::compose(&["3d", "gravity", "sticky"]);
        let mut b = Body::at(WorldPos::from_metres([0.0, 0.0, 60.0]).unwrap());
        for _ in 0..600 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
            collide(&mut b, &laws, &Crate, 2.0);
        }
        let z = b.pos.offset_from(&WorldPos::ORIGIN)[2];
        assert!(
            (z - 22.0).abs() < 0.5,
            "resting at {z}, expected on top of the crate"
        );
        assert!(b.vel.z.abs() < 0.5);
    }

    #[test]
    fn two_d_collision_uses_the_side_slice() {
        let laws = gm_laws::traits::compose(&["2d", "gravity", "sticky"]);
        let mut b = Body::at(WorldPos::from_metres([0.0, 60.0, 0.0]).unwrap());
        for _ in 0..600 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
            collide(&mut b, &laws, &Crate, 2.0);
        }
        let y = b.pos.offset_from(&WorldPos::ORIGIN)[1];
        assert!((y - 22.0).abs() < 0.5, "2D body resting at {y}");
    }

    #[test]
    fn each_world_gets_fitting_controls() {
        use gm_laws::traits::compose;
        assert_eq!(
            ControlScheme::for_laws(&compose(&["3d", "zero-g"])),
            ControlScheme::Flight3D
        );
        assert_eq!(
            ControlScheme::for_laws(&compose(&["3d", "gravity"])),
            ControlScheme::Ground3D
        );
        assert_eq!(
            ControlScheme::for_laws(&compose(&["2d", "zero-g"])),
            ControlScheme::Flight2D
        );
        assert_eq!(
            ControlScheme::for_laws(&compose(&["2d", "heavy"])),
            ControlScheme::Platformer2D
        );
        assert!(ControlScheme::Ground3D.help().contains("space jump"));
        assert!(ControlScheme::Flight3D.help().contains("space brake"));
    }

    #[test]
    fn platformer_runs_along_x_and_faces_that_way() {
        let laws = gm_laws::traits::compose(&["2d", "gravity", "arcade"]);
        let mut b = Body::at(WorldPos::ORIGIN);
        fly(
            &mut b,
            &laws,
            Controls {
                strafe: -1.0,
                ..Default::default()
            },
            60,
        );
        assert!(b.pos.offset_from(&WorldPos::ORIGIN)[0] < -5.0);
        assert!(b.forward().x < -0.99);
    }

    #[test]
    fn you_can_only_jump_off_something() {
        let laws = gm_laws::traits::compose(&["3d", "gravity", "sticky"]);
        let jump = Controls {
            jump: true,
            ..Default::default()
        };
        // Standing on the crate: jumps.
        let mut b = Body::at(WorldPos::from_metres([0.0, 0.0, 22.0]).unwrap());
        assert!(try_jump(&mut b, &laws, &jump, &Crate, 2.0));
        assert!(b.vel.z > 5.0);
        // In mid-air: no double jump.
        let mut air = Body::at(WorldPos::from_metres([0.0, 0.0, 60.0]).unwrap());
        assert!(!try_jump(&mut air, &laws, &jump, &Crate, 2.0));
        assert_eq!(air.vel.z, 0.0);
        // On flat ground in a 2D platformer.
        let plat = gm_laws::traits::compose(&["2d", "gravity"]);
        let mut p = Body::at(WorldPos::from_metres([500.0, 2.0, 0.0]).unwrap());
        assert!(try_jump(&mut p, &plat, &jump, &NoCollider, 2.0));
        assert!(p.vel.y > 5.0);
    }

    #[test]
    fn jumps_are_higher_in_low_gravity() {
        let moon_laws = gm_laws::traits::compose(&["low-g"]);
        let heavy_laws = gm_laws::traits::compose(&["heavy"]);
        let moon = gm_laws::jump::height(gm_laws::jump::gravity_of(&moon_laws));
        let heavy = gm_laws::jump::height(gm_laws::jump::gravity_of(&heavy_laws));
        assert!(
            moon > 5.0 * heavy,
            "same legs, so the moon jump is far higher"
        );
        assert_eq!(jump_speed(&moon_laws), jump_speed(&heavy_laws));
        assert!(jump_speed(&gm_laws::traits::compose(&["zero-g"])) >= 4.0);
    }

    #[test]
    fn sticky_ground_stops_things() {
        let laws = gm_laws::traits::compose(&["3d", "heavy", "sticky"]);
        let mut b = Body::at(WorldPos::from_metres([0.0, 0.0, 20.0]).unwrap());
        for _ in 0..600 {
            step(&mut b, &laws, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert_eq!(b.vel.z, 0.0);
        assert_eq!(b.pos.offset_from(&WorldPos::ORIGIN)[2], 0.0);
    }

    #[test]
    fn gravity_pulls_down_in_each_mode() {
        let mut platformer = Laws::platformer();
        let mut b = Body::at(WorldPos::from_metres([0.0, 100.0, 0.0]).unwrap());
        for _ in 0..30 {
            step(&mut b, &platformer, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert!(b.vel.y < 0.0);

        platformer.dimensions = Dimensions::Three;
        let mut b = Body::at(WorldPos::from_metres([0.0, 0.0, 100.0]).unwrap());
        for _ in 0..30 {
            step(&mut b, &platformer, &HardLimits::default(), DVec3::ZERO, DT);
        }
        assert!(b.vel.z < 0.0 && b.vel.y == 0.0);
    }
}
