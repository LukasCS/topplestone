//! Loose parts: how they leave the world, live as bodies, break, and become ground again.

use crate::hands::{Held, Landed, MAX_CARRY, heart_middle};
use crate::{Event, HeartState, Sim, StepOut};
use glam::{IVec3, Vec3};
use std::collections::{HashMap, HashSet};
use tp_break::{Budget, Loose};
use tp_core::{
    BodyId, Caps, Cause, Change, Edits, Mat, Piece, VOXEL_M, VoxelGrid, leaf_bit, voxel_at,
    voxel_center, voxel_corner,
};

/// Loose parts that may hang in place while all bodies are used up.
pub const MAX_WAITING: usize = 256;
/// Steps they hang (2 seconds). Then they become rubble.
const WAIT_STEPS: u64 = 120;
/// Voxels of a part that is loud enough to frighten a creature.
const LOUD_VOXELS: u32 = 150;
/// How fast a part begins to tip over, in radians per second.
const TIP_SPIN: f32 = 0.07;
/// While pieces fall, the break rules get only this part (1 / n) of their work per tick.
const BUSY_SHARE: u32 = 3;
/// After this many voxels have become bodies in one world tick, further parts wait for the
/// next one. The first part of a tick is always taken, however large it is.
const VOXELS_PER_TICK: u32 = 8_000;
/// Floats that are remembered, and places of water below each of them.
const MAX_FLOATS: usize = 128;
const MAX_FLOAT_PLACES: usize = 64;
/// A washed up Heart is put this far from the water line, in metres. Right at the line it
/// rolls back into the sea.
const WASH_UP: f32 = 2.5;
/// How far up displaced water looks for air, in voxels.
const LIFT_WATER: i32 = 48;

struct Waiting {
    part: Loose,
    since: u64,
}

#[derive(Default)]
pub(crate) struct Pieces {
    waiting: Vec<Waiting>,
    landed: Landed,
    /// Landed parts that swim on fresh water: the places of water right below each of them.
    pub floats: Vec<Vec<IVec3>>,
    /// Step of the first edit that the break rules are still working on.
    work_since: u64,
    /// Voxels that became bodies in this world tick.
    moved: u32,
}

impl Pieces {
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    pub fn landed_at(&mut self, w: &VoxelGrid, at: IVec3) -> Option<Loose> {
        self.landed.find(w, at)
    }

    /// Takes out the waiting parts that share voxels with this new one. Returns the oldest
    /// time, so that a part that is found again does not wait for ever.
    fn replaces(&mut self, part: &Loose, now: u64) -> u64 {
        if self.waiting.is_empty() {
            return now;
        }
        let new: HashMap<IVec3, u64> = part.leaves.iter().copied().collect();
        let mut since = now;
        self.waiting.retain(|w| {
            let same = w.part.leaves.iter().any(|(l, m)| new.get(l).is_some_and(|n| n & m != 0));
            if same {
                since = since.min(w.since);
            }
            !same
        });
        since
    }
}

/// The voxels of a Heart as leaves and bits.
fn heart_leaves(at: IVec3) -> HashMap<IVec3, u64> {
    let mut out = HashMap::new();
    for v in heart_voxels(at) {
        let p = v & 3;
        *out.entry(v >> 2).or_default() |= 1 << leaf_bit(p.x, p.y, p.z);
    }
    out
}

pub(crate) fn heart_voxels(at: IVec3) -> impl Iterator<Item = IVec3> {
    (0..8).map(move |i| at + IVec3::new(i & 1, i >> 1 & 1, i >> 2))
}

fn heart_piece(origin: IVec3) -> Piece {
    let mut grid = VoxelGrid::for_voxels(IVec3::splat(2));
    grid.fill_box(IVec3::ZERO, IVec3::splat(2), Mat::HEART);
    Piece { grid, origin, burning: Vec::new(), cause: Cause::Cut }
}

