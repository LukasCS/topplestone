//! The ground: one height for each column, then layers of materials, then the sea, the
//! pond water and bedrock.
//!
//! Everything here is quiet by construction: loose materials (sand, gravel) only lie where
//! no neighbour column is more than one voxel lower, and no dry place lies below the sea.

use crate::noise::{hills, value};
use crate::plan::{Frame, Plan, SEA_LAYER, SEA_M, middle_of};
use glam::{IVec2, IVec3, Vec2};
use tp_core::{Brick, Mat, VOXEL_M, VoxelGrid};
use tp_data::PackSet;

/// The materials of the base game that the generator uses.
#[derive(Copy, Clone)]
pub struct Mats {
    pub grass: Mat,
    pub dirt: Mat,
    pub sand: Mat,
    pub gravel: Mat,
    pub clay: Mat,
    pub stone: Mat,
    pub dark_stone: Mat,
    pub old_stone: Mat,
    pub brick: Mat,
    pub planks: Mat,
    pub oak_log: Mat,
    pub thatch: Mat,
    pub iron: Mat,
    pub copper: Mat,
    pub lamp: Mat,
    pub wool_red: Mat,
    pub glass: Mat,
}

impl Mats {
    /// A material that a broken core pack lacks becomes rubble.
    pub fn find(packs: &PackSet) -> Mats {
        let m = |name: &str| packs.mats.find(&format!("core:{name}")).unwrap_or(Mat::RUBBLE);
        Mats {
            grass: m("grass"),
            dirt: m("dirt"),
            sand: m("sand"),
            gravel: m("gravel"),
            clay: m("clay"),
            stone: m("stone"),
            dark_stone: m("dark_stone"),
            old_stone: m("old_stone"),
            brick: m("brick"),
            planks: m("planks"),
            oak_log: m("oak_log"),
            thatch: m("thatch"),
            iron: m("iron"),
            copper: m("copper"),
            lamp: m("lamp"),
            wool_red: m("wool_red"),
            glass: m("glass"),
        }
    }
}

/// Depth of the pond in voxels.
pub const POND_DEPTH: i32 = 6;
/// Width of the earth bank around the pond, in voxels.
pub const BANK: i32 = 4;
/// Half the width of the opening of the sluice gate, in voxels.
pub const GATE_HALF: i32 = 4;

/// The pond, in voxels of the plan.
#[derive(Copy, Clone)]
pub struct Pond {
    pub middle: IVec2,
    pub radius: i32,
    /// First layer above the water.
    pub level: i32,
}

impl Pond {
    pub fn new(plan: &Plan) -> Pond {
        Pond {
            middle: crate::plan::cell_of(plan.pond),
            radius: (plan.pond_radius / VOXEL_M) as i32,
            level: plan.pond_level,
        }
    }

    /// Floor layer of a column inside the water, or `None` outside.
    fn floor(&self, c: IVec2) -> Option<i32> {
        let d = middle_of(c - self.middle) / VOXEL_M;
        let r = d.length();
        if r > self.radius as f32 {
            return None;
        }
        // Flat and deep; only the side away from the gate slopes up to the shore.
        let shore = (r - (self.radius - 5) as f32).max(0.0);
        let rise = if d.x > 0.0 { (shore as i32).min(POND_DEPTH - 2) } else { 0 };
        Some(self.level - POND_DEPTH + rise)
    }

    /// The bank right around the water, and the sill under the sluice gate.
    fn bank(&self, c: IVec2) -> bool {
        let r = (middle_of(c - self.middle) / VOXEL_M).length();
        r > self.radius as f32 && r <= (self.radius + BANK) as f32
    }

    /// The narrow way through the bank that the gate closes.
    pub fn notch(&self, c: IVec2) -> bool {
        let d = c - self.middle;
        d.y >= -GATE_HALF && d.y < GATE_HALF && d.x < 0 && self.bank(c)
    }
}

/// Ground of the pond, its bank and the way through it: the first free layer, and the layer
/// that a neighbour can lean on. `None` for all other places.
pub fn pond_column(pond: &Pond, cell: IVec2) -> Option<(i32, i32)> {
    if let Some(floor) = pond.floor(cell) {
        Some((floor, pond.level))
    } else if pond.notch(cell) {
        Some((pond.level - POND_DEPTH, pond.level - POND_DEPTH))
    } else if pond.bank(cell) {
        Some((pond.level + 2, pond.level + 2))
    } else {
        None
    }
}

/// What the generator knows about one place of the ground.
#[derive(Copy, Clone)]
pub struct Column {
    /// Number of solid layers: the first free layer.
    pub top: i32,
    pub surface: Mat,
    /// Layers of the material below the surface, down to the rock.
    soil: Mat,
    soil_depth: i32,
    /// Layers below this one are dark stone.
    dark: i32,
    /// Fresh water fills the layers from `top` up to here.
    water: i32,
}

