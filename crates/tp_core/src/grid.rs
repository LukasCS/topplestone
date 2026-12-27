use crate::{
    Down, Mat, MatTable, Patch, PlanetShape, Turn, WorldInfo, WorldShape, down_at, voxel_center,
};
use glam::{I16Vec3, IVec3, UVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Voxels along one edge of a leaf (1 m block).
pub const LEAF_V: i32 = 4;
/// Voxels along one edge of a brick (2 m).
pub const BRICK_V: i32 = 8;
/// Voxels along one edge of a chunk (8 m).
pub const CHUNK_V: i32 = 32;

/// Bit number inside a leaf mask, for x, y, z from 0 to 3: x + 4 z + 16 y.
/// The same order names the bricks inside a chunk mask.
pub const fn leaf_bit(x: i32, y: i32, z: i32) -> u32 {
    (x + 4 * z + 16 * y) as u32
}

/// The leaf that contains this voxel. Correct for negative numbers too.
pub fn leaf_of_voxel(v: IVec3) -> IVec3 {
    v >> 2
}

/// Place of a voxel inside its brick's 512 materials: x + 8 z + 64 y.
pub fn voxel_in_brick(v: IVec3) -> usize {
    let p = v & 7;
    (p.x + 8 * p.z + 64 * p.y) as usize
}

/// A brick with mixed contents. The graphics card uses the same byte layout.
#[repr(C)]
#[derive(Clone, PartialEq, Eq)]
pub struct DenseBrick {
    /// Order: x + 8 z + 64 y.
    mats: [u8; 512],
    /// Fill bits of the 8 leaves. Leaf order: x + 2 z + 4 y. Bit order: [`leaf_bit`].
    masks: [u64; 8],
}

impl DenseBrick {
    pub fn mats(&self) -> &[u8; 512] {
        &self.mats
    }

    pub fn masks(&self) -> &[u64; 8] {
        &self.masks
    }
}

/// 2 x 2 x 2 m of voxels. A brick that holds only one material is always `Uniform`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "BrickData", try_from = "BrickData")]
pub enum Brick {
    Uniform(Mat),
    Dense(Box<DenseBrick>),
}

impl std::fmt::Debug for Brick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Brick::Uniform(m) => write!(f, "Uniform({})", m.0),
            Brick::Dense(_) => write!(f, "Dense({} filled)", self.count()),
        }
    }
}

impl Brick {
    pub const EMPTY: Brick = Brick::Uniform(Mat::AIR);

    /// Builds a brick from 512 materials in the order x + 8 z + 64 y.
    pub fn from_mats(mats: &[u8; 512]) -> Brick {
        if mats.iter().all(|&m| m == mats[0]) {
            return Brick::Uniform(Mat(mats[0]));
        }
        let mut masks = [0u64; 8];
        for (i, &m) in mats.iter().enumerate() {
            if m != 0 {
                let (x, z, y) = (i & 7, i >> 3 & 7, i >> 6);
                let leaf = (x >> 2) + 2 * (z >> 2) + 4 * (y >> 2);
                masks[leaf] |= 1 << leaf_bit((x & 3) as i32, (y & 3) as i32, (z & 3) as i32);
            }
        }
        Brick::Dense(Box::new(DenseBrick { mats: *mats, masks }))
    }

    /// Material of a voxel; only the place inside the brick counts.
    #[inline(always)]
    pub fn get(&self, v: IVec3) -> Mat {
        match self {
            Brick::Uniform(m) => *m,
            Brick::Dense(d) => Mat(d.mats[voxel_in_brick(v)]),
        }
    }

    /// All 512 materials in the order x + 8 z + 64 y.
    pub fn to_mats(&self) -> [u8; 512] {
        match self {
            Brick::Uniform(m) => [m.0; 512],
            Brick::Dense(d) => d.mats,
        }
    }

    /// Fill bits of all 8 leaves.
    pub fn masks(&self) -> [u64; 8] {
        match self {
            Brick::Uniform(Mat::AIR) => [0; 8],
            Brick::Uniform(_) => [u64::MAX; 8],
            Brick::Dense(d) => d.masks,
        }
    }

    /// Number of voxels that are not air.
    pub fn count(&self) -> u32 {
        self.masks().iter().map(|m| m.count_ones()).sum()
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Brick::Uniform(Mat::AIR))
    }
}

#[derive(Serialize, Deserialize)]
enum BrickData {
    Uniform(Mat),
    Dense(Vec<u8>),
}

impl From<Brick> for BrickData {
    fn from(b: Brick) -> Self {
        match b {
            Brick::Uniform(m) => BrickData::Uniform(m),
            Brick::Dense(d) => BrickData::Dense(d.mats.to_vec()),
        }
    }
}