impl Sim {
    /// The rules Cut, Balance and Reach for everything that changed since the last tick.
    pub(crate) fn break_rules(&mut self, out: &mut StepOut) {
        self.pieces.moved = 0;
        self.dry_floats();
        self.old_waiting(out);
        if !self.reach.busy() {
            self.pieces.work_since = self.steps.saturating_sub(crate::STEPS_PER_TICK);
        }
        let e = std::mem::take(&mut self.log.rules);
        let mut budget = Budget::from(self.cfg.caps);
        let heart = matches!(self.goal.heart, HeartState::Awake { .. }) as usize;
        if self.bodies.len() > heart {
            // The physics needs its share of the time too. What is left over is done next tick.
            budget.leaves /= BUSY_SHARE;
            budget.spans /= BUSY_SHARE;
        }
        let mood = self.quake();
        let mut parts =
            tp_break::after_edit(&self.world, &self.packs.mats, &mut self.reach, &e, budget, mood);
        if parts.is_empty() {
            return;
        }
        parts.retain(|p| !self.bell_stands(p));
        if parts.is_empty() {
            return;
        }
        self.undo.mark_fallen(self.pieces.work_since);
        let split = self.keep_heart_whole(&mut parts);
        // Large parts first: if there is no room for all, the small ones wait.
        parts.sort_by_key(|l| std::cmp::Reverse(l.count()));
        for part in parts {
            let since = self.pieces.replaces(&part, self.steps);
            if part.count() < Caps::MIN_BODY_VOXELS {
                self.crumble(&part, out);
            } else if self.has_heart(&part) || (self.bodies.has_room() && self.pieces.moved < VOXELS_PER_TICK) {
                self.to_body(&part, true, out);
            } else if self.pieces.waiting.len() < MAX_WAITING && self.steps - since < WAIT_STEPS {
                self.pieces.waiting.push(Waiting { part, since });
            } else {
                self.to_rubble(&part);
            }
        }
        if let Some(at) = split {
            self.heart_alone(at, out);
        }
    }

    /// The water below a float went away: the break rules look at it like at any part that
    /// lost its hold. They do not follow water, because that moves all the time.
    fn dry_floats(&mut self) {
        let (w, log) = (&self.world, &mut self.log);
        self.pieces.floats.retain(|places| {
            if places.iter().any(|&v| w.get(v) == Mat::WATER) {
                return true;
            }
            // As if something solid had been there. First in the list: the oldest change counts.
            let gone = places.iter().map(|&at| Change { at, old: Mat::RUBBLE, new: w.get(at) });
            log.rules.changes.splice(0..0, gone);
            false
        });
    }

    /// Remembers a landed part if it has fresh water below it, or if running water carried it
    /// and is gone already.
    fn note_float(&mut self, landed: &[Change]) {
        let (w, t) = (&self.world, &self.packs.mats);
        let below = landed.iter().map(|c| c.at + w.down_at(c.at).step());
        let mut places: Vec<IVec3> = below.clone().filter(|&v| w.get(v) == Mat::WATER).collect();
        if places.is_empty() {
            let own: HashSet<IVec3> = landed.iter().map(|c| c.at).collect();
            let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
            let holds = |v: IVec3| (t.is_solid(w.get(v)) || w.get(v) == Mat::SEA) && !own.contains(&v);
            if landed.iter().any(|c| sides.iter().any(|&s| holds(c.at + s))) {
                return;
            }
            places.extend(below.filter(|&v| w.contains(v) && w.get(v).is_air()));
        }
        if places.is_empty() {
            return;
        }
        if self.pieces.floats.len() == MAX_FLOATS {
            self.pieces.floats.remove(0);
        }
        let every = places.len().div_ceil(MAX_FLOAT_PLACES);
        self.pieces.floats.push(places.into_iter().step_by(every).collect());
    }

    /// The bell was made for quakes: its thin frame does not fall because the ground shakes.
    /// It still breaks and falls like everything else when somebody cuts it loose.
    fn bell_stands(&mut self, part: &Loose) -> bool {
        if self.goal.quake_left.is_none() || part.cause == Cause::Cut || !self.has_bell(part) {
            return false;
        }
        let same = |v| Change { at: v, old: self.world.get(v), new: self.world.get(v) };
        let all: Vec<Change> = part.voxels().map(same).collect();
        self.reach.settle(&self.world, &self.packs.mats, &all);
        true
    }

