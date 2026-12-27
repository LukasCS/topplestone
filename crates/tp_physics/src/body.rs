//! What one body remembers, and the parts of a step that need only one body.

use crate::ground::Ground;
use crate::{BODY_GRAVITY, STEP, WATER_DENSITY, turned_half};
use crate::bent::Rows;
use glam::{DMat3, DVec3, IVec3, Mat3, Vec3};
use rapier3d::prelude::*;
use std::collections::BTreeMap;
use tp_core::{
    BRICK_V, Brick, Down, MatTable, Piece, VOXEL_M, VOXEL_M3, VoxelGrid, WorldInfo, WorldShape, voxel_center,
};

/// At most this many surface points are followed when a fast body flies toward the ground.
const MAX_POINTS: usize = 768;
/// At most this many points are asked what is around them.
const SAMPLE_POINTS: usize = 48;

/// Slower than this for [`REST_STEPS`] counts as resting.
const REST_SPEED: f32 = 0.15;
const REST_STEPS: u32 = 90;
/// After this time a body also rests if it is only a little restless.
const OLD_STEPS: u32 = 20 * 60;
const OLD_SPEED: f32 = 0.5;
/// The same on water, where the turning does not count.
const BOB_SPEED: f32 = 1.0;
/// Water lifts a body with at most this many times its weight.
const MAX_LIFT: f32 = 3.0;

/// Everything about a grid that does not change while the body moves.
pub(crate) struct Facts {
    pub mass: f32,
    /// Centre of mass, in the grid's own metres.
    pub com: Vec3,
    inertia: Mat3,
    /// From the centre of mass to the furthest corner of a voxel.
    pub radius: f32,
    lo: Vec3,
    hi: Vec3,
    /// Tight boxes around the voxels of each brick: middle and half edges.
    bricks: Vec<(Vec3, Vec3)>,
    /// Evenly spread voxel centres, to ask what is around the body.
    sample: Vec<Vec3>,
    volume: f32,
}

impl Facts {
    pub fn mass_properties(&self) -> MassProperties {
        MassProperties::with_inertia_matrix(self.com, self.mass, self.inertia)
    }
}

/// Middles of the voxels of one brick column of a piece of the planet: the lowest one, and the
/// way up to the next layer. Upright lines are straight, so this is exact, and much quicker
/// than asking for every voxel.
type Column = [(Vec3, Vec3); 64];

fn column(info: &WorldInfo, corner: IVec3) -> Box<Column> {
    const FAR: i32 = 16;
    Box::new(std::array::from_fn(|n| {
        let v = IVec3::new(corner.x + (n as i32 & 7), 0, corner.z + (n as i32 >> 3));
        let low = info.center(v);
        (low, (info.center(v.with_y(FAR)) - low) / FAR as f32)
    }))
}

/// Fill bits of a brick: 8 bits along x for each row, rows in the order z, y.
pub(crate) fn rows_of(b: &Brick) -> Rows {
    let masks = b.masks();
    std::array::from_fn(|n| {
        let (z, y) = (n & 7, n >> 3);
        let leaf = 2 * (z >> 2) + 4 * (y >> 2);
        let at = 16 * (y & 3) + 4 * (z & 3);
        let half = |x: usize| (masks[leaf + x] >> at & 15) as u8;
        half(0) | half(1) << 4
    })
}

