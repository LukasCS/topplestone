//! Voxels, materials, rays, edits and random numbers. No engine in here.
//!
//! Units, everywhere in the project:
//! - `Vec3` is always metres. `IVec3` is always whole voxels, leaves, bricks or chunks.
//! - A voxel `v` fills the space from `v * 0.25` to `(v + 1) * 0.25` metres.
//! - The world starts at (0, 0, 0). The lowest corner of voxel (0, 0, 0) is the point (0, 0, 0).
//! - The pose of a moving grid is `(pos, rot)`: a point `p` in the grid's own metres
//!   lies in the world at `pos + rot * p`. `pos` is the grid's corner, not its centre.
//! - Never assume that down is minus Y. Ask [`down_at`] or [`VoxelGrid::down_at`].

mod act;
mod edits;
mod fixture;
mod grid;
mod mat;
mod piece;
mod rand;
mod ray;
mod shape;
mod support;
pub mod testkit;
mod walker;
mod world;

pub use act::{Blast, Crush, Effect};
pub use edits::{Change, Edits};
pub use fixture::{Fixture, FixtureKind};
pub use grid::{
    BRICK_V, Brick, CHUNK_V, DenseBrick, LEAF_V, VoxelGrid, leaf_bit, leaf_of_voxel, voxel_in_brick,
};
pub use mat::{Burn, Mat, MatDef, MatKind, MatTable, NEVER_BREAKS};
pub use piece::{BodyId, Cause, Piece};
pub use rand::{hash_u64, hash01};
pub use ray::Hit;
pub use shape::BlockShape;
pub use support::SupportView;
pub use walker::{MoveFn, Walker};
pub use world::{
    Caps, Down, VOXEL_M, VOXEL_M3, WorldInfo, WorldShape, down_at, voxel_at, voxel_center,
    voxel_corner,
};

pub use glam;