    /// Parts from earlier ticks: now there is room, or their time is over.
    fn old_waiting(&mut self, out: &mut StepOut) {
        let mut left = std::mem::take(&mut self.pieces.waiting);
        left.sort_by_key(|w| w.since);
        for w in left {
            if self.bodies.has_room() {
                if self.pieces.moved < VOXELS_PER_TICK {
                    self.to_body(&w.part, false, out);
                } else {
                    self.pieces.waiting.push(w);
                }
            } else if self.steps - w.since >= WAIT_STEPS {
                self.to_rubble(&w.part);
            } else {
                self.pieces.waiting.push(w);
            }
        }
    }

    fn has_heart(&self, part: &Loose) -> bool {
        let HeartState::Asleep { at } = self.goal.heart else { return false };
        let heart = heart_leaves(at);
        part.leaves.iter().any(|(l, m)| heart.get(l).is_some_and(|h| h & m != 0))
    }

    /// A very large part is cut on a grid, and that cut can go through the Heart. Then the
    /// Heart is left out of all parts. Returns its place in that case.
    fn keep_heart_whole(&self, parts: &mut [Loose]) -> Option<IVec3> {
        let HeartState::Asleep { at } = self.goal.heart else { return None };
        let heart = heart_leaves(at);
        let inside = |p: &Loose| -> u32 {
            p.leaves.iter().map(|(l, m)| (heart.get(l).unwrap_or(&0) & m).count_ones()).sum()
        };
        if !parts.iter().any(|p| (1..8).contains(&inside(p))) {
            return None;
        }
        for (leaf, mask) in parts.iter_mut().flat_map(|p| &mut p.leaves) {
            *mask &= !heart.get(leaf).unwrap_or(&0);
        }
        Some(at)
    }

    /// Takes the Heart out of the world as a piece of its own, still asleep.
    fn heart_alone(&mut self, at: IVec3, out: &mut StepOut) {
        let mut e = Edits::new();
        for v in heart_voxels(at) {
            e.set(&mut self.world, v, Mat::AIR);
        }
        self.log.all(&e);
        self.make_room(out);
        if let Some(id) = self.bodies.add(&self.packs.mats, heart_piece(at), Vec3::ZERO, Vec3::ZERO) {
            out.added.push(id);
            self.goal.heart = HeartState::Falling { body: id, at: IVec3::ZERO };
        }
    }

    /// Fewer than 8 voxels: only crumbs that fly and are gone.
    fn crumble(&mut self, part: &Loose, out: &mut StepOut) {
        let mut e = Edits::new();
        tp_break::take_out(&mut self.world, part, &mut e);
        self.log.not_rules(&e);
        self.crumbs(crate::edits::olds(&e.changes), out);
    }

    fn crumbs(&mut self, voxels: impl Iterator<Item = (IVec3, Mat)>, out: &mut StepOut) {
        if let Some((at, mat, voxels)) = Sim::describe(voxels) {
            out.small(Event::Broke { at, mat, voxels });
            self.goal.toppled += voxels as u64;
        }
    }

    /// Turns a loose part of the world into a body. `known`: the break rules handed it out in
    /// this tick, so they need no edits.
    fn to_body(&mut self, part: &Loose, known: bool, out: &mut StepOut) {
        let burning = tp_cells::take_fire(&mut self.cells, part.voxels());
        let mut e = Edits::new();
        let mut piece = tp_break::take_out(&mut self.world, part, &mut e);
        if known {
            self.log.not_rules(&e);
        } else {
            self.log.all(&e);
        }
        let origin = piece.origin;
        piece.burning = burning.into_iter().map(|v| v - origin).collect();
        let Some((at, mat, voxels)) = Sim::describe(crate::edits::olds(&e.changes)) else { return };
        let heart = match self.goal.heart {
            HeartState::Asleep { at } if piece.grid.get(at - origin) == Mat::HEART => Some(at),
            _ => None,
        };
        self.pieces.moved += voxels;
        if voxels < Caps::MIN_BODY_VOXELS && heart.is_none() {
            return self.crumbs(crate::edits::olds(&e.changes), out);
        }
        if heart.is_some() {
            self.make_room(out);
        }
        piece.cause = self.impact.cause_at(at, self.steps).unwrap_or(part.cause);
        let cause = piece.cause;
        let (vel, spin) = if part.cause == Cause::Balance { self.tip(part, at) } else { Default::default() };
        let Some(id) = self.bodies.add(&self.packs.mats, piece, vel, spin) else { return };
        out.added.push(id);
        self.goal.toppled += voxels as u64;
        if let Some(at) = heart {
            self.goal.heart = HeartState::Falling { body: id, at: at - origin };
        }
        if voxels >= LOUD_VOXELS {
            self.noises.push(at);
        }
        let event = Event::Loose { at, mat, voxels, cause };
        if voxels >= LOUD_VOXELS { out.events.push(event) } else { out.small(event) }
        for (at, radius, power) in self.impact.fresh_pushes(self.steps) {
            self.push_from(id, at, radius, power);
        }
    }

