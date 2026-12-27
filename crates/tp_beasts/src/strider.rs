//! The Topplestone on four legs walks (design chapter 11). It is one stiff piece, so it walks
//! the way a heavy cupboard is moved: it stands on the two feet of one side, turns around them
//! and swings the other side forward, then the other way round. The tower sways above it.
//!
//! What the simulation has to do:
//! - find the voxels with [`Strider::wake`], take them out of the world and make a body of them;
//! - once per step call [`Strider::step`] and give the speed that it returns to `Bodies::lead`;
//! - call `Bodies::release` when [`Strider::has_legs`] says no. Then it is a piece like any other: with
//!   three legs it stands still, with two legs on one side it falls.

use crate::DT;
use glam::{IVec3, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tp_core::{LEAF_V, Mat, MatTable, VoxelGrid, leaf_bit, sides_of};

/// Seconds from one foot to the other.
pub const STRIDE_SECONDS: f32 = 1.7;
/// How far it turns around the standing feet, and how far it leans over them, as angles.
const SWING: f32 = 0.34;
const LEAN: f32 = 0.055;
/// It turns by at most this much in one stride.
const BEND: f32 = 0.32;
/// Higher steps than this, up or down, turn it back. Metres.
const STEP_M: f32 = 0.8;
/// Most leaves that can belong to it.
const MOST_LEAVES: usize = 4000;

/// How it walks now. Places in metres of the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strider {
    /// Where the body was made, and the directions right, up and ahead at that time.
    origin: Vec3,
    home: Vec3,
    home_turn: Quat,
    /// Middles of the four feet as seen from `home`: right, ahead.
    half: f32,
    /// Metres from its home at which it walks around it.
    pub round: f32,
    /// The middle between the feet on the ground, and the direction of the way.
    at: Vec3,
    ahead: Vec3,
    /// Stands on the left feet (right is up in the air).
    left: bool,
    /// 0 to 1 through the present stride.
    t: f32,
    bend: f32,
    /// Heights of the ground, before and after the present stride, as seen from `at`.
    rise: f32,
    blocked: bool,
}