pub struct Land<'a> {
    pub plan: &'a Plan,
    pub seed: u64,
    pub frame: Frame,
    pub pond: Pond,
}

pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distance from `p` to the line through `points`, and how far along the line that is.
pub fn along_line(p: Vec2, points: &[Vec2]) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0);
    let mut gone = 0.0;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let ab = b - a;
        let len = ab.length();
        let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        let d = (p - (a + ab * t)).length();
        if d < best.0 {
            best = (d, gone + len * t);
        }
        gone += len;
    }
    best
}

pub fn line_length(points: &[Vec2]) -> f32 {
    points.windows(2).map(|p| (p[1] - p[0]).length()).sum()
}

impl Land<'_> {
    /// Height in metres of the natural island with its hills, before flat places,
    /// the stream and the pond.
    fn natural(&self, p: Vec2) -> (f32, f32) {
        let plan = self.plan;
        let scale = (plan.radius / 110.0).max(0.45);
        let warp = hills(self.seed, p, 46.0 * scale, 10) * 34.0 * scale
            + hills(self.seed, p, 15.0 * scale, 20) * 10.0 * scale;
        let inland = plan.radius - p.length() + warp;
        let mut h = if inland > 0.0 {
            SEA_M
                + (inland * 0.14).min(2.6)
                + smooth(inland / 22.0) * hills(self.seed, p, 34.0, 30) * 7.0 * scale
                + smooth(inland / 8.0) * hills(self.seed, p, 9.0, 40) * 1.2
        } else {
            SEA_M - (-inland * 0.3).min(7.0) + hills(self.seed, p, 11.0, 50) * 1.6
        };

        // The crag: a steep rocky height with ledges.
        let d = (p - plan.crag).length()
            + hills(self.seed, p, 16.0 * scale, 60) * 12.0 * scale;
        let t = smooth(1.0 - d / plan.crag_radius);
        if t > 0.0 {
            h += (plan.crag_top - h) * t;
            h += hills(self.seed, p, 6.0, 70) * 3.0 * t * (1.0 - t) * 2.0;
        }

        // The hill of the Topplestone, flat on top.
        let d = (p - plan.stone).length();
        let t = smooth((plan.stone_hill - d) / (plan.stone_hill - plan.stone_flat));
        h += (plan.stone_top - h) * t;
        (h, inland)
    }

    /// Height in metres of the finished ground.
    pub fn height(&self, p: Vec2) -> f32 {
        let plan = self.plan;
        let (mut h, inland) = self.natural(p);

        // The bay with its sandy shore beside the Hearth.
        let out = plan.hearth.normalize_or(Vec2::NEG_X);
        let from = p - plan.hearth;
        let (along, beside) = (from.dot(out), from.perp_dot(out).abs());
        let wave = hills(self.seed, p, 17.0, 80) * plan.bay * 0.45
            + hills(self.seed, p, 6.0, 85) * 2.2;
        // How far into the bay, with rounded corners.
        let (a, b) = (along - plan.beach, plan.bay - beside);
        let round = plan.bay * 0.8;
        let corner = Vec2::new((round - a).max(0.0), (round - b).max(0.0)).length();
        let deep = a.min(b).min(round - corner) + wave;
        if deep > 0.0 {
            h = h.min(SEA_M - (deep * 0.3).min(4.0));
        } else {
            // Around it the ground climbs gently, so that there is no cliff.
            h = h.min(SEA_M - deep * 0.26);
        }

        // A flat approach in front of the cave.
        let mouth = self.cave_mouth();
        let t = smooth((6.0 - (p - mouth).length()) / 4.0);
        if t > 0.0 {
            h += (self.cave_floor_m() - h) * t;
        }

        // The pond lies on a shelf; on the far side of its bank the dry stream begins.
        let pond_d = (p - plan.pond).length();
        let rim = plan.pond_radius + BANK as f32 * VOXEL_M;
        let level = self.pond.level as f32 * VOXEL_M;
        let shelf = level + 0.5 - (pond_d - rim - 2.0).max(0.0) * 0.45;
        if inland > 4.0 {
            h = h.max(shelf).min(level + 0.5 + (pond_d - rim - 1.0).max(0.0) * 0.7);
        }

        let (stream_d, gone) = self.stream(p);
        if stream_d < 14.0 {
            let start = level - POND_DEPTH as f32 * VOXEL_M - 0.25;
            let part = gone / (line_length(plan.stream) * 0.72);
            let bed = (start - (start - (SEA_M + 0.25)) * part).max(SEA_M + 0.25);
            let half = 0.8 + hills(self.seed, p, 8.0, 86) * 0.8;
            h = h.min(bed + (stream_d - half).max(0.0) * 0.8);
        }

        // Ground under the Hearth ring and the hut is flat.
        for (middle, flat, fade) in [(plan.hearth, 11.0, 6.0), (plan.hut, 5.0, 5.0)] {
            let t = smooth((flat + fade - (p - middle).length()) / fade);
            h += (plan.floor - h) * t;
        }

        // No dry hole may lie below the sea inland.
        if inland > 3.0 && deep < -7.0 {
            h = h.max(SEA_M + 0.25);
        }
        h
    }

    /// Distance to the stream bed and how far along it. It winds, except where it leaves
    /// the gate.
    pub fn stream(&self, p: Vec2) -> (f32, f32) {
        let free = smooth(((p - self.plan.stream[0]).length() - 2.0) / 8.0);
        let bend = Vec2::new(hills(self.seed, p, 13.0, 87), hills(self.seed, p, 13.0, 97));
        along_line(p + bend * 7.0 * free, self.plan.stream)
    }

    pub fn cave_mouth(&self) -> Vec2 {
        self.plan.cave - Vec2::new(0.0, self.plan.cave_way)
    }

    /// Height of the cave floor: the natural ground at the mouth.
    pub fn cave_floor_m(&self) -> f32 {
        let h = self.natural(self.cave_mouth()).0.max(SEA_M + 1.5);
        (h / VOXEL_M).floor() * VOXEL_M
    }

    pub fn top(&self, p: Vec2) -> i32 {
        (self.height(p) / VOXEL_M + 0.5).floor() as i32
    }
}

