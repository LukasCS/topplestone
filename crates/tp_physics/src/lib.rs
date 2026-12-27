//! Falling bodies, landing, holding, and walking (design chapters 6.6 and 6.7).
//!
//! One step is always 1/60 second. No type of rapier appears in a public signature.
//!
//! Order for the caller, every step:
//! 1. [`Bodies::set_walkers`] with the player and the creatures.
//! 2. [`Bodies::hold`] for a held body.
//! 3. [`Bodies::step`] with all world edits since the last step.
//! 4. [`Bodies::push_walker`] for each walker, then [`move_box`].

mod bent;
mod body;
mod ground;
mod joints;
mod stamp;
#[cfg(test)]
mod tests;
mod walk;

use body::{Body, measure};
use glam::{IVec3, Mat3, Quat, Vec3};
use ground::{Ground, shape_for};
use rapier3d::prelude::*;
use std::collections::BTreeMap;
use tp_core::{
    BodyId, Caps, Change, Edits, Hit, JointId, MatTable, Piece, VOXEL_M, VoxelGrid, Walker, WorldInfo,
    WorldShape,
};

pub use walk::move_box;

/// Length of one step in seconds.
pub const STEP: f32 = 1.0 / 60.0;
/// Bodies fall slower than the player, so that large things look large. m/s².
pub const BODY_GRAVITY: f32 = 9.81;

/// Contacts slower than this are not reported.
const HIT_SPEED: f32 = 2.0;
/// Distance at which an edit wakes a body.
const WAKE_DISTANCE: f32 = 2.0;
/// Metres outside of the world after which a body is lost.
const LOST_DISTANCE: f32 = 8.0;
const MAX_SPEED: f32 = 60.0;
const MAX_SPIN: f32 = 25.0;
/// Kilograms per cubic metre of a walker's box. The player gets 81 kg.
const WALKER_DENSITY: f32 = 125.0;
const WATER_DENSITY: f32 = 1000.0;

const GROUND: Group = Group::GROUP_1;
const FREE: Group = Group::GROUP_2;
const HELD: Group = Group::GROUP_3;
const WALKER: Group = Group::GROUP_4;

fn groups(member: Group, filter: Group) -> InteractionGroups {
    InteractionGroups { memberships: member, filter, test_mode: InteractionTestMode::And }
}

/// A hard contact of a body, strongest contact per pair and step.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BodyHit {
    pub body: BodyId,
    pub other: Struck,
    /// World metres.
    pub at: Vec3,
    /// Points from the other thing to `body`.
    pub normal: Vec3,
    /// Speed along the normal before the contact, in metres per second, always positive.
    pub speed: f32,
    /// `0.5 * m * v²` with the lighter mass, in joule. For `Crush::from_energy`.
    pub energy: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Struck {
    World,
    Body(BodyId),
    Player,
}

/// What happened in one step. `step` empties it first.
#[derive(Clone, Debug, Default)]
pub struct PhysOut {
    /// Contacts faster than 2 m/s, highest energy first. A pair of two bodies is listed
    /// once, under the lower number. Contacts with walkers other than the player are left out.
    pub hits: Vec<BodyHit>,
    /// Bodies that came to rest by the rule of chapter 6.6 and may be stamped.
    /// Held bodies, bodies with a joint and bodies with `set_keep` are never listed. A body that is not stamped
    /// is listed again after a second.
    pub rested: Vec<BodyId>,
    /// Bodies that left the world (more than 8 m outside). The simulation removes them.
    pub lost: Vec<BodyId>,
    /// Joints that ended since the last step because one of their bodies was removed.
    pub ended: Vec<JointId>,
}

/// What a collider belongs to, packed into rapier's user data.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Who {
    World,
    Body(BodyId),
    Walker(usize),
}

impl Who {
    fn pack(self) -> u128 {
        match self {
            Who::World => 0,
            Who::Body(b) => 1 << 64 | b.0 as u128,
            Who::Walker(n) => 2 << 64 | n as u128,
        }
    }

    fn unpack(n: u128) -> Who {
        match n >> 64 {
            1 => Who::Body(BodyId(n as u32)),
            2 => Who::Walker(n as usize),
            _ => Who::World,
        }
    }
}

struct WalkerCopy {
    rb: RigidBodyHandle,
    collider: ColliderHandle,
    half: Vec3,
    turn: Quat,
    mass: f32,
    vel: Vec3,
}

