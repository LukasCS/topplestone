use crate::{Down, Mat, MatTable, WorldInfo, WorldShape, down_at, voxel_center};
use glam::{IVec3, UVec3};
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
    #[inline]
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

/// A box of voxels: the world, a falling piece, a creature part or a held thing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "GridData", try_from = "GridData")]
pub struct VoxelGrid {
    info: WorldInfo,
    size: IVec3,   // in bricks
    chunks: IVec3, // in chunks, rounded up
    bricks: Vec<Brick>,
    chunk_masks: Vec<u64>,
    count: u32,
}

impl std::fmt::Debug for VoxelGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VoxelGrid({} bricks, {} filled voxels)", self.size, self.count)
    }
}

#[inline]
fn place(p: IVec3, size: IVec3) -> Option<usize> {
    let ok = (p.x as u32) < size.x as u32
        && (p.y as u32) < size.y as u32
        && (p.z as u32) < size.z as u32;
    ok.then(|| p.x as usize + size.x as usize * (p.z as usize + size.z as usize * p.y as usize))
}

impl VoxelGrid {
    /// The largest edge in bricks. Together with this limit no index overflows.
    pub const MAX_EDGE: u32 = 512;

    /// An empty grid without a sea. Each edge is 1 to 512 bricks; other values are clamped.
    pub fn new(size_bricks: UVec3) -> Self {
        let size = size_bricks.clamp(UVec3::ONE, UVec3::splat(Self::MAX_EDGE)).as_ivec3();
        let chunks = (size + 3) >> 2;
        VoxelGrid {
            info: WorldInfo {
                shape: WorldShape::Flat,
                size_voxels: size * BRICK_V,
                sea_level: i32::MIN,
            },
            size,
            chunks,
            bricks: vec![Brick::EMPTY; size.element_product() as usize],
            chunk_masks: vec![0; chunks.element_product() as usize],
            count: 0,
        }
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

    /// Which way things fall at this voxel.
    pub fn down_at(&self, v: IVec3) -> Down {
        down_at(&self.info, voxel_center(v))
    }

    // ---- sizes and indices ----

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

    pub fn contains(&self, v: IVec3) -> bool {
        place(v, self.size * BRICK_V).is_some()
    }

    pub fn brick_count(&self) -> u32 {
        self.bricks.len() as u32
    }

    /// Brick order: x + size.x * (z + size.z * y).
    #[inline]
    pub fn brick_index(&self, brick: IVec3) -> Option<u32> {
        place(brick, self.size).map(|i| i as u32)
    }

    #[inline]
    pub fn brick_index_of_voxel(&self, v: IVec3) -> Option<u32> {
        self.brick_index(v >> 3)
    }

    /// The place of a brick, counted in bricks. The reverse of [`Self::brick_index`].
    pub fn brick_pos(&self, index: u32) -> IVec3 {
        let (i, sx, sz) = (index as i32, self.size.x, self.size.z);
        IVec3::new(i % sx, i / (sx * sz), i / sx % sz)
    }

    // ---- reading ----

    /// Outside the grid everything is air.
    #[inline]
    pub fn get(&self, v: IVec3) -> Mat {
        match place(v >> 3, self.size) {
            Some(i) => self.bricks[i].get(v),
            None => Mat::AIR,
        }
    }

    /// One bit per voxel of a 1 m block: x + 4 z + 16 y. Set for everything that is not
    /// air, so also for water. For rules about solids use [`Self::leaf_solid_mask`].
    #[inline]
    pub fn leaf_mask(&self, leaf: IVec3) -> u64 {
        match place(leaf >> 1, self.size).map(|i| &self.bricks[i]) {
            None | Some(Brick::Uniform(Mat::AIR)) => 0,
            Some(Brick::Uniform(_)) => u64::MAX,
            Some(Brick::Dense(d)) => {
                let p = leaf & 1;
                d.masks[(p.x + 2 * p.z + 4 * p.y) as usize]
            }
        }
    }

    /// Like [`Self::leaf_mask`], but only voxels for which `want` is true.
    pub fn leaf_mask_of(&self, leaf: IVec3, want: impl Fn(Mat) -> bool) -> u64 {
        let all = self.leaf_mask(leaf);
        if all == 0 {
            return 0;
        }
        let Some(i) = place(leaf >> 1, self.size) else { return 0 };
        match &self.bricks[i] {
            Brick::Uniform(m) => if want(*m) { u64::MAX } else { 0 },
            Brick::Dense(d) => {
                let first = voxel_in_brick(leaf << 2);
                let (mut left, mut out) = (all, 0);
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
        &self.bricks[index as usize]
    }

    /// One bit per brick that is not empty: x + 4 z + 16 y inside the chunk.
    pub fn chunk_mask(&self, chunk: IVec3) -> u64 {
        place(chunk, self.chunks).map_or(0, |i| self.chunk_masks[i])
    }

    /// Number of voxels that are not air. In a piece, which holds no liquid, these are its solids.
    pub fn solid_count(&self) -> u32 {
        self.count
    }

    /// Every voxel that is not air, brick by brick in index order.
    pub fn filled(&self) -> impl Iterator<Item = (IVec3, Mat)> + '_ {
        (0..self.brick_count()).filter(|&i| !self.brick(i).is_empty()).flat_map(move |i| {
            let (corner, brick) = (self.brick_pos(i) * BRICK_V, self.brick(i));
            (0..512).filter_map(move |n| {
                let v = corner + IVec3::new(n & 7, n >> 6, n >> 3 & 7);
                let m = brick.get(v);
                (!m.is_air()).then_some((v, m))
            })
        })
    }

    /// Smallest box around everything that is not air: first voxel and one past the last.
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
        for b in &self.bricks {
            match b {
                Brick::Uniform(m) => add(m.0 as u64),
                Brick::Dense(d) => {
                    add(256);
                    for word in d.mats.as_chunks::<8>().0 {
                        add(u64::from_le_bytes(*word));
                    }
                }
            }
        }
        h
    }

    // ---- writing ----

    /// Returns the old material. Writing outside the grid does nothing and returns air.
    /// The world itself is only changed through `Edits`.
    pub fn set(&mut self, v: IVec3, m: Mat) -> Mat {
        let Some(i) = place(v >> 3, self.size) else { return Mat::AIR };
        let old = self.bricks[i].get(v);
        if old == m {
            return old;
        }
        let was_empty = self.bricks[i].is_empty();
        if let Brick::Uniform(u) = self.bricks[i] {
            let masks = if u.is_air() { [0; 8] } else { [u64::MAX; 8] };
            self.bricks[i] = Brick::Dense(Box::new(DenseBrick { mats: [u.0; 512], masks }));
        }
        if let Brick::Dense(d) = &mut self.bricks[i] {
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
                self.count += old.is_air() as u32;
            }
            let same = if m.is_air() {
                d.masks == [0; 8]
            } else {
                d.masks == [u64::MAX; 8] && d.mats.iter().all(|&n| n == m.0)
            };
            if same {
                self.bricks[i] = Brick::Uniform(m);
            }
        }
        if was_empty != self.bricks[i].is_empty() {
            self.mark_chunk(v >> 3, was_empty);
        }
        old
    }