/// Everything that is needed to know about a grid, and the middles of voxels on its outside,
/// evenly thinned out if there are many.
///
/// A voxel weighs the same at every place of the planet, although its size differs a little, as
/// in the rules for cutting and balance: else a wall would get lighter by moving it.
pub(crate) fn measure(t: &MatTable, g: &VoxelGrid) -> (Facts, Vec<Vec3>) {
    let masses: Vec<f32> = (0..=255).map(|i| t.voxel_mass(tp_core::Mat(i)).max(0.05)).collect();
    let info = g.info();
    let home = match info.shape {
        WorldShape::Patch(p) => Some(p.corner),
        _ => None,
    };
    let count = g.solid_count() as usize;
    let every = count.div_ceil(SAMPLE_POINTS).max(1);
    let mut all: Vec<Vec3> = Vec::with_capacity(count);
    let mut outside: Vec<Vec3> = Vec::new();
    // f64, because thousands of small numbers are added.
    let (mut mass, mut sum) = (0.0f64, DVec3::ZERO);
    let (mut square, mut mixed) = (DVec3::ZERO, DVec3::ZERO);
    // Tight boxes around the voxels of each brick. On the planet the bricks of the home, so
    // that no box reaches over a seam.
    let mut boxes: Vec<(IVec3, IVec3)> = Vec::new();
    let mut at_home: BTreeMap<[i32; 3], (IVec3, IVec3)> = BTreeMap::new();
    let mut columns: BTreeMap<(i32, i32), Box<Column>> = BTreeMap::new();

    for index in 0..g.brick_count() {
        let brick = g.brick(index);
        if brick.is_empty() {
            continue;
        }
        let place = g.brick_pos(index);
        let corner = place * BRICK_V;
        let bent: Option<&Column> = home.map(|_| {
            &**columns.entry((place.x, place.z)).or_insert_with(|| column(info, corner))
        });
        let rows = rows_of(brick);
        let beside = Down::ALL.map(|d| rows_of(g.brick_at(place + d.step())));
        let [nx, px, ny, py, nz, pz] = &beside;
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for n in 0..64usize {
            let row = rows[n];
            if row == 0 {
                continue;
            }
            let (z, y) = (n & 7, n >> 3);
            let closed = (row << 1 | nx[n] >> 7)
                & (row >> 1 | px[n] << 7)
                & if y > 0 { rows[n - 8] } else { ny[n + 56] }
                & if y < 7 { rows[n + 8] } else { py[n - 56] }
                & if z > 0 { rows[n - 1] } else { nz[n + 7] }
                & if z < 7 { rows[n + 1] } else { pz[n - 7] };
            let first = corner + IVec3::new(0, y as i32, z as i32);
            let mut left = row;
            while left != 0 {
                let x = left.trailing_zeros() as usize;
                left &= left - 1;
                let v = first + IVec3::new(x as i32, 0, 0);
                let at = match bent {
                    Some(c) => {
                        let (low, up) = c[x + 8 * z];
                        low + up * v.y as f32
                    }
                    None => voxel_center(v),
                };
                let kg = masses[brick.get(v).0 as usize] as f64;
                let p = at.as_dvec3();
                mass += kg;
                sum += p * kg;
                square += p * p * kg;
                mixed += DVec3::new(p.y * p.z, p.z * p.x, p.x * p.y) * kg;
                all.push(at);
                if closed >> x & 1 == 0 {
                    outside.push(at);
                }
            }
            let (a, b) = (row.trailing_zeros() as i32, 8 - row.leading_zeros() as i32);
            let (a, b) = (first + IVec3::new(a, 0, 0), first + IVec3::new(b, 1, 1));
            if let Some(home) = home {
                // The corner of a piece is at a whole block, so a row can lie in two bricks.
                let cut = ((a.x + home.x) | 7) + 1 - home.x;
                for (a, b) in [(a, b.with_x(b.x.min(cut))), (a.with_x(cut), b)] {
                    if a.x < b.x {
                        let key: IVec3 = (a + home) >> 3;
                        let h = at_home.entry(key.to_array()).or_insert((a, b));
                        *h = (h.0.min(a), h.1.max(b));
                    }
                }
            } else {
                (lo, hi) = (lo.min(a), hi.max(b));
            }
        }
        if home.is_none() {
            boxes.push((lo, hi));
        }
    }
    let com = sum / mass.max(1e-9);
    let far = all.iter().map(|p| (p.as_dvec3() - com).length_squared()).fold(0.0, f64::max);
    // The same sums seen from the centre of mass, and the turning weight of each small cube.
    let square = square - com * com * mass + mass * (VOXEL_M * VOXEL_M) as f64 / 12.0;
    let mixed = mixed - DVec3::new(com.y * com.z, com.z * com.x, com.x * com.y) * mass;
    let inertia = DMat3::from_cols(
        DVec3::new(square.y + square.z, -mixed.z, -mixed.y),
        DVec3::new(-mixed.z, square.z + square.x, -mixed.x),
        DVec3::new(-mixed.y, -mixed.x, square.x + square.y),
    );
    // Lowest and highest corner in metres. A round roof rises a little over its corners.
    let round = |(a, b): (IVec3, IVec3)| {
        let c = info.box_corners(a, b);
        let (lo, hi) = c.iter().fold((c[0], c[0]), |b, &c| (b.0.min(c), b.1.max(c)));
        (lo - 0.02, hi + 0.02)
    };
    let metres: Vec<(Vec3, Vec3)> = if home.is_some() {
        at_home.into_values().map(round).collect()
    } else {
        boxes.into_iter().map(|(a, b)| (a.as_vec3() * VOXEL_M, b.as_vec3() * VOXEL_M)).collect()
    };
    let around = |b: (Vec3, Vec3), c: &(Vec3, Vec3)| (b.0.min(c.0), b.1.max(c.1));
    let (lo, hi) = metres.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), around);
    let step = outside.len().div_ceil(MAX_POINTS).max(1);
    let facts = Facts {
        mass: mass as f32,
        com: com.as_vec3(),
        inertia: inertia.as_mat3(),
        radius: far.sqrt() as f32 + VOXEL_M * 0.87,
        lo,
        hi,
        bricks: metres.iter().map(|&(a, b)| ((a + b) * 0.5, (b - a) * 0.5)).collect(),
        sample: all.into_iter().skip(every / 2).step_by(every).collect(),
        volume: count as f32 * VOXEL_M3,
    };
    (facts, outside.into_iter().step_by(step).collect())
}