/// All live bodies.
pub struct Bodies {
    caps: Caps,
    next: u32,
    steps: u32,
    all: BTreeMap<BodyId, Body>,
    p: PhysicsWorld,
    ground: Ground,
    walkers: Vec<WalkerCopy>,
    joints: joints::Joints,
    /// Solid or grain, per material number. Taken from the table in every call that gets one.
    solid: [bool; 256],
    /// The world of the last step.
    world: WorldInfo,
}

impl std::fmt::Debug for Bodies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bodies({} live)", self.all.len())
    }
}

fn solid_list(t: &MatTable) -> [bool; 256] {
    std::array::from_fn(|i| t.is_solid(tp_core::Mat(i as u8)))
}

impl Bodies {
    pub fn new(caps: Caps) -> Bodies {
        let mut p = PhysicsWorld::new();
        p.integration_parameters.dt = STEP;
        Bodies {
            caps,
            next: 1,
            steps: 0,
            all: BTreeMap::new(),
            p,
            ground: Ground::default(),
            walkers: Vec::new(),
            joints: joints::Joints::default(),
            solid: std::array::from_fn(|i| i != 0),
            world: WorldInfo {
                shape: WorldShape::Flat,
                size_voxels: IVec3::ZERO,
                sea_level: i32::MIN,
            },
        }
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// In rising order.
    pub fn ids(&self) -> impl Iterator<Item = BodyId> + '_ {
        self.all.keys().copied()
    }

    pub fn contains(&self, id: BodyId) -> bool {
        self.all.contains_key(&id)
    }

    /// Makes a body at the place the piece had in the world (`p.origin`), not turned.
    /// `None` = the list is full; ask `has_room` first, because the piece is then lost.
    /// Also `None` for a piece without voxels.
    pub fn add(&mut self, t: &MatTable, p: Piece, vel: Vec3, spin: Vec3) -> Option<BodyId> {
        let pos = p.home_point();
        self.add_at(t, p, pos, Quat::IDENTITY, vel, spin)
    }

    /// Like `add`, but with a free pose: parts of a broken body, loaded saves.
    pub fn add_at(
        &mut self,
        t: &MatTable,
        p: Piece,
        pos: Vec3,
        rot: Quat,
        vel: Vec3,
        spin: Vec3,
    ) -> Option<BodyId> {
        if !self.has_room() || p.grid.solid_count() == 0 {
            return None;
        }
        self.solid = solid_list(t);
        let id = BodyId(self.next);
        self.next += 1;
        let pose = Pose::from_parts(pos, rot.normalize());
        let (facts, points) = measure(t, &p.grid);
        let mut rb = RigidBodyBuilder::dynamic()
            .pose(pose)
            .additional_mass_properties(facts.mass_properties())
            .angular_damping(0.05)
            .build();
        let a = rb.activation_mut();
        // Something that slowly starts to tip must not fall asleep.
        a.normalized_linear_threshold = 0.02;
        a.time_until_sleep = 1.0;
        let c = ColliderBuilder::new(shape_for(&p.grid))
            .density(0.0)
            .friction(0.7)
            .restitution(0.0)
            .collision_groups(groups(FREE, GROUND | FREE | HELD | WALKER))
            .user_data(Who::Body(id).pack());
        let (rb, collider) = self.p.insert(rb, c);
        self.p.bodies[rb].recompute_mass_properties_from_colliders(&self.p.colliders);
        self.all.insert(id, Body::new(p, rb, collider, facts, points));
        self.set_velocity(id, vel, spin);
        Some(id)
    }

    pub fn has_room(&self) -> bool {
        self.all.len() < self.caps.bodies
    }

    /// Takes a body out and gives its piece back. Bodies that lay on it wake up. Its joints end.
    pub fn remove(&mut self, id: BodyId) -> Option<Piece> {
        self.end_joints(id);
        let b = self.all.remove(&id)?;
        self.wake_touching(b.collider);
        self.p.remove_body(b.rb);
        Some(b.piece)
    }

    fn wake_touching(&mut self, c: ColliderHandle) {
        let near: Vec<RigidBodyHandle> = self
            .p
            .narrow_phase
            .contact_pairs_with(c)
            .flat_map(|pair| [pair.collider1, pair.collider2])
            .filter_map(|c| self.p.colliders.get(c)?.parent())
            .collect();
        for rb in near {
            self.p.wake_up(rb, true);
        }
    }