    /// The first small lean of a part that lost its balance, away from what it stands on.
    /// Its middle is only just outside of its foot. Without this it could stand there like a
    /// pencil on its tip, count as resting, and become ground again.
    fn tip(&self, part: &Loose, middle: Vec3) -> (Vec3, Vec3) {
        let down = self.down(middle);
        let (up, step) = (down.up(), down.step());
        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
        for v in part.voxels() {
            if self.packs.mats.is_solid(self.world.get(v + step)) {
                sum += voxel_center(v);
                n += 1.0;
            }
        }
        let arm = middle - sum / f32::max(n, 1.0);
        let level = arm - up * arm.dot(up);
        if n == 0.0 || level.length() < 0.01 {
            return Default::default();
        }
        let spin = up.cross(level.normalize()) * TIP_SPIN;
        (spin.cross(arm), spin)
    }

    /// No room for another body: the matter stays, as loose rubble that falls like sand.
    fn to_rubble(&mut self, part: &Loose) {
        let mut e = Edits::new();
        for v in part.voxels() {
            if self.packs.mats.breaks(self.world.get(v), f32::MAX) {
                e.set(&mut self.world, v, Mat::RUBBLE);
            }
        }
        self.goal.toppled += e.changes.len() as u64;
        self.log.all(&e);
    }

    /// The Heart must always get a place. The smallest other body becomes rubble.
    fn make_room(&mut self, out: &mut StepOut) {
        if self.bodies.has_room() {
            return;
        }
        let size = |id: &BodyId| self.bodies.piece(*id).map_or(0, |p| p.grid.solid_count());
        let least = self
            .bodies
            .ids()
            .filter(|&id| self.held() != Some(id) && !self.is_heart_body(id))
            .min_by_key(size);
        if let Some(id) = least {
            let (pos, rot) = self.bodies.pose(id);
            if let Some(piece) = self.remove_body(id, out) {
                self.rubble_at(&piece.grid, pos, rot);
            }
        }
    }

    pub(crate) fn is_heart_body(&self, id: BodyId) -> bool {
        matches!(self.goal.heart, HeartState::Falling { body, .. } | HeartState::Awake { body } if body == id)
    }

    /// Writes the voxels of a grid that has no body any more into the world as rubble.
    fn rubble_at(&mut self, grid: &VoxelGrid, pos: Vec3, rot: glam::Quat) {
        let mut e = Edits::new();
        for (v, m) in grid.filled() {
            let at = voxel_at(pos + rot * voxel_center(v));
            if m != Mat::HEART && !self.packs.mats.is_solid(self.world.get(at)) {
                e.set(&mut self.world, at, Mat::RUBBLE);
            }
        }
        self.log.all(&e);
    }

    /// The only place where a body is removed.
    pub(crate) fn remove_body(&mut self, id: BodyId, out: &mut StepOut) -> Option<Piece> {
        let piece = self.bodies.remove(id)?;
        out.body_gone(id);
        if self.held() == Some(id) {
            self.held = None;
        }
        self.impact.forget(id);
        Some(piece)
    }

    // ---- damage to bodies ----