impl Strider {
    /// Finds everything that belongs to the walking stone: all solids at or above the layer
    /// `foot` that hang together with its Heart. The list has the form of `tp_break::Loose`.
    /// `None` if it has not got its four legs, or if something ties it to the world.
    pub fn wake(w: &VoxelGrid, t: &MatTable, heart: IVec3, foot: i32) -> Option<(Strider, Vec<(IVec3, u64)>)> {
        let info = *w.info();
        let heart = info.canon(heart)?;
        let mut leaves: BTreeMap<[i32; 3], u64> = BTreeMap::new();
        let mut todo = vec![heart];
        let (mut sum, mut feet) = (Vec3::ZERO, Vec::new());
        while let Some(v) = todo.pop() {
            let (leaf, p): (IVec3, IVec3) = (v >> 2, v & (LEAF_V - 1));
            let mask = leaves.entry(leaf.to_array()).or_default();
            let bit = 1u64 << leaf_bit(p.x, p.y, p.z);
            if *mask & bit != 0 {
                continue;
            }
            *mask |= bit;
            if leaves.len() > MOST_LEAVES {
                return None;
            }
            if v.y == foot {
                sum += info.center(v);
                feet.push(info.center(v));
            }
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                if let Some(to) = info.step(v, d)
                    && to.y >= foot
                    && t.is_solid(w.get(to))
                {
                    todo.push(to);
                }
            }
        }
        if feet.is_empty() {
            return None;
        }
        let up = info.up_at(info.center(heart));
        let home = sum / feet.len() as f32 - up * 0.125;
        // The feet stand at the corners of a square: its sides are the directions of the way.
        let [x, z] = sides_of(up);
        let far = feet.iter().map(|f| (*f - home).dot(x).abs().max((*f - home).dot(z).abs())).fold(0.0, f32::max);
        let corner = |sx: f32, sz: f32| {
            let of: Vec<Vec3> = feet
                .iter()
                .copied()
                .filter(|f| (*f - home).dot(x) * sx > 0.0 && (*f - home).dot(z) * sz > 0.0)
                .collect();
            (!of.is_empty()).then(|| of.iter().sum::<Vec3>() / of.len() as f32)
        };
        let four = [corner(1.0, 1.0)?, corner(1.0, -1.0)?, corner(-1.0, 1.0)?, corner(-1.0, -1.0)?];
        let half = four.iter().map(|f| (*f - home).dot(x).abs()).sum::<f32>() / 4.0;
        // Not a wall or a house, and wide enough to walk.
        if half < 0.75 || far > 8.0 || four.iter().any(|f| ((*f - home).dot(z).abs() - half).abs() > 0.5) {
            return None;
        }
        let list: Vec<(IVec3, u64)> = leaves.into_iter().map(|(l, m)| (IVec3::from_array(l), m)).collect();
        let me = Strider {
            origin: Vec3::ZERO,
            home,
            home_turn: basis(up, z),
            half,
            round: 6.0,
            at: home,
            ahead: z,
            left: true,
            t: 0.5,
            bend: 0.0,
            rise: 0.0,
            blocked: false,
        };
        Some((me, list))
    }

    /// Tells where the body stood when it was made: `Piece::home_point`.
    pub fn born(&mut self, home_point: Vec3) {
        self.origin = home_point;
    }

    /// Tells that the body lost voxels and became a smaller grid. `corner` = place of the new
    /// voxel (0, 0, 0) in the metres of the old grid.
    pub fn cut(&mut self, corner: Vec3) {
        self.origin += corner;
    }

    /// Has the grid of the body still all four feet and the legs above them?
    pub fn has_legs(&self, body: &VoxelGrid) -> bool {
        let info = body.info();
        let turn = Mat3::from_quat(self.home_turn);
        [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].into_iter().all(|(sx, sz)| {
            let foot = self.home + (turn.x_axis * sx + turn.z_axis * sz) * self.half - self.origin;
            [0.4, 1.5].iter().all(|h| !body.get(info.voxel_at(foot + turn.y_axis * *h)).is_air())
        })
    }

    /// The middle between its feet on the ground when the present stride began.
    pub fn place(&self) -> Vec3 {
        self.at
    }

    /// One step of the simulation (1/60 s). `pose` and `center` are those of the body now. Returns
    /// the speed of its centre and its spin, for `Bodies::lead`.
    pub fn step(&mut self, w: &VoxelGrid, t: &MatTable, pose: (Vec3, Quat), center: Vec3) -> (Vec3, Vec3) {
        let info = w.info();
        self.t += DT / STRIDE_SECONDS;
        if self.t >= 1.0 {
            self.t -= 1.0;
            self.land(w, t);
        }
        let up = info.up_at(self.at);
        let (mid, turn) = self.pose_at(self.t, up);
        let rot = (turn * self.home_turn.inverse()).normalize();
        let pos = mid + rot * (self.origin - self.home);

        // The body has to be there at the end of this step.
        let local = pose.1.inverse() * (center - pose.0);
        let vel = (pos + rot * local - center) / DT;
        let mut diff = rot * pose.1.inverse();
        if diff.w < 0.0 {
            diff = -diff;
        }
        let spin = diff.to_scaled_axis() / DT;
        // Slowly at first if something pushed it away.
        (vel.clamp_length_max(4.0), spin.clamp_length_max(1.0))
    }

    /// Side of the standing feet: -1 left, 1 right.
    fn side(&self) -> f32 {
        if self.left { -1.0 } else { 1.0 }
    }

    /// Middle and directions of the walker in the present stride.
    fn pose_at(&self, t: f32, up: Vec3) -> (Vec3, Quat) {
        let s = t * t * (3.0 - 2.0 * t);
        let swing = if self.blocked { 0.0 } else { SWING };
        // On the left feet it turns to the left: the right side comes forward.
        let yaw = self.side() * swing * (s - 0.5) + self.bend * s;
        let ahead = Quat::from_axis_angle(up, yaw) * self.flat(up);
        let start = Quat::from_axis_angle(up, -self.side() * swing * 0.5) * self.flat(up);
        let foot = self.at + up.cross(start) * (self.side() * self.half);
        let right = up.cross(ahead);
        // It leans over the standing feet, so that the others come off the ground.
        let lean = Quat::from_axis_angle(ahead, -self.side() * LEAN * 4.0 * t * (1.0 - t));
        let mid = foot - lean * right * (self.side() * self.half) + up * (self.rise * s);
        (mid, lean * basis(up, ahead))
    }

    fn flat(&self, up: Vec3) -> Vec3 {
        (self.ahead - up * self.ahead.dot(up)).normalize_or(sides_of(up)[1])
    }

    /// The swinging feet touch the ground: the other side carries it now.
    fn land(&mut self, w: &VoxelGrid, t: &MatTable) {
        let info = w.info();
        let up = info.up_at(self.at);
        let (mid, _) = self.pose_at(1.0, up);
        self.ahead = Quat::from_axis_angle(up, self.bend) * self.flat(up);
        self.at = mid;
        self.left = !self.left;

        // Around its home, always the same way, and back to that ring if it is off it.
        let up = info.up_at(mid);
        let from = mid - self.home;
        let from = from - up * from.dot(up);
        let far = from.length();
        let out = from.normalize_or(up.cross(self.flat(up)));
        let mut wish = out.cross(up) + out * ((self.round - far) / self.round.max(1.0) * 1.5).clamp(-2.0, 2.0);
        self.blocked = false;
        (self.rise, self.bend) = (0.0, 0.0);
        let next = self.at + self.flat(up) * (self.half * SWING * 2.0);
        match (ground(w, t, self.at, up, self.half), ground(w, t, next, up, self.half)) {
            (Some(here), Some(there)) if (there - here).abs() <= STEP_M => self.rise = here,
            (here, _) => {
                // A wall or a hole: it turns on the spot, toward its home.
                self.blocked = true;
                self.rise = here.unwrap_or(0.0).clamp(-STEP_M, STEP_M);
                wish = -out;
            }
        }
        let (ahead, wish) = (self.flat(up), wish.normalize_or(out));
        let right = up.cross(ahead);
        let angle = wish.dot(right).atan2(wish.dot(ahead));
        self.bend = angle.clamp(-BEND, BEND);
    }
}