pub(crate) struct Body {
    pub piece: Piece,
    pub rb: RigidBodyHandle,
    pub collider: ColliderHandle,
    pub facts: Facts,
    pub points: Vec<Vec3>,
    /// Away from the ground.
    pub up: Vec3,
    /// Speed and spin before the last step.
    pub before: (Vec3, Vec3),
    /// Pose before the last step.
    pub from: Pose,
    pub keep: bool,
    pub held: bool,
    /// Its speed comes from outside in every step ([`crate::Bodies::lead`]).
    pub led: bool,
    /// Steps for which it still ignores walkers after it was let go.
    pub shy: u32,
    /// It pressed on the ground in the last step in which it was awake.
    pub grounded: bool,
    /// It swims: lighter than water and partly under it.
    pub afloat: bool,
    /// Most of it is inside solid voxels.
    pub buried: bool,
    age: u32,
    /// From this age on a little restless body counts as resting.
    next_old: u32,
    quiet: u32,
    /// Speed when the quiet time began.
    quiet_speed: f32,
    /// Step and pose of the last search for ground bricks. 0 = never.
    pub marked: u32,
    marked_pose: Pose,
}

impl Body {
    pub fn new(
        piece: Piece,
        rb: RigidBodyHandle,
        collider: ColliderHandle,
        facts: Facts,
        points: Vec<Vec3>,
    ) -> Body {
        Body {
            piece,
            rb,
            collider,
            facts,
            points,
            up: Vec3::Y,
            before: (Vec3::ZERO, Vec3::ZERO),
            from: Pose::IDENTITY,
            keep: false,
            held: false,
            led: false,
            shy: 0,
            grounded: false,
            afloat: false,
            buried: false,
            age: 0,
            next_old: OLD_STEPS,
            quiet: 0,
            quiet_speed: 0.0,
            marked: 0,
            marked_pose: Pose::IDENTITY,
        }
    }

    pub fn bounds(&self, pose: &Pose) -> (Vec3, Vec3) {
        let mid = *pose * ((self.facts.lo + self.facts.hi) * 0.5);
        let half = turned_half(pose.rotation, (self.facts.hi - self.facts.lo) * 0.5);
        (mid - half, mid + half)
    }

    /// Something happened to the body, so it must prove again that it rests.
    pub fn restart_rest(&mut self) {
        self.quiet = 0;
    }

    /// Counts quiet steps. True once when the body has come to rest, and then once a second.
    pub fn rest(&mut self, speed: f32, spin: f32) -> bool {
        if self.held || self.led {
            (self.age, self.quiet, self.next_old) = (0, 0, OLD_STEPS);
            return false;
        }
        self.age = self.age.saturating_add(1);
        let now = speed.max(spin);
        if now >= REST_SPEED {
            self.quiet = 0;
        } else if self.quiet == 0 || now > self.quiet_speed * 1.25 + 0.01 {
            // It gets faster: something starts to tip over. That is not rest.
            (self.quiet, self.quiet_speed) = (1, now);
        } else {
            self.quiet += 1;
        }
        if self.keep || !(self.grounded || self.afloat || self.buried) {
            return false;
        }
        // Light things bob and roll on the waves for ever. The waves are small, so that is rest too.
        let calm = now < OLD_SPEED || self.afloat && speed < BOB_SPEED;
        // Not only at every 60th step: a shaking body can be in the same bad moment each time.
        let old = calm && self.age >= self.next_old;
        if old {
            self.next_old = self.age + 60;
        }
        let quiet = self.quiet >= REST_STEPS && (self.quiet - REST_STEPS).is_multiple_of(60);
        old || quiet
    }

