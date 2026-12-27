//! Where the body parts are, from the state and the time. It changes nothing.
//!
//! What a body file should follow so that it moves well (the same as for the Tumbleback):
//! feet middle = 0, front = +z, left = +x, up = +y; parts named "body", "head", "leg_fl",
//! "leg_fr", "leg_bl", "leg_br", "leg_l", "leg_r", "arm_l", "arm_r", "wing_l", "wing_r",
//! "tail". The joint is the point a part turns around. Other names move with the body.

use super::{Critter, HillState, Mind, NesterState, NightState, night};
use crate::defs::BeastDef;
use crate::shell::Shell;
use crate::{World, level, sides};
use glam::{Mat3, Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

/// One part as the pack describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyPart {
    pub name: String,
    /// Place of the joint, in metres from the middle of the feet.
    pub joint: Vec3,
    /// The joint measured from the lowest corner of the part, in metres.
    pub pivot: Vec3,
    pub shell: Shell,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub parts: Vec<BodyPart>,
}

impl Body {
    pub fn shells(&self) -> Vec<Shell> {
        self.parts.iter().map(|p| p.shell.clone()).collect()
    }

    /// Height of the lowest voxel of the body above the feet.
    fn clearance(&self) -> f32 {
        let body = self.parts.iter().find(|p| p.name.starts_with("body"));
        body.map_or(0.0, |p| p.joint.y - p.pivot.y + p.shell.bottom())
    }
}

#[derive(Default)]
struct Bend {
    shift: Vec3,
    turn: Quat,
    head: (f32, f32),
    legs: f32,
    /// 0 = legs down, 1 = folded away.
    tuck: f32,
    /// Metres that the legs go up into the body when it lies down.
    sink: f32,
    arms: (f32, f32),
    /// Up and down of the wings, and how far they are folded.
    wings: (f32, f32),
    tail: f32,
}

impl Critter {
    /// World place of the lowest corner and turn of each part, in the order of the body.
    pub fn poses(&self, def: &BeastDef, body: &Body, w: &dyn World) -> Vec<(Vec3, Quat)> {
        let up = self.up(w);
        let front = level(self.facing, up).normalize_or(sides(up).0);
        let base = Quat::from_mat3(&Mat3::from_cols(up.cross(front), up, front)).normalize();
        let b = self.bend(def, body, up);
        let middle = Vec3::Y * (def.height * 0.4);
        body.parts
            .iter()
            .map(|p| {
                let (corner, turn) = place(p, &b);
                let corner = middle + b.turn * (corner - middle) + b.shift;
                (self.motion.pos + base * corner, (base * b.turn * turn).normalize())
            })
            .collect()
    }

