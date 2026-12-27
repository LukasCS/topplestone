//! Bodies and ground on the round planet, where voxels are bent (docs/PLANET.md).
//!
//! rapier's own voxel shape is straight. Here voxels are joined to few boxes inside of each
//! 2 m brick, and each box becomes a convex shape with its eight true corners. The walls of a
//! bent box are flat. Floor and roof are parts of a ball, but over 2 m that is at most 1.3 cm on
//! the smallest planet and 3 mm on the large one.

use glam::{DVec3, IVec3, Vec3};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use tp_core::{BRICK_V, Brick, Change, Down, Edits, VOXEL_M, VoxelGrid, WorldInfo, WorldShape};

/// Which voxels of a brick are solid: 8 bits along x for each row, rows in the order z, y.
pub(crate) type Rows = [u8; 64];

/// Few boxes that together fill the same voxels: lowest voxel, and first voxel behind.
pub(crate) fn boxes(rows: &Rows) -> Vec<(IVec3, IVec3)> {
    let mut left = *rows;
    let mut out = Vec::new();
    for y in 0..8usize {
        for z in 0..8usize {
            while left[z + 8 * y] != 0 {
                let row = left[z + 8 * y];
                let x = row.trailing_zeros();
                let long = (row >> x).trailing_ones();
                let mask = (((1u16 << long) - 1) << x) as u8;
                let full = |left: &Rows, y: usize, z: usize| left[z + 8 * y] & mask == mask;
                let mut z1 = z + 1;
                while z1 < 8 && full(&left, y, z1) {
                    z1 += 1;
                }
                let mut y1 = y + 1;
                while y1 < 8 && (z..z1).all(|z| full(&left, y1, z)) {
                    y1 += 1;
                }
                for y in y..y1 {
                    for z in z..z1 {
                        left[z + 8 * y] &= !mask;
                    }
                }
                out.push((
                    IVec3::new(x as i32, y as i32, z as i32),
                    IVec3::new((x + long) as i32, y1 as i32, z1 as i32),
                ));
            }
        }
    }
    out
}

/// The outside of a box in two triangles for each side, corners as in `box_corners`.
const SIDES: [[u32; 3]; 12] = [
    [0, 1, 3],
    [0, 3, 2],
    [4, 6, 7],
    [4, 7, 5],
    [0, 2, 6],
    [0, 6, 4],
    [1, 5, 7],
    [1, 7, 3],
    [0, 4, 5],
    [0, 5, 1],
    [2, 3, 7],
    [2, 7, 6],
];

/// Edges and corners are round with this radius. rapier then always measures a distance between
/// two bodies that only touch. With sharp boxes that lie exactly on each other it sometimes took
/// a side wall for the side that touches, and threw the body away.
const ROUND: f32 = 0.03;

/// One bent box, from voxel `lo` up to, but not including, `hi`. Its corners are counted from
/// its own middle, because rapier works with short numbers and the planet is large.
fn hull(info: &WorldInfo, lo: IVec3, hi: IVec3, origin: Vec3) -> Option<(Pose, SharedShape)> {
    let f = info.frame(lo);
    let inset = DVec3::new(f.x.length() as f64, f.y.length() as f64, f.z.length() as f64);
    let inset = ROUND as f64 / inset.max(DVec3::splat(0.08));
    let (a, b) = (lo.as_dvec3() + inset, hi.as_dvec3() - inset);
    let corners: [Vec3; 8] = std::array::from_fn(|i| {
        let pick = |bit: usize, axis: usize| if i >> bit & 1 == 0 { a[axis] } else { b[axis] };
        info.point(DVec3::new(pick(0, 0), pick(2, 1), pick(1, 2)))
    });
    let middle = corners.iter().sum::<Vec3>() / 8.0;
    let points = corners.iter().map(|c| c - middle).collect();
    let shape = SharedShape::round_convex_mesh(points, &SIDES, ROUND)?;
    Some((Pose::from_translation(middle - origin), shape))
}