    /// Replaces a whole brick. Panics if the index is not below [`Self::brick_count`].
    pub fn set_brick(&mut self, index: u32, b: Brick) {
        let old = std::mem::replace(&mut self.bricks[index as usize], b);
        let new = &self.bricks[index as usize];
        self.count = self.count - old.count() + new.count();
        let filled = !new.is_empty();
        self.mark_chunk(self.brick_pos(index), filled);
    }

    /// Fills the box from `lo` up to, but not including, `hi`. Whole bricks are written at once.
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
                    let mut mats = self.brick(i).to_mats();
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

    fn mark_chunk(&mut self, brick: IVec3, filled: bool) {
        if let Some(c) = place(brick >> 2, self.chunks) {
            let p = brick & 3;
            let bit = 1u64 << leaf_bit(p.x, p.y, p.z);
            if filled {
                self.chunk_masks[c] |= bit;
            } else {
                self.chunk_masks[c] &= !bit;
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct GridData {
    size: [u32; 3],
    info: WorldInfo,
    bricks: Vec<Brick>,
}

impl From<VoxelGrid> for GridData {
    fn from(g: VoxelGrid) -> Self {
        GridData { size: g.size.as_uvec3().to_array(), info: g.info, bricks: g.bricks }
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
        let mut g = VoxelGrid::new(size);
        g.info.shape = d.info.shape;
        g.info.sea_level = d.info.sea_level;
        for (i, b) in d.bricks.into_iter().enumerate() {
            if !b.is_empty() {
                g.set_brick(i as u32, b);
            }
        }
        Ok(g)
    }
}