/// All columns of the world, in the order x + size * z (world columns).
pub struct Heights {
    pub size: IVec2,
    pub columns: Vec<Column>,
}

impl Heights {
    pub fn get(&self, c: IVec2) -> &Column {
        let c = c.clamp(IVec2::ZERO, self.size - 1);
        &self.columns[(c.x + self.size.x * c.y) as usize]
    }
}

/// `f(0) .. f(n)`, on several threads where there are some. The order of the result is fixed.
pub fn each_row<T: Send>(n: i32, f: impl Fn(i32) -> T + Send + Sync) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        (0..n).into_par_iter().map(f).collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        (0..n).map(f).collect()
    }
}

pub fn heights(land: &Land<'_>, mats: &Mats, size: IVec2) -> Heights {
    let pond = land.pond;
    // First pass: the height of every column.
    let tops: Vec<i32> = each_row(size.y, |z| {
        (0..size.x)
            .map(|x| {
                let cell = land.frame.cell(IVec2::new(x, z));
                if let Some(floor) = pond.floor(cell) {
                    floor
                } else if pond.notch(cell) {
                    pond.level - POND_DEPTH
                } else if pond.bank(cell) {
                    pond.level + 2
                } else {
                    land.top(middle_of(cell)).clamp(8, 200)
                }
            })
            .collect::<Vec<i32>>()
    })
    .concat();
    let top_at = |c: IVec2| {
        let c = c.clamp(IVec2::ZERO, size - 1);
        tops[(c.x + size.x * c.y) as usize]
    };

    // The pond counts as level ground for its banks.
    let ground_at = |c: IVec2| {
        let cell = land.frame.cell(c.clamp(IVec2::ZERO, size - 1));
        if pond.floor(cell).is_some() { pond.level } else { top_at(c) }
    };

    // Second pass: what each column is made of, which needs the neighbours.
    let columns = each_row(size.y, |z| {
        (0..size.x)
            .map(|x| {
                let here = IVec2::new(x, z);
                let cell = land.frame.cell(here);
                let p = middle_of(cell);
                let top = top_at(here);
                let mut drop = 0;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        drop = drop.max(top - ground_at(here + IVec2::new(dx, dz)));
                    }
                }
                column(land, mats, cell, p, top, drop)
            })
            .collect::<Vec<Column>>()
    })
    .concat();
    Heights { size, columns }
}