/// Voxels of a piece, brick by brick. The bricks are those of its home on the planet, so that
/// no box reaches over a seam. The keys are `(voxel + corner) >> 3`.
pub(crate) fn piece_bricks(g: &VoxelGrid) -> Option<(IVec3, BTreeMap<[i32; 3], Rows>)> {
    let WorldShape::Patch(p) = g.info().shape else { return None };
    let mut all: BTreeMap<[i32; 3], Rows> = BTreeMap::new();
    let mut last: Option<([i32; 3], Rows)> = None;
    for (v, _) in g.filled() {
        let (v, key): (IVec3, IVec3) = (v + p.corner, (v + p.corner) >> 3);
        let key = key.to_array();
        if last.as_ref().is_none_or(|l| l.0 != key) {
            if let Some((k, rows)) = last.take() {
                all.insert(k, rows);
            }
            last = Some((key, all.remove(&key).unwrap_or([0; 64])));
        }
        if let Some((_, rows)) = &mut last {
            rows[((v.z & 7) + 8 * (v.y & 7)) as usize] |= 1 << (v.x & 7);
        }
    }
    all.extend(last);
    Some((p.corner, all))
}

/// The collision shape of a piece of the planet. `None` if it is no such piece.
pub(crate) fn piece_shape(g: &VoxelGrid) -> Option<SharedShape> {
    let (corner, bricks) = piece_bricks(g)?;
    let mut all = Vec::new();
    for (key, rows) in &bricks {
        let base = IVec3::from_array(*key) * BRICK_V - corner;
        all.extend(boxes(rows).into_iter().map(|(lo, hi)| (base + lo, base + hi)));
    }
    let make = |&(lo, hi): &(IVec3, IVec3)| hull(g.info(), lo, hi, Vec3::ZERO);
    // A tower has hundreds of boxes, and all of them are needed in the step in which it breaks
    // off. The order stays the same, so the result does too.
    #[cfg(not(target_arch = "wasm32"))]
    let parts: Vec<_> = if all.len() > 64 {
        use rayon::prelude::*;
        all.par_iter().with_min_len(16).map(make).collect::<Vec<_>>().into_iter().flatten().collect()
    } else {
        all.iter().filter_map(make).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let parts: Vec<_> = all.iter().filter_map(make).collect();
    (!parts.is_empty()).then(|| SharedShape::compound(parts))
}

/// Calls `found` with the number of every brick of the planet that a ball can touch, and a few
/// more. Quick, because every body asks for each of its parts.
pub(crate) fn bricks_near(w: &VoxelGrid, at: Vec3, r: f32, mut found: impl FnMut(u32)) {
    let info = w.info();
    let WorldShape::Planet(p) = &info.shape else { return };
    let (far, low) = (at.length(), p.radius(0) as f32);
    let layer = |r: f32| ((r - low) / VOXEL_M).floor() as i32 >> 3;
    let (y0, y1) = (layer(far - r).max(0), layer(far + r).min(p.layers / BRICK_V - 1));
    if y0 > y1 || !at.is_finite() {
        return;
    }
    let mut v = info.voxel_at(at);
    v.y = v.y.clamp(0, p.layers - 1);
    let f = info.frame(v);
    let (x, z) = (f.x.length() * BRICK_V as f32, f.z.length() * BRICK_V as f32);
    // Near the eight points the lines run at an angle and lie closer together.
    let reach = |size: f32| ((r / (size * 0.8)).ceil() as i32).min(4);
    let (nx, nz) = (reach(x), reach(z));
    let wide = r + (x + z) * 0.6;
    let middle = v >> 3;
    for dz in -nz..=nz {
        for dx in -nx..=nx {
            let Some((b, _)) = p.canon_brick(middle + IVec3::new(dx, 0, dz)) else { continue };
            let c = info.point((b * BRICK_V).as_dvec3() + DVec3::new(4.0, (v.y & 7) as f64, 4.0));
            let flat = (c - at).reject_from(f.y);
            if flat.length() > wide {
                continue;
            }
            for y in y0..=y1 {
                if let Some(i) = w.brick_index(b.with_y(y)) {
                    found(i);
                }
            }
        }
    }
}

fn is_full(b: &Brick, solid: &[bool; 256]) -> bool {
    match b {
        Brick::Uniform(m) => solid[m.0 as usize],
        Brick::Dense(d) => {
            d.masks().iter().all(|&m| m == u64::MAX) && d.mats().iter().all(|&m| solid[m as usize])
        }
    }
}

/// Collision shape of one brick of the planet, and its place. `None` = nothing to touch: no
/// solid voxel, or all six neighbours are full too.
fn brick_shape(w: &VoxelGrid, index: u32, solid: &[bool; 256]) -> Option<(Vec3, SharedShape)> {
    let (at, brick) = (w.brick_pos(index), w.brick(index));
    let WorldShape::Planet(p) = &w.info().shape else { return None };
    let full = is_full(brick, solid);
    if full {
        let closed = Down::ALL.iter().all(|d| {
            p.canon_brick(at + d.step()).is_some_and(|(b, _)| is_full(w.brick_at(b), solid))
        });
        if closed {
            return None;
        }
    }
    let mut rows = [0u8; 64];
    match brick {
        _ if full => rows = [255; 64],
        Brick::Uniform(_) => return None,
        Brick::Dense(d) => {
            for (n, &m) in d.mats().iter().enumerate() {
                rows[n >> 3] |= (solid[m as usize] as u8) << (n & 7);
            }
        }
    }
    let info: &WorldInfo = w.info();
    let origin = info.center(at * BRICK_V + 4);
    let parts: Vec<_> = boxes(&rows)
        .into_iter()
        .filter_map(|(lo, hi)| hull(info, at * BRICK_V + lo, at * BRICK_V + hi, origin))
        .collect();
    (!parts.is_empty()).then(|| (origin, SharedShape::compound(parts)))
}

/// Steps until an unused brick is taken out: 2 seconds.
const QUIET: u32 = 120;
/// Bricks that may be put in ahead of time in one step.
const AHEAD_PER_STEP: usize = 24;
const OUT_AT_ONCE: usize = 32;
const OUT_EVERY: u32 = 30;

struct Seen {
    step: u32,
    collider: Option<ColliderHandle>,
}

/// The ground near live bodies: one collider for each brick, so that an edit changes only the
/// bricks beside it.
#[derive(Default)]
pub(crate) struct BentGround {
    seen: BTreeMap<u32, Seen>,
    soon: BTreeSet<u32>,
    load: BTreeSet<u32>,
}

/// The shapes of many bricks, in the same order.
fn brick_shapes(w: &VoxelGrid, bricks: &[u32], solid: &[bool; 256]) -> Vec<Option<(Vec3, SharedShape)>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        bricks.par_iter().with_min_len(24).map(|&i| brick_shape(w, i, solid)).collect()
    }
    #[cfg(target_arch = "wasm32")]
    bricks.iter().map(|&i| brick_shape(w, i, solid)).collect()
}

