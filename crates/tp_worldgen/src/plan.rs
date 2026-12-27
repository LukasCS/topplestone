//! Where everything lies, for each world size, and the turn of the whole island that the
//! seed chooses.
//!
//! "Plan" places are metres from the middle of the island, before the turn. "Plan cells"
//! are the same in voxels: cell `i` covers `i * 0.25` to `(i + 1) * 0.25` metres.

use crate::WorldSize;
use glam::{DVec3, IVec2, IVec3, Vec2, Vec3};
use tp_core::{VOXEL_M, VoxelGrid, hash_u64};

/// Height of the sea in metres and as the first voxel layer above it.
pub const SEA_M: f32 = 16.0;
pub const SEA_LAYER: i32 = 64;

pub struct Plan {
    /// Radius of the island in metres.
    pub radius: f32,
    pub hearth: Vec2,
    /// Metres of the Hearth floor.
    pub floor: f32,
    /// Distance from the Hearth to the water of the bay, and half the width of the bay.
    pub beach: f32,
    pub bay: f32,
    pub stone: Vec2,
    /// The hill of the Topplestone: height of its flat top, its radius and the foot radius.
    pub stone_top: f32,
    pub stone_flat: f32,
    pub stone_hill: f32,
    pub crag: Vec2,
    pub crag_top: f32,
    pub crag_radius: f32,
    pub pond: Vec2,
    /// Radius of the water, and the first voxel layer above it.
    pub pond_radius: f32,
    pub pond_level: i32,
    /// The dry stream bed, from the pond bank to the sea.
    pub stream: &'static [Vec2],
    /// Middle of the hut.
    pub hut: Vec2,
    /// Middle of the cave room. The way in runs toward -z.
    pub cave: Vec2,
    pub cave_way: f32,
    pub cave_radius: f32,
    /// Height of the room and size of the sand pocket above it, in voxels.
    pub cave_height: i32,
    pub sand_pocket: IVec3,
    pub creatures: usize,
}

const fn v(x: f32, z: f32) -> Vec2 {
    Vec2::new(x, z)
}

const BIG: Plan = Plan {
    radius: 110.0,
    hearth: v(-62.0, 20.0),
    floor: 17.5,
    beach: 16.0,
    bay: 22.0,
    stone: v(26.0, -20.0),
    stone_top: 28.0,
    stone_flat: 8.0,
    stone_hill: 42.0,
    crag: v(18.0, 54.0),
    crag_top: 40.0,
    crag_radius: 50.0,
    pond: v(-14.0, 34.0),
    pond_radius: 6.0,
    pond_level: 89,
    stream: &[v(-20.0, 34.0), v(-30.0, 40.0), v(-42.0, 52.0), v(-56.0, 56.0), v(-72.0, 66.0), v(-98.0, 80.0)],
    hut: v(-58.0, 1.0),
    cave: v(18.0, 38.0),
    cave_way: 20.0,
    cave_radius: 6.0,
    cave_height: 16,
    sand_pocket: IVec3::new(16, 4, 12),
    creatures: 6,
};

const SMALL: Plan = Plan {
    radius: 54.0,
    hearth: v(-30.0, 10.0),
    floor: 17.5,
    beach: 14.0,
    bay: 12.0,
    stone: v(18.0, -10.0),
    stone_top: 26.0,
    stone_flat: 6.0,
    stone_hill: 23.0,
    crag: v(10.0, 28.0),
    crag_top: 36.0,
    crag_radius: 24.0,
    pond: v(-9.0, 19.0),
    pond_radius: 4.0,
    pond_level: 83,
    stream: &[v(-13.0, 19.0), v(-18.0, 22.0), v(-25.0, 29.0), v(-36.0, 34.0), v(-50.0, 43.0)],
    hut: v(-27.0, -6.0),
    cave: v(10.0, 19.0),
    cave_way: 12.0,
    cave_radius: 4.0,
    cave_height: 14,
    sand_pocket: IVec3::new(12, 4, 8),
    creatures: 3,
};

const TEST: Plan = Plan {
    radius: 28.0,
    hearth: v(-15.0, 5.0),
    floor: 17.5,
    beach: 11.5,
    bay: 7.0,
    stone: v(11.0, -7.0),
    stone_top: 22.0,
    stone_flat: 4.5,
    stone_hill: 13.0,
    crag: v(7.0, 17.0),
    crag_top: 31.0,
    crag_radius: 14.0,
    pond: v(-4.0, 16.0),
    pond_radius: 3.0,
    pond_level: 79,
    stream: &[v(-7.0, 16.0), v(-10.0, 18.0), v(-15.0, 20.0), v(-22.0, 24.0), v(-27.0, 29.0)],
    hut: v(-12.0, -9.0),
    cave: v(7.0, 12.0),
    cave_way: 8.0,
    cave_radius: 3.0,
    cave_height: 12,
    sand_pocket: IVec3::new(8, 3, 8),
    creatures: 2,
};