    /// Lift and drag of water and sea. Stops a body that was buried by an edit: contacts
    /// know only the surface of the ground, so it would sink through the world.
    pub fn surroundings(&mut self, rb: &mut RigidBody, w: &VoxelGrid, t: &MatTable) {
        let (up, info) = (self.up, w.info());
        let pose = *rb.position();
        let (mut n, mut sum, mut inside) = (0, Vec3::ZERO, 0);
        for &p in &self.facts.sample {
            let at = pose * p;
            let m = w.get(info.voxel_at(at));
            if t.is_liquid(m) {
                n += 1;
                sum += at;
            }
            inside += t.is_solid(m) as usize;
        }
        self.afloat = false;
        self.buried = !self.held && !self.led && inside * 5 > self.facts.sample.len() * 3;
        if self.buried {
            rb.set_linvel(Vec3::ZERO, false);
            rb.set_angvel(Vec3::ZERO, false);
            rb.sleep();
            return;
        }
        if n == 0 || self.held || self.led {
            return;
        }
        let part = n as f32 / self.facts.sample.len() as f32;
        self.afloat = self.facts.mass < self.facts.volume * WATER_DENSITY;
        // Very light things (leaves, straw) would get so much speed in one step that they jump on
        // the water for ever.
        let most = (self.facts.volume * WATER_DENSITY).min(self.facts.mass * MAX_LIFT);
        let lift = part * most * BODY_GRAVITY * STEP;
        rb.apply_impulse_at_point(up * lift, sum / n as f32, false);
        let slow = 1.0 - (2.0 * part * STEP);
        rb.set_linvel(rb.linvel() * slow, false);
        rb.set_angvel(rb.angvel() * (1.0 - 2.5 * part * STEP), false);
    }

    /// rapier has no continuous collision for voxels: a fast body would end deep inside the
    /// ground. So after the step a fast body is set back to where it first touches the world
    /// on its way from `from`. It keeps its speed, and the next step stops it there.
    pub fn stop_at_world(&self, rb: &mut RigidBody, from: &Pose, w: &VoxelGrid, t: &MatTable) {
        /// The outside of a voxel is half an edge away from its middle.
        const FRONT: f32 = VOXEL_M * 0.5;
        let to = *rb.position();
        let (com, goal) = (*from * self.facts.com, to * self.facts.com);
        let turn = from.rotation.angle_between(to.rotation);
        if (goal - com).length() + turn * self.facts.radius < 0.4 * VOXEL_M {
            return;
        }
        let mut free = 1.0f32;
        for &p in &self.points {
            let at = *from * p;
            let way = to * p - at;
            let long = way.length();
            if long < 0.03 {
                continue;
            }
            let Some(h) = w.raycast(t, at, way, long * free + FRONT) else { continue };
            // Points that touched something before the step are the business of the solver.
            let gap = h.distance - FRONT;
            if gap > 0.01 {
                free = free.min(gap / long);
            }
        }
        if free < 1.0 {
            let rot = from.rotation.slerp(to.rotation, free).normalize();
            let com = com.lerp(goal, free);
            rb.set_position(Pose::from_parts(com - rot * self.facts.com, rot), false);
        }
    }

    /// Tells the ground which bricks this body can touch now and soon.
    pub fn need_ground(
        &mut self,
        ground: &mut Ground,
        w: &VoxelGrid,
        pose: &Pose,
        step: u32,
        salt: u32,
        load: &mut Vec<u32>,
    ) {
        /// A brick that is needed now has this much room around the body.
        const NOW: f32 = 0.65;
        let (vel, spin) = self.before;
        let speed = vel.length() + spin.length() * self.facts.radius;
        let turn = (pose.rotation * self.marked_pose.rotation.inverse()).xyz().length() * 2.0;
        let com = *pose * self.facts.com;
        let moved = (com - self.marked_pose * self.facts.com).length() + turn * self.facts.radius;
        // The rest of the room stays free: contacts look one voxel further than the body.
        let fresh = self.marked != 0 && step < self.marked + 50 + salt % 10;
        if fresh && moved + speed * STEP * 2.0 < 0.3 {
            return;
        }
        (self.marked, self.marked_pose) = (step, *pose);
        // On the planet, where this search costs more, what lies ahead can wait for a few steps: it
        // is asked for a third of a second early.
        let look = (step + salt).is_multiple_of(4);
        for &(mid, half) in &self.facts.bricks {
            let mid = *pose * mid;
            if w.info().is_planet() {
                let (r, v) = (half.length() + NOW, vel + spin.cross(mid - com));
                ground.bent.need(w, mid + v * STEP, r + v.length() * STEP, step, true);
                let later = (v * 0.35).clamp_length_max(4.0);
                if look && later.length() > 0.5 {
                    ground.bent.need(w, mid + later * 0.5, r, step, false);
                    ground.bent.need(w, mid + later, r, step, false);
                }
                continue;
            }
            let half = turned_half(pose.rotation, half) + NOW;
            let v = vel + spin.cross(mid - com);
            let next = v * (STEP * 2.0);
            ground.need(w, (mid - half) + next.min(Vec3::ZERO), mid + half + next.max(Vec3::ZERO), step, true, load);
            let later = (v * 0.35).clamp_length_max(4.0);
            if later.length() > 0.5 {
                ground.need(w, (mid - half) + later.min(Vec3::ZERO), mid + half + later.max(Vec3::ZERO), step, false, load);
            }
        }
    }
}