    /// Changes voxels of a body. It can fall apart; each part goes on with the speed it had.
    pub(crate) fn damage_body(&mut self, id: BodyId, changes: &[Change], out: &mut StepOut) {
        let Some(piece) = self.bodies.piece(id) else { return };
        let mut grid = piece.grid.clone();
        let mut gone = 0;
        for c in changes {
            if grid.get(c.at) == c.old && c.old != c.new {
                grid.set(c.at, c.new);
                gone += c.new.is_air() as u64;
            }
        }
        self.goal.toppled += gone;
        let mut parts = tp_break::split(&grid);
        if parts.len() == 1 && (grid.solid_count() >= Caps::MIN_BODY_VOXELS || self.is_heart_body(id)) {
            if let Some(whole) = parts.pop()
                && self.bodies.set_grid(&self.packs.mats, id, whole.grid)
            {
                out.body_changed(id);
            }
            return;
        }
        let (pos, rot) = self.bodies.pose(id);
        let (vel, spin) = self.bodies.velocity(id);
        let center = self.bodies.center(id);
        let held = match self.held {
            Some(Held::Body { id: h, .. }) if h == id => self.held,
            _ => None,
        };
        let heart = match self.goal.heart {
            HeartState::Falling { body, at } if body == id => Some(at),
            _ => None,
        };
        let Some(old) = self.remove_body(id, out) else { return };
        let mut held = held;
        // The part with the Heart first, so that it gets a place.
        let holds = |p: &Piece| heart.is_some_and(|h| p.grid.get(h - p.origin) == Mat::HEART);
        parts.sort_by_key(|p| !holds(p));
        for mut p in parts {
            let place = pos + rot * voxel_corner(p.origin);
            let origin = p.origin;
            let mine = holds(&p);
            if p.grid.solid_count() < Caps::MIN_BODY_VOXELS && !mine {
                let voxels = p.grid.filled().map(|(v, m)| (voxel_at(place + rot * voxel_center(v)), m));
                let voxels: Vec<_> = voxels.collect();
                self.crumbs(voxels.into_iter(), out);
                continue;
            }
            if !self.bodies.has_room() {
                self.rubble_at(&p.grid, place, rot);
                continue;
            }
            p.burning = old
                .burning
                .iter()
                .map(|&v| v - origin)
                .filter(|&v| !p.grid.get(v).is_air())
                .collect();
            let Some(new) = self.bodies.add_at(&self.packs.mats, p, place, rot, Vec3::ZERO, spin) else {
                continue;
            };
            let at = self.bodies.center(new);
            self.bodies.set_velocity(new, vel + spin.cross(at - center), spin);
            out.added.push(new);
            if let (Some(h), true) = (heart, mine) {
                self.goal.heart = HeartState::Falling { body: new, at: h - origin };
            }
            if let Some(Held::Body { away, rot, stuck, .. }) = held.take() {
                self.held = Some(Held::Body { id: new, away, rot, stuck });
            }
        }
    }

    // ---- landing ----

    /// A resting body becomes ground (design chapter 6.6).
    pub(crate) fn land(&mut self, id: BodyId, out: &mut StepOut) {
        if self.held() == Some(id) || matches!(self.goal.heart, HeartState::Awake { body } if body == id) {
            return;
        }
        let Some(mut plan) = self.bodies.stamp(id, &self.world) else { return };
        let heart = match self.goal.heart {
            HeartState::Falling { body, .. } if body == id => self.heart_place(),
            _ => None,
        };
        let mut e = Edits::new();
        if let Some(middle) = heart {
            // A turned Heart would lose its shape. It is written as a clean cube instead.
            plan.retain(|c| c.new != Mat::HEART);
            let up = -self.world.down_at(voxel_at(middle)).step();
            let mut at = ((middle / VOXEL_M).round().as_ivec3() - 1)
                .clamp(IVec3::ZERO, self.world.size_voxels() - 2);
            while heart_voxels(at).any(|v| self.world.get(v) == Mat::BEDROCK) {
                at += up;
            }
            for v in heart_voxels(at) {
                e.set(&mut self.world, v, Mat::HEART);
            }
            self.goal.heart = HeartState::Asleep { at };
        }
        e.apply(&mut self.world, &plan);
        let mats = &self.packs.mats;
        self.reach.settle(&self.world, mats, &e.changes);
        self.log.not_rules(&e);
        self.note_float(&e.changes);
        let mats = &self.packs.mats;

        let burning: Vec<IVec3> = self.bodies.piece(id).map_or(Vec::new(), |p| {
            p.burning.iter().map(|&v| self.bodies.world_voxel(id, v)).collect()
        });
        for v in burning {
            tp_cells::ignite(&mut self.cells, &self.world, mats, v);
        }
        if self.bodies.mass(id) <= MAX_CARRY && heart.is_none() {
            self.pieces.landed.add(&e.changes);
        }
        let center = self.bodies.center(id);
        let count = self.bodies.piece(id).map_or(0, |p| p.grid.solid_count());
        self.remove_body(id, out);
        if let Some((_, mat, _)) = Sim::describe(e.changes.iter().map(|c| (c.at, c.new))) {
            out.small(Event::Landed { at: center, mat, voxels: count });
        }
        let wet: Vec<IVec3> =
            e.changes.iter().filter(|c| c.old == Mat::WATER).map(|c| c.at).collect();
        if let Some(&first) = wet.first() {
            self.lift_water(first, wet.len() as u32);
        }
    }

