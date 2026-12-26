//! Where the body parts are, from the mood and the time. Pure drawing: it changes nothing.
//!
//! What a `CreatureDef` should follow so that it moves well:
//! - parts named "body", "head" and "leg..."; all other names move with the body;
//! - creature space: feet middle = 0, front = +z, up = +y;
//! - the joint of a leg at its top, the joint of the head at the neck (its back);
//! - grids without empty rows below the lowest voxel, so that `joint - pivot` is the
//!   lowest corner of the part.

use crate::{Beast, Mood, WINDUP_SECONDS};
use glam::{Mat3, Quat, Vec3};
use std::f32::consts::{PI, TAU};
use tp_data::{CreaturePart, CreatureDef};

/// Metres of one full cycle of the legs.
const STRIDE: f32 = 0.9;

/// How the whole body and its parts are bent at this moment.
#[derive(Default)]
struct Bend {
    /// Moves the whole creature, in its own space.
    shift: Vec3,
    /// Turns the whole creature around its middle.
    turn: Quat,
    head_down: f32,
    head_in: f32,
    head_side: f32,
    /// 0 = legs out, 1 = folded under the shell.
    tuck: f32,
    /// Swing of the two diagonal leg pairs, in radians.
    swing: [f32; 2],
    /// The front left leg scrapes the ground.
    paw: f32,
}

impl Beast {
    /// World pose (corner and turn) of each part, in the order of `def.parts`.
    /// Ready for `VoxelScene::set_pose`.
    pub fn poses(&self, def: &CreatureDef) -> Vec<(Vec3, Quat)> {
        let up = self.walker.down.up();
        let forward = (self.facing - up * self.facing.dot(up))
            .normalize_or(self.walker.down.sides()[0].as_vec3());
        let base = Quat::from_mat3(&Mat3::from_cols(up.cross(forward), up, forward)).normalize();
        let bend = self.bend(def);
        let middle = Vec3::new(0.0, def.height * 0.5, 0.0);
        def.parts
            .iter()
            .map(|p| {
                let (corner, turn) = part(p, &bend);
                let corner = middle + bend.turn * (corner - middle) + bend.shift;
                (self.walker.pos + base * corner, (base * bend.turn * turn).normalize())
            })
            .collect()
    }

    fn bend(&self, def: &CreatureDef) -> Bend {
        let t = self.time;
        let phase = self.walked / STRIDE * TAU;
        let mut b = Bend::default();
        let moving = (level_speed(self) / def.walk_speed.max(0.1)).clamp(0.0, 1.0);
        match self.mood {
            Mood::Graze => {
                b.swing = [0.45 * moving * phase.sin(), -0.45 * moving * phase.sin()];
                if self.wait > 0.0 {
                    // Head down, chewing.
                    let ease = (t * 3.0).min(1.0) * (self.wait * 3.0).min(1.0);
                    b.head_down = ease * (0.65 + 0.07 * (t * 9.0).sin());
                } else {
                    b.head_down = 0.1 + 0.05 * phase.sin();
                }
            }
            Mood::Alert => {
                let c = (t * 5.0).min((def.curl_seconds - t) * 4.0).clamp(0.0, 1.0);
                b.tuck = c;
                b.head_in = c;
                b.head_down = 0.6 * c;
                // It lets itself down until the shell almost touches the ground.
                b.shift.y = -c * (body_bottom(def) - 0.02).max(0.0);
            }
            Mood::Charge { .. } if t <= WINDUP_SECONDS => {
                let c = (t * 6.0).min(1.0);
                b.head_down = 0.55 * c;
                b.paw = c * (t * 16.0).sin().max(0.0);
                b.turn = Quat::from_rotation_x(0.08 * c);
            }
            Mood::Charge { .. } => {
                let fast = self.walked / (STRIDE * 1.8) * TAU;
                b.swing = [0.85 * fast.sin(), -0.85 * fast.sin()];
                b.head_down = 0.5;
                b.turn = Quat::from_rotation_x(0.1);
                b.shift.y = 0.05 * (2.0 * fast).sin().abs();
            }
            Mood::Dizzy => {
                b.turn = Quat::from_rotation_z(0.13 * (t * 5.0).sin());
                b.head_side = 0.45 * (t * 4.0).sin();
                b.head_down = 0.25 + 0.2 * (t * 4.0).cos();
                b.swing = [0.12, -0.12];
            }
            Mood::Held => {
                let k = 0.55 * (t * 13.0 + self.number as f32).sin();
                b.swing = [k, -k];
                b.head_side = 0.3 * (t * 7.0).sin();
                b.head_down = -0.2;
            }
            Mood::Thrown => {
                // A ball that rolls through the air.
                b.tuck = 0.8;
                b.head_in = 0.8;
                b.head_down = 0.7;
                b.turn = Quat::from_rotation_x((t * 9.0) % TAU);
            }
        }
        b
    }
}

fn level_speed(beast: &Beast) -> f32 {
    let up = beast.walker.down.up();
    let v = beast.walker.vel;
    (v - up * v.dot(up)).length()
}

/// Height of the lowest point of the body above the feet.
fn body_bottom(def: &CreatureDef) -> f32 {
    def.parts
        .iter()
        .find(|p| p.name.starts_with("body"))
        .map_or(0.0, |p| p.joint.y - p.pivot.y)
}

/// Lowest corner and turn of one part in creature space.
fn part(p: &CreaturePart, b: &Bend) -> (Vec3, Quat) {
    let mut joint = p.joint;
    let mut turn = Quat::IDENTITY;
    if p.name.starts_with("head") {
        turn = Quat::from_rotation_y(b.head_side) * Quat::from_rotation_x(b.head_down);
        joint.z -= 0.22 * b.head_in;
        joint.y -= 0.06 * b.head_in;
    } else if p.name.starts_with("leg") {
        let front = p.joint.z >= 0.0;
        let pair = usize::from(front != (p.joint.x >= 0.0));
        let mut angle = b.swing[pair];
        // A positive turn around x moves a hanging leg backward.
        angle += b.tuck * if front { 0.45 * PI } else { -0.45 * PI };
        if front && p.joint.x >= 0.0 {
            angle -= 0.9 * b.paw;
        }
        turn = Quat::from_rotation_x(angle);
        joint.x *= 1.0 - 0.3 * b.tuck;
    }
    (joint - turn * p.pivot, turn)
}