impl BentGround {
    /// Bricks that are followed, with or without something solid in them.
    pub fn bricks(&self) -> usize {
        self.seen.len()
    }

    pub fn clear(&mut self, p: &mut PhysicsWorld) {
        for s in std::mem::take(self).seen.into_values() {
            if let Some(c) = s.collider {
                p.remove_collider(c);
            }
        }
    }

    /// Takes over world edits: the changed bricks and the ones beside them, which can be
    /// opened or closed by the edit.
    pub fn edit(&mut self, p: &mut PhysicsWorld, w: &VoxelGrid, solid: &[bool; 256], e: &Edits, g: InteractionGroups) {
        let WorldShape::Planet(shape) = &w.info().shape else { return };
        if self.seen.is_empty() || e.changes.is_empty() {
            return;
        }
        let changed = |c: &Change| solid[c.old.0 as usize] != solid[c.new.0 as usize];
        let touched: BTreeSet<u32> = e
            .changes
            .iter()
            .filter(|c| changed(c))
            .filter_map(|c| w.brick_index_of_voxel(c.at))
            .collect();
        let mut again = BTreeSet::new();
        for i in touched {
            if self.seen.contains_key(&i) {
                again.insert(i);
            }
            for d in Down::ALL {
                let beside = shape.canon_brick(w.brick_pos(i) + d.step());
                if let Some(n) = beside.and_then(|(b, _)| w.brick_index(b))
                    // Only a full brick can have been closed.
                    && self.seen.contains_key(&n)
                    && is_full(w.brick(n), solid)
                {
                    again.insert(n);
                }
            }
        }
        // A landed tower changes hundreds of them in one step.
        let again: Vec<u32> = again.into_iter().collect();
        let shapes = brick_shapes(w, &again, solid);
        for (i, shape) in again.into_iter().zip(shapes) {
            let Some(s) = self.seen.get_mut(&i) else { continue };
            match (shape, s.collider) {
                (Some((_, shape)), Some(c)) => {
                    if let Some(c) = p.colliders.get_mut(c) {
                        c.set_shape(shape);
                    }
                }
                (None, Some(c)) => {
                    p.remove_collider(c);
                    s.collider = None;
                }
                (Some((at, shape)), None) => s.collider = Some(insert(p, at, shape, g)),
                (None, None) => {}
            }
        }
    }

