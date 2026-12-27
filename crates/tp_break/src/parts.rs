//! Loose parts: finding connected parts, keeping them small enough, taking them out.

use crate::Loose;
use crate::bits::{cross, each, fill, voxel};
use crate::leafmap::LeafMap;
use crate::near::Near;
use glam::IVec3;
use std::collections::BTreeMap;
use tp_core::{
    Brick, Caps, Cause, Change, Edits, Mat, Patch, Piece, Turn, VoxelGrid, WorldInfo, WorldShape,
    voxel_in_brick,
};

pub type Leaves = Vec<(IVec3, u64)>;

fn order(a: IVec3) -> (i32, i32, i32) {
    (a.y, a.z, a.x)
}

fn count(set: &[(IVec3, u64)]) -> u32 {
    set.iter().map(|l| l.1.count_ones()).sum()
}

/// Box around the voxels: first voxel and one past the last.
fn bounds(set: impl Iterator<Item = (IVec3, u64)>) -> (IVec3, IVec3) {
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    for (leaf, mask) in set {
        for axis in 0..3 {
            for i in 0..4 {
                if mask & crate::bits::plane(axis, i) != 0 {
                    lo[axis] = lo[axis].min(leaf[axis] * 4 + i);
                    hi[axis] = hi[axis].max(leaf[axis] * 4 + i + 1);
                }
            }
        }
    }
    (lo, hi)
}

/// The leaves of a part in the straight counting that a piece of its own would have, each with
/// the turn from its own directions into that counting. On the island nothing changes. `None`
/// = the part goes around so much of the planet that no single piece can hold it.
struct Laid {
    /// Only for parts of the planet.
    patch: Option<Patch>,
    size: IVec3,
    at: Vec<(IVec3, Turn)>,
}

fn lay(info: &WorldInfo, set: &[(IVec3, u64)]) -> Option<Laid> {
    let WorldShape::Planet(planet) = &info.shape else {
        let at = set.iter().map(|l| (l.0, Turn::NONE)).collect();
        return Some(Laid { patch: None, size: IVec3::ZERO, at });
    };
    let (patch, size) = planet.patch_around(set.iter().map(|l| l.0))?;
    let place = |leaf: IVec3| patch.from_home(leaf * 4).map(|(v, turn)| (v >> 2, turn));
    let at = set.iter().map(|l| place(l.0)).collect::<Option<Vec<_>>>()?;
    Some(Laid { patch: Some(patch), size: size.as_ivec3(), at })
}

/// Splits a set of voxels into parts that are connected through faces.
/// Each leaf may appear once in the set. The result does not depend on the order of the set.
pub fn connected(mut set: Leaves, near: Near) -> Vec<Leaves> {
    set.retain(|l| l.1 != 0);
    set.sort_unstable_by_key(|l| order(l.0));
    let Some(first) = set.first() else { return Vec::new() };
    let (lo, hi) = set.iter().fold((first.0, first.0), |b, l| (b.0.min(l.0), b.1.max(l.0)));
    let mut left = LeafMap::new(lo, hi + 1);
    for &(leaf, mask) in &set {
        left.add(leaf, mask);
    }
    let mut out = Vec::new();
    let mut todo = Vec::new();
    for &(leaf, _) in &set {
        loop {
            let here = left.get(leaf);
            if here == 0 {
                break;
            }
            let mut part: BTreeMap<(i32, i32, i32), (IVec3, u64)> = BTreeMap::new();
            todo.push((leaf, here & here.wrapping_neg()));
            while let Some((at, bits)) = todo.pop() {
                let within = left.get(at);
                let v = fill(bits, within);
                if v == 0 {
                    continue;
                }
                left.set(at, within & !v);
                part.entry(order(at)).or_insert((at, 0)).1 |= v;
                for d in 0..6 {
                    if cross(v, d) == 0 {
                        continue;
                    }
                    let (to, out) = near.cross(at, v, d);
                    let next = out & left.get(to);
                    if next != 0 {
                        todo.push((to, next));
                    }
                }
            }
            out.push(part.into_values().collect());
        }
    }
    out
}

