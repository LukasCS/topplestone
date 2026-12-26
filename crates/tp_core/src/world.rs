use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Edge of one voxel in metres.
pub const VOXEL_M: f32 = 0.25;
/// Volume of one voxel in cubic metres. Mass of a voxel = density * VOXEL_M3.
pub const VOXEL_M3: f32 = VOXEL_M * VOXEL_M * VOXEL_M;

/// The voxel that contains this point.
pub fn voxel_at(p: Vec3) -> IVec3 {
    (p / VOXEL_M).floor().as_ivec3()
}

/// Lowest corner of a voxel, in metres.
pub fn voxel_corner(v: IVec3) -> Vec3 {
    v.as_vec3() * VOXEL_M
}

/// Middle of a voxel, in metres.
pub fn voxel_center(v: IVec3) -> Vec3 {
    (v.as_vec3() + 0.5) * VOXEL_M
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WorldShape {
    /// The island of the first playable. Down is minus Y everywhere.
    #[default]
    Flat,
}

/// Facts about the world that rules need. Every `VoxelGrid` carries one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfo {
    pub shape: WorldShape,
    pub size_voxels: IVec3,
    /// First voxel layer above the sea: layers below this number can hold sea.
    /// Counted along the up direction. `i32::MIN` means no sea.
    pub sea_level: i32,
}

/// One of the six directions something can fall.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Down {
    NegX,
    PosX,
    #[default]
    NegY,
    PosY,
    NegZ,
    PosZ,
}

impl Down {
    pub const ALL: [Down; 6] =
        [Down::NegX, Down::PosX, Down::NegY, Down::PosY, Down::NegZ, Down::PosZ];

    /// One voxel step downward.
    pub const fn step(self) -> IVec3 {
        match self {
            Down::NegX => IVec3::NEG_X,
            Down::PosX => IVec3::X,
            Down::NegY => IVec3::NEG_Y,
            Down::PosY => IVec3::Y,
            Down::NegZ => IVec3::NEG_Z,
            Down::PosZ => IVec3::Z,
        }
    }

    /// Unit vector downward.
    pub fn dir(self) -> Vec3 {
        self.step().as_vec3()
    }

    /// Unit vector upward.
    pub fn up(self) -> Vec3 {
        -self.dir()
    }

    /// 0 = x, 1 = y, 2 = z.
    pub const fn axis(self) -> usize {
        match self {
            Down::NegX | Down::PosX => 0,
            Down::NegY | Down::PosY => 1,
            Down::NegZ | Down::PosZ => 2,
        }
    }

    /// The two steps sideways that span the ground.
    pub const fn sides(self) -> [IVec3; 2] {
        match self.axis() {
            0 => [IVec3::Y, IVec3::Z],
            1 => [IVec3::X, IVec3::Z],
            _ => [IVec3::X, IVec3::Y],
        }
    }

    /// Height of a point in metres above the zero plane of this direction.
    pub fn height(self, p: Vec3) -> f32 {
        p.dot(self.up())
    }

    /// Height of a voxel, counted in voxels along up.
    pub fn layer(self, v: IVec3) -> i32 {
        -v.dot(self.step())
    }
}

/// Which way things fall at this point (in metres).
pub fn down_at(world: &WorldInfo, _p: Vec3) -> Down {
    match world.shape {
        WorldShape::Flat => Down::NegY,
    }
}

/// Upper limits for every list in the simulation (design chapters 6, 7 and 15).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Caps {
    pub bodies: usize,
    /// Leaves the search rules may visit in one world tick.
    pub leaves_per_tick: u32,
    /// Blocks the reach rule may update in one world tick.
    pub spans_per_tick: u32,
    /// Active grain and water voxels in one world tick.
    pub cells: usize,
    pub burning: usize,
    pub crushes_per_tick: usize,
    pub crumbs_per_blast: usize,
    pub upload_bricks: usize,
    pub shadow_grids: usize,
    pub beasts: usize,
}

impl Caps {
    /// Loose parts with fewer voxels than this become crumbs.
    pub const MIN_BODY_VOXELS: u32 = 8;
    /// Loose parts with more voxels than this are cut on an 8 m grid.
    pub const MAX_BODY_VOXELS: u32 = 32_768;
    /// Bodies longer than this on one axis are cut in two.
    pub const MAX_BODY_AXIS: i32 = 128;

    pub const DESKTOP: Caps = Caps {
        bodies: 64,
        leaves_per_tick: 20_000,
        spans_per_tick: 20_000,
        cells: 20_000,
        burning: 4_096,
        crushes_per_tick: 8,
        crumbs_per_blast: 200,
        upload_bricks: 512,
        shadow_grids: 32,
        beasts: 6,
    };

    pub const BROWSER: Caps = Caps {
        bodies: 24,
        cells: 4_000,
        burning: 1_024,
        upload_bricks: 128,
        shadow_grids: 12,
        beasts: 3,
        ..Caps::DESKTOP
    };

    /// The limits for the computer this was compiled for.
    pub const fn here() -> Caps {
        if cfg!(target_arch = "wasm32") { Caps::BROWSER } else { Caps::DESKTOP }
    }
}

impl Default for Caps {
    fn default() -> Self {
        Caps::here()
    }
}
