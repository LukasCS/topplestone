use crate::{CHUNK_V, Patch, PlanetShape, Turn};
use glam::{DVec3, IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Edge of one voxel in metres.
pub const VOXEL_M: f32 = 0.25;
/// Volume of one voxel in cubic metres. Mass of a voxel = density * VOXEL_M3.
pub const VOXEL_M3: f32 = VOXEL_M * VOXEL_M * VOXEL_M;

/// The voxel that contains this point. Only for straight grids: the island and things cut
/// out of it. [`WorldInfo::voxel_at`] works for every world.
pub fn voxel_at(p: Vec3) -> IVec3 {
    (p / VOXEL_M).floor().as_ivec3()
}

/// Lowest corner of a voxel, in metres. Only for straight grids, see [`WorldInfo::corner`].
pub fn voxel_corner(v: IVec3) -> Vec3 {
    v.as_vec3() * VOXEL_M
}

/// Middle of a voxel, in metres. Only for straight grids, see [`WorldInfo::center`].
pub fn voxel_center(v: IVec3) -> Vec3 {
    (v.as_vec3() + 0.5) * VOXEL_M
}

/// How the addresses of a grid lie in space. New kinds are added at the end only, because
/// the place in this list is written into saves.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WorldShape {
    /// Straight: the island, and everything cut out of it. Down is minus Y everywhere.
    #[default]
    Flat,
    /// The round planet, see `planet.rs`. The point (0, 0, 0) is its middle.
    Planet(PlanetShape),
    /// A piece that was cut out of the planet and keeps the bent shape of that place.
    Patch(Patch),
}

/// Facts about the world that rules need. Every `VoxelGrid` carries one.
///
/// Its functions translate between addresses (voxels) and places (metres). They work for the
/// island, for the planet and for pieces, so code that uses them runs on all worlds.
/// Places are world metres; for a piece they are the piece's own metres, before its pose.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfo {
    pub shape: WorldShape,
    pub size_voxels: IVec3,
    /// First voxel layer above the sea: layers below this number can hold sea.
    /// Counted along the up direction. `i32::MIN` means no sea.
    pub sea_level: i32,
}

/// Where a voxel lies and how large it is there.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Frame {
    /// Middle of the voxel in metres.
    pub at: Vec3,
    /// The way in metres to the opposite side, for a step of one voxel along +x, +y and +z.
    /// On the planet x and z are a bit shorter or longer than 25 cm, and near the eight
    /// points where three faces meet they are not at a right angle. y is always upright.
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

/// A column of chunks: 32 x 32 voxels (about 8 x 8 m) from the lowest layer to the sky. The
/// unit for making the world, for loading it into the graphics card and for progress bars.
/// The numbers are the x and z of the chunks. On the planet they are true addresses.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub z: i32,
}

impl WorldInfo {
    pub fn is_planet(&self) -> bool {
        matches!(self.shape, WorldShape::Planet(_))
    }

    // ---- addresses ----

    /// The one true address of a voxel. `None` = outside of the grid. On the island and in a
    /// piece every address inside is true. On the planet an address up to 32 voxels beside a
    /// face means a voxel of the next face.
    #[inline]
    pub fn canon(&self, v: IVec3) -> Option<IVec3> {
        self.canon_turned(v).map(|c| c.0)
    }

