//! Walking, jumping, climbing, swimming and flying of a box through voxels (design chapter 6.7).
//!
//! No rapier in here. The box moves along one axis at a time and stops exactly at the first
//! solid voxel, at any speed.
//!
//! The round planet uses the same code. There the box walks through the addresses of the
//! voxels, which are straight and go on over a seam, and [`Lattice`] translates between them
//! and the bent space. Speeds are always real metres per second.

use glam::{DVec3, IVec3, Mat3, Quat, Vec3};
use tp_core::{Down, MatTable, VOXEL_M, VoxelGrid, Walker, WorldInfo, sides_of};

/// The box may touch a voxel this deep (2 mm) without being "inside". It swallows rounding.
const TOUCH: f32 = 0.002;
/// How fast speed follows the wish, in m/s².
const GROUND_ACCEL: f32 = 60.0;
const AIR_ACCEL: f32 = 18.0;
const FLY_ACCEL: f32 = 60.0;
const SWIM_ACCEL: f32 = 14.0;
/// Swimming is slow.
const SWIM_SPEED: f32 = 0.6;
/// A body at rest floats with this part of its height under water.
const FLOAT_WET: f32 = 0.8;
const MAX_FALL: f32 = 55.0;

/// In the hollow middle of the planet: how fast a walker turns upright again, radians per second.
const TURN_BACK: f32 = 8.0;
/// Push of a held jump there, so that he can steer without ground, in m/s.
const DRIFT: f32 = 6.0;

/// The straight space in which the box moves. On the island it is the world. On the planet it
/// is the voxel addresses around the walker, times 25 cm, counted from `origin`.
pub(crate) struct Lattice {
    /// Voxel that has the address (0, 0, 0) here.
    origin: IVec3,
    /// Half edges of the base. 0 along up.
    half: Vec3,
    height: f32,
    up: Vec3,
    /// Up in here is this axis.
    axis: usize,
    /// Only on the planet: a way in here to a way in the world, and back.
    bent: Option<(Mat3, Mat3)>,
}

impl Lattice {
    pub fn new(info: &WorldInfo, b: &Walker) -> Lattice {
        if !info.is_planet() {
            let axis = b.grid_down().axis();
            let mut half = Vec3::splat(b.width * 0.5);
            half[axis] = 0.0;
            return Lattice { origin: IVec3::ZERO, half, height: b.height, up: b.up, axis, bent: None };
        }
        let v = info.voxel_at(b.pos);
        let f = info.frame(v);
        let (x, z) = (f.x / VOXEL_M, f.z / VOXEL_M);
        let out = Mat3::from_cols(x, info.up_at(b.pos), z);
        let half = b.width * 0.5;
        Lattice {
            origin: v & -32,
            half: Vec3::new(half / x.length(), 0.0, half / z.length()),
            height: b.height,
            up: Vec3::Y,
            axis: 1,
            bent: Some((out, out.inverse())),
        }
    }

    /// A place in the world, seen from in here.
    fn enter(&self, info: &WorldInfo, at: Vec3) -> Vec3 {
        if self.bent.is_none() {
            return at;
        }
        ((info.address(at) - self.origin.as_dvec3()) * VOXEL_M as f64).as_vec3()
    }

    fn leave(&self, info: &WorldInfo, at: Vec3) -> Vec3 {
        if self.bent.is_none() {
            return at;
        }
        let a: DVec3 = at.as_dvec3() / VOXEL_M as f64 + self.origin.as_dvec3();
        info.point(a)
    }

    /// A way or a speed in the world, seen from in here.
    fn way_in(&self, d: Vec3) -> Vec3 {
        self.bent.map_or(d, |(_, back)| back * d)
    }

    fn way_out(&self, d: Vec3) -> Vec3 {
        self.bent.map_or(d, |(out, _)| out * d)
    }