impl TryFrom<BrickData> for Brick {
    type Error = String;
    fn try_from(d: BrickData) -> Result<Self, String> {
        match d {
            BrickData::Uniform(m) => Ok(Brick::Uniform(m)),
            BrickData::Dense(v) => {
                let mats: &[u8; 512] =
                    v.as_slice().try_into().map_err(|_| format!("a brick has {} voxels", v.len()))?;
                Ok(Brick::from_mats(mats))
            }
        }
    }
}

/// The 64 bricks of a chunk, in the order x + 4 z + 16 y.
type Bricks = [Brick; 64];

/// 8 x 8 x 8 m of voxels.
#[derive(Clone, PartialEq, Eq)]
enum Chunk {
    /// All 64 bricks are full of one material. A chunk like that is never `Mixed`.
    Uniform(Mat),
    Mixed(Box<Bricks>),
    /// In the gutter of the planet: a second name for the chunk at this place, turned.
    Alias { at: [i16; 3], turn: Turn },
}

/// What a chunk holds, for drawing and saving.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ChunkView<'a> {
    Uniform(Mat),
    /// Order: x + 4 z + 16 y.
    Mixed(&'a [Brick; 64]),
    /// In the gutter of the planet: the same voxels as this chunk. `turn` changes directions
    /// here into directions there.
    Alias { chunk: u32, turn: Turn },
}

/// One brick for each material, to hand out bricks of uniform chunks by reference.
static UNIFORM: [Brick; 256] = {
    let mut all = [const { Brick::EMPTY }; 256];
    let mut i = 0;
    while i < 256 {
        std::mem::forget(std::mem::replace(&mut all[i], Brick::Uniform(Mat(i as u8))));
        i += 1;
    }
    all
};

/// A box of voxels: the world, a falling piece, a creature part or a held thing.
///
/// The grid of a planet holds all six faces, see `planet.rs`. Reading and writing works with
/// every address, also with those in the gutter beside a face. Only code that remembers
/// addresses, or that works on whole bricks, needs [`WorldInfo::canon`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "GridData", try_from = "GridData")]
pub struct VoxelGrid {
    info: WorldInfo,
    size: IVec3,   // in bricks
    chunks: IVec3, // in chunks, rounded up
    store: Vec<Chunk>,
    chunk_masks: Vec<u64>,
    count: u64,
}

impl std::fmt::Debug for VoxelGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VoxelGrid({} bricks, {} filled voxels)", self.size, self.count)
    }
}

#[inline(always)]
fn place(p: IVec3, size: IVec3) -> Option<usize> {
    let ok = (p.x as u32) < size.x as u32
        && (p.y as u32) < size.y as u32
        && (p.z as u32) < size.z as u32;
    ok.then(|| p.x as usize + size.x as usize * (p.z as usize + size.z as usize * p.y as usize))
}

/// The place of an index in a box, the reverse of [`place`].
fn place_of(i: usize, size: IVec3) -> IVec3 {
    let (i, sx, sz) = (i as i32, size.x, size.z);
    IVec3::new(i % sx, i / (sx * sz), i / sx % sz)
}

/// Place of a brick in the list of its chunk.
#[inline]
fn in_chunk(brick: IVec3) -> usize {
    let p = brick & 3;
    (p.x + 4 * p.z + 16 * p.y) as usize
}

impl VoxelGrid {
    /// The largest edge in bricks. Together with this limit no index overflows.
    pub const MAX_EDGE: u32 = 512;

    /// An empty grid without a sea. Each edge is 1 to 512 bricks; other values are clamped.
    pub fn new(size_bricks: UVec3) -> Self {
        let size = size_bricks.clamp(UVec3::ONE, UVec3::splat(Self::MAX_EDGE)).as_ivec3();
        let chunks: IVec3 = (size + 3) >> 2;
        let count = chunks.element_product() as usize;
        VoxelGrid {
            info: WorldInfo {
                shape: WorldShape::Flat,
                size_voxels: size * BRICK_V,
                sea_level: i32::MIN,
            },
            size,
            chunks,
            store: vec![Chunk::Uniform(Mat::AIR); count],
            chunk_masks: vec![0; count],
            count: 0,
        }
    }

    /// An empty planet without a sea. Panics if the shape is not valid.
    pub fn planet(shape: PlanetShape) -> Self {
        assert!(shape.is_valid(), "this planet cannot be made: {shape:?}");
        let mut g = Self::new(shape.size_bricks());
        g.info.shape = WorldShape::Planet(shape);
        for i in 0..g.store.len() {
            let here = place_of(i, g.chunks);
            if let Some((at, turn)) = shape.canon_chunk(here)
                && at != here
            {
                g.store[i] = Chunk::Alias { at: at.as_i16vec3().to_array(), turn };
            }
        }
        g
    }

