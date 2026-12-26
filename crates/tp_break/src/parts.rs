//! Loose parts: finding connected parts, keeping them small enough, taking them out.

use crate::Loose;
use crate::bits::{DIRS, cross, each, fill, voxel};
use crate::leafmap::LeafMap;
use glam::IVec3;
use std::collections::BTreeMap;
use tp_core::{Brick, Caps, Cause, Change, Edits, Mat, Piece, VoxelGrid, voxel_in_brick};

pub type Leaves = Vec<(IVec3, u64)>;

fn order(a: IVec3) -> (i32, i32, i32) {
    (a.y, a.z, a.x)
}

fn count(set: &Leaves) -> u32 {
    set.iter().map(|l| l.1.count_ones()).sum()
}

/// Box around the voxels: first voxel and one past the last.
fn bounds(set: &Leaves) -> (IVec3, IVec3) {
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    for &(leaf, mask) in set {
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

/// Splits a set of voxels into parts that are connected through faces.
/// Each leaf may appear once in the set. The result does not depend on the order of the set.
pub fn connected(mut set: Leaves) -> Vec<Leaves> {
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
                for (d, step) in DIRS.into_iter().enumerate() {
                    let next = cross(v, d) & left.get(at + step);
                    if next != 0 {
                        todo.push((at + step, next));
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
pub fn body_parts(set: Leaves) -> Vec<Leaves> {
    let mut out = Vec::new();
    let mut todo = connected(set);
    todo.reverse();
    while let Some(part) = todo.pop() {
        let (lo, hi) = bounds(&part);
        let size = hi - lo;
        let halves: Vec<Leaves> = if count(&part) > Caps::MAX_BODY_VOXELS {
            let mut chunks: BTreeMap<(i32, i32, i32), Leaves> = BTreeMap::new();
            for l in part {
                chunks.entry(order(l.0 >> 3)).or_default().push(l);
            }
            chunks.into_values().collect()
        } else if size.max_element() > Caps::MAX_BODY_AXIS {
            let axis = (0..3).max_by_key(|&a| size[a]).unwrap_or(1);
            let middle = lo[axis] + size[axis] / 2;
            let (mut low, mut high) = (Leaves::new(), Leaves::new());
            for (leaf, mask) in part {
                let below = (0..4)
                    .filter(|i| leaf[axis] * 4 + i < middle)
                    .fold(0, |m, i| m | crate::bits::plane(axis, i));
                low.push((leaf, mask & below));
                high.push((leaf, mask & !below));
            }
            vec![low, high]
        } else {
            out.push(part);
            continue;
        };
        let mut parts: Vec<Leaves> = halves.into_iter().flat_map(connected).collect();
        parts.reverse();
        todo.extend(parts);
    }
    out
}

pub fn to_loose(set: Leaves, cause: Cause) -> impl Iterator<Item = Loose> {
    body_parts(set).into_iter().map(move |leaves| Loose { leaves, cause })
}

/// Copies voxels into a new, tight grid.
fn copy(g: &VoxelGrid, set: &Leaves) -> (VoxelGrid, IVec3) {
    if set.is_empty() {
        return (VoxelGrid::for_voxels(IVec3::ONE), IVec3::ZERO);
    }
    let (lo, hi) = bounds(set);
    let mut grid = VoxelGrid::for_voxels(hi - lo);
    let mut bricks: BTreeMap<u32, [u8; 512]> = BTreeMap::new();
    for &(leaf, mask) in set {
        for b in each(mask) {
            let from = voxel(leaf, b);
            let to = from - lo;
            if let Some(i) = grid.brick_index_of_voxel(to) {
                bricks.entry(i).or_insert([0; 512])[voxel_in_brick(to)] = g.get(from).0;
            }
        }
    }
    for (i, mats) in bricks {
        grid.set_brick(i, Brick::from_mats(&mats));
    }
    (grid, lo)
}

pub fn take_out(w: &mut VoxelGrid, l: &Loose, e: &mut Edits) -> Piece {
    // Water can have come in, or something else has taken the voxel away.
    let is_there = |m: Mat| !matches!(m, Mat::AIR | Mat::SEA | Mat::WATER);
    let mut set: Leaves = l.leaves.clone();
    for (leaf, mask) in &mut set {
        *mask = each(*mask).filter(|&b| is_there(w.get(voxel(*leaf, b)))).fold(0, |m, b| m | 1 << b);
    }
    set.retain(|l| l.1 != 0);
    let (grid, origin) = copy(w, &set);
    // Whole bricks at once: a tower has 30,000 voxels.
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
    let mut parts = body_parts(all);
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
