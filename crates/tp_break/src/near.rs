//! Neighbours of 1 m blocks, in every kind of world.
//!
//! On the planet the neighbour over a seam has another address and lies turned, and at the
//! eight points where three faces meet the usual counting would lead into a quarter that
//! does not exist. All rules ask here, so they never see any of this.

use crate::bits::{DIRS, cross};
use glam::{IVec3, Vec3};
use tp_core::{Turn, WorldInfo, WorldShape, voxel_corner};

/// A leaf that is in no world: it reads as empty and nothing can be written there.
pub const NOWHERE: IVec3 = IVec3::splat(-1_000_000);

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum Near {
    /// Every neighbour is one step away.
    #[default]
    Straight,
    /// The planet, or a piece of it that lies around one of the eight points.
    Bent(WorldInfo),
}

impl Near {
    pub fn of(info: &WorldInfo) -> Near {
        match &info.shape {
            WorldShape::Flat => Near::Straight,
            WorldShape::Planet(_) => Near::Bent(*info),
            WorldShape::Patch(p) => {
                let end = p.corner + info.size_voxels;
                let over = |lo: i32, hi: i32| lo < 0 || hi > p.planet.face;
                if over(p.corner.x, end.x) && over(p.corner.z, end.z) {
                    Near::Bent(*info)
                } else {
                    Near::Straight
                }
            }
        }
    }

    /// The leaf one step in direction `d`, and how directions turn on the way.
    #[inline]
    pub fn next(&self, leaf: IVec3, d: usize) -> (IVec3, Turn) {
        match self {
            Near::Straight => (leaf + DIRS[d], Turn::NONE),
            Near::Bent(info) => bent(info, leaf, d),
        }
    }

    /// The voxels of `mask` that leave the leaf in one step, as bits of the leaf there.
    #[inline]
    pub fn cross(&self, leaf: IVec3, mask: u64, d: usize) -> (IVec3, u64) {
        let (to, turn) = self.next(leaf, d);
        (to, turn.mask(cross(mask, d)))
    }

    /// The reverse: which places of `leaf` are touched from direction `d` by the voxels `there`
    /// of its neighbour.
    #[inline]
    pub fn touched(&self, turn: Turn, there: u64, d: usize) -> u64 {
        cross(turn.back().mask(there), d ^ 1)
    }

    /// Middle of a leaf in metres.
    pub fn place(&self, leaf: IVec3) -> Vec3 {
        match self {
            Near::Straight => voxel_corner(leaf * 4 + 2),
            Near::Bent(info) => info.corner(leaf * 4 + 2),
        }
    }

    /// Square of the distance of two places along the ground, whatever their heights are. On
    /// the planet it is measured at the height of the second one.
    pub fn along_ground(&self, a: Vec3, b: Vec3) -> f32 {
        match self {
            Near::Straight => (a - b).with_y(0.0).length_squared(),
            Near::Bent(info) => {
                (info.up_at(a) * b.length()).distance_squared(info.up_at(b) * b.length())
            }
        }
    }

    /// True address of a leaf that may lie beside a face of the planet.
    pub fn canon(&self, leaf: IVec3) -> (IVec3, Turn) {
        match self {
            Near::Bent(info) if info.is_planet() => {
                info.canon_leaf(leaf).unwrap_or((NOWHERE, Turn::NONE))
            }
            _ => (leaf, Turn::NONE),
        }
    }
}

/// A direction after a turn.
#[inline]
pub fn turned(d: usize, turn: Turn) -> usize {
    if turn == Turn::NONE || d >> 1 == 1 {
        return d;
    }
    let to = turn.dir(DIRS[d]);
    DIRS.iter().position(|&s| s == to).unwrap_or(d)
}

fn bent(info: &WorldInfo, leaf: IVec3, d: usize) -> (IVec3, Turn) {
    let to = leaf + DIRS[d];
    if info.is_planet() {
        // Seams lie between two chunks.
        if to >> 3 == leaf >> 3 || d >> 1 == 1 {
            return (to, Turn::NONE);
        }
        return info.canon_leaf(to).unwrap_or((NOWHERE, Turn::NONE));
    }
    // In a piece: ask for a voxel on the side of the block.
    let v = leaf * 4 + 1 + DIRS[d].max(IVec3::ZERO) * 2 + DIRS[d].min(IVec3::ZERO);
    match info.step_turned(v, DIRS[d]) {
        Some((at, turn)) => (at >> 2, turn),
        None => (NOWHERE, Turn::NONE),
    }
}
