//! Walking, jumping, climbing, swimming and flying of a box through voxels (design chapter 6.7).
//!
//! No rapier in here. The box moves along one axis at a time and stops exactly at the first
//! solid voxel, at any speed.

use glam::{IVec3, Vec3};
use tp_core::{Down, MatTable, VOXEL_M, VoxelGrid, Walker, down_at};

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

/// Edges of the box from `pos`, lowest and highest corner.
pub(crate) fn corners(b: &Walker, pos: Vec3) -> (Vec3, Vec3) {
    let a = b.down.axis();
    let up = b.down.up();
    let mut half = Vec3::splat(b.width * 0.5);
    half[a] = 0.0;
    let (foot, head) = (pos, pos + up * b.height);
    (foot.min(head) - half, foot.max(head) + half)
}

fn cells(lo: Vec3, hi: Vec3) -> (IVec3, IVec3) {
    let a = ((lo + TOUCH) / VOXEL_M).floor().as_ivec3();
    let b = ((hi - TOUCH) / VOXEL_M).ceil().as_ivec3() - 1;
    (a, b.max(a))
}

/// Any solid voxel in the box from `a` up to and including `b`?
fn solid_in(w: &VoxelGrid, t: &MatTable, a: IVec3, b: IVec3) -> bool {
    for y in a.y..=b.y {
        for z in a.z..=b.z {
            for x in a.x..=b.x {
                if t.is_solid(w.get(IVec3::new(x, y, z))) {
                    return true;
                }
            }
        }
    }
    false
}

/// Is a walker at this place inside something solid?
pub(crate) fn stuck(w: &VoxelGrid, t: &MatTable, b: &Walker, pos: Vec3) -> bool {
    let (lo, hi) = corners(b, pos);
    let (a, z) = cells(lo, hi);
    solid_in(w, t, a, z)
}

/// Moves along one axis until something solid is in the way. Returns what was moved.
fn slide_axis(w: &VoxelGrid, t: &MatTable, b: &Walker, pos: &mut Vec3, axis: usize, d: f32) -> f32 {
    if d == 0.0 || !d.is_finite() {
        return 0.0;
    }
    let (lo, hi) = corners(b, *pos);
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
        if solid_in(w, t, a, z) {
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
pub(crate) fn slide(w: &VoxelGrid, t: &MatTable, b: &Walker, pos: &mut Vec3, d: Vec3) -> Vec3 {
    let up = b.down.axis();
    let mut done = Vec3::ZERO;
    // The longer way first: this slides better along corners.
    let (s1, s2) = ((up + 1) % 3, (up + 2) % 3);
    let order = if d[s1].abs() >= d[s2].abs() { [s1, s2, up] } else { [s2, s1, up] };
    for a in order {
        done[a] = slide_axis(w, t, b, pos, a, d[a]);
    }
    done
}

/// The free place nearest to `b.pos`, up to 8 m away.
fn nearest_free(w: &VoxelGrid, t: &MatTable, b: &Walker) -> Option<Vec3> {
    let (lo, hi) = corners(b, b.pos);
    let up = b.down.up();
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
                    if best.is_none_or(|x| cost < x.0) && !stuck(w, t, b, b.pos + d) {
                        best = Some((cost, b.pos + d));
                    }
                    x += if edge { 1 } else { 2 * ring };
                }
            }
        }
    }
    best.map(|x| x.1)
}

/// How much of the height is under water or sea, 0 to 1.
fn wetness(w: &VoxelGrid, t: &MatTable, b: &Walker) -> f32 {
    let up = b.down.up();
    let axis = b.down.axis();
    let (lo, hi) = corners(b, b.pos);
    let (lo, hi) = (lo[axis], hi[axis]);
    let mut wet = 0.0;
    let mut v = tp_core::voxel_at(b.pos + up * (b.height * 0.5));
    for layer in (lo / VOXEL_M).floor() as i32..=(hi / VOXEL_M).floor() as i32 {
        v[axis] = layer;
        if t.is_liquid(w.get(v)) {
            let edge = layer as f32 * VOXEL_M;
            wet += (hi.min(edge + VOXEL_M) - lo.max(edge)).max(0.0);
        }
    }
    (wet / (hi - lo).max(1e-6)).min(1.0)
}

fn toward(from: Vec3, to: Vec3, most: f32) -> Vec3 {
    from + (to - from).clamp_length_max(most)
}

fn grounded(w: &VoxelGrid, t: &MatTable, b: &Walker) -> bool {
    let mut probe = b.pos;
    let axis = b.down.axis();
    let d = b.down.dir()[axis] * 0.01;
    slide_axis(w, t, b, &mut probe, axis, d).abs() < 0.0099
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
            b.pos = w.size_voxels().as_vec3() * VOXEL_M * 0.5;
        }
    }
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }
    let wish = if wish.is_finite() { wish } else { Vec3::ZERO };
    b.down = down_at(w.info(), b.pos);
    if stuck(w, t, b, b.pos) {
        if let Some(free) = nearest_free(w, t, b) {
            b.pos = free;
        }
        b.vel = Vec3::ZERO;
    }
    let up = b.down.up();
    let axis = b.down.axis();
    b.wet = wetness(w, t, b);
    let swims = !b.flying && b.wet > 0.5;
    let on_world = grounded(w, t, b);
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
    goal_side[axis] = 0.0;

    // Sideways, with climbing of low steps.
    let want = goal_side * dt;
    let mut pos = b.pos;
    let mut got = slide(w, t, b, &mut pos, want);
    let blocked = (got - want).length_squared() > 1e-10;
    if blocked && !b.flying && !jumped && (stood || swims) && b.step > 0.0 {
        let mut high = b.pos;
        let lifted = slide_axis(w, t, b, &mut high, axis, up[axis] * (b.step + 2.0 * TOUCH));
        let across = slide(w, t, b, &mut high, want);
        slide_axis(w, t, b, &mut high, axis, -lifted);
        let better = across.dot(want) > got.dot(want) + 1e-6;
        // Do not hop onto something that is then still lower than the feet were.
        if better && (high - b.pos).dot(up) > 0.0 && grounded(w, t, &Walker { pos: high, ..*b }) {
            pos = high;
            got = across;
        }
    }
    let real_side = got / dt;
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
    let went = slide_axis(w, t, b, &mut pos, axis, up[axis] * climb) * up[axis];
    b.pos = pos;
    let stopped = (went - climb).abs() > 1e-6;
    if stopped {
        rise = 0.0;
    }
    b.on_ground = stopped && climb < 0.0;
    if !b.on_ground && on_world && !jumped && !b.flying && !swims && b.step > 0.0 {
        // Follow stairs and slopes down instead of falling from each one.
        let mut low = b.pos;
        let reach = b.step + 2.0 * TOUCH;
        let d = slide_axis(w, t, b, &mut low, axis, -up[axis] * reach);
        if d.abs() < reach {
            b.pos = low;
            b.on_ground = true;
            rise = 0.0;
        }
    }
    if b.flying || swims {
        b.on_ground = !jumped && grounded(w, t, b);
    }
    b.vel = real_side + up * rise;
    b.vel[axis] = up[axis] * rise;
    b.down = down_at(w.info(), b.pos);
}

/// Half edges of the box in world axes, for the copy in the physics.
pub(crate) fn half_box(b: &Walker, down: Down) -> Vec3 {
    let mut h = Vec3::splat(b.width * 0.5);
    h[down.axis()] = b.height * 0.5;
    h
}
