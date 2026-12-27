use crate::{VoxelGrid, WorldShape};
use glam::{IVec3, Vec3};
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
    /// Voxel (0, 0, 0) of `grid` was at this voxel of the larger grid. For a piece of the planet
    /// ask `Patch::home` in `grid.info().shape` where a voxel was: this corner can lie outside
    /// of the faces, and the piece can go on over a seam.
    pub origin: IVec3,
    /// Burning voxels, in the coordinates of `grid`.
    pub burning: Vec<IVec3>,
    pub cause: Cause,
}

impl Piece {
    /// World place, in metres, of the corner of voxel (0, 0, 0) before the piece moved. With
    /// this position and no turn a body lies exactly where its voxels were.
    pub fn home_point(&self) -> Vec3 {
        match self.grid.info().shape {
            WorldShape::Patch(p) => p.home_point().as_vec3(),
            _ => crate::voxel_corner(self.origin),
        }
    }
}

/// Number of a live body. Numbers are never used twice in one run.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyId(pub u32);