/// x = right, y = up, z = ahead.
fn basis(up: Vec3, ahead: Vec3) -> Quat {
    let ahead = (ahead - up * ahead.dot(up)).normalize_or(sides_of(up)[1]);
    Quat::from_mat3(&Mat3::from_cols(up.cross(ahead), up, ahead))
}

/// Height of the ground under the four feet of something that stands at `at`, as seen from
/// there: the highest of them. `None` if one finds no ground, or has a wall or water in front.
fn ground(w: &VoxelGrid, t: &MatTable, at: Vec3, up: Vec3, half: f32) -> Option<f32> {
    let info = w.info();
    let [x, z] = sides_of(up);
    let mut high = f32::MIN;
    for n in 0..9 {
        let foot = at + x * ((n % 3 - 1) as f32 * half) + z * ((n / 3 - 1) as f32 * half);
        let from = foot + up * 1.6;
        if t.is_solid(w.get(info.voxel_at(from))) {
            return None;
        }
        let hit = w.raycast(t, from, -up, 4.0)?;
        let wet = w.get(info.voxel_at(from - up * (hit.distance - 0.05)));
        if wet == Mat::SEA || wet == Mat::WATER {
            return None;
        }
        // On a ball the ground falls away beside the middle; that is no step.
        let bent = if info.is_planet() { half * half * 0.5 / at.length().max(1.0) } else { 0.0 };
        high = high.max(1.6 - hit.distance + if n == 4 { 0.0 } else { bent });
    }
    Some(high)
}
