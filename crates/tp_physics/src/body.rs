//! What one body remembers, and the parts of a step that need only one body.

use crate::ground::Ground;
use crate::{BODY_GRAVITY, STEP, WATER_DENSITY, turned_half};
use glam::{IVec3, Mat3, Vec3};
use rapier3d::prelude::*;
use tp_core::{Down, MatTable, Piece, VOXEL_M, VOXEL_M3, VoxelGrid, voxel_at, voxel_center};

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

pub(crate) fn facts(t: &MatTable, g: &VoxelGrid) -> Facts {
    let masses: Vec<f32> =
        (0..=255).map(|i| t.voxel_mass(tp_core::Mat(i)).max(0.05)).collect();
    // f64, because thousands of small numbers are added.
    let (mut mass, mut sum) = (0.0f64, glam::DVec3::ZERO);
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    let every = (g.solid_count() as usize).div_ceil(SAMPLE_POINTS).max(1);
    let mut sample = Vec::new();
    let mut bricks: Vec<(IVec3, IVec3, IVec3)> = Vec::new();
    for (n, (v, m)) in g.filled().enumerate() {
        let kg = masses[m.0 as usize] as f64;
        mass += kg;
        sum += voxel_center(v).as_dvec3() * kg;
        lo = lo.min(v);
        hi = hi.max(v + 1);
        if n % every == every / 2 {
            sample.push(voxel_center(v));
        }
        match bricks.last_mut() {
            Some(b) if b.0 == v >> 3 => (b.1, b.2) = (b.1.min(v), b.2.max(v + 1)),
            _ => bricks.push((v >> 3, v, v + 1)),
        }
    }
    let com = sum / mass.max(1e-9);
    let mut inertia = glam::DMat3::ZERO;
    let mut far = 0.0f64;
    let edge = VOXEL_M as f64;
    for (v, m) in g.filled() {
        let kg = masses[m.0 as usize] as f64;
        let d = voxel_center(v).as_dvec3() - com;
        far = far.max(d.length_squared());
        let own = d.length_squared() + edge * edge / 6.0;
        inertia += glam::DMat3::from_diagonal(glam::DVec3::splat(own * kg));
        let outer = glam::DMat3::from_cols(d * d.x, d * d.y, d * d.z);
        inertia -= outer * kg;
    }
    Facts {
        mass: mass as f32,
        com: com.as_vec3(),
        inertia: inertia.as_mat3(),
        radius: far.sqrt() as f32 + VOXEL_M * 0.87,
        lo: lo.as_vec3() * VOXEL_M,
        hi: hi.as_vec3() * VOXEL_M,
        bricks: bricks
            .iter()
            .map(|(_, a, b)| {
                ((*a + *b).as_vec3() * (VOXEL_M * 0.5), (*b - *a).as_vec3() * (VOXEL_M * 0.5))
            })
            .collect(),
        sample,
        volume: g.solid_count() as f32 * VOXEL_M3,
    }
}

impl Facts {
    pub fn mass_properties(&self) -> MassProperties {
        MassProperties::with_inertia_matrix(self.com, self.mass, self.inertia)
    }
}

/// Centres of voxels on the outside, evenly thinned out if there are many.
pub(crate) fn surface_points(g: &VoxelGrid) -> Vec<Vec3> {
    const SIDES: [IVec3; 6] =
        [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let all: Vec<Vec3> = g
        .filled()
        .filter(|&(v, _)| SIDES.iter().any(|&s| g.get(v + s).is_air()))
        .map(|(v, _)| voxel_center(v))
        .collect();
    let every = all.len().div_ceil(MAX_POINTS).max(1);
    all.into_iter().step_by(every).collect()
}

pub(crate) struct Body {
    pub piece: Piece,
    pub rb: RigidBodyHandle,
    pub collider: ColliderHandle,
    pub facts: Facts,
    pub points: Vec<Vec3>,
    pub down: Down,
    /// Speed and spin before the last step.
    pub before: (Vec3, Vec3),
    /// Pose before the last step.
    pub from: Pose,
    pub keep: bool,
    pub held: bool,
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
            down: Down::NegY,
            before: (Vec3::ZERO, Vec3::ZERO),
            from: Pose::IDENTITY,
            keep: false,
            held: false,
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
        if self.held {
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
    pub fn surroundings(&mut self, rb: &mut RigidBody, w: &VoxelGrid, t: &MatTable, up: Vec3) {
        let pose = *rb.position();
        let (mut n, mut sum, mut inside) = (0, Vec3::ZERO, 0);
        for &p in &self.facts.sample {
            let at = pose * p;
            let m = w.get(voxel_at(at));
            if t.is_liquid(m) {
                n += 1;
                sum += at;
            }
            inside += t.is_solid(m) as usize;
        }
        self.afloat = false;
        self.buried = !self.held && inside * 5 > self.facts.sample.len() * 3;
        if self.buried {
            rb.set_linvel(Vec3::ZERO, false);
            rb.set_angvel(Vec3::ZERO, false);
            rb.sleep();
            return;
        }
        if n == 0 || self.held {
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
        for &(mid, half) in &self.facts.bricks {
            let mid = *pose * mid;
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
