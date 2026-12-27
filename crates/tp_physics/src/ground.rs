//! The part of the world that bodies can touch, as one voxel collider.
//!
//! Only bricks near live bodies are in it. One collider for all bricks has no seams, so
//! nothing has to be joined and bodies do not catch on inner edges.

use crate::bent::BentGround;
use crate::body::rows_of;
use glam::{IVec3, Vec3};
use rapier3d::prelude::*;
use tp_core::{BRICK_V, Brick, Change, Edits, VOXEL_M, VoxelGrid, WorldInfo};

/// Steps until an unused brick is taken out: 2 seconds.
const QUIET: u32 = 120;
/// Bricks that may be put in ahead of time in one step. Bricks that a body can touch now
/// are always put in at once.
const AHEAD_PER_STEP: usize = 24;
/// Unused bricks are taken out in groups: this many at most, once in this many steps.
const OUT_AT_ONCE: usize = 32;
const OUT_EVERY: u32 = 30;

#[derive(Default)]
pub(crate) struct Ground {
    /// The ground of the planet. Then nothing else in here is used.
    pub bent: BentGround,
    groups: InteractionGroups,
    /// The planet that `bent` belongs to.
    world: Option<WorldInfo>,
    pub collider: Option<ColliderHandle>,
    /// Per world brick: the last step that needed it, 0 = not in the collider.
    seen: Vec<u32>,
    /// Bricks in the collider, in the order they were put in.
    inside: Vec<u32>,
    /// Bricks that will be needed soon.
    soon: Vec<u32>,
}

/// Ground without any brick. Two voxels just outside the world, at opposite corners, are
/// always there: a shape without voxels is not allowed, and parry numbers its contacts by the
/// box around all voxels. With a fixed box these numbers stay the same when bricks come and
/// go. The box must also stay below 2^31 voxels, or the numbers run over.
fn empty(size: IVec3) -> Voxels {
    let mut s = Voxels::new(Vec3::splat(VOXEL_M), &[IVec3::splat(-12)]);
    s.set_voxel(size + 11, true);
    s
}

/// The collision shape of a grid. All shape building of bodies goes through here.
///
/// The voxels go in one by one on purpose: `Voxels::new` with a list walks over a hash map
/// with a random order, and then two equal runs would give different results.
pub(crate) fn shape_for(g: &VoxelGrid) -> SharedShape {
    if let Some(bent) = crate::bent::piece_shape(g) {
        return bent;
    }
    let mut out: Option<Voxels> = None;
    for (v, _) in g.filled() {
        match &mut out {
            Some(s) => {
                s.set_voxel(v, true);
            }
            None => out = Some(Voxels::new(Vec3::splat(VOXEL_M), &[v])),
        }
    }
    SharedShape::new(out.unwrap_or_else(|| empty(IVec3::ZERO)))
}

/// Changes the shape of a body from one grid to another. If both have the same size, only the
/// voxels that differ are written: a hit breaks a few out of thousands.
pub(crate) fn change_shape(c: &mut Collider, old: &VoxelGrid, new: &VoxelGrid) {
    if old.info() == new.info()
        && let Some(s) = c.shape_mut().as_voxels_mut()
    {
        for i in 0..new.brick_count() {
            let (a, b) = (rows_of(old.brick(i)), rows_of(new.brick(i)));
            for n in (0..64).filter(|&n| a[n] != b[n]) {
                let row = new.brick_pos(i) * BRICK_V + IVec3::new(0, n as i32 >> 3, n as i32 & 7);
                for x in (0..8).filter(|x| (a[n] ^ b[n]) >> x & 1 == 1) {
                    s.set_voxel(row + IVec3::new(x, 0, 0), b[n] >> x & 1 == 1);
                }
            }
        }
        return;
    }
    c.set_shape(shape_for(new));
}

fn shape(colliders: &mut ColliderSet, handle: ColliderHandle) -> Option<&mut Voxels> {
    colliders.get_mut(handle)?.shape_mut().as_voxels_mut()
}

impl Ground {
    /// Number of bricks in the collider.
    pub fn bricks(&self) -> usize {
        self.inside.len() + self.bent.bricks()
    }

    /// Starts from nothing if there is no collider yet or the world has another size.
    pub fn prepare(&mut self, p: &mut PhysicsWorld, w: &VoxelGrid, groups: InteractionGroups) {
        if w.info().is_planet() {
            if self.world != Some(*w.info()) {
                self.bent.clear(p);
                if let Some(old) = self.collider.take() {
                    p.remove_collider(old);
                }
                *self = Ground { groups, world: Some(*w.info()), ..Ground::default() };
            }
            return;
        }
        if self.world.take().is_some() {
            self.bent.clear(p);
        }
        if self.collider.is_some() && self.seen.len() == w.brick_count() as usize {
            return;
        }
        if let Some(old) = self.collider.take() {
            p.remove_collider(old);
        }
        let c = ColliderBuilder::new(SharedShape::new(empty(w.size_voxels())))
            .friction(0.8)
            .restitution(0.0)
            .collision_groups(groups);
        *self = Ground {
            collider: Some(p.insert_collider(c, None)),
            seen: vec![0; w.brick_count() as usize],
            ..Ground::default()
        };
    }

