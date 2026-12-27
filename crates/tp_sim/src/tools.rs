//! What the player's commands do: digging, building, fire, water, doors.

use crate::edits::olds;
use crate::{Command, DigTool, Event, Sim, StepOut, Target};
use glam::{IVec3, Quat, Vec3, Vec3Swizzles};
use tp_adventure::adventure::How;
use tp_core::{
    BlockShape, BodyId, Change, Edits, FixtureKind, Mat, NEVER_BREAKS, VOXEL_M, WorldInfo, leaf_bit,
};

/// Tools and building work up to this far from the eye, in metres.
pub const REACH_M: f32 = 12.0;
const PICK_POWER: f32 = 30.0;
/// In voxels (0.5 m).
const PICK_RADIUS: f32 = 2.0;
/// The bare hand breaks leaves, straw and moss.
const HAND_POWER: f32 = 4.5;
/// Push of the bare hand, in newton seconds, and the most speed it gives.
const HAND_PUSH: f32 = 160.0;
const HAND_SPEED: f32 = 5.0;
/// Weak bites add up for this long, in steps.
const DAMAGE_STEPS: u64 = 300;
const MAX_DAMAGE: usize = 64;
const MAX_FILL: i32 = 1024;

/// Bites into one block that were too weak to break it.
struct Damage {
    body: Option<BodyId>,
    leaf: IVec3,
    power: f32,
    step: u64,
}

#[derive(Default)]
pub(crate) struct Tools {
    damage: Vec<Damage>,
    pub show: Option<Mat>,
}

impl Tools {
    /// Adds a bite and returns the power of all fresh bites together.
    pub fn bite(&mut self, body: Option<BodyId>, leaf: IVec3, step: u64, power: f32) -> f32 {
        self.damage.retain(|d| step - d.step <= DAMAGE_STEPS);
        if let Some(d) = self.damage.iter_mut().find(|d| d.body == body && d.leaf == leaf) {
            d.power += power;
            d.step = step;
            return d.power;
        }
        if self.damage.len() == MAX_DAMAGE {
            self.damage.remove(0);
        }
        self.damage.push(Damage { body, leaf, power, step });
        power
    }

    pub fn healed(&mut self, body: Option<BodyId>, leaf: IVec3) {
        self.damage.retain(|d| d.body != body || d.leaf != leaf);
    }
}

/// The main direction of a vector as one voxel step.
fn snapped(v: Vec3) -> IVec3 {
    let a = v.abs();
    let axis = if a.x >= a.y && a.x >= a.z { 0 } else if a.y >= a.z { 1 } else { 2 };
    let mut out = IVec3::ZERO;
    out[axis] = if v[axis] < 0.0 { -1 } else { 1 };
    out
}

/// The voxels that a tool reaches around the voxel it points at. `look` and `up` are in the
/// space of the grid.
fn tool_cells(tool: DigTool, at: IVec3, normal: IVec3, look: Vec3, up: Vec3) -> Vec<IVec3> {
    match tool {
        DigTool::Hand | DigTool::Chisel => vec![at],
        DigTool::Block => {
            let corner = (at >> 2) << 2;
            (0..64).map(|b| corner + IVec3::new(b & 3, b >> 4, b >> 2 & 3)).collect()
        }
        DigTool::Pick => {
            let mut all = Vec::with_capacity(33);
            for y in -2..=2 {
                for z in -2..=2 {
                    for x in -2..=2 {
                        let o = IVec3::new(x, y, z);
                        if o.as_vec3().length() <= PICK_RADIUS + 0.01 {
                            all.push(at + o);
                        }
                    }
                }
            }
            all
        }
        DigTool::Notch => {
            let up = snapped(up);
            let level = look - up.as_vec3() * look.dot(up.as_vec3());
            // Into the side that was hit; on a floor or ceiling along the view.
            let depth = if normal != IVec3::ZERO && normal.dot(up) == 0 {
                -snapped(normal.as_vec3())
            } else {
                snapped(if level.length_squared() > 1e-4 { level } else { up.as_vec3().zxy() })
            };
            let side = up.cross(depth);
            let mut all = Vec::with_capacity(48);
            for h in 0..2 {
                for d in 0..3 {
                    for s in -4..4 {
                        all.push(at + up * h + depth * d + side * s);
                    }
                }
            }
            all
        }
    }
}