    /// One step of 1/60 second. `e` holds the world edits since the last step: colliders
    /// follow them, and every body within 2 m of an edit wakes up.
    pub fn step(&mut self, w: &VoxelGrid, t: &MatTable, e: &Edits, out: &mut PhysOut) {
        out.hits.clear();
        out.rested.clear();
        out.lost.clear();
        out.ended.clear();
        out.ended.append(&mut self.joints.ended);
        self.steps += 1;
        self.solid = solid_list(t);
        self.world = *w.info();
        // rapier sweeps every part of a fast body against every part of the ground near it. For a
        // tower that falls on the planet that took up to 20 ms. `Body::stop_at_world` does it here.
        self.p.integration_parameters.max_ccd_substeps = !self.world.is_planet() as usize;
        // On the planet each body gets its own pull in `before_step`.
        self.p.gravity = if self.world.is_planet() { Vec3::ZERO } else { Vec3::NEG_Y * BODY_GRAVITY };
        self.ground.prepare(&mut self.p, w, groups(GROUND, FREE | HELD));
        self.ground.edit(&mut self.p, w, &self.solid, e);
        self.wake_near(w, e);
        self.before_step(w, t);
        self.p.step();
        self.read_contacts(out);
        for b in self.all.values() {
            let rb = &mut self.p.bodies[b.rb];
            if !rb.is_sleeping() {
                b.stop_at_world(rb, &b.from, w, t);
            }
        }
        self.after_step(w, out);
    }

    /// Wakes the bodies near changes of solid voxels. Moving water wakes nobody.
    fn wake_near(&mut self, w: &VoxelGrid, e: &Edits) {
        if e.changes.is_empty() || self.all.is_empty() {
            return;
        }
        // One box per 2 m brick is exact enough and keeps large edits cheap.
        let mut boxes: BTreeMap<[i32; 3], (IVec3, IVec3)> = BTreeMap::new();
        for c in &e.changes {
            if self.solid[c.old.0 as usize] != self.solid[c.new.0 as usize] {
                let brick: IVec3 = c.at >> 3;
                let b = boxes.entry(brick.to_array()).or_insert((c.at, c.at + 1));
                *b = (b.0.min(c.at), b.1.max(c.at + 1));
            }
        }
        if boxes.is_empty() {
            return;
        }
        // The same boxes in metres. A box lies inside of one brick, so its corners are enough.
        let around = |&(a, z): &(IVec3, IVec3)| {
            if !w.info().is_planet() {
                return (a.as_vec3() * VOXEL_M, z.as_vec3() * VOXEL_M);
            }
            let c = w.info().box_corners(a, z);
            c.iter().fold((c[0], c[0]), |b, &c| (b.0.min(c), b.1.max(c)))
        };
        let boxes: Vec<(Vec3, Vec3)> = boxes.values().map(around).collect();
        for b in self.all.values_mut() {
            let (lo, hi) = b.bounds(self.p.bodies[b.rb].position());
            let hit = boxes.iter().any(|&(a, z)| {
                (a - WAKE_DISTANCE).cmple(hi).all() && (z + WAKE_DISTANCE).cmpge(lo).all()
            });
            if hit {
                b.restart_rest();
                self.p.islands.wake_up(&mut self.p.bodies, b.rb, true);
            }
        }
    }

    /// Ground, water and speed limits for every body that moves.
    fn before_step(&mut self, w: &VoxelGrid, t: &MatTable) {
        let step = self.steps;
        let mut load = Vec::new();
        for (id, b) in &mut self.all {
            let rb = &mut self.p.bodies[b.rb];
            if b.shy > 0 {
                b.shy -= 1;
                if b.shy == 0
                    && !b.held
                    && !b.led
                    && let Some(c) = self.p.colliders.get_mut(b.collider)
                {
                    c.set_collision_groups(groups(FREE, GROUND | FREE | HELD | WALKER));
                }
            }
            let sleeps = rb.is_sleeping();
            let mut vel = rb.linvel();
            let mut spin = rb.angvel();
            if !sleeps {
                if !vel.is_finite() || !spin.is_finite() {
                    (vel, spin) = (Vec3::ZERO, Vec3::ZERO);
                    rb.set_linvel(vel, false);
                    rb.set_angvel(spin, false);
                }
                if vel.length() > MAX_SPEED || spin.length() > MAX_SPIN {
                    vel = vel.clamp_length_max(MAX_SPEED);
                    spin = spin.clamp_length_max(MAX_SPIN);
                    rb.set_linvel(vel, false);
                    rb.set_angvel(spin, false);
                }
                if self.world.is_planet() {
                    let at = rb.center_of_mass();
                    b.up = self.world.up_at(at);
                    rb.reset_forces(false);
                    if !b.held && !b.led {
                        let pull = self.world.gravity_at(at, BODY_GRAVITY);
                        rb.add_force(pull * b.facts.mass, false);
                    }
                }
                b.surroundings(rb, w, t);
                vel = rb.linvel();
                spin = rb.angvel();
            }
            b.before = (vel, spin);
            let pose = *rb.position();
            b.from = pose;
            b.need_ground(&mut self.ground, w, &pose, step, id.0, &mut load);
        }
        self.ground.update(&mut self.p, w, &self.solid, step, &mut load);
    }