    /// Fresh water keeps its amount: what a landed piece pushed away comes out above it.
    fn lift_water(&mut self, from: IVec3, voxels: u32) {
        let up = -self.world.down_at(from).step();
        let place = (1..LIFT_WATER)
            .map(|k| from + up * k)
            .find(|&v| !self.packs.mats.is_solid(self.world.get(v)));
        if let Some(at) = place {
            let mut e = Edits::new();
            tp_cells::pour(&mut self.world, &self.packs.mats, at, voxels, &mut e);
            self.log.all(&e);
        }
    }

    /// A body left the world.
    pub(crate) fn lose_body(&mut self, id: BodyId, out: &mut StepOut) {
        if self.is_heart_body(id) {
            self.lose_heart(out);
        }
        self.remove_body(id, out);
    }

    // ---- the Heart as a body ----

    /// Takes the sleeping Heart out of its falling piece as an awake body of its own.
    pub(crate) fn wake_heart(&mut self, out: &mut StepOut) {
        let HeartState::Falling { body, at } = self.goal.heart else { return };
        let (pos, rot) = self.bodies.pose(body);
        let (vel, spin) = self.bodies.velocity(body);
        let place = pos + rot * heart_middle(at);
        let vel = vel + spin.cross(place - self.bodies.center(body));
        let alone = self.bodies.piece(body).is_some_and(|p| p.grid.solid_count() <= 8);
        let id = if alone {
            Some(body)
        } else {
            self.goal.heart = HeartState::None;
            let holes: Vec<Change> =
                heart_voxels(at).map(|at| Change { at, old: Mat::HEART, new: Mat::AIR }).collect();
            self.damage_body(body, &holes, out);
            self.make_room(out);
            let corner = pos + rot * voxel_corner(at);
            let mats = &self.packs.mats;
            let id = self.bodies.add_at(mats, heart_piece(IVec3::ZERO), corner, rot, vel, spin);
            out.added.extend(id);
            id
        };
        match id {
            Some(body) => {
                self.bodies.set_keep(body, true);
                self.goal.heart = HeartState::Awake { body };
                out.events.push(Event::HeartAwake { at: place });
            }
            None => self.lose_heart(out),
        }
    }

    /// A new awake Heart at the beach of the Hearth.
    pub(crate) fn heart_at_beach(&mut self, out: &mut StepOut) {
        let place = self.beach_corner();
        self.make_room(out);
        let id = self.bodies.add_at(
            &self.packs.mats,
            heart_piece(IVec3::ZERO),
            place,
            glam::Quat::IDENTITY,
            Vec3::ZERO,
            Vec3::ZERO,
        );
        if let Some(body) = id {
            self.bodies.set_keep(body, true);
            out.added.push(body);
            self.goal.heart = HeartState::Awake { body };
        }
    }

    /// Where the corner of a washed up Heart is put: on the sand, not in what was built there.
    pub(crate) fn beach_corner(&self) -> Vec3 {
        let up = self.down(self.marks.beach).up();
        let inland = self.marks.hearth - self.marks.beach;
        let inland = (inland - up * inland.dot(up)).normalize_or_zero();
        let mut middle = self.marks.beach + inland * WASH_UP + up * 0.4;
        let blocked = |p: Vec3| {
            let corner = voxel_at(p - VOXEL_M);
            heart_voxels(corner).any(|v| self.packs.mats.is_solid(self.world.get(v)))
        };
        for _ in 0..200 {
            if !blocked(middle) {
                break;
            }
            middle += up * VOXEL_M;
        }
        middle - VOXEL_M
    }
}