    /// An empty grid for a piece of the planet. Panics if the patch is not valid.
    pub fn patch(patch: Patch, size_bricks: UVec3) -> Self {
        assert!(patch.is_valid(), "this piece cannot be made: {patch:?}");
        let mut g = Self::new(size_bricks);
        g.info.shape = WorldShape::Patch(patch);
        g
    }

    /// The smallest empty grid that holds this many voxels on each edge.
    pub fn for_voxels(size_voxels: IVec3) -> Self {
        let size: IVec3 = (size_voxels.max(IVec3::ONE) + 7) >> 3;
        Self::new(size.as_uvec3())
    }

    // ---- facts about the world ----

    pub fn info(&self) -> &WorldInfo {
        &self.info
    }

    /// Layers below this voxel layer can hold sea.
    pub fn set_sea_level(&mut self, layer: i32) {
        self.info.sea_level = layer;
    }

    /// Which way voxels fall at this voxel. The same in all worlds, see [`down_at`].
    pub fn down_at(&self, v: IVec3) -> Down {
        down_at(&self.info, voxel_center(v))
    }

    // ---- sizes and indices ----

    /// On a planet: the size of the atlas.
    pub fn size_voxels(&self) -> IVec3 {
        self.size * BRICK_V
    }

    pub fn size_bricks(&self) -> IVec3 {
        self.size
    }

    pub fn size_leaves(&self) -> IVec3 {
        self.size * 2
    }

    pub fn size_chunks(&self) -> IVec3 {
        self.chunks
    }

    /// Does this address mean a voxel of the grid? Also true for addresses beside a face.
    pub fn contains(&self, v: IVec3) -> bool {
        place(v, self.size * BRICK_V).is_some()
            && (!self.info.is_planet() || self.info.canon(v).is_some())
    }

    pub fn brick_count(&self) -> u32 {
        self.size.element_product() as u32
    }

    /// Brick order: x + size.x * (z + size.z * y). On a planet the bricks of the gutter have
    /// numbers too, but they always read as empty.
    #[inline]
    pub fn brick_index(&self, brick: IVec3) -> Option<u32> {
        place(brick, self.size).map(|i| i as u32)
    }

    /// The brick that holds this voxel. An address beside a face gives the brick of the next
    /// face; to read a voxel use [`Self::get`], because that brick lies turned.
    #[inline]
    pub fn brick_index_of_voxel(&self, v: IVec3) -> Option<u32> {
        let v = if self.info.is_planet() { self.info.canon(v)? } else { v };
        self.brick_index(v >> 3)
    }

    /// The place of a brick, counted in bricks. The reverse of [`Self::brick_index`].
    pub fn brick_pos(&self, index: u32) -> IVec3 {
        place_of(index as usize, self.size)
    }

    pub fn chunk_count(&self) -> u32 {
        self.store.len() as u32
    }

    /// Chunk order: x + size.x * (z + size.z * y), with [`Self::size_chunks`].
    pub fn chunk_index(&self, chunk: IVec3) -> Option<u32> {
        place(chunk, self.chunks).map(|i| i as u32)
    }

    pub fn chunk_pos(&self, index: u32) -> IVec3 {
        place_of(index as usize, self.chunks)
    }

    // ---- reading ----

    /// Outside the grid everything is air.
    #[inline(always)]
    pub fn get(&self, v: IVec3) -> Mat {
        let Some(c) = place(v >> 5, self.chunks) else { return Mat::AIR };
        match &self.store[c] {
            Chunk::Uniform(m) => *m,
            Chunk::Mixed(b) => b[in_chunk(v >> 3)].get(v),
            Chunk::Alias { .. } => self.get_beside(c, v),
        }
    }

    // The ways through the gutter of a planet stay out of the fast functions, so that these
    // are small enough to be built into the loops that call them.
    #[cold]
    #[inline(never)]
    fn get_beside(&self, chunk: usize, v: IVec3) -> Mat {
        let Chunk::Alias { at, turn } = &self.store[chunk] else { return Mat::AIR };
        self.get(turned_place(*at, *turn, v, CHUNK_V))
    }

    #[cold]
    #[inline(never)]
    fn mask_beside(&self, chunk: usize, leaf: IVec3) -> u64 {
        let Chunk::Alias { at, turn } = &self.store[chunk] else { return 0 };
        turn.back().mask(self.leaf_mask(turned_place(*at, *turn, leaf, 8)))
    }