    /// Takes over world edits in the bricks that are in the collider.
    pub fn edit(&mut self, p: &mut PhysicsWorld, w: &VoxelGrid, solid: &[bool; 256], e: &Edits) {
        if w.info().is_planet() {
            return self.bent.edit(p, w, solid, e, self.groups);
        }
        let changed = |c: &Change| solid[c.old.0 as usize] != solid[c.new.0 as usize];
        let known = |b: &u32| self.seen.get(*b as usize).is_some_and(|&s| s != 0);
        // Asking for the shape makes rapier look at all contacts again. So only if it must be.
        if !e.bricks.iter().any(known) || !e.changes.iter().any(changed) {
            return;
        }
        let Some(s) = self.collider.and_then(|h| shape(&mut p.colliders, h)) else { return };
        for c in &e.changes {
            let Some(b) = w.brick_index_of_voxel(c.at).filter(|_| changed(c)) else { continue };
            if self.seen[b as usize] != 0 {
                // The world and not the list decides: one voxel can be listed more than once.
                s.set_voxel(c.at, solid[w.get(c.at).0 as usize]);
            }
        }
    }

    /// Notes that all bricks in a box of the world (metres) are needed. With `now` they go
    /// into the collider in this step.
    pub fn need(&mut self, w: &VoxelGrid, lo: Vec3, hi: Vec3, step: u32, now: bool, load: &mut Vec<u32>) {
        const M: f32 = BRICK_V as f32 * VOXEL_M;
        let a = (lo / M).floor().as_ivec3().max(IVec3::ZERO);
        let b = (hi / M).floor().as_ivec3().min(w.size_bricks() - 1);
        for y in a.y..=b.y {
            for z in a.z..=b.z {
                for x in a.x..=b.x {
                    let Some(i) = w.brick_index(IVec3::new(x, y, z)) else { continue };
                    let seen = &mut self.seen[i as usize];
                    if *seen != 0 {
                        *seen = step;
                    } else if now {
                        *seen = step;
                        load.push(i);
                    } else {
                        self.soon.push(i);
                    }
                }
            }
        }
    }

    /// Puts bricks into the collider and takes old ones out.
    pub fn update(
        &mut self,
        p: &mut PhysicsWorld,
        w: &VoxelGrid,
        solid: &[bool; 256],
        step: u32,
        load: &mut Vec<u32>,
    ) {
        if w.info().is_planet() {
            return self.bent.update(p, w, solid, step, self.groups);
        }
        let mut ahead = 0;
        for i in std::mem::take(&mut self.soon) {
            if ahead == AHEAD_PER_STEP {
                break;
            }
            if self.seen[i as usize] == 0 {
                self.seen[i as usize] = step;
                load.push(i);
                ahead += usize::from(!w.brick(i).is_empty());
            }
        }
        let has_solid = |i: u32| match w.brick(i) {
            Brick::Uniform(m) => solid[m.0 as usize],
            Brick::Dense(_) => true,
        };
        // Every change of the shape makes rapier look at all contacts of the ground again.
        // So old bricks go out in groups, and not a few in every step.
        let mut old = Vec::new();
        if step.is_multiple_of(OUT_EVERY) {
            let seen = &mut self.seen;
            self.inside.retain(|&i| {
                let stay = seen[i as usize] + QUIET >= step || has_solid(i) && old.len() >= OUT_AT_ONCE;
                if !stay {
                    seen[i as usize] = 0;
                    if has_solid(i) {
                        old.push(i);
                    }
                }
                stay
            });
        }
        self.inside.extend_from_slice(load);
        if old.is_empty() && !load.iter().any(|&i| has_solid(i)) {
            load.clear();
            return;
        }
        let Some(s) = self.collider.and_then(|h| shape(&mut p.colliders, h)) else { return };
        let list = old.iter().map(|&i| (i, false)).chain(load.drain(..).map(|i| (i, true)));
        for (i, put) in list.filter(|&(i, _)| has_solid(i)) {
            let (corner, brick) = (w.brick_pos(i) * BRICK_V, w.brick(i));
            for n in 0..512 {
                let v = corner + IVec3::new(n & 7, n >> 6, n >> 3 & 7);
                if solid[brick.get(v).0 as usize] {
                    s.set_voxel(v, put);
                }
            }
        }
    }

    /// Compares every voxel of the collider with the world. For tests.
    #[cfg(test)]
    pub fn check(&self, p: &PhysicsWorld, w: &VoxelGrid, solid: &[bool; 256]) -> Result<u32, String> {
        if w.info().is_planet() {
            return self.bent.check(p, w, solid).map(|n| n as u32);
        }
        let Some(s) = self.collider.and_then(|h| p.colliders.get(h)) else { return Ok(0) };
        let s = s.shape().as_voxels().ok_or("no voxels")?;
        let mut n = 0;
        for i in 0..w.brick_count() {
            let corner = w.brick_pos(i) * BRICK_V;
            for k in 0..512 {
                let v = corner + IVec3::new(k & 7, k >> 6, k >> 3 & 7);
                let want = self.seen[i as usize] != 0 && solid[w.get(v).0 as usize];
                let has = s.voxel_state(v).is_some_and(|x| !x.is_empty());
                if want != has {
                    return Err(format!("voxel {v}: world {want}, collider {has}"));
                }
                n += has as u32;
            }
        }
        Ok(n)
    }
}