/// Connected parts, none of them too large for a body: more than 32,768 voxels are cut on
/// the 8 m grid, more than 128 voxels in length are cut in two.
pub fn body_parts(set: Leaves, info: &WorldInfo) -> Vec<Leaves> {
    let near = Near::of(info);
    let mut out = Vec::new();
    let mut todo = connected(set, near);
    todo.reverse();
    while let Some(part) = todo.pop() {
        let laid = if count(&part) > Caps::MAX_BODY_VOXELS { None } else { lay(info, &part) };
        let halves: Vec<Leaves> = if let Some(laid) = laid {
            let there = part.iter().zip(&laid.at).map(|(l, (at, turn))| (*at, turn.mask(l.1)));
            let (lo, hi) = bounds(there);
            let size = hi - lo;
            if size.max_element() <= Caps::MAX_BODY_AXIS {
                out.push(part);
                continue;
            }
            let axis = (0..3).max_by_key(|&a| size[a]).unwrap_or(1);
            let middle = lo[axis] + size[axis] / 2;
            let (mut low, mut high) = (Leaves::new(), Leaves::new());
            for ((leaf, mask), (at, turn)) in part.into_iter().zip(laid.at) {
                let below = (0..4)
                    .filter(|i| at[axis] * 4 + i < middle)
                    .fold(0, |m, i| m | crate::bits::plane(axis, i));
                let below = turn.back().mask(below);
                low.push((leaf, mask & below));
                high.push((leaf, mask & !below));
            }
            vec![low, high]
        } else {
            let mut chunks: BTreeMap<(i32, i32, i32), Leaves> = BTreeMap::new();
            for l in part {
                chunks.entry(order(l.0 >> 3)).or_default().push(l);
            }
            chunks.into_values().collect()
        };
        let mut parts: Vec<Leaves> = halves.into_iter().flat_map(|h| connected(h, near)).collect();
        parts.reverse();
        todo.extend(parts);
    }
    out
}

pub fn to_loose(set: Leaves, info: &WorldInfo, cause: Cause) -> impl Iterator<Item = Loose> {
    body_parts(set, info).into_iter().map(move |leaves| Loose { leaves, cause })
}

/// The 64 materials of a leaf, in the bit order of `VoxelGrid::leaf_mask`.
fn mats_of(g: &VoxelGrid, leaf: IVec3) -> [u8; 64] {
    match g.brick_at(leaf >> 1) {
        Brick::Uniform(m) => [m.0; 64],
        Brick::Dense(d) => {
            let first = voxel_in_brick(leaf * 4);
            std::array::from_fn(|b| d.mats()[first + (b & 3) + 8 * (b >> 2 & 3) + 64 * (b >> 4)])
        }
    }
}