    #[cold]
    #[inline(never)]
    fn set_beside(&mut self, chunk: usize, v: IVec3, m: Mat) -> Mat {
        let Chunk::Alias { at, turn } = self.store[chunk] else { return Mat::AIR };
        self.set(turned_place(at, turn, v, CHUNK_V), m)
    }

    /// A uniform chunk gets 64 bricks of its own, because one of them is about to change.
    #[cold]
    #[inline(never)]
    fn open_chunk(&mut self, chunk: usize, m: Mat) {
        self.store[chunk] = Chunk::Mixed(Box::new([(); 64].map(|_| Brick::Uniform(m))));
    }

    /// The brick at a place counted in bricks. Empty outside and in the gutter of a planet.
    /// Faster than going through `brick_index` and `brick`.
    #[inline]
    pub fn brick_at(&self, brick: IVec3) -> &Brick {
        let Some(c) = place(brick >> 2, self.chunks) else { return &UNIFORM[0] };
        match &self.store[c] {
            Chunk::Uniform(m) => &UNIFORM[m.0 as usize],
            Chunk::Mixed(b) => &b[in_chunk(brick)],
            Chunk::Alias { .. } => &UNIFORM[0],
        }
    }

    /// One bit per voxel of a 1 m block: x + 4 z + 16 y. Set for everything that is not
    /// air, so also for water. For rules about solids use [`Self::leaf_solid_mask`].
    #[inline(always)]
    pub fn leaf_mask(&self, leaf: IVec3) -> u64 {
        let Some(c) = place(leaf >> 3, self.chunks) else { return 0 };
        match &self.store[c] {
            Chunk::Uniform(Mat::AIR) => 0,
            Chunk::Uniform(_) => u64::MAX,
            Chunk::Mixed(b) => match &b[in_chunk(leaf >> 1)] {
                Brick::Uniform(Mat::AIR) => 0,
                Brick::Uniform(_) => u64::MAX,
                Brick::Dense(d) => {
                    let p = leaf & 1;
                    d.masks[(p.x + 2 * p.z + 4 * p.y) as usize]
                }
            },
            Chunk::Alias { .. } => self.mask_beside(c, leaf),
        }
    }

    /// Like [`Self::leaf_mask`], but only voxels for which `want` is true.
    pub fn leaf_mask_of(&self, leaf: IVec3, want: impl Fn(Mat) -> bool) -> u64 {
        if let Some(c) = place(leaf >> 3, self.chunks)
            && let Chunk::Alias { at, turn } = &self.store[c]
        {
            let there = turned_place(*at, *turn, leaf, 8);
            return turn.back().mask(self.mask_of_true_leaf(there, want));
        }
        self.mask_of_true_leaf(leaf, want)
    }

    fn mask_of_true_leaf(&self, leaf: IVec3, want: impl Fn(Mat) -> bool) -> u64 {
        match self.brick_at(leaf >> 1) {
            Brick::Uniform(m) => if !m.is_air() && want(*m) { u64::MAX } else { 0 },
            Brick::Dense(d) => {
                let p = leaf & 1;
                let first = voxel_in_brick(leaf << 2);
                let (mut left, mut out) = (d.masks[(p.x + 2 * p.z + 4 * p.y) as usize], 0);
                while left != 0 {
                    let b = left.trailing_zeros() as usize;
                    left &= left - 1;
                    let at = first + (b & 3) + 8 * (b >> 2 & 3) + 64 * (b >> 4);
                    if want(Mat(d.mats[at])) {
                        out |= 1 << b;
                    }
                }
                out
            }
        }
    }

    /// Solids and grains of a 1 m block, in the bit order of [`Self::leaf_mask`].
    pub fn leaf_solid_mask(&self, t: &MatTable, leaf: IVec3) -> u64 {
        self.leaf_mask_of(leaf, |m| t.is_solid(m))
    }

    /// Panics if the index is not below [`Self::brick_count`].
    pub fn brick(&self, index: u32) -> &Brick {
        assert!(index < self.brick_count(), "there is no brick {index}");
        self.brick_at(self.brick_pos(index))
    }