/// The point of a box of voxels that is nearest to the eye.
fn nearest_of_box(info: &WorldInfo, eye: Vec3, lo: IVec3, hi: IVec3) -> Vec3 {
    let at = info.address(eye);
    let inside = |v: glam::DVec3| v.clamp(lo.as_dvec3(), hi.as_dvec3());
    let first = info.point(inside(at));
    // On the planet the box can be counted from another face than the eye.
    if !info.is_planet() {
        return first;
    }
    let corners = info.box_corners(lo, hi);
    let middle = corners.iter().sum::<Vec3>() / 8.0;
    corners.into_iter().chain([first, middle]).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye))).unwrap_or(middle)
}

impl Sim {
    pub(crate) fn command(&mut self, c: &Command, out: &mut StepOut) {
        match c {
            Command::Move { dir, run, jump, fly } => self.wish(*dir, *run, *jump, *fly),
            Command::Look { dir } => {
                if dir.is_finite() {
                    self.look = dir.normalize_or(self.look);
                }
            }
            Command::Dig { target, normal, tool } if self.life.is_free() => {
                self.dig(*target, *normal, *tool, out);
            }
            Command::Dig { target, .. } => self.strike(*target, out),
            Command::SetVoxel { at, mat } if mat.is_air() => {
                self.dig(Target::World(*at), IVec3::ZERO, DigTool::Chisel, out);
            }
            Command::SetVoxel { at, mat } => {
                let bit = 1 << leaf_bit(at.x & 3, at.y & 3, at.z & 3);
                self.build(*at >> 2, *at >> 2, bit, *mat, out);
            }
            Command::PlaceBlock { leaf, shape, turn, mat } => {
                self.build(*leaf, *leaf, shape.mask(*turn), *mat, out);
            }
            Command::Fill { min, max, shape, turn, mat } => self.fill(*min, *max, *shape, *turn, *mat, out),
            Command::Grab => self.grab(out),
            Command::AdjustHeld { nearer, turn } => self.adjust_held(*nearer, *turn),
            Command::Drop => self.drop_held(),
            Command::Throw => self.throw_held(),
            Command::UseItem { item, at } => self.use_item(item, *at, out),
            Command::Ignite { target } => self.light(*target, out),
            Command::Pour { at } => self.bucket(*at, true, out),
            Command::Scoop { at } => self.bucket(*at, false, out),
            Command::Use { at } => self.use_fixture(*at, out),
            Command::Show { mat } => self.tools.show = *mat,
            Command::Undo => self.undo(out),
            Command::Redo => self.redo(out),
            Command::RingBell => self.ring_bell(out),
            Command::Power { power } => self.use_power(*power, out),
            Command::SetMode { mode } => self.set_mode(*mode, out),
            Command::Life(c) => self.life_command(c, out),
            Command::Machine(c) => self.machine_command(c, out),
            Command::Script { pack, on } => self.mods.host.set_on(pack, *on),
            Command::Spawn { creature, at } => {
                if self.packs.creature(creature).is_none() {
                    out.say(&format!("There is no creature named {creature}."));
                } else if !at.is_finite() || !self.add_beast(creature, *at) {
                    out.say("There is no room for another creature.");
                }
            }
            Command::Teleport { feet } => self.teleport(*feet, out),
        }
    }

    pub(crate) fn in_reach(&self, at: Vec3, out: &mut StepOut) -> bool {
        let ok = at.distance(self.player.eye()) <= REACH_M;
        if !ok {
            out.say("That is too far away.");
        }
        ok
    }

