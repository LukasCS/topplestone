use crate::{Change, Mat, VoxelGrid};
use glam::IVec3;
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FixtureKind {
    Door,
    Lever,
    Chest,
}

/// A door, lever or chest. It consists of normal voxels, so it breaks like everything
/// else. Using it swaps one set of voxels for another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub kind: FixtureKind,
    pub open: bool,
    /// World voxels while shut (door closed, lever up, lid down).
    pub shut_cells: Vec<(IVec3, Mat)>,
    /// World voxels while open.
    pub open_cells: Vec<(IVec3, Mat)>,
    /// Places in the list of fixtures that switch together with this one (levers).
    pub links: Vec<u32>,
    /// Item names that a chest hands out the first time.
    pub gives: Vec<String>,
}

impl Fixture {
    /// The voxels it should have now.
    pub fn cells(&self) -> &[(IVec3, Mat)] {
        if self.open { &self.open_cells } else { &self.shut_cells }
    }

    /// Does this voxel belong to it now?
    pub fn owns(&self, w: &VoxelGrid, at: IVec3) -> bool {
        self.cells().iter().any(|&(p, m)| p == at && w.get(p) == m)
    }

    /// It works while at least half of its voxels are in place.
    pub fn works(&self, w: &VoxelGrid) -> bool {
        let there = self.cells().iter().filter(|&&(p, m)| w.get(p) == m).count();
        there > 0 && there * 2 >= self.cells().len()
    }

    /// The changes that open or shut it. `None` if it is broken or something solid is in
    /// the way. The caller applies them and then flips `open`.
    pub fn plan_use(&self, w: &VoxelGrid) -> Option<Vec<Change>> {
        if !self.works(w) {
            return None;
        }
        let next = if self.open { &self.shut_cells } else { &self.open_cells };
        let mut plan: Vec<Change> = Vec::new();
        for &(at, m) in self.cells() {
            let stays = next.iter().any(|&(p, n)| p == at && n == m);
            if w.get(at) == m && !stays {
                plan.push(Change { at, old: m, new: Mat::AIR });
            }
        }
        for &(at, new) in next {
            let now = w.get(at);
            if now == new && self.cells().contains(&(at, new)) {
                continue; // stays where it is
            }
            let mine = plan.iter_mut().find(|c| c.at == at);
            match (mine, now) {
                (Some(c), _) => c.new = new,
                (None, Mat::AIR | Mat::WATER | Mat::SEA) => plan.push(Change { at, old: now, new }),
                _ => return None,
            }
        }
        Some(plan)
    }
}