    /// The contents of a chunk. The fastest way to read a whole world.
    /// Panics if the index is not below [`Self::chunk_count`].
    pub fn chunk(&self, index: u32) -> ChunkView<'_> {
        match &self.store[index as usize] {
            Chunk::Uniform(m) => ChunkView::Uniform(*m),
            Chunk::Mixed(b) => ChunkView::Mixed(b),
            Chunk::Alias { at, turn } => {
                let at = I16Vec3::from_array(*at).as_ivec3();
                ChunkView::Alias { chunk: place(at, self.chunks).unwrap_or(0) as u32, turn: *turn }
            }
        }
    }

    /// One bit per brick that is not empty: x + 4 z + 16 y inside the chunk.
    pub fn chunk_mask(&self, chunk: IVec3) -> u64 {
        let Some(c) = place(chunk, self.chunks) else { return 0 };
        match &self.store[c] {
            Chunk::Alias { at, turn } => {
                let at = I16Vec3::from_array(*at).as_ivec3();
                turn.back().mask(self.chunk_mask(at))
            }
            _ => self.chunk_masks[c],
        }
    }

    /// Number of voxels that are not air. In a piece, which holds no liquid, these are its
    /// solids. A planet can hold more than this number can count; it then stays at the end.
    pub fn solid_count(&self) -> u32 {
        self.count.min(u32::MAX as u64) as u32
    }

    /// Every voxel that is not air, brick by brick in index order.
    pub fn filled(&self) -> impl Iterator<Item = (IVec3, Mat)> + '_ {
        let rows = (0..self.size.y).flat_map(move |y| (0..self.size.z).map(move |z| (y, z)));
        let bricks = rows.flat_map(move |(y, z)| {
            (0..self.chunks.x)
                .filter(move |&cx| {
                    let c = place(IVec3::new(cx, y >> 2, z >> 2), self.chunks);
                    c.is_some_and(|c| self.chunk_masks[c] != 0)
                })
                .flat_map(move |cx| (0..4).map(move |x| IVec3::new(4 * cx + x, y, z)))
        });
        bricks.filter(|&b| !self.brick_at(b).is_empty()).flat_map(move |b| {
            let (corner, brick) = (b * BRICK_V, self.brick_at(b));
            (0..512).filter_map(move |n| {
                let v = corner + IVec3::new(n & 7, n >> 6, n >> 3 & 7);
                let m = brick.get(v);
                (!m.is_air()).then_some((v, m))
            })
        })
    }

    /// Smallest box around everything that is not air: first voxel and one past the last.
    /// On a planet this is a box in the atlas.
    pub fn bounds(&self) -> Option<(IVec3, IVec3)> {
        self.filled().fold(None, |b, (v, _)| match b {
            None => Some((v, v + 1)),
            Some((lo, hi)) => Some((v.min(lo), hi.max(v + 1))),
        })
    }

    /// One number for the whole contents. Equal grids have equal numbers on every computer.
    pub fn hash(&self) -> u64 {
        const P: u64 = 0x0000_0100_0000_01b3;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut add = |n: u64| h = (h ^ n).wrapping_mul(P).rotate_left(23);
        for n in self.size.to_array() {
            add(n as u64);
        }
        for y in 0..self.size.y {
            for z in 0..self.size.z {
                for x in 0..self.size.x {
                    match self.brick_at(IVec3::new(x, y, z)) {
                        Brick::Uniform(m) => add(m.0 as u64),
                        Brick::Dense(d) => {
                            add(256);
                            for word in d.mats.as_chunks::<8>().0 {
                                add(u64::from_le_bytes(*word));
                            }
                        }
                    }
                }
            }
        }
        h
    }

    /// Every voxel, air too, whose middle is closer than `radius` metres to a place in metres,
    /// with this distance. True addresses, in rising order of y, z, x. For blasts, tools,
    /// fire. Works over the seams of the planet and at the points where three faces meet.
    pub fn ball(&self, at: Vec3, radius: f32) -> Vec<(IVec3, f32)> {
        let mut out = Vec::new();
        if !(radius > 0.0 && radius.is_finite() && at.is_finite()) {
            return out;
        }
        let mut add = |lo: IVec3, hi: IVec3, middle: &dyn Fn(IVec3) -> Vec3| {
            for y in lo.y..hi.y {
                for z in lo.z..hi.z {
                    for x in lo.x..hi.x {
                        let v = IVec3::new(x, y, z);
                        let square = middle(v).distance_squared(at);
                        if square < radius * radius {
                            out.push((v, square.sqrt()));
                        }
                    }
                }
            }
        };
        if self.info.shape == WorldShape::Flat {
            let lo = crate::voxel_at(at - radius).max(IVec3::ZERO);
            let hi = (crate::voxel_at(at + radius) + 1).min(self.size_voxels());
            add(lo, hi, &voxel_center);
            return out;
        }
        for b in self.bricks_near(at, radius) {
            let corner = b * BRICK_V;
            add(corner, corner + BRICK_V, &|v| self.info.center(v));
        }
        out.sort_unstable_by_key(|(v, _)| (v.y, v.z, v.x));
        out
    }

    /// True places of all bricks that a ball can touch, on the planet or in a piece of it.
    fn bricks_near(&self, at: Vec3, radius: f32) -> Vec<IVec3> {
        let near = |b: IVec3| {
            let corners = self.info.box_corners(b * BRICK_V, (b + 1) * BRICK_V);
            let middle = corners.iter().sum::<Vec3>() / 8.0;
            let size = corners.iter().map(|c| c.distance(middle)).fold(0.0, f32::max);
            middle.distance(at) <= radius + size + 0.1
        };
        let WorldShape::Planet(p) = &self.info.shape else {
            return (0..self.brick_count()).map(|i| self.brick_pos(i)).filter(|&b| near(b)).collect();
        };
        // Search from the brick below or above the point, from neighbour to neighbour.
        let mut start = self.info.voxel_at(at);
        start.y = start.y.clamp(0, p.layers - 1);
        let first: IVec3 = start >> 3;
        let mut seen = std::collections::BTreeSet::from([first.to_array()]);
        let (mut todo, mut out) = (vec![first], Vec::new());
        while let Some(b) = todo.pop() {
            if !near(b) {
                continue;
            }
            out.push(b);
            for d in Down::ALL {
                if let Some((next, _)) = p.canon_brick(b + d.step())
                    && seen.insert(next.to_array())
                {
                    todo.push(next);
                }
            }
        }
        out
    }

    // ---- pieces ----

    /// Copies parts of 1 m blocks into a tight grid of their own, in the bit order of
    /// [`Self::leaf_mask`]. Returns it with the address of its voxel (0, 0, 0) here, for
    /// `Piece::origin`. A piece of the planet becomes a [`Patch`] and keeps its bent shape;
    /// the world stays as it is.
    ///
    /// On the planet the leaves must have true addresses. Its grid starts at a whole block.
    pub fn copy_out(&self, leaves: &[(IVec3, u64)]) -> (VoxelGrid, IVec3) {
        let used = || leaves.iter().filter(|l| l.1 != 0);
        let voxels = |&(leaf, mask): &(IVec3, u64)| {
            (0..64).filter(move |b| mask >> b & 1 == 1).map(move |b| {
                leaf * LEAF_V + IVec3::new(b & 3, b >> 4, b >> 2 & 3)
            })
        };
        if let WorldShape::Planet(p) = &self.info.shape
            && let Some((patch, size)) = p.patch_around(used().map(|l| l.0))
        {
            let mut out = VoxelGrid::patch(patch, (size + 1) / 2);
            for at in used().flat_map(voxels) {
                if let Some((v, _)) = patch.from_home(at) {
                    out.set(v, self.get(at));
                }
            }
            return (out, p.atlas(patch.face as usize, patch.corner));
        }
        let mut b: Option<(IVec3, IVec3)> = None;
        for v in used().flat_map(voxels) {
            b = Some(b.map_or((v, v + 1), |b| (b.0.min(v), b.1.max(v + 1))));
        }
        let Some((lo, hi)) = b else { return (VoxelGrid::for_voxels(IVec3::ONE), IVec3::ZERO) };
        // Whole blocks keep the rays through pieces of the planet fast.
        let lo = if self.info.shape == WorldShape::Flat { lo } else { lo & -LEAF_V };
        let mut out = VoxelGrid::for_voxels(hi - lo);
        if let WorldShape::Patch(p) = self.info.shape {
            out.info.shape = WorldShape::Patch(Patch { corner: p.corner + lo, ..p });
        }
        for at in used().flat_map(voxels) {
            out.set(at - lo, self.get(at));
        }
        (out, lo)
    }

    // ---- writing ----

    /// Returns the old material. Writing outside the grid does nothing and returns air.
    /// The world itself is only changed through `Edits`.
    pub fn set(&mut self, v: IVec3, m: Mat) -> Mat {
        let brick = v >> 3;
        let (Some(_), Some(c)) = (place(brick, self.size), place(brick >> 2, self.chunks)) else {
            return Mat::AIR;
        };
        match self.store[c] {
            Chunk::Mixed(_) => {}
            Chunk::Alias { .. } => return self.set_beside(c, v, m),
            Chunk::Uniform(u) => {
                if u == m || !self.may_hold(c) {
                    return u;
                }
                self.open_chunk(c, u);
            }
        }
        let Chunk::Mixed(bricks) = &mut self.store[c] else { return Mat::AIR };
        let slot = in_chunk(brick);
        let b = &mut bricks[slot];
        let old = b.get(v);
        if old == m {
            return old;
        }
        if let Brick::Uniform(u) = *b {
            let masks = if u.is_air() { [0; 8] } else { [u64::MAX; 8] };
            *b = Brick::Dense(Box::new(DenseBrick { mats: [u.0; 512], masks }));
        }
        let mut same = false;
        if let Brick::Dense(d) = b {
            d.mats[voxel_in_brick(v)] = m.0;
            let l: IVec3 = (v >> 2) & 1;
            let p: IVec3 = v & 3;
            let mask = &mut d.masks[(l.x + 2 * l.z + 4 * l.y) as usize];
            let bit = 1u64 << leaf_bit(p.x, p.y, p.z);
            if m.is_air() {
                *mask &= !bit;
                self.count -= 1;
            } else {
                *mask |= bit;
                self.count += old.is_air() as u64;
            }
            same = if m.is_air() {
                d.masks == [0; 8]
            } else {
                d.masks == [u64::MAX; 8] && d.mats.iter().all(|&n| n == m.0)
            };
        }
        if same {
            *b = Brick::Uniform(m);
        }
        let empty = b.is_empty();
        self.mark(c, slot, !empty);
        if same {
            self.join(c);
        }
        old
    }

    /// The empty quarter beyond a corner of a face can hold nothing: such a chunk stays
    /// uniform air for ever, so only uniform chunks have to ask.
    fn may_hold(&self, chunk: usize) -> bool {
        match &self.info.shape {
            WorldShape::Planet(p) => p.is_face_chunk(place_of(chunk, self.chunks)),
            _ => true,
        }
    }

    /// Replaces a whole brick. Panics if the index is not below [`Self::brick_count`].
    /// In the gutter of a planet this writes the turned brick of the next face.
    pub fn set_brick(&mut self, index: u32, b: Brick) {
        assert!(index < self.brick_count(), "there is no brick {index}");
        let brick = self.brick_pos(index);
        let Some(c) = place(brick >> 2, self.chunks) else { return };
        if let Chunk::Alias { at, turn } = &self.store[c] {
            let (to, turn) = (turned_place(*at, *turn, brick, 4), *turn);
            if let Some(i) = self.brick_index(to) {
                self.set_brick(i, turned_brick(&b, turn));
            }
            return;
        }
        if let Chunk::Uniform(u) = self.store[c] {
            if b == Brick::Uniform(u) || !self.may_hold(c) {
                return;
            }
            self.open_chunk(c, u);
        }
        let Chunk::Mixed(bricks) = &mut self.store[c] else { return };
        let (slot, uniform) = (in_chunk(brick), matches!(b, Brick::Uniform(_)));
        let old = std::mem::replace(&mut bricks[slot], b);
        let new = &bricks[slot];
        self.count = self.count - old.count() as u64 + new.count() as u64;
        let filled = !new.is_empty();
        self.mark(c, slot, filled);
        if uniform {
            self.join(c);
        }
    }

    /// Writes a whole chunk at once, for making worlds. Bricks outside of the grid, chunks
    /// outside of it and chunks in the gutter of a planet are left out.
    pub fn set_chunk(&mut self, chunk: IVec3, mut bricks: Box<[Brick; 64]>) {
        let Some(c) = place(chunk, self.chunks) else { return };
        if matches!(self.store[c], Chunk::Alias { .. }) || !self.may_hold(c) {
            return;
        }
        let mut mask = 0;
        for (n, b) in bricks.iter_mut().enumerate() {
            let p = chunk * 4 + IVec3::new(n as i32 & 3, n as i32 >> 4, n as i32 >> 2 & 3);
            if place(p, self.size).is_none() {
                *b = Brick::EMPTY;
            }
            mask |= (!b.is_empty() as u64) << n;
        }
        let count = |all: &Bricks| all.iter().map(|b| b.count() as u64).sum::<u64>();
        self.count += count(&bricks);
        self.count -= match &self.store[c] {
            Chunk::Mixed(old) => count(old),
            Chunk::Uniform(m) if !m.is_air() => 64 * 512,
            _ => 0,
        };
        self.chunk_masks[c] = mask;
        self.store[c] = Chunk::Mixed(bricks);
        self.join(c);
    }

    /// Fills the box from `lo` up to, but not including, `hi`. Whole bricks are written at
    /// once. On a planet the box may reach up to 32 voxels beside a face.
    pub fn fill_box(&mut self, lo: IVec3, hi: IVec3, m: Mat) {
        let (lo, hi) = (lo.max(IVec3::ZERO), hi.min(self.size_voxels()));
        if lo.cmpge(hi).any() {
            return;
        }
        let b0: IVec3 = lo >> 3;
        let b1: IVec3 = (hi - 1) >> 3;
        for y in b0.y..=b1.y {
            for z in b0.z..=b1.z {
                for x in b0.x..=b1.x {
                    let b = IVec3::new(x, y, z);
                    let (from, to) = (lo.max(b * BRICK_V), hi.min((b + 1) * BRICK_V));
                    let Some(i) = self.brick_index(b) else { continue };
                    if to - from == IVec3::splat(BRICK_V) {
                        self.set_brick(i, Brick::Uniform(m));
                        continue;
                    }
                    let mut mats = self.brick_copy(b).to_mats();
                    for vy in from.y..to.y {
                        for vz in from.z..to.z {
                            let row = voxel_in_brick(IVec3::new(from.x, vy, vz));
                            mats[row..row + (to.x - from.x) as usize].fill(m.0);
                        }
                    }
                    self.set_brick(i, Brick::from_mats(&mats));
                }
            }
        }
    }

    /// The brick at a place counted in bricks, as it looks from there: beside a face it is
    /// the turned brick of the next face. Empty outside.
    pub fn brick_copy(&self, brick: IVec3) -> Brick {
        if let Some(c) = place(brick >> 2, self.chunks)
            && let Chunk::Alias { at, turn } = &self.store[c]
        {
            return turned_brick(self.brick_at(turned_place(*at, *turn, brick, 4)), turn.back());
        }
        self.brick_at(brick).clone()
    }

    fn mark(&mut self, chunk: usize, slot: usize, filled: bool) {
        if filled {
            self.chunk_masks[chunk] |= 1 << slot;
        } else {
            self.chunk_masks[chunk] &= !(1 << slot);
        }
    }

    /// Makes a chunk `Uniform` again if all of its bricks are the same.
    fn join(&mut self, chunk: usize) {
        if let Chunk::Mixed(b) = &self.store[chunk]
            && let Brick::Uniform(m) = b[0]
            && b.iter().all(|b| matches!(b, Brick::Uniform(n) if *n == m))
        {
            self.store[chunk] = Chunk::Uniform(m);
        }
    }

    /// Bytes in main memory, about.
    pub fn memory(&self) -> usize {
        let chunk = |c: &Chunk| match c {
            Chunk::Mixed(b) => {
                let dense = b.iter().filter(|b| matches!(b, Brick::Dense(_))).count();
                size_of::<Bricks>() + dense * size_of::<DenseBrick>()
            }
            _ => 0,
        };
        self.store.iter().map(chunk).sum::<usize>()
            + self.store.len() * (size_of::<Chunk>() + size_of::<u64>())
    }
}

