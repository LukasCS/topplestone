//! Taking and giving water in portions.

use crate::CellState;
use crate::flow::{FACES, canon};
use glam::IVec3;
use std::collections::{HashSet, VecDeque};
use tp_core::{Edits, Mat, MatKind, MatTable, VoxelGrid};

/// One bucket is one 1 m block of water.
pub const BUCKET_VOXELS: u32 = 64;

/// How far a bucket reaches from the voxel it was used on, in steps.
const FAR: u32 = 12;

/// Visits voxels from `at` through everything `open`, nearest first, until `f` says stop.
fn spread(w: &VoxelGrid, at: IVec3, open: impl Fn(IVec3) -> bool, mut f: impl FnMut(IVec3) -> bool) {
    let Some(at) = canon(w, at) else { return };
    let mut seen = HashSet::from([at]);
    let mut queue = VecDeque::from([(at, 0)]);
    while let Some((v, far)) = queue.pop_front() {
        if !open(v) {
            continue;
        }
        if !f(v) {
            return;
        }
        for n in FACES.iter().filter_map(|o| canon(w, v + o)) {
            if far < FAR && seen.insert(n) {
                queue.push_back((n, far + 1));
            }
        }
    }
}

/// Pours up to `voxels` voxels of fresh water into the air around `at`, nearest first.
/// Returns how many found a place; in a small closed hole that can be fewer. Poured into
/// the sea, all of it is gone and the world does not change.
pub fn pour(w: &mut VoxelGrid, t: &MatTable, at: IVec3, voxels: u32, e: &mut Edits) -> u32 {
    if t.kind(w.get(at)) == MatKind::Sea {
        return voxels;
    }
    let (mut free, mut left) = (Vec::new(), voxels);
    // Through water too, so that a bucket on a pond raises it.
    spread(
        w,
        at,
        |v| matches!(t.kind(w.get(v)), MatKind::Air | MatKind::Liquid),
        |v| {
            if left > 0 && w.get(v).is_air() {
                free.push(v);
                left -= 1;
            }
            left > 0
        },
    );
    for v in free {
        e.set(w, v, Mat::WATER);
    }
    voxels - left
}

/// Takes up to `voxels` voxels of fresh water that hang together with `at`, nearest first.
/// Returns how many are in the bucket. The sea is endless: it fills the bucket and stays as it is.
pub fn scoop(w: &mut VoxelGrid, t: &MatTable, at: IVec3, voxels: u32, e: &mut Edits) -> u32 {
    if t.kind(w.get(at)) == MatKind::Sea {
        return voxels;
    }
    let mut found = Vec::new();
    spread(
        w,
        at,
        |v| w.get(v) == Mat::WATER,
        |v| {
            if found.len() < voxels as usize {
                found.push(v);
            }
            found.len() < voxels as usize
        },
    );
    for &v in &found {
        e.set(w, v, Mat::AIR);
    }
    found.len() as u32
}

impl CellState {
    /// Forgets all awake voxels and all fire, for a new or loaded world.
    pub fn clear(&mut self) {
        *self = CellState { classes: self.classes, ..CellState::new(self.caps) };
    }
}
