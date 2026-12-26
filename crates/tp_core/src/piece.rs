use crate::VoxelGrid;
use glam::IVec3;
use serde::{Deserialize, Serialize};

/// Why something came loose.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cause {
    Cut,
    Balance,
    Reach,
    Blast,
    Impact,
}

/// A part that was taken out of a larger grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// Only solids and grains, never liquids.
    pub grid: VoxelGrid,
    /// Voxel (0, 0, 0) of `grid` was at this voxel of the larger grid.
    pub origin: IVec3,
    /// Burning voxels, in the coordinates of `grid`.
    pub burning: Vec<IVec3>,
    pub cause: Cause,
}

/// Number of a live body. Numbers are never used twice in one run.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyId(pub u32);