    /// The same, with the turn that changes directions at `v` into directions at the result.
    #[inline]
    pub fn canon_turned(&self, v: IVec3) -> Option<(IVec3, Turn)> {
        if let WorldShape::Planet(p) = &self.shape {
            return p.canon_turned(v);
        }
        let inside = v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size_voxels).all();
        inside.then_some((v, Turn::NONE))
    }

    /// Like [`Self::canon_turned`] for a leaf (1 m block). Turn its bits with `Turn::mask`.
    pub fn canon_leaf(&self, leaf: IVec3) -> Option<(IVec3, Turn)> {
        if let WorldShape::Planet(p) = &self.shape {
            return p.canon_leaf(leaf);
        }
        let size: IVec3 = self.size_voxels >> 2;
        let inside = leaf.cmpge(IVec3::ZERO).all() && leaf.cmplt(size).all();
        inside.then_some((leaf, Turn::NONE))
    }

    /// **Ask this before a building is written**: is there room in the world for the whole box
    /// from voxel `lo` up to, but not including, `hi`? On the planet a box beside one of the
    /// eight points can reach into a quarter that does not exist, and what is written there is
    /// lost. A box that fits can be written with plain addresses, also over a seam.
    pub fn fits(&self, lo: IVec3, hi: IVec3) -> bool {
        if let WorldShape::Planet(p) = &self.shape {
            return p.fits(lo, hi);
        }
        lo.cmpge(IVec3::ZERO).all() && lo.cmplt(hi).all() && hi.cmple(self.size_voxels).all()
    }

    /// **The neighbour of a voxel**, one of the six steps `d` away. `None` = outside. Rules
    /// that search from voxel to voxel must use this and not `v + d`.
    ///
    /// On the planet and in its pieces this is right everywhere, also at the eight points
    /// where three faces meet. In a piece around such a point two neighbours can have
    /// addresses that do not differ by one.
    pub fn step(&self, v: IVec3, d: IVec3) -> Option<IVec3> {
        self.step_turned(v, d).map(|s| s.0)
    }

    /// The same, with the turn that changes directions at `v` into directions at the neighbour.
    pub fn step_turned(&self, v: IVec3, d: IVec3) -> Option<(IVec3, Turn)> {
        let WorldShape::Patch(p) = &self.shape else { return self.canon_turned(v + d) };
        let (at, to_home) = p.home_turned(v)?;
        let (next, over) = p.planet.canon_turned(at + to_home.dir(d))?;
        let (to, back) = p.from_home(next)?;
        let inside = to.cmpge(IVec3::ZERO).all() && to.cmplt(self.size_voxels).all();
        let turn = to_home.quarters() + over.quarters() + back.quarters();
        inside.then_some((to, Turn::new(turn)))
    }

    /// Solids here hold everything that is connected to them, although they can be broken:
    /// the lowest block of the planet. The island has bedrock for this.
    pub fn is_anchor(&self, v: IVec3) -> bool {
        self.is_planet() && (0..crate::LEAF_V).contains(&v.y)
    }

    // ---- places ----

    /// Place of an address with fractions, in metres.
    pub fn point(&self, a: DVec3) -> Vec3 {
        self.point_of(a.floor().as_ivec3(), a)
    }

    fn point_of(&self, cell: IVec3, a: DVec3) -> Vec3 {
        match &self.shape {
            WorldShape::Flat => a.as_vec3() * VOXEL_M,
            WorldShape::Planet(p) => p.point_of(cell, a).as_vec3(),
            WorldShape::Patch(p) => (p.point_at_home(cell, a) - p.home_point()).as_vec3(),
        }
    }

    /// Lowest corner of a voxel, in metres.
    pub fn corner(&self, v: IVec3) -> Vec3 {
        self.point_of(v, v.as_dvec3())
    }

    /// Middle of a voxel, in metres.
    pub fn center(&self, v: IVec3) -> Vec3 {
        self.point_of(v, v.as_dvec3() + 0.5)
    }

    /// The eight corners of the box from voxel `lo` up to, but not including, `hi`, in
    /// metres. Order: x + 2 z + 4 y. On the planet the box must not reach over a seam, but it
    /// may lie beside one. Boxes inside of one brick never reach over a seam.
    ///
    /// The four walls of a box on the planet are flat; floor and roof are parts of a ball.
    pub fn box_corners(&self, lo: IVec3, hi: IVec3) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            let i = i as i32;
            let p = lo + (hi - lo) * IVec3::new(i & 1, i >> 2, i >> 1 & 1);
            self.point_of(lo, p.as_dvec3())
        })
    }

    /// Points that together lie around a whole piece: corners of its outer bricks.
    pub(crate) fn box_corners_of_all(&self) -> Vec<Vec3> {
        let n = (self.size_voxels / 8).max(IVec3::ONE);
        let mut out = Vec::new();
        for i in 0..27 {
            let b = (n - 1) * IVec3::new(i % 3, i / 9, i / 3 % 3) / 2;
            out.extend(self.box_corners(b * 8, (b + 1) * 8));
        }
        out
    }

    pub fn frame(&self, v: IVec3) -> Frame {
        let m = v.as_dvec3() + 0.5;
        let along = |d: DVec3| self.point_of(v, m + d * 0.5) - self.point_of(v, m - d * 0.5);
        Frame {
            at: self.point_of(v, m),
            x: along(DVec3::X),
            y: along(DVec3::Y),
            z: along(DVec3::Z),
        }
    }

    /// Address with fractions of a point. On the planet it is a true address. Outside of the
    /// world the numbers go on, for example to layers above the sky. A point that a piece
    /// cannot count (the other side of its planet) gives an address far outside.
    pub fn address(&self, p: Vec3) -> DVec3 {
        match &self.shape {
            WorldShape::Flat => p.as_dvec3() / VOXEL_M as f64,
            WorldShape::Planet(s) => s.address(p.as_dvec3()),
            WorldShape::Patch(s) => {
                s.address_at_home(p.as_dvec3() + s.home_point()).unwrap_or(DVec3::splat(-1e6))
            }
        }
    }

    /// The voxel that contains this point. It can lie outside of the grid.
    pub fn voxel_at(&self, p: Vec3) -> IVec3 {
        match &self.shape {
            WorldShape::Flat => voxel_at(p),
            WorldShape::Planet(s) => s.voxel_at(p.as_dvec3()),
            WorldShape::Patch(_) => self.address(p).floor().as_ivec3(),
        }
    }

    // ---- down as a free direction ----

    /// Unit vector away from the ground at this place.
    pub fn up_at(&self, p: Vec3) -> Vec3 {
        match &self.shape {
            WorldShape::Flat => Vec3::Y,
            WorldShape::Planet(_) => p.normalize_or(Vec3::Y),
            WorldShape::Patch(s) => {
                (p.as_dvec3() + s.home_point()).normalize_or(DVec3::Y).as_vec3()
            }
        }
    }

    /// Pull at this place, for things that are pulled with `strength` (m/s²) at the ground.
    /// In the hollow middle of the planet it gets weaker toward the middle, so that a body
    /// that falls through the planet swings to and fro and its "down" never jumps.
    pub fn gravity_at(&self, p: Vec3, strength: f32) -> Vec3 {
        let part = match &self.shape {
            WorldShape::Planet(s) => (p.length() / s.radius(0) as f32).min(1.0),
            _ => 1.0,
        };
        self.up_at(p) * (-strength * part)
    }

    /// Height in metres above the lowest layer. In the hollow middle it is below 0.
    pub fn height(&self, p: Vec3) -> f32 {
        match &self.shape {
            WorldShape::Flat => p.y,
            WorldShape::Planet(s) => p.length() - s.radius(0) as f32,
            WorldShape::Patch(s) => {
                ((p.as_dvec3() + s.home_point()).length() - s.planet.radius(0)) as f32
            }
        }
    }

    /// Metres from a point to the world. 0 = inside; the hollow middle counts as inside.
    pub fn outside(&self, p: Vec3) -> f32 {
        match &self.shape {
            WorldShape::Planet(s) => (p.length() - s.radius(s.layers) as f32).max(0.0),
            _ => {
                let size = self.size_voxels.as_vec3() * VOXEL_M;
                p.distance(p.clamp(Vec3::ZERO, size))
            }
        }
    }

    // ---- areas ----

    /// The area of a voxel. `None` = outside.
    pub fn area_of(&self, v: IVec3) -> Option<Area> {
        self.canon(v).map(|v| Area { x: v.x / CHUNK_V, z: v.z / CHUNK_V })
    }

    /// All areas: 9600 on the large planet, 1024 on the large island.
    pub fn areas(&self) -> Vec<Area> {
        let count = (self.size_voxels + CHUNK_V - 1) / CHUNK_V;
        let all = (0..count.z).flat_map(|z| (0..count.x).map(move |x| Area { x, z }));
        match &self.shape {
            WorldShape::Planet(p) => {
                all.filter(|a| p.is_face_chunk(IVec3::new(a.x, 0, a.z))).collect()
            }
            _ => all.collect(),
        }
    }

    /// Middle of an area at the height of the sea (of the lowest layer without a sea).
    pub fn area_middle(&self, a: Area) -> Vec3 {
        let half = CHUNK_V as f64 * 0.5;
        let (x, z) = ((a.x * CHUNK_V) as f64 + half, (a.z * CHUNK_V) as f64 + half);
        self.point(DVec3::new(x, self.sea_level.max(0) as f64, z))
    }

    /// All areas with their distance in metres, the nearest one first.
    pub fn areas_from(&self, p: Vec3) -> Vec<(Area, f32)> {
        let mut all: Vec<_> =
            self.areas().into_iter().map(|a| (a, self.area_middle(a).distance(p))).collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        all
    }
}

/// Two unit vectors along the ground, at right angles to `up` and to each other. For an
/// upright `up` they are X and Z.
pub fn sides_of(up: Vec3) -> [Vec3; 2] {
    let base = if up.x.abs() < 0.9 { Vec3::X } else { Vec3::NEG_Y };
    let x = (base - up * base.dot(up)).normalize_or(Vec3::X);
    [x, x.cross(up)]
}

/// One of the six directions something can fall, for rules that go from voxel to voxel.
/// In every world, also on the planet, voxels fall toward `NegY`. For places in metres the
/// direction is free: [`WorldInfo::up_at`].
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

    /// The direction nearest to the opposite of a free "up".
    pub fn below(up: Vec3) -> Down {
        let mut best = Down::NegY;
        for d in Down::ALL {
            if d.up().dot(up) > best.up().dot(up) + 1e-3 {
                best = d;
            }
        }
        best
    }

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

/// Which way voxels fall. The answer is the same in every world, on the planet too. For the
/// free direction of a place in metres use [`WorldInfo::up_at`].
pub fn down_at(_world: &WorldInfo, _p: Vec3) -> Down {
    Down::NegY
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