    /// Notes that all bricks near a ball are needed. With `now` they come in this step.
    pub fn need(&mut self, w: &VoxelGrid, at: Vec3, r: f32, step: u32, now: bool) {
        bricks_near(w, at, r, |i| match self.seen.get_mut(&i) {
            Some(s) => s.step = step,
            None if now => {
                self.load.insert(i);
            }
            None => {
                self.soon.insert(i);
            }
        });
    }

    pub fn update(&mut self, p: &mut PhysicsWorld, w: &VoxelGrid, solid: &[bool; 256], step: u32, g: InteractionGroups) {
        let mut ahead = 0;
        for i in std::mem::take(&mut self.soon) {
            if ahead == AHEAD_PER_STEP {
                break;
            }
            if !self.load.contains(&i) {
                ahead += usize::from(!w.brick(i).is_empty());
                self.load.insert(i);
            }
        }
        // Around a tower that breaks off these are hundreds in one step.
        let load: Vec<u32> = std::mem::take(&mut self.load).into_iter().collect();
        let shapes = brick_shapes(w, &load, solid);
        for (i, shape) in load.into_iter().zip(shapes) {
            let collider = shape.map(|(at, shape)| insert(p, at, shape, g));
            self.seen.insert(i, Seen { step, collider });
        }
        if step.is_multiple_of(OUT_EVERY) {
            let mut out = 0;
            self.seen.retain(|_, s| {
                let stay = s.step + QUIET >= step || s.collider.is_some() && out >= OUT_AT_ONCE;
                if !stay && let Some(c) = s.collider {
                    p.remove_collider(c);
                    out += 1;
                }
                stay
            });
        }
    }

    /// Compares every collider with the world. For tests: number of boxes.
    #[cfg(test)]
    pub fn check(&self, p: &PhysicsWorld, w: &VoxelGrid, solid: &[bool; 256]) -> Result<usize, String> {
        let mut boxes = 0;
        for (&i, s) in &self.seen {
            let want = brick_shape(w, i, solid).map_or(0, |b| b.1.as_compound().map_or(0, |c| c.shapes().len()));
            let has = s
                .collider
                .and_then(|c| p.colliders.get(c)?.shape().as_compound())
                .map_or(0, |c| c.shapes().len());
            if want != has {
                return Err(format!("brick {}: {want} boxes in the world, {has} here", w.brick_pos(i)));
            }
            boxes += has;
        }
        Ok(boxes)
    }
}

fn insert(p: &mut PhysicsWorld, at: Vec3, shape: SharedShape, g: InteractionGroups) -> ColliderHandle {
    let c = ColliderBuilder::new(shape)
        .translation(at)
        .friction(0.8)
        .restitution(0.0)
        .collision_groups(g);
    p.insert_collider(c, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_fill_the_same_voxels() {
        let mut n = 7u32;
        for round in 0..300 {
            let mut rows = [0u8; 64];
            for r in &mut rows {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *r = match round % 3 {
                    0 => (n >> 13) as u8,
                    1 => (n >> 13 | n >> 21) as u8,
                    _ => if n >> 30 == 0 { 0x3c } else { 0xff },
                };
            }
            let mut again = [0u8; 64];
            for (lo, hi) in boxes(&rows) {
                for y in lo.y..hi.y {
                    for z in lo.z..hi.z {
                        for x in lo.x..hi.x {
                            let r = &mut again[(z + 8 * y) as usize];
                            assert_eq!(*r >> x & 1, 0, "two boxes in one voxel");
                            *r |= 1 << x;
                        }
                    }
                }
            }
            assert_eq!(rows, again);
        }
    }
}