/// Copies voxels into a new grid. On the island it is tight. A piece of the planet starts at a
/// whole leaf and keeps its bent shape.
fn copy(g: &VoxelGrid, set: &Leaves) -> (VoxelGrid, IVec3) {
    let nothing = || (VoxelGrid::for_voxels(IVec3::ONE), IVec3::ZERO);
    if set.is_empty() {
        return nothing();
    }
    let Some(laid) = lay(g.info(), set) else { return nothing() };
    let (mut grid, origin, lo) = match (laid.patch, g.info().shape) {
        (Some(patch), _) => {
            let grid = VoxelGrid::patch(patch, ((laid.size + 1) / 2).as_uvec3());
            (grid, patch.planet.atlas(patch.face as usize, patch.corner), IVec3::ZERO)
        }
        (None, WorldShape::Patch(p)) => {
            let (lo, hi) = bounds(set.iter().copied());
            let lo = lo & -4;
            let size: IVec3 = (hi - lo + 7) >> 3;
            (VoxelGrid::patch(Patch { corner: p.corner + lo, ..p }, size.as_uvec3()), lo, lo)
        }
        _ => {
            let (lo, hi) = bounds(set.iter().copied());
            (VoxelGrid::for_voxels(hi - lo), lo, lo)
        }
    };
    let mut bricks: Vec<Option<Box<[u8; 512]>>> = vec![None; grid.brick_count() as usize];
    let size = grid.size_bricks();
    for (&(leaf, mask), &(at, turn)) in set.iter().zip(&laid.at) {
        let mats = mats_of(g, leaf);
        let corner = at * 4 - lo;
        for b in each(mask) {
            let p = IVec3::new(b as i32 & 3, b as i32 >> 4, b as i32 >> 2 & 3);
            let to = corner + turn.inside(p, 4);
            let n: IVec3 = to >> 3;
            let i = (n.x + size.x * (n.z + size.z * n.y)) as usize;
            bricks[i].get_or_insert_with(|| Box::new([0; 512]))[voxel_in_brick(to)] = mats[b as usize];
        }
    }
    for (i, mats) in bricks.into_iter().enumerate() {
        if let Some(mats) = mats {
            grid.set_brick(i as u32, Brick::from_mats(&mats));
        }
    }
    (grid, origin)
}

pub fn take_out(w: &mut VoxelGrid, l: &Loose, e: &mut Edits) -> Piece {
    // Water can have come in, or something else has taken the voxel away.
    let is_there = |m: u8| !matches!(Mat(m), Mat::AIR | Mat::SEA | Mat::WATER);
    let mut set: Leaves = l.leaves.clone();
    for (leaf, mask) in &mut set {
        let mats = mats_of(w, *leaf);
        *mask = each(*mask).filter(|&b| is_there(mats[b as usize])).fold(0, |m, b| m | 1 << b);
    }
    set.retain(|l| l.1 != 0);
    let (grid, origin) = copy(w, &set);
    // Whole bricks at once: a tower has 30,000 voxels.
    e.changes.reserve(count(&set) as usize);
    set.sort_by_key(|l| order(l.0 >> 1));
    for leaves in set.chunk_by(|a, b| a.0 >> 1 == b.0 >> 1) {
        let Some(i) = w.brick_index(leaves[0].0 >> 1) else { continue };
        let mut mats = w.brick(i).to_mats();
        for &(leaf, mask) in leaves {
            for b in each(mask) {
                let at = voxel(leaf, b);
                let m = std::mem::take(&mut mats[voxel_in_brick(at)]);
                e.changes.push(Change { at, old: Mat(m), new: Mat::AIR });
            }
        }
        w.set_brick(i, Brick::from_mats(&mats));
        e.bricks.insert(i);
    }
    Piece { grid, origin, burning: Vec::new(), cause: l.cause }
}

pub fn split(g: &VoxelGrid) -> Vec<Piece> {
    let mut all = Leaves::new();
    for i in (0..g.brick_count()).filter(|&i| !g.brick(i).is_empty()) {
        let corner = g.brick_pos(i) * 2;
        for (n, mask) in g.brick(i).masks().into_iter().enumerate() {
            let n = n as i32;
            all.push((corner + IVec3::new(n & 1, n >> 2, n >> 1 & 1), mask));
        }
    }
    let mut parts = body_parts(all, g.info());
    if parts.len() == 1 {
        return vec![Piece {
            grid: g.clone(),
            origin: IVec3::ZERO,
            burning: Vec::new(),
            cause: Cause::Impact,
        }];
    }
    parts.sort_by_key(|p| std::cmp::Reverse(count(p)));
    parts
        .iter()
        .map(|p| {
            let (grid, origin) = copy(g, p);
            Piece { grid, origin, burning: Vec::new(), cause: Cause::Impact }
        })
        .collect()
}