    // ---- digging ----

    fn dig(&mut self, target: Target, normal: IVec3, tool: DigTool, out: &mut StepOut) {
        match target {
            Target::Beast(number) => self.hit_beast(number, out),
            Target::Critter(_) => {
                self.strike_critter(out);
            }
            Target::World(at) => self.dig_world(at, normal, tool, out),
            Target::Body(id, at) => self.dig_body(id, at, normal, tool, out),
        }
    }

    /// The power of this blow. Weak bites of the pick add up.
    fn power(&mut self, tool: DigTool, body: Option<BodyId>, at: IVec3) -> f32 {
        match tool {
            DigTool::Hand => HAND_POWER,
            DigTool::Pick | DigTool::Notch => self.tools.bite(body, at >> 2, self.steps, PICK_POWER),
            DigTool::Block | DigTool::Chisel => f32::MAX,
        }
    }

    fn dig_world(&mut self, at: IVec3, normal: IVec3, tool: DigTool, out: &mut StepOut) {
        let info = *self.world.info();
        let place = info.center(at);
        if !self.in_reach(place, out) {
            return;
        }
        let mat = self.world.get(at);
        if mat == Mat::HEART {
            out.events.push(Event::HeartHit { at: place });
        }
        if !self.packs.mats.is_solid(mat) {
            return;
        }
        if self.take_down_station(at, out) {
            return;
        }
        let power = self.power(tool, None, at);
        let look = crate::along_grid(&info, at, self.look);
        let mut e = Edits::new();
        for v in tool_cells(tool, at, normal, look, Vec3::Y) {
            if self.packs.mats.breaks(self.world.get(v), power) {
                e.set(&mut self.world, v, Mat::AIR);
            }
        }
        self.dug(e, at, mat, out);
    }

    /// The end of every blow against the world.
    pub(crate) fn dug(&mut self, e: Edits, at: IVec3, mat: Mat, out: &mut StepOut) {
        let place = self.world.info().center(at);
        let Some((middle, most, voxels)) = self.describe(olds(&e.changes)) else {
            return out.small(Event::Hit { at: place, mat, energy: 0.0 });
        };
        if self.world.get(at).is_air() {
            self.tools.healed(None, at >> 2);
        }
        out.small(Event::Broke { at: middle, mat: most, voxels });
        self.goal.toppled += voxels as u64;
        self.collect(How::Tool, &e.changes, place);
        self.log.all(&e);
        self.remember(e);
    }

    fn dig_body(&mut self, id: BodyId, at: IVec3, normal: IVec3, tool: DigTool, out: &mut StepOut) {
        let place = self.body_point(id, at);
        let Some(mat) = self.bodies.piece(id).map(|p| p.grid.get(at)) else { return };
        if mat.is_air() || !self.in_reach(place, out) {
            return;
        }
        if mat == Mat::HEART {
            out.events.push(Event::HeartHit { at: place });
        }
        if tool == DigTool::Hand && !self.is_sleeping_heart(id) {
            let speed = (HAND_PUSH / self.bodies.mass(id).max(1.0)).min(HAND_SPEED);
            self.bodies.push(id, place, self.look * speed * self.bodies.mass(id));
        }
        let power = self.power(tool, Some(id), at);
        let (back, up) = (self.bodies.pose(id).1.inverse(), self.world.info().up_at(place));
        let Some(piece) = self.bodies.piece(id) else { return };
        let inside = |d: Vec3| crate::along_grid(piece.grid.info(), at, back * d);
        let changes: Vec<Change> = tool_cells(tool, at, normal, inside(self.look), inside(up))
            .into_iter()
            .map(|v| Change { at: v, old: piece.grid.get(v), new: Mat::AIR })
            .filter(|c| self.packs.mats.breaks(c.old, power))
            .collect();
        self.dug_body(id, at, &changes, mat, out);
    }