    /// Edges of the box from `pos`, lowest and highest corner.
    fn corners(&self, pos: Vec3) -> (Vec3, Vec3) {
        let (foot, head) = (pos, pos + self.up * self.height);
        (foot.min(head) - self.half, foot.max(head) + self.half)
    }

    /// Is the box inside something solid at this place in here?
    fn stuck(&self, w: &VoxelGrid, t: &MatTable, pos: Vec3) -> bool {
        let (lo, hi) = self.corners(pos);
        let (a, z) = cells(lo, hi);
        self.solid_in(w, t, a, z)
    }

    /// Any solid voxel in the box from `a` up to and including `b`?
    fn solid_in(&self, w: &VoxelGrid, t: &MatTable, a: IVec3, b: IVec3) -> bool {
        for y in a.y..=b.y {
            for z in a.z..=b.z {
                for x in a.x..=b.x {
                    if t.is_solid(w.get(self.origin + IVec3::new(x, y, z))) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

fn cells(lo: Vec3, hi: Vec3) -> (IVec3, IVec3) {
    let a = ((lo + TOUCH) / VOXEL_M).floor().as_ivec3();
    let b = ((hi - TOUCH) / VOXEL_M).ceil().as_ivec3() - 1;
    (a, b.max(a))
}

/// Is a walker at this place in the world inside something solid?
#[cfg(test)]
pub(crate) fn stuck(w: &VoxelGrid, t: &MatTable, b: &Walker, pos: Vec3) -> bool {
    let l = Lattice::new(w.info(), &Walker { pos, ..*b });
    l.stuck(w, t, l.enter(w.info(), pos))
}

/// Moves a walker by a way in the world until something solid stops him.
pub(crate) fn shove(w: &VoxelGrid, t: &MatTable, b: &mut Walker, way: Vec3) {
    let l = Lattice::new(w.info(), b);
    let start = l.enter(w.info(), b.pos);
    let mut pos = start;
    slide(w, t, &l, &mut pos, l.way_in(way));
    if pos != start {
        b.pos = l.leave(w.info(), pos);
    }
}

/// Moves along one axis until something solid is in the way. Returns what was moved.
fn slide_axis(w: &VoxelGrid, t: &MatTable, l: &Lattice, pos: &mut Vec3, axis: usize, d: f32) -> f32 {
    if d == 0.0 || !d.is_finite() {
        return 0.0;
    }
    let (lo, hi) = l.corners(*pos);
    let (mut a, mut z) = cells(lo, hi);
    let face = if d > 0.0 { hi[axis] } else { lo[axis] };
    let (now, step) = if d > 0.0 { (z[axis], 1) } else { (a[axis], -1) };
    // The last layer the front face reaches.
    let end = if d > 0.0 {
        ((face + d - TOUCH) / VOXEL_M).ceil() as i32 - 1
    } else {
        ((face + d + TOUCH) / VOXEL_M).floor() as i32
    };
    let mut layer = now;
    while layer != end && (end - layer).signum() == step {
        layer += step;
        a[axis] = layer;
        z[axis] = layer;
        if l.solid_in(w, t, a, z) {
            let plane = (if d > 0.0 { layer } else { layer + 1 }) as f32 * VOXEL_M;
            let done = plane - face;
            // Never backwards.
            let done = if done * d > 0.0 { done } else { 0.0 };
            // Set the face exactly on the voxel, so that no error grows.
            let offset = pos[axis] - face;
            if done != 0.0 {
                pos[axis] = plane + offset;
            }
            return done;
        }
    }
    pos[axis] += d;
    d
}

/// Moves by `d`, first sideways and then up or down. Returns what was moved.
fn slide(w: &VoxelGrid, t: &MatTable, l: &Lattice, pos: &mut Vec3, d: Vec3) -> Vec3 {
    let up = l.axis;
    let mut done = Vec3::ZERO;
    // The longer way first: this slides better along corners.
    let (s1, s2) = ((up + 1) % 3, (up + 2) % 3);
    let order = if d[s1].abs() >= d[s2].abs() { [s1, s2, up] } else { [s2, s1, up] };
    for a in order {
        done[a] = slide_axis(w, t, l, pos, a, d[a]);
    }
    done
}

/// The free place nearest to `pos`, up to 8 m away.
fn nearest_free(w: &VoxelGrid, t: &MatTable, l: &Lattice, pos: Vec3) -> Option<Vec3> {
    let (lo, hi) = l.corners(pos);
    let up = l.up;
    let mut best: Option<(f32, Vec3)> = None;
    for ring in 1..=32i32 {
        if best.is_some_and(|x| x.0 < (ring - 1) as f32 * VOXEL_M) {
            break;
        }
        for y in -ring..=ring {
            for z in -ring..=ring {
                let edge = y.abs() == ring || z.abs() == ring;
                let mut x = -ring;
                while x <= ring {
                    let n = IVec3::new(x, y, z);
                    let mut d = Vec3::ZERO;
                    for a in 0..3 {
                        // Go just far enough to stand with one side on a voxel border.
                        d[a] = match n[a] {
                            0 => 0.0,
                            k if k > 0 => ((lo[a] / VOXEL_M).floor() + k as f32) * VOXEL_M - lo[a],
                            k => ((hi[a] / VOXEL_M).ceil() + k as f32) * VOXEL_M - hi[a],
                        };
                    }
                    // Up is a little cheaper: whoever is buried comes out on top.
                    let cost = d.length() * if d.dot(up) > 0.0 { 0.9 } else { 1.0 };
                    if best.is_none_or(|x| cost < x.0) && !l.stuck(w, t, pos + d) {
                        best = Some((cost, pos + d));
                    }
                    x += if edge { 1 } else { 2 * ring };
                }
            }
        }
    }
    best.map(|x| x.1)
}

/// How much of the height is under water or sea, 0 to 1.
fn wetness(w: &VoxelGrid, t: &MatTable, l: &Lattice, pos: Vec3) -> f32 {
    let axis = l.axis;
    let (lo, hi) = l.corners(pos);
    let (lo, hi) = (lo[axis], hi[axis]);
    let mut wet = 0.0;
    let mut v = tp_core::voxel_at(pos + l.up * (l.height * 0.5));
    for layer in (lo / VOXEL_M).floor() as i32..=(hi / VOXEL_M).floor() as i32 {
        v[axis] = layer;
        if t.is_liquid(w.get(l.origin + v)) {
            let edge = layer as f32 * VOXEL_M;
            wet += (hi.min(edge + VOXEL_M) - lo.max(edge)).max(0.0);
        }
    }
    (wet / (hi - lo).max(1e-6)).min(1.0)
}

fn toward(from: Vec3, to: Vec3, most: f32) -> Vec3 {
    from + (to - from).clamp_length_max(most)
}

fn grounded(w: &VoxelGrid, t: &MatTable, l: &Lattice, pos: Vec3) -> bool {
    let mut probe = pos;
    slide_axis(w, t, l, &mut probe, l.axis, -l.up[l.axis] * 0.01).abs() < 0.0099
}

/// In the hollow middle of the planet there is nothing to stand on: the walker falls to and
/// fro through the middle. He can steer a little, and a held jump carries him outward.
/// Returns false if he is not in there.
fn drift(w: &VoxelGrid, b: &mut Walker, wish: Vec3, jump: bool, dt: f32) -> bool {
    let info = w.info();
    let middle = b.center();
    if !info.is_planet() || info.height(middle) + b.height * 0.5 > -0.02 {
        return false;
    }
    if b.flying {
        b.vel = toward(b.vel, wish, FLY_ACCEL * dt);
    } else {
        b.vel += info.gravity_at(middle, b.gravity) * dt;
        let want = wish + b.up * if jump { DRIFT } else { 0.0 };
        if want != Vec3::ZERO {
            b.vel = toward(b.vel, want, (AIR_ACCEL + b.gravity) * dt);
        }
    }
    b.vel = b.vel.clamp_length_max(MAX_FALL);
    let middle = middle + b.vel * dt;
    // Right in the middle there is no up. He turns slowly, or the picture would jump.
    let goal = middle.normalize_or(b.up);
    let angle = b.up.angle_between(goal);
    if angle > 1e-4 {
        let axis = b.up.cross(goal).try_normalize().unwrap_or(sides_of(b.up)[0]);
        b.up = (Quat::from_axis_angle(axis, angle.min(TURN_BACK * dt)) * b.up).normalize();
    }
    b.pos = middle - b.up * (b.height * 0.5);
    (b.on_ground, b.wet) = (false, 0.0);
    true
}

/// Moves a walker for `dt` seconds. `wish` is the wanted speed in m/s: along the ground when
/// walking, in all directions when flying or swimming. Never ends inside a solid voxel if it
/// started outside. If an edit put it inside a solid, it is moved to the nearest free place.
///
/// Steps up to `Walker::step` are climbed at once, and stairs are followed downward, so the
/// height of `pos` can jump by that much in one call. The camera must smooth it.
pub fn move_box(w: &VoxelGrid, t: &MatTable, b: &mut Walker, wish: Vec3, dt: f32) {
    let jump = std::mem::take(&mut b.jump);
    b.bumped = 0.0;
    if !b.pos.is_finite() || !b.vel.is_finite() {
        // A broken number must not spread. The caller sees a walker that stands still.
        b.vel = Vec3::ZERO;
        if !b.pos.is_finite() {
            let planet = w.info().is_planet();
            b.pos = if planet { Vec3::ZERO } else { w.size_voxels().as_vec3() * VOXEL_M * 0.5 };
        }
    }
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }
    let wish = if wish.is_finite() { wish } else { Vec3::ZERO };
    if drift(w, b, wish, jump, dt) {
        return;
    }
    let info = w.info();
    b.up = info.up_at(b.pos);
    let l = &Lattice::new(info, b);
    let mut here = l.enter(info, b.pos);
    if l.stuck(w, t, here) {
        if let Some(free) = nearest_free(w, t, l, here) {
            here = free;
            b.pos = l.leave(info, here);
        }
        b.vel = Vec3::ZERO;
    }
    let start = here;
    let up = b.up;
    // Up as a number along the axis in the lattice.
    let (axis, sign) = (l.axis, l.up[l.axis]);
    b.wet = wetness(w, t, l, here);
    let swims = !b.flying && b.wet > 0.5;
    let on_world = grounded(w, t, l, here);
    let stood = b.on_ground || on_world;

    let before = b.vel;
    let mut rise = before.dot(up);
    let side = before - up * rise;
    let wish_up = wish.dot(up);
    let wish_side = wish - up * wish_up;
    // Where the box should go in this step, up or down.
    let mut climb;
    let mut goal_side;
    let mut jumped = false;
    if b.flying {
        let v = toward(before, wish, FLY_ACCEL * dt);
        rise = v.dot(up);
        goal_side = v - up * rise;
        climb = rise * dt;
    } else if swims {
        goal_side = toward(side, wish_side * SWIM_SPEED, SWIM_ACCEL * dt);
        // Floats up by itself until the head is out. Diving goes against that.
        let float = ((b.wet - FLOAT_WET) * 8.0).clamp(-1.0, 1.6);
        let goal = if wish_up < 0.0 { wish_up * SWIM_SPEED } else { float + wish_up * SWIM_SPEED * 0.5 };
        rise += (goal - rise).clamp(-SWIM_ACCEL * dt, SWIM_ACCEL * dt);
        if jump {
            let push = if b.wet < 0.95 { b.jump_speed * 0.8 } else { 3.0 };
            rise = rise.max(push);
            jumped = true;
        }
        climb = rise * dt;
    } else {
        let accel = if stood { GROUND_ACCEL } else { AIR_ACCEL };
        goal_side = toward(side, wish_side * (1.0 - 0.6 * b.wet), accel * dt);
        if jump && stood {
            rise = b.jump_speed;
            jumped = true;
        }
        // Average of old and new speed: the jump height does not depend on `dt`.
        let new = (rise - b.gravity * dt).max(-MAX_FALL);
        climb = (rise + new) * 0.5 * dt;
        rise = new;
    }
    if l.bent.is_none() {
        goal_side[axis] = 0.0;
    }

    // Sideways, with climbing of low steps.
    let mut want = l.way_in(goal_side * dt);
    want[axis] = 0.0;
    let mut pos = here;
    let mut got = slide(w, t, l, &mut pos, want);
    let blocked = (got - want).length_squared() > 1e-10;
    if blocked && !b.flying && !jumped && (stood || swims) && b.step > 0.0 {
        let mut high = here;
        let lifted = slide_axis(w, t, l, &mut high, axis, sign * (b.step + 2.0 * TOUCH));
        let across = slide(w, t, l, &mut high, want);
        slide_axis(w, t, l, &mut high, axis, -lifted);
        let better = across.dot(want) > got.dot(want) + 1e-6;
        // Do not hop onto something that is then still lower than the feet were.
        if better && (high - here).dot(l.up) > 0.0 && grounded(w, t, l, high) {
            pos = high;
            got = across;
        }
    }
    let real_side = l.way_out(got) / dt;
    b.bumped = (goal_side - real_side).length();
    if b.bumped < 1e-3 {
        b.bumped = 0.0;
    }

    // Whoever swims against a shore pulls himself up, to about half a metre above the water.
    if !b.flying && !stood && b.wet > 0.0 && b.bumped > 0.2 {
        climb = climb.max(5.0 * dt);
        rise = rise.max(5.0);
    }

    // Up or down.
    let went = slide_axis(w, t, l, &mut pos, axis, sign * climb) * sign;
    here = pos;
    let stopped = (went - climb).abs() > 1e-6;
    if stopped {
        rise = 0.0;
    }
    b.on_ground = stopped && climb < 0.0;
    if !b.on_ground && on_world && !jumped && !b.flying && !swims && b.step > 0.0 {
        // Follow stairs and slopes down instead of falling from each one.
        let mut low = here;
        let reach = b.step + 2.0 * TOUCH;
        let d = slide_axis(w, t, l, &mut low, axis, -sign * reach);
        if d.abs() < reach {
            here = low;
            b.on_ground = true;
            rise = 0.0;
        }
    }
    if b.flying || swims {
        b.on_ground = !jumped && grounded(w, t, l, here);
    }
    b.vel = real_side + up * rise;
    if l.bent.is_none() {
        b.vel[axis] = up[axis] * rise;
    }
    // Who stands still keeps his place to the last digit.
    if here != start {
        b.pos = l.leave(info, here);
    }
    b.up = info.up_at(b.pos);
}

/// Half edges of the box in world axes.
fn half_box(b: &Walker, down: Down) -> Vec3 {
    let mut h = Vec3::splat(b.width * 0.5);
    h[down.axis()] = b.height * 0.5;
    h
}

/// Turn and half edges of the box for the copy in the physics. Straight along the axes if the
/// walker stands straight, and turned where up is a free direction.
pub(crate) fn copy_box(b: &Walker) -> (Quat, Vec3) {
    let down = b.grid_down();
    if down.up() == b.up {
        return (Quat::IDENTITY, half_box(b, down));
    }
    let [x, z] = sides_of(b.up);
    let turn = Quat::from_mat3(&Mat3::from_cols(x, b.up, z)).normalize();
    (turn, half_box(b, Down::NegY))
}
