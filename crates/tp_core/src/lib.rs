//! Voxels, materials, rays, edits and random numbers. No engine in here.
//!
//! Units, everywhere in the project:
//! - `Vec3` is always metres. `IVec3` is always whole voxels, leaves, bricks or chunks.
//! - On the island a voxel `v` fills the space from `v * 0.25` to `(v + 1) * 0.25` metres, and
//!   the lowest corner of voxel (0, 0, 0) is the point (0, 0, 0).
//! - On the planet the point (0, 0, 0) is the middle of the planet, and voxels are a little
//!   bent. [`WorldInfo`] translates between addresses and places in every world.
//! - The pose of a moving grid is `(pos, rot)`: a point `p` in the grid's own metres
//!   lies in the world at `pos + rot * p`. `pos` is the grid's corner, not its centre.
//! - In addresses down is always `Down::NegY`, on the planet too. In metres down is free: ask
//!   [`WorldInfo::up_at`].
//! - The neighbour of a voxel is [`WorldInfo::step`], not `v + d`. See docs/PLANET.md.

mod act;
mod edits;
mod fixture;
mod grid;
mod joint;
mod mat;
mod piece;
mod planet;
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
    BRICK_V, Brick, CHUNK_V, ChunkView, DenseBrick, LEAF_V, VoxelGrid, leaf_bit, leaf_of_voxel, voxel_in_brick,
};
pub use joint::{Joint, JointEnd, JointId, JointKind, JointPlace, JointState, Motor};
pub use mat::{Burn, Mat, MatDef, MatKind, MatTable, NEVER_BREAKS};
pub use piece::{BodyId, Cause, Piece};
pub use planet::{GUTTER, Patch, PlanetShape, Turn};
pub use rand::{hash_u64, hash01};
pub use ray::Hit;
pub use shape::BlockShape;
pub use support::SupportView;
pub use walker::{MoveFn, Walker};
pub use world::{
    Area, Caps, Down, Frame, VOXEL_M, VOXEL_M3, WorldInfo, WorldShape, down_at, sides_of, voxel_at,
    voxel_center, voxel_corner,
};

pub use glam;