    /// The end of every blow against a loose piece.
    pub(crate) fn dug_body(&mut self, id: BodyId, at: IVec3, changes: &[Change], mat: Mat, out: &mut StepOut) {
        let place = self.body_point(id, at);
        let Some((_, most, voxels)) = self.describe(olds(changes)) else {
            return out.small(Event::Hit { at: place, mat, energy: 0.0 });
        };
        self.tools.healed(Some(id), at >> 2);
        out.small(Event::Broke { at: place, mat: most, voxels });
        self.collect(How::Tool, changes, place);
        self.damage_body(id, changes, out);
    }

    // ---- building ----

    fn fill(&mut self, a: IVec3, b: IVec3, shape: BlockShape, turn: u8, mat: Mat, out: &mut StepOut) {
        let (lo, hi) = (a.min(b), a.max(b));
        let size = hi.saturating_sub(lo).max(IVec3::ZERO).min(IVec3::splat(32)) + 1;
        if size.max_element() > 32 || size.element_product() > MAX_FILL {
            return out.say("That is too much for one stroke: at most 32 by 32 blocks.");
        }
        self.build(lo, hi, shape.mask(turn), mat, out);
    }

    /// Puts `mask` into every block of a box. Fills air and water, never solids.
    fn build(&mut self, lo: IVec3, hi: IVec3, mask: u64, mat: Mat, out: &mut StepOut) {
        let t = &self.packs.mats;
        if !t.is_solid(mat) || t.toughness(mat) == NEVER_BREAKS {
            return;
        }
        let eye = self.player.eye();
        let info = *self.world.info();
        if !self.in_reach(nearest_of_box(&info, eye, lo * 4, hi * 4 + 4), out) {
            return;
        }
        let (mut e, mut in_the_way) = (Edits::new(), false);
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let corner = IVec3::new(x, y, z) * 4;
                    let voxels = || {
                        (0..64)
                            .filter(|b| mask >> b & 1 == 1)
                            .map(move |b| corner + IVec3::new(b & 3, b >> 4, b >> 2 & 3))
                    };
                    let near = info.center(corner + 2).distance(self.player.center()) < 3.0;
                    if near && voxels().any(|v| self.is_in_player(v)) {
                        in_the_way = true;
                        continue;
                    }
                    for v in voxels() {
                        if !t.is_solid(self.world.get(v)) {
                            e.set(&mut self.world, v, mat);
                        }
                    }
                }
            }
        }
        if e.is_empty() {
            if in_the_way {
                out.say("You are standing there.");
            }
            return;
        }
        if !self.pay_for(&e.changes, mat) {
            // Not enough in the bag: nothing was built.
            e.undo(&mut self.world, &mut Edits::new());
            return out.say("You do not have enough of that. Dig some or make some.");
        }
        let new = e.changes.iter().map(|c| (c.at, c.new));
        if let Some((at, mat, voxels)) = self.describe(new) {
            out.events.push(Event::Placed { at, mat, voxels });
        }
        self.has_built(&e.changes);
        self.log.all(&e);
        self.remember(e);
    }

    /// Would this voxel of the world be inside of the player?
    pub(crate) fn is_in_player(&self, v: IVec3) -> bool {
        let info = self.world.info();
        let p = &self.player;
        // Seen from the feet, in metres along his own axes.
        let d = info.center(v) - p.pos;
        let [x, z] = tp_core::sides_of(p.up);
        let (half, own) = (VOXEL_M * 0.5, p.width * 0.5);
        let h = d.dot(p.up);
        d.dot(x).abs() < half + own - 0.01
            && d.dot(z).abs() < half + own - 0.01
            && h > 0.01 - half
            && h < p.height + half - 0.01
    }

    // ---- fire, water, doors ----

    fn light(&mut self, target: Target, out: &mut StepOut) {
        if !self.life.has_fire() {
            return out.say("Light a torch first.");
        }
        let mats = &self.packs.mats;
        match target {
            Target::Beast(number) => self.hit_beast(number, out),
            Target::Critter(_) => {}
            Target::World(at) => {
                let place = self.world.info().center(at);
                if !self.in_reach(place, out) {
                    return;
                }
                let mats = &self.packs.mats;
                // The voxel and its neighbours, so that one touch is enough for a real fire.
                let hit = tp_cells::ignite(&mut self.cells, &self.world, mats, at);
                let more = tp_cells::ignite_ball(&mut self.cells, &self.world, mats, place, VOXEL_M * 1.1);
                if hit || more > 0 {
                    out.events.push(Event::FireStarted { at: place });
                }
            }
            Target::Body(id, at) => {
                let Some(piece) = self.bodies.piece(id) else { return };
                let burns = mats.get(piece.grid.get(at)).burn.is_some() && !piece.burning.contains(&at);
                let place = self.body_point(id, at);
                if burns
                    && self.in_reach(place, out)
                    && let Some(fire) = self.bodies.piece_mut_burning(id)
                {
                    fire.push(at);
                    out.events.push(Event::FireStarted { at: place });
                }
            }
        }
    }

    fn bucket(&mut self, at: IVec3, pour: bool, out: &mut StepOut) {
        let place = self.world.info().center(at);
        if !self.in_reach(place, out) {
            return;
        }
        let (mats, mut e) = (&self.packs.mats, Edits::new());
        let voxels = tp_cells::BUCKET_VOXELS;
        let n = if pour {
            tp_cells::pour(&mut self.world, mats, at, voxels, &mut e)
        } else {
            tp_cells::scoop(&mut self.world, mats, at, voxels, &mut e)
        };
        if n > 0 {
            out.events.push(Event::Splash { at: place });
        }
        self.log.all(&e);
    }

    fn use_fixture(&mut self, at: IVec3, out: &mut StepOut) {
        let place = self.world.info().center(at);
        let Some(i) = self.fixtures.iter().position(|f| f.owns(&self.world, at)) else {
            if place.distance(self.player.eye()) <= REACH_M {
                self.mods_used(at, place);
            }
            return;
        };
        if !self.in_reach(place, out) || !self.switch(i, out) {
            return;
        }
        if self.fixtures[i].kind == FixtureKind::Lever {
            for n in self.fixtures[i].links.clone() {
                if (n as usize) < self.fixtures.len() && n as usize != i {
                    self.switch(n as usize, out);
                }
            }
        }
        let gives = std::mem::take(&mut self.fixtures[i].gives);
        if !gives.is_empty() {
            for item in &gives {
                if !self.got.contains(item) {
                    self.got.push(item.clone());
                }
            }
            self.found(&gives);
            out.events.push(Event::Got { items: gives });
        }
    }

    /// Opens or shuts one fixture.
    fn switch(&mut self, i: usize, out: &mut StepOut) -> bool {
        let f = &mut self.fixtures[i];
        let Some(plan) = f.plan_use(&self.world) else {
            out.say(if f.works(&self.world) { "Something is in the way." } else { "It is broken." });
            return false;
        };
        let mut e = Edits::new();
        e.apply(&mut self.world, &plan);
        f.open ^= true;
        out.events.push(Event::Used { fixture: i as u32, open: f.open });
        self.log.all(&e);
        true
    }

    pub(crate) fn teleport(&mut self, feet: Vec3, out: &mut StepOut) {
        if !feet.is_finite() {
            return;
        }
        let way = feet - self.player.pos;
        self.player.pos = feet;
        self.player.up = self.world.info().up_at(feet);
        self.powers.rope = None;
        self.player.vel = Vec3::ZERO;
        if let Some(id) = self.held() {
            let (pos, rot): (Vec3, Quat) = self.bodies.pose(id);
            self.bodies.set_pose(id, pos + way, rot);
        }
        out.events.push(Event::Jumped);
    }
}