pub fn column(land: &Land<'_>, mats: &Mats, cell: IVec2, p: Vec2, top: i32, drop: i32) -> Column {
    let seed = land.seed;
    let pond = land.pond;
    let dark = 44 + (hills(seed, p, 24.0, 90) * 24.0) as i32;
    let mut c = Column {
        top,
        surface: mats.grass,
        soil: mats.dirt,
        soil_depth: 6,
        dark,
        water: 0,
    };

    if pond.floor(cell).is_some() {
        (c.surface, c.soil, c.water) = (mats.clay, mats.clay, pond.level);
        return c;
    }
    if pond.bank(cell) {
        // Toward the stream the bank is bare clay, ready to be broken.
        let d = cell - pond.middle;
        if d.x < 0 && d.y.abs() < pond.radius * 3 / 4 {
            (c.surface, c.soil, c.soil_depth) = (mats.clay, mats.clay, POND_DEPTH + 4);
            return c;
        }
    }

    // Loose ground only where it cannot slide: no neighbour more than one voxel lower.
    let firm = drop <= 1;
    let h = top as f32 * VOXEL_M;
    let speckle = value(seed, p / 1.7, 100);
    let patch = value(seed, p / 7.0, 110);
    let (stream_d, _) = land.stream(p);
    let ring = (p - land.plan.hearth).length() < 11.0;
    let shore = !ring && h < SEA_M + 0.35 + patch * 1.4;
    let rocks = value(seed, p / 13.0, 120);
    if top < SEA_LAYER {
        (c.surface, c.soil, c.soil_depth) = if firm {
            (mats.sand, mats.sand, 3)
        } else {
            (mats.stone, mats.stone, 0)
        };
    } else if stream_d < 0.8 + patch * 1.2 {
        let mix = value(seed, p / 2.3, 105);
        c.surface = if mix > 0.62 {
            mats.stone
        } else if mix > 0.36 && firm {
            mats.gravel
        } else {
            mats.dirt
        };
    } else if shore && rocks > 0.7 && patch > 0.45 && (p - land.plan.hearth).length() > 30.0 {
        (c.surface, c.soil, c.soil_depth) = (mats.stone, mats.stone, 0);
    } else if shore {
        (c.surface, c.soil, c.soil_depth) = if firm {
            (mats.sand, mats.sand, 3)
        } else {
            (mats.dirt, mats.dirt, 4)
        };
    } else if ring {
        c.surface = mats.grass;
    } else if drop >= 3 || (rocks > 0.8 && h > 19.0 && speckle < (rocks - 0.8) * 4.0) {
        (c.surface, c.soil, c.soil_depth) = (mats.stone, mats.stone, 0);
    } else if drop == 2 && speckle < 0.45 {
        c.surface = mats.dirt;
    } else if h > 33.0 && patch > 0.52 {
        (c.surface, c.soil_depth) = (mats.stone, 2);
    } else if speckle > 0.955 && patch > 0.62 {
        c.surface = mats.dirt;
    }
    c
}

impl Column {
    /// Surface, soil below it and the layers of that soil.
    pub fn ground(&self) -> (Mat, Mat, i32) {
        (self.surface, self.soil, self.soil_depth)
    }

    /// The material of this column at layer `y`, without structures.
    pub fn at(&self, mats: &Mats, y: i32) -> Mat {
        if y >= self.top {
            if y < self.water {
                Mat::WATER
            } else if y < SEA_LAYER {
                Mat::SEA
            } else {
                Mat::AIR
            }
        } else if y < 4 {
            Mat::BEDROCK
        } else if y == self.top - 1 {
            self.surface
        } else if y >= self.top - self.soil_depth {
            self.soil
        } else if y < self.dark {
            mats.dark_stone
        } else {
            mats.stone
        }
    }
}

/// Writes all columns into the grid, brick by brick. Bricks of one material stay small.
pub fn write(w: &mut VoxelGrid, heights: &Heights, mats: &Mats) {
    let bricks = w.size_bricks();
    let rows: Vec<Vec<(u32, Brick)>> = {
        let w: &VoxelGrid = w;
        each_row(bricks.z, |bz| {
            let mut out = Vec::new();
            for bx in 0..bricks.x {
                let columns: [&Column; 64] = std::array::from_fn(|i| {
                    heights.get(IVec2::new(bx * 8 + (i as i32 & 7), bz * 8 + (i as i32 >> 3)))
                });
                let (mut low, mut high, mut dark_low, mut dark_high) = (i32::MAX, 0, i32::MAX, 0);
                for c in columns {
                    low = low.min(c.top - c.soil_depth.max(1));
                    high = high.max(c.top).max(c.water);
                    dark_low = dark_low.min(c.dark);
                    dark_high = dark_high.max(c.dark);
                }
                for by in 0..bricks.y {
                    let (y0, y1) = (by * 8, by * 8 + 8);
                    let brick = if y0 >= high && y0 >= SEA_LAYER {
                        continue;
                    } else if y0 >= 4 && y1 <= low && y1 <= dark_low {
                        Brick::Uniform(mats.dark_stone)
                    } else if y0 >= 4 && y0 >= dark_high && y1 <= low {
                        Brick::Uniform(mats.stone)
                    } else {
                        let mut voxels = [0u8; 512];
                        for (i, c) in columns.iter().enumerate() {
                            for y in 0..8 {
                                voxels[i + 64 * y] = c.at(mats, y0 + y as i32).0;
                            }
                        }
                        Brick::from_mats(&voxels)
                    };
                    if let Some(index) = w.brick_index(IVec3::new(bx, by, bz))
                        && !brick.is_empty()
                    {
                        out.push((index, brick));
                    }
                }
            }
            out
        })
    };
    for (index, brick) in rows.into_iter().flatten() {
        w.set_brick(index, brick);
    }
}