    /// Finds hard contacts, and which bodies stand on the ground.
    fn read_contacts(&mut self, out: &mut PhysOut) {
        for b in self.all.values_mut() {
            if !self.p.bodies[b.rb].is_sleeping() {
                b.grounded = false;
            }
        }
        let who = |c: ColliderHandle| self.p.colliders.get(c).map(|c| Who::unpack(c.user_data));
        for pair in self.p.narrow_phase.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let (Some(a), Some(b)) = (who(pair.collider1), who(pair.collider2)) else { continue };
            // `one` is always a body, the lower one of two.
            let turned = !matches!(a, Who::Body(_)) || matches!(b, Who::Body(_)) && b < a;
            let (one, other) = if turned { (b, a) } else { (a, b) };
            let Who::Body(id) = one else { continue };
            // Speeds before this step. The world stands still.
            let motion = |x: Who| match x {
                Who::World => Some((Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, f32::INFINITY)),
                Who::Body(n) => self.all.get(&n).map(|b| {
                    (b.before.0, b.before.1, self.p.bodies[b.rb].center_of_mass(), b.facts.mass)
                }),
                Who::Walker(n) => self
                    .walkers
                    .get(n)
                    .map(|x| (x.vel, Vec3::ZERO, self.p.bodies[x.rb].center_of_mass(), x.mass)),
            };
            let (Some(m1), Some(m2)) = (motion(one), motion(other)) else { continue };
            let mut best: Option<BodyHit> = None;
            let mut touches = false;
            for m in pair.solver_manifolds() {
                // rapier's normal points from the first to the second collider.
                let normal = if turned { m.data.normal } else { -m.data.normal };
                for c in &m.data.solver_contacts {
                    let index = (c.contact_id[0] & 0x7fff_ffff) as usize;
                    if m.points.get(index).is_none_or(|p| p.data.impulse <= 0.0) {
                        continue;
                    }
                    touches = true;
                    let (p1, p2) = m.data.solver_contact_world_points(c, &self.p.bodies);
                    let at = (p1 + p2) * 0.5;
                    let speed_at = |m: (Vec3, Vec3, Vec3, f32)| m.0 + m.1.cross(at - m.2);
                    let speed = -(speed_at(m1) - speed_at(m2)).dot(normal);
                    if speed > HIT_SPEED && best.is_none_or(|b| speed > b.speed) {
                        let energy = 0.5 * m1.3.min(m2.3) * speed * speed;
                        let other = match other {
                            Who::World => Struck::World,
                            Who::Body(n) => Struck::Body(n),
                            Who::Walker(_) => Struck::Player,
                        };
                        best = Some(BodyHit { body: id, other, at, normal, speed, energy });
                    }
                }
            }
            if touches && other == Who::World && let Some(b) = self.all.get_mut(&id) {
                b.grounded = true;
            }
            if !matches!(other, Who::Walker(1..)) {
                out.hits.extend(best);
            }
        }
        out.hits.sort_by(|a, b| b.energy.total_cmp(&a.energy).then(a.body.cmp(&b.body)));
    }

    /// Resting and lost bodies.
    fn after_step(&mut self, w: &VoxelGrid, out: &mut PhysOut) {
        let size = w.size_voxels().as_vec3() * VOXEL_M;
        for (id, b) in &mut self.all {
            let rb = &self.p.bodies[b.rb];
            let at = rb.center_of_mass();
            // Something thrown high above the world comes back. That is not lost. From a
            // planet nothing gets lost, not even through a hole to its middle.
            let under = at.with_y(at.y.min(size.y));
            let lost = !self.world.is_planet()
                && under.distance(under.clamp(Vec3::ZERO, size)) > LOST_DISTANCE;
            if lost || !at.is_finite() {
                out.lost.push(*id);
                continue;
            }
            if b.rest(rb.linvel().length(), rb.angvel().length())
                && self.joints.of(*id).next().is_none()
            {
                out.rested.push(*id);
            }
        }
    }

    /// World place of the corner of voxel (0, 0, 0) and the turn around that corner.
    /// A body that does not exist gives zero and no turn.
    pub fn pose(&self, id: BodyId) -> (Vec3, Quat) {
        self.rigid(id).map_or((Vec3::ZERO, Quat::IDENTITY), |rb| {
            (rb.position().translation, rb.position().rotation)
        })
    }

    fn rigid(&self, id: BodyId) -> Option<&RigidBody> {
        self.p.bodies.get(self.all.get(&id)?.rb)
    }

    fn rigid_mut(&mut self, id: BodyId) -> Option<&mut RigidBody> {
        let b = self.all.get_mut(&id)?;
        b.restart_rest();
        self.p.islands.wake_up(&mut self.p.bodies, b.rb, true);
        self.p.bodies.get_mut(b.rb)
    }

    pub fn set_pose(&mut self, id: BodyId, pos: Vec3, rot: Quat) {
        if pos.is_finite()
            && let Some(rb) = self.rigid_mut(id)
        {
            rb.set_position(Pose::from_parts(pos, rot.normalize()), true);
        }
    }

    /// Speed of the centre of mass (m/s) and turning speed (radians per second).
    pub fn velocity(&self, id: BodyId) -> (Vec3, Vec3) {
        self.rigid(id).map_or((Vec3::ZERO, Vec3::ZERO), |rb| (rb.linvel(), rb.angvel()))
    }

    /// The speeds that a body had before the last step. After a crush made a hole at the
    /// place of a hit, the simulation can give a part of this speed back with
    /// [`Self::set_velocity`]. Then a falling tower goes through a roof instead of stopping.
    pub fn velocity_before(&self, id: BodyId) -> (Vec3, Vec3) {
        self.all.get(&id).map_or((Vec3::ZERO, Vec3::ZERO), |b| b.before)
    }

    pub fn set_velocity(&mut self, id: BodyId, vel: Vec3, spin: Vec3) {
        if vel.is_finite()
            && spin.is_finite()
            && let Some(rb) = self.rigid_mut(id)
        {
            rb.set_linvel(vel.clamp_length_max(MAX_SPEED), true);
            rb.set_angvel(spin.clamp_length_max(MAX_SPIN), true);
        }
    }

    /// Kilograms.
    pub fn mass(&self, id: BodyId) -> f32 {
        self.all.get(&id).map_or(0.0, |b| b.facts.mass)
    }

    /// World place of the centre of mass.
    pub fn center(&self, id: BodyId) -> Vec3 {
        let (pos, rot) = self.pose(id);
        self.all.get(&id).map_or(Vec3::ZERO, |b| pos + rot * b.facts.com)
    }

    /// Box around the body in world metres: lowest and highest corner.
    pub fn bounds(&self, id: BodyId) -> Option<(Vec3, Vec3)> {
        Some(self.all.get(&id)?.bounds(self.rigid(id)?.position()))
    }

    pub fn piece(&self, id: BodyId) -> Option<&Piece> {
        self.all.get(&id).map(|b| &b.piece)
    }

    /// Fire on a body is only remembered here, see `Piece::burning`.
    pub fn piece_mut_burning(&mut self, id: BodyId) -> Option<&mut Vec<IVec3>> {
        self.all.get_mut(&id).map(|b| &mut b.piece.burning)
    }

    /// Replaces the voxels of a body that was damaged but is still whole.
    /// Pose and speed stay. An empty grid removes the body and returns false.
    pub fn set_grid(&mut self, t: &MatTable, id: BodyId, grid: VoxelGrid) -> bool {
        if grid.solid_count() == 0 {
            self.remove(id);
            return false;
        }
        let Some(b) = self.all.get_mut(&id) else { return false };
        let touching = b.collider;
        let (facts, points) = measure(t, &grid);
        let moved = facts.com - b.facts.com;
        (b.facts, b.points) = (facts, points);
        b.piece.burning.retain(|&v| !grid.get(v).is_air());
        let old = std::mem::replace(&mut b.piece.grid, grid);
        b.marked = 0;
        b.restart_rest();
        let (rb, props) = (b.rb, b.facts.mass_properties());
        if let Some(c) = self.p.colliders.get_mut(b.collider) {
            ground::change_shape(c, &old, &b.piece.grid);
        }
        let rb = &mut self.p.bodies[rb];
        // The same motion, seen from the new centre of mass.
        let vel = rb.linvel() + rb.angvel().cross(rb.position().rotation * moved);
        rb.set_additional_mass_properties(props, true);
        rb.recompute_mass_properties_from_colliders(&self.p.colliders);
        rb.set_linvel(vel, true);
        self.wake_touching(touching);
        true
    }

    /// A kept body never appears in `PhysOut::rested` (the Heart, stunned creatures).
    pub fn set_keep(&mut self, id: BodyId, keep: bool) {
        if let Some(b) = self.all.get_mut(&id) {
            b.keep = keep;
        }
    }

    /// Pushes at a world point, in newton seconds (kg m/s). Wakes the body.
    pub fn push(&mut self, id: BodyId, at: Vec3, impulse: Vec3) {
        if at.is_finite()
            && impulse.is_finite()
            && let Some(rb) = self.rigid_mut(id)
        {
            rb.apply_impulse_at_point(impulse, at, true);
        }
    }

    /// Holds a body with a soft spring: its centre of mass goes to `center` and it turns
    /// toward `rot`. Call it before every step while it is held. A held body wakes up and
    /// never rests. It passes through walkers, so nobody can stand on what he carries.
    pub fn hold(&mut self, id: BodyId, center: Vec3, rot: Quat) {
        if !center.is_finite() {
            return;
        }
        let now = self.center(id);
        let Some(b) = self.all.get_mut(&id) else { return };
        if !b.held {
            b.held = true;
            if let Some(c) = self.p.colliders.get_mut(b.collider) {
                c.set_collision_groups(groups(HELD, GROUND | FREE | HELD));
            }
            self.p.bodies[b.rb].set_gravity_scale(0.0, true);
        }
        let Some(rb) = self.rigid_mut(id) else { return };
        let want = ((center - now) * 12.0).clamp_length_max(14.0);
        let vel = rb.linvel().lerp(want, 0.3);
        let mut turn = rot.normalize() * rb.position().rotation.inverse();
        if turn.w < 0.0 {
            turn = -turn;
        }
        let spin = rb.angvel().lerp((turn.to_scaled_axis() * 9.0).clamp_length_max(9.0), 0.2);
        rb.set_linvel(vel, true);
        rb.set_angvel(spin, true);
    }

    /// Moves a body that walks by itself: a stone on legs. Call it before every step, with the
    /// speed of its centre and its spin. It has no weight of its own and does not touch the
    /// ground, because whoever leads it knows where the ground is. Other bodies and walkers
    /// feel it, and it never rests. [`Bodies::release`] ends it, then it stands or falls.
    pub fn lead(&mut self, id: BodyId, vel: Vec3, spin: Vec3) {
        let Some(b) = self.all.get_mut(&id) else { return };
        if !b.led {
            b.led = true;
            if let Some(c) = self.p.colliders.get_mut(b.collider) {
                c.set_collision_groups(groups(FREE, FREE | HELD | WALKER));
            }
            self.p.bodies[b.rb].set_gravity_scale(0.0, true);
        }
        self.set_velocity(id, vel, spin);
    }

    /// Ends holding and leading. The body keeps its speed plus `extra` (a throw).
    pub fn release(&mut self, id: BodyId, extra: Vec3) {
        let Some(b) = self.all.get_mut(&id) else { return };
        if b.led {
            b.led = false;
            if let Some(c) = self.p.colliders.get_mut(b.collider) {
                c.set_collision_groups(groups(FREE, GROUND | FREE | HELD | WALKER));
            }
            self.p.bodies[b.rb].set_gravity_scale(1.0, true);
        }
        if b.held {
            b.held = false;
            // It still ignores walkers for a moment and does not hit the one who threw it.
            b.shy = 15;
            self.p.bodies[b.rb].set_gravity_scale(1.0, true);
        }
        let (vel, spin) = self.velocity(id);
        self.set_velocity(id, vel + if extra.is_finite() { extra } else { Vec3::ZERO }, spin);
    }

    /// Plans how a resting body becomes ground (chapter 6.6, points 2 and 3). The changes
    /// only fill empty or liquid world voxels. `None` = it touches nothing and stays a body.
    /// The caller applies the plan, calls `ReachMap::settle`, moves the fire and removes the body.
    ///
    /// A body that swims needs no ground: it becomes a fixed part of the water surface.
    /// Thin shapes that lie askew get a few extra voxels, so that they stay in one part.
    pub fn stamp(&self, id: BodyId, w: &VoxelGrid) -> Option<Vec<Change>> {
        let b = self.all.get(&id)?;
        let (pos, rot) = self.pose(id);
        let pose = stamp::Pose {
            grid: &b.piece.grid,
            pos,
            rot,
            com: b.facts.com,
            radius: b.facts.radius,
            afloat: b.afloat,
        };
        stamp::plan(&pose, w, &self.solid)
    }

    /// World voxel that a voxel of the body lies in now. For fire that goes on after landing.
    pub fn world_voxel(&self, id: BodyId, v: IVec3) -> IVec3 {
        let (pos, rot) = self.pose(id);
        let grid = self.all.get(&id).map(|b| b.piece.grid.info());
        let at = grid.map_or(tp_core::voxel_center(v), |g| g.center(v));
        self.world.voxel_at(pos + rot * at)
    }

    /// First body on a ray. `Hit::voxel` and `Hit::normal` are in the body's own grid,
    /// `Hit::distance` in metres.
    pub fn raycast(&self, t: &MatTable, from: Vec3, dir: Vec3, max: f32) -> Option<(BodyId, Hit)> {
        let dir = dir.try_normalize()?;
        let mut best: Option<(BodyId, Hit)> = None;
        for (&id, b) in &self.all {
            let reach = best.as_ref().map_or(max, |h| h.1.distance);
            // Skip bodies whose ball the ray does not meet.
            let to = self.center(id) - from;
            let along = to.dot(dir).clamp(0.0, reach.max(0.0));
            if (to - dir * along).length() > b.facts.radius {
                continue;
            }
            let (pos, rot) = self.pose(id);
            let back = rot.inverse();
            if let Some(h) = b.piece.grid.raycast(t, back * (from - pos), back * dir, reach)
                && best.as_ref().is_none_or(|b| h.distance < b.1.distance)
            {
                best = Some((id, h));
            }
        }
        best
    }

    /// Bodies whose centre of mass lies inside a ball.
    pub fn near(&self, center: Vec3, radius: f32) -> Vec<BodyId> {
        self.ids().filter(|&id| self.center(id).distance(center) <= radius).collect()
    }

    /// Puts copies of walkers into the physics, so that they push bodies and are hit by them.
    /// Number 0 is the player. Call it before every step.
    pub fn set_walkers(&mut self, all: &[Walker]) {
        while self.walkers.len() > all.len() {
            if let Some(old) = self.walkers.pop() {
                self.p.remove_body(old.rb);
            }
        }
        for (n, b) in all.iter().enumerate() {
            let (turn, half) = walk::copy_box(b);
            let half = half - 0.005;
            if self.walkers.get(n).is_some_and(|c| c.half != half) {
                let new = self.walker_copy(n, half);
                let old = std::mem::replace(&mut self.walkers[n], new);
                self.p.remove_body(old.rb);
            } else if n == self.walkers.len() {
                let new = self.walker_copy(n, half);
                self.walkers.push(new);
            }
            if !b.pos.is_finite() || !b.vel.is_finite() {
                continue;
            }
            let c = &mut self.walkers[n];
            c.vel = b.vel;
            c.turn = turn;
            let rb = &mut self.p.bodies[c.rb];
            let place = Pose::from_parts(b.center(), turn);
            // A walker who stands still lets the bodies around him sleep.
            let moved = (rb.translation() - place.translation).length() > 0.002
                || rb.position().rotation.dot(turn).abs() < 0.9999;
            if moved || b.vel.length() > 0.05 {
                rb.set_position(place, true);
                rb.set_linvel(b.vel, true);
            } else if !rb.is_sleeping() {
                rb.set_linvel(Vec3::ZERO, false);
            }
        }
    }

    fn walker_copy(&mut self, n: usize, half: Vec3) -> WalkerCopy {
        let mass = 8.0 * half.element_product() * WALKER_DENSITY;
        let rb = RigidBodyBuilder::dynamic().lock_rotations().gravity_scale(0.0);
        let c = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .density(WALKER_DENSITY)
            .friction(0.0)
            .friction_combine_rule(CoefficientCombineRule::Min)
            .restitution(0.0)
            .collision_groups(groups(WALKER, FREE))
            // Pairs with a hook always get fresh contacts, and `push_walker` needs fresh depths.
            .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS)
            .user_data(Who::Walker(n).pack());
        let (rb, collider) = self.p.insert(rb, c);
        WalkerCopy { rb, collider, half, turn: Quat::IDENTITY, mass, vel: Vec3::ZERO }
    }

    /// Moves a walker out of the bodies that he touches: he can stand on a body, rides on it,
    /// is stopped by it, climbs over low pieces and is shoved by a moving one. Call it after
    /// `step` with the same number as in `set_walkers`, and before `move_box`.
    /// Returns true if the walker stands on a body.
    pub fn push_walker(&self, n: usize, w: &VoxelGrid, t: &MatTable, b: &mut Walker) -> bool {
        const SLOP: f32 = 0.005;
        let Some(copy) = self.walkers.get(n) else { return false };
        let up = b.up;
        let mut pushes: Vec<(Vec3, f32)> = Vec::new();
        let mut ride: Option<(f32, Vec3)> = None;
        let mut climb: f32 = 0.0;
        for pair in self.p.narrow_phase.contact_pairs_with(copy.collider) {
            let first = pair.collider1 == copy.collider;
            let other = if first { pair.collider2 } else { pair.collider1 };
            let Some(rb) = self.p.colliders.get(other).and_then(|c| c.parent()) else { continue };
            let rb = &self.p.bodies[rb];
            let (mut low, mut wall) = (0.0f32, Vec::new());
            for m in pair.manifolds() {
                let normal = if first { -m.data.normal } else { m.data.normal };
                for c in &m.points {
                    if c.dist > 0.015 {
                        continue;
                    }
                    let local = if first { c.local_p1 } else { c.local_p2 };
                    let sub = if first { m.subshape_pos1() } else { m.subshape_pos2() };
                    let local = sub.map_or(local, |s| s * local);
                    // Where the contact was before the step moved everything.
                    let at = b.center() + copy.turn * local;
                    let steep = normal.dot(up);
                    if steep > 0.6 {
                        // A floor lifts straight up, so nobody slides off a slope.
                        pushes.push((up, -c.dist / steep));
                        let v = rb.velocity_at_point(at);
                        if ride.is_none_or(|r| c.dist < r.0) {
                            ride = Some((c.dist, v));
                        }
                    } else {
                        low = low.max((at - b.pos).dot(up));
                        wall.push((normal, -c.dist));
                    }
                }
            }
            if steps_over(b, low) {
                climb = climb.max(low);
            } else {
                pushes.extend(wall);
            }
        }
        let mut shift = Vec3::ZERO;
        for _ in 0..4 {
            for &(normal, depth) in &pushes {
                let open = depth - SLOP - shift.dot(normal);
                if open > 0.0 {
                    shift += normal * open;
                }
            }
        }
        if climb > 0.0 {
            // At once, like the stairs in `move_box`. The next move goes onto the piece.
            shift += up * (climb + SLOP - shift.dot(up)).max(0.0);
        }
        let rides = ride.is_some() && !b.flying;
        if let (Some((_, v)), true) = (ride, rides) {
            let along = v - up * v.dot(up);
            shift += along * STEP + up * v.dot(up).min(0.0) * STEP;
            b.on_ground = true;
            let rise = b.vel.dot(up);
            b.vel += up * (rise.max(0.0) - rise);
        }
        // A body never pushes a walker into the ground; it then goes through him.
        walk::shove(w, t, b, shift.clamp_length_max(0.6));
        for &(normal, depth) in &pushes {
            let into = b.vel.dot(normal);
            if depth > 0.0 && into < 0.0 && normal != up {
                b.vel -= normal * into;
            }
        }
        rides
    }

    /// Size of the ground collider in bricks, for the speed list.
    pub fn ground_bricks(&self) -> usize {
        self.ground.bricks()
    }
}

/// Is an obstacle of this height low enough to walk onto?
fn steps_over(b: &Walker, height: f32) -> bool {
    b.on_ground && !b.flying && height > 0.0 && height <= b.step + 0.02
}

/// Half edges of a turned box, seen along the world axes.
fn turned_half(rot: Quat, half: Vec3) -> Vec3 {
    let m = Mat3::from_quat(rot);
    m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z
}