/// The true place of a cell in the gutter. A chunk has `n` of these cells on an edge.
fn turned_place(chunk: [i16; 3], turn: Turn, cell: IVec3, n: i32) -> IVec3 {
    I16Vec3::from_array(chunk).as_ivec3() * n + turn.inside(cell & (n - 1), n)
}

fn turned_brick(b: &Brick, turn: Turn) -> Brick {
    let Brick::Dense(d) = b else { return b.clone() };
    let mut mats = [0; 512];
    for (n, &m) in d.mats.iter().enumerate() {
        let n = n as i32;
        mats[voxel_in_brick(turn.inside(IVec3::new(n & 7, n >> 6, n >> 3 & 7), 8))] = m;
    }
    Brick::from_mats(&mats)
}

/// The form in files. Small grids only: a world is saved as its changed bricks.
#[derive(Serialize, Deserialize)]
struct GridData {
    size: [u32; 3],
    info: WorldInfo,
    bricks: Vec<Brick>,
}

impl From<VoxelGrid> for GridData {
    fn from(g: VoxelGrid) -> Self {
        let bricks = (0..g.brick_count()).map(|i| g.brick(i).clone()).collect();
        GridData { size: g.size.as_uvec3().to_array(), info: g.info, bricks }
    }
}

impl TryFrom<GridData> for VoxelGrid {
    type Error = String;
    fn try_from(d: GridData) -> Result<Self, String> {
        let size = UVec3::from_array(d.size);
        if size.cmplt(UVec3::ONE).any() || size.cmpgt(UVec3::splat(Self::MAX_EDGE)).any() {
            return Err(format!("a grid has the size {size}"));
        }
        if d.bricks.len() as u32 != size.element_product() {
            return Err(format!("a grid of size {size} has {} bricks", d.bricks.len()));
        }
        let mut g = match d.info.shape {
            WorldShape::Flat => VoxelGrid::new(size),
            WorldShape::Planet(p) if p.is_valid() && p.size_bricks() == size => VoxelGrid::planet(p),
            WorldShape::Patch(p) if p.is_valid() => VoxelGrid::patch(p, size),
            _ => return Err("a grid has an impossible shape".into()),
        };
        g.info.sea_level = d.info.sea_level;
        for (i, b) in d.bricks.into_iter().enumerate() {
            if !b.is_empty() {
                g.set_brick(i as u32, b);
            }
        }
        Ok(g)
    }
}
