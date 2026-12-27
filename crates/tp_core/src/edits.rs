use crate::{Mat, VoxelGrid};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub at: IVec3,
    pub old: Mat,
    pub new: Mat,
}

/// The only way to change the world. Collects what changed for all readers.
/// One voxel can appear more than once in `changes`; the last entry is the newest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edits {
    pub changes: Vec<Change>,
    /// Numbers of all bricks that changed, for drawing and saving.
    pub bricks: BTreeSet<u32>,
}

impl Edits {
    pub fn new() -> Edits {
        Edits::default()
    }

    /// Writes one voxel and remembers it. Returns the old material.
    /// Places outside the world and writes that change nothing are not remembered.
    /// On the planet the true address is remembered, also if `at` lies beside a face.
    pub fn set(&mut self, w: &mut VoxelGrid, at: IVec3, m: Mat) -> Mat {
        let Some(at) = w.info().canon(at) else { return Mat::AIR };
        let old = w.get(at);
        if old != m
            && let Some(brick) = w.brick_index_of_voxel(at)
        {
            w.set(at, m);
            self.changes.push(Change { at, old, new: m });
            self.bricks.insert(brick);
        }
        old
    }

    /// Carries out planned changes, for example from `tp_break::blast`. A change is
    /// skipped if the voxel is no longer what the plan expected. Returns how many were done.
    pub fn apply(&mut self, w: &mut VoxelGrid, plan: &[Change]) -> usize {
        let before = self.changes.len();
        for c in plan {
            if w.get(c.at) == c.old {
                self.set(w, c.at, c.new);
            }
        }
        self.changes.len() - before
    }

    /// Takes these edits back, newest first. The undo is recorded in `into`.
    pub fn undo(&self, w: &mut VoxelGrid, into: &mut Edits) {
        for c in self.changes.iter().rev() {
            into.set(w, c.at, c.old);
        }
    }

    pub fn append(&mut self, other: &Edits) {
        self.changes.extend_from_slice(&other.changes);
        self.bricks.extend(&other.bricks);
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn clear(&mut self) {
        self.changes.clear();
        self.bricks.clear();
    }
}