    fn bend(&self, def: &BeastDef, body: &Body, up: Vec3) -> Bend {
        let mut b = Bend::default();
        let t = self.time;
        let speed = level(self.motion.vel, up).length();
        let stride = (def.height * 0.9).max(0.3);
        let phase = self.walked / stride * TAU;
        let moving = (speed / def.speed.max(0.05)).min(1.0);
        match &self.mind {
            Mind::Nester { state, .. } => {
                let sits = matches!(state, NesterState::Sit | NesterState::Build { .. });
                if sits {
                    b.wings = (0.0, 1.0);
                    b.head = (0.12 * (t * 1.7).sin(), 0.5 * (t * 0.8).sin());
                    b.tail = 0.15 + 0.08 * (t * 2.3).sin();
                    if matches!(state, NesterState::Build { .. }) {
                        // It pushes twigs into place.
                        b.head.0 = 0.6 + 0.4 * (t * 7.0).sin();
                    }
                    b.shift.y = 0.01 * (t * 3.0).sin();
                } else {
                    // Some strong beats, then it glides.
                    let beat = ((t * 0.6 + self.id as f32).sin() + 0.6).clamp(0.0, 1.0);
                    let climb = self.motion.vel.dot(up);
                    let beat = (beat + climb.max(0.0) * 0.4).min(1.0);
                    b.wings = (0.12 + 0.75 * beat * (t * 11.0).sin(), 0.0);
                    b.turn = Quat::from_rotation_x((-climb * 0.12).clamp(-0.5, 0.5));
                    b.tuck = 1.0;
                    b.tail = -0.1;
                    b.shift.y = -0.04 * beat * (t * 11.0).cos();
                }
            }
            Mind::Hill { state } => {
                b.legs = 0.32 * moving * phase.sin();
                b.head = (0.05 * (t * 0.9).sin(), 0.18 * (t * 0.35).sin());
                b.turn = Quat::from_rotation_z(0.012 * moving * phase.sin());
                let down = match state {
                    HillState::Rest | HillState::Sulk => (t * 0.35).min(1.0),
                    // It gets up before it walks.
                    HillState::Stand { .. } if self.lay => (1.0 - t * 0.35).max(0.0),
                    _ => 0.0,
                };
                b.head.0 += 0.22 * down;
                if down > 0.0 {
                    b.sink = down * (body.clearance() - 0.05).max(0.0);
                }
                b.shift.y = -b.sink;
                if matches!(state, HillState::Stand { .. }) {
                    b.head.0 += 0.3 + 0.12 * (t * 1.8).sin();
                }
            }
            Mind::Night { state, .. } => {
                b.legs = 0.6 * moving * phase.sin();
                b.arms = (0.35 * moving * phase.sin() - 0.25, -0.35 * moving * phase.sin() - 0.25);
                b.turn = Quat::from_rotation_x(0.12);
                b.head = (0.05, 0.25 * (t * 1.1).sin());
                match state {
                    NightState::Come => {
                        b.turn = Quat::from_rotation_x(0.35);
                        b.arms = (b.arms.0 - 0.9, b.arms.1 - 0.9);
                    }
                    NightState::Wind => {
                        let k = (t / night::WIND_SECONDS).min(1.0);
                        b.arms = (-0.4 - 2.4 * k, -0.4 - 2.4 * k);
                        b.turn = Quat::from_rotation_x(-0.25 * k);
                    }
                    NightState::Rest => {
                        let k = (t * 6.0).min(1.0);
                        b.arms = (-2.8 + 2.6 * k, -2.8 + 2.6 * k);
                        b.turn = Quat::from_rotation_x(0.5 * k * (1.0 - t / night::REST_SECONDS).max(0.2));
                        b.head.0 = 0.4;
                    }
                    NightState::Flee => {
                        b.arms = (-2.0, -2.0);
                        b.head.0 = 0.5;
                    }
                    NightState::Stone => {
                        // Caught in the light, with the arms before the face.
                        b.legs = 0.12;
                        b.arms = (-1.9, -1.7);
                        b.head = (0.35, 0.2);
                        b.turn = Quat::from_rotation_x(-0.12);
                    }
                    NightState::Dig => {
                        b.shift.y = -def.height * (t / night::DIG_SECONDS).min(1.0);
                        b.arms = (-2.6 + 0.5 * (t * 14.0).sin(), -2.6 - 0.5 * (t * 14.0).sin());
                    }
                    NightState::Lurk => {}
                }
            }
            Mind::Hauler => b.legs = 0.5 * moving * phase.sin(),
        }
        b
    }
}

/// Lowest corner and turn of one part in the space of the creature.
fn place(p: &BodyPart, b: &Bend) -> (Vec3, Quat) {
    let mut joint = p.joint;
    let left = p.joint.x >= 0.0;
    let name = p.name.as_str();
    let turn = if name.starts_with("head") {
        Quat::from_rotation_y(b.head.1) * Quat::from_rotation_x(b.head.0)
    } else if name.starts_with("leg") {
        // A leg pair swings together: front left with back right.
        let front = !name.starts_with("leg_b");
        let way = if front == left { 1.0 } else { -1.0 };
        joint.x *= 1.0 + 0.1 * b.tuck;
        // Lying down, the legs go up into the body and a little inward. The small number keeps
        // their sides from lying exactly in the sides of the body, which would flicker.
        joint.y += b.sink;
        joint.x -= joint.x.signum() * (b.sink * 0.5 + 0.013);
        joint.z -= joint.z.signum() * (b.sink * 0.3 + 0.013);
        let fold = b.tuck * if front && name.len() > 5 { FRAC_PI_2 * 0.8 } else { -FRAC_PI_2 * 0.8 };
        Quat::from_rotation_x(b.legs * way + fold)
    } else if name.starts_with("arm") {
        let (l, r) = b.arms;
        let out = if left { 0.12 } else { -0.12 };
        Quat::from_rotation_z(out) * Quat::from_rotation_x(if left { l } else { r })
    } else if name.starts_with("wing") {
        let (flap, fold) = b.wings;
        let way = if left { 1.0 } else { -1.0 };
        // Folded wings point backward and stand upright against the body.
        joint.x += way * 0.05 * fold;
        Quat::from_rotation_y(way * fold * 1.5)
            * Quat::from_rotation_z(way * (flap - fold * 0.12))
            * Quat::from_rotation_x(-1.35 * fold)
    } else if name.starts_with("tail") {
        Quat::from_rotation_x(b.tail)
    } else {
        Quat::IDENTITY
    };
    (joint - turn * p.pivot, turn)
}