impl Plan {
    pub fn of(size: WorldSize) -> &'static Plan {
        match size {
            WorldSize::Big => &BIG,
            WorldSize::Small => &SMALL,
            WorldSize::Test => &TEST,
        }
    }

    /// Hectares of the whole island.
    pub fn hectares(&self) -> f32 {
        std::f32::consts::PI * self.radius * self.radius / 10_000.0
    }
}

/// One of the eight ways to lay a plan on the voxels of the world.
#[derive(Copy, Clone)]
pub struct Frame {
    middle: IVec2,
    /// World layer of plan layer 0.
    pub lift: i32,
    swap: bool,
    flip_x: bool,
    flip_z: bool,
}

impl Frame {
    pub fn new(seed: u64, w: &VoxelGrid) -> Frame {
        let pick = hash_u64(seed, 0, IVec3::ZERO, 900);
        let s = w.size_voxels();
        Frame::at(IVec2::new(s.x / 2, s.z / 2), 0, pick)
    }

    /// The plan lies around the corner `middle` (x, z). The lowest three bits of `pick` choose
    /// the way.
    pub fn at(middle: IVec2, lift: i32, pick: u64) -> Frame {
        Frame {
            middle,
            lift,
            swap: pick & 1 != 0,
            flip_x: pick & 2 != 0,
            flip_z: pick & 4 != 0,
        }
    }

    /// The world column (x, z) of a plan cell.
    pub fn column(&self, c: IVec2) -> IVec2 {
        let mut p = if self.swap { IVec2::new(c.y, c.x) } else { c };
        if self.flip_x {
            p.x = -1 - p.x;
        }
        if self.flip_z {
            p.y = -1 - p.y;
        }
        self.middle + p
    }

    /// The plan cell of a world column: the reverse of [`Self::column`].
    pub fn cell(&self, column: IVec2) -> IVec2 {
        let mut p = column - self.middle;
        if self.flip_x {
            p.x = -1 - p.x;
        }
        if self.flip_z {
            p.y = -1 - p.y;
        }
        if self.swap { IVec2::new(p.y, p.x) } else { p }
    }

    /// The world voxel of a plan cell at layer `y`.
    pub fn voxel(&self, x: i32, y: i32, z: i32) -> IVec3 {
        let c = self.column(IVec2::new(x, z));
        IVec3::new(c.x, y + self.lift, c.y)
    }

    /// The world point of a plan place at height `y` metres.
    pub fn point(&self, p: Vec2, y: f32) -> Vec3 {
        let m = self.middle.as_vec2() * VOXEL_M + self.turned(p);
        Vec3::new(m.x, y, m.y)
    }

    /// The address with fractions of a plan place at height `y` metres, for the planet.
    pub fn address(&self, p: Vec2, y: f32) -> DVec3 {
        let m = self.middle.as_vec2() + self.turned(p) / VOXEL_M;
        DVec3::new(m.x as f64, (y / VOXEL_M) as f64 + self.lift as f64, m.y as f64)
    }

    fn turned(&self, p: Vec2) -> Vec2 {
        let mut q = if self.swap { Vec2::new(p.y, p.x) } else { p };
        if self.flip_x {
            q.x = -q.x;
        }
        if self.flip_z {
            q.y = -q.y;
        }
        q
    }

    /// Fills the plan box from `lo` up to, not including, `hi`.
    pub fn fill(&self, w: &mut VoxelGrid, lo: IVec3, hi: IVec3, m: tp_core::Mat) {
        if lo.cmpge(hi).any() {
            return;
        }
        let a = self.voxel(lo.x, lo.y, lo.z);
        let b = self.voxel(hi.x - 1, hi.y - 1, hi.z - 1);
        w.fill_box(a.min(b), a.max(b) + 1, m);
    }
}

/// Middle of a plan cell in metres.
pub fn middle_of(c: IVec2) -> Vec2 {
    (c.as_vec2() + 0.5) * VOXEL_M
}

/// The plan cell that contains a plan place.
pub fn cell_of(p: Vec2) -> IVec2 {
    (p / VOXEL_M).floor().as_ivec2()
}
