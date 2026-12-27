//! The ground of the round planet: one height for each column, then its layers.
//!
//! Every column is made from its place in space, never from its address, so no seam of the
//! grid can be seen. The start country on face 2 is the island of the first version, laid
//! on the ball and joined to the land around it.
//!
//! The ground is quiet by construction, like that of the island: loose sand only lies where
//! no neighbour is more than one voxel lower, and everything below the sea is sea.

use crate::climate::{Climate, Grounds, strongest, weights};
use crate::noise::{hills3, ridge3, value3};
use crate::plan::{SEA_LAYER, middle_of};
use crate::terrain::{self, Land, Mats, each_row, smooth};
use glam::{DVec3, IVec2, IVec3, Vec3};
use tp_core::{BRICK_V, Brick, CHUNK_V, Mat, PlanetShape, VOXEL_M, VoxelGrid};

/// The face of the start.
pub const START: usize = 2;

/// What makes a place special for the ground.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Shape {
    /// Level ground at `Site::level`.
    Flat,
    /// Fresh water of radius `flat`, this many voxels deep. In the cold it is ice.
    Lake { depth: i32 },
    /// A mountain with an open chimney in its middle: inside `flat` the ground lies
    /// `depth` voxels lower than `level`, around it the rock is `rise` voxels higher.
    Chimney { depth: i32, rise: i32 },
}

#[derive(Copy, Clone, Debug)]
pub struct Site {
    pub face: usize,
    /// Column on the face, 0 to `shape.face`.
    pub cell: IVec2,
    /// Direction from the middle of the planet.
    pub up: Vec3,
    pub shape: Shape,
    /// Metres that are exact, and metres until the land is as if nothing was there.
    pub flat: f32,
    pub fade: f32,
    /// First free layer of the level ground.
    pub level: i32,
}

pub struct Round<'a> {
    pub shape: PlanetShape,
    pub seed: u64,
    pub mats: Mats,
    pub grounds: Grounds,
    /// The start country.
    pub land: Land<'a>,
    pub sites: Vec<Site>,
    /// First layer above the sea, and its distance from the middle in metres.
    pub sea: i32,
    pub radius: f32,
    /// Metres of sky above the sea.
    pub sky: f32,
    /// Scale of heights and of wide features. 1 on the large planet.
    pub high: f32,
    pub wide: f32,
}

/// First free layer of every column of the planet, and its climate.
pub struct Tops {
    face: i32,
    tops: Vec<i16>,
    /// The top of the water of a lake, or the ground: what a neighbour can lean on.
    level: Vec<i16>,
    climates: Vec<u8>,
}

impl Tops {
    fn index(&self, face: usize, x: i32, z: i32) -> usize {
        ((face as i32 * self.face + z) * self.face + x) as usize
    }

    /// First free layer of the column of a voxel. `None` = no such column.
    pub fn top(&self, shape: &PlanetShape, v: IVec3) -> Option<i32> {
        self.find(shape, v).map(|i| self.tops[i] as i32)
    }

    /// The same with the water of the lakes.
    pub fn level(&self, shape: &PlanetShape, v: IVec3) -> Option<i32> {
        self.find(shape, v).map(|i| self.level[i] as i32)
    }

    /// First free layer that can be stood on: frozen water counts, open water does not.
    pub fn ground(&self, shape: &PlanetShape, v: IVec3) -> Option<i32> {
        self.find(shape, v).map(|i| {
            let ice = self.climates[i] as usize == Climate::Frost.face();
            (if ice { self.level[i] } else { self.tops[i] }) as i32
        })
    }

    pub fn climate(&self, shape: &PlanetShape, v: IVec3) -> Option<Climate> {
        self.find(shape, v).map(|i| Climate::ALL[self.climates[i] as usize])
    }

    fn find(&self, shape: &PlanetShape, v: IVec3) -> Option<usize> {
        let v = shape.canon(v.with_y(0))?;
        let (face, at) = shape.split(v)?;
        Some(self.index(face, at.x, at.z))
    }
}

/// One column, from top to bottom.
#[derive(Copy, Clone)]
struct Column {
    top: i32,
    surface: Mat,
    soil: Mat,
    soil_depth: i32,
    rock: Mat,
    /// Bands of a second rock in the first one.
    bands: Mat,
    /// Layers below this one are dark stone.
    dark: i32,
    water: i32,
    /// Glowing rock at the very bottom, seen from the hollow middle.
    glow: bool,
    /// A hole below the sea that no water reaches: rock lies all around it.
    dry: bool,
}

/// The eight points where three faces meet.
fn corners() -> impl Iterator<Item = (u32, Vec3)> {
    (0..8u32).map(|i| {
        let side = |bit: u32| if i >> bit & 1 == 0 { 1.0 } else { -1.0 };
        (i, Vec3::new(side(0), side(1), side(2)).normalize())
    })
}

impl Round<'_> {
    /// Direction of the middle of a column.
    pub fn up(&self, face: usize, x: i32, z: i32) -> Vec3 {
        let v = self.shape.atlas(face, IVec3::new(x, 0, z));
        let p = self.shape.point_of(v, v.as_dvec3() + DVec3::new(0.5, 0.0, 0.5));
        p.normalize().as_vec3()
    }

    /// Metres along the ground (nearly) between two directions.
    pub fn apart(&self, a: Vec3, b: Vec3) -> f32 {
        (a - b).length() * self.radius
    }

    /// How far the eight points reach, in metres.
    pub fn corner_reach(&self) -> f32 {
        (42.0 * self.wide).max(15.0)
    }

    /// Height of the wild land in metres above the sea, before all sites.
    fn wild(&self, up: Vec3, w: &[f32; 6]) -> f32 {
        let (seed, k, s) = (self.seed, self.high, self.wide);
        let p = up * self.radius;
        let broad = hills3(seed, p, 88.0 * s, 2100);
        let small = hills3(seed, p, 9.0, 2110);
        // Wide basins that the sea fills.
        let basin = smooth((value3(seed, p / (62.0 * s), 2120) - 0.6) / 0.25) * 17.0 * k;
        let mut h = 0.0;
        for (i, &part) in w.iter().enumerate() {
            if part <= 0.0 {
                continue;
            }
            let here = match Climate::ALL[i] {
                Climate::Meadow => {
                    3.6 + broad * 24.0 * k + hills3(seed, p, 33.0 * s, 2130) * 8.0 * k + small * 1.3 - basin
                }
                Climate::Dunes => {
                    // The crests lie across the wind and lean a little.
                    let dune = ridge3(seed, p + Vec3::new(0.0, p.x * 0.35, 0.0), 19.0, 2140);
                    let table = smooth((value3(seed, p / (30.0 * s), 2141) - 0.6) / 0.045);
                    let step = smooth((value3(seed, p / (30.0 * s), 2141) - 0.7) / 0.03);
                    4.6 + broad * 13.0 * k + dune * dune * 4.6 * k + (table * 8.5 + step * 6.0) * k - basin * 0.8
                }
                Climate::Jungle => {
                    let pillar = smooth((value3(seed, p / 11.0, 2150) - 0.77) / 0.05);
                    4.8 + broad * 18.0 * k + hills3(seed, p, 24.0 * s, 2151) * 12.0 * k + small * 1.6
                        + pillar * (11.0 + small * 8.0) * k - basin
                }
                Climate::Lagoon => {
                    let isle = smooth((value3(seed, p / 21.0, 2160) - 0.56) / 0.26);
                    -4.2 * k.max(0.6) + broad * 4.0 * k + isle * 7.6 * k.max(0.7) + small * 1.4
                }
                Climate::Ashland => {
                    let crest = ridge3(seed, p, 46.0 * s, 2170);
                    5.0 + broad * 12.0 * k + crest * crest * crest * 25.0 * k + hills3(seed, p, 7.0, 2171) * 2.6
                        - basin * 0.7
                }
                Climate::Frost => {
                    let crest = ridge3(seed, p, 54.0 * s, 2180);
                    let peak = crest * crest * 26.0 * k * smooth((broad + 0.12) / 0.3);
                    (5.0 + broad * 15.0 * k + peak + small * 1.2 - basin * 0.6).max(-2.6)
                }
            };
            h += here * part;
        }
        // Deep sea or a high mountain covers each of the eight points, in turn.
        for (i, at) in corners() {
            let d = self.apart(up, at) + hills3(seed, p, 17.0, 2190) * 13.0 * s;
            let reach = self.corner_reach();
            if d < reach {
                let t = smooth((reach - d) / (reach * 0.72));
                let sea = (i.count_ones() & 1) as u64 == (tp_core::hash_u64(seed, 0, IVec3::ZERO, 2191) & 1);
                let goal = if sea { -14.0 * k } else { self.sky * 0.62 + small * 9.0 * k };
                h += (goal - h) * t;
            }
        }
        h.clamp(-16.0 * k, self.sky * 0.7)
    }

    /// Height in metres above the sea in any direction, without the sites. For choosing them.
    pub fn natural(&self, up: Vec3) -> f32 {
        self.wild(up, &weights(self.seed, up, self.radius))
    }

    /// Where the start country ends: metres of its plan at which it begins to change into the
    /// wild land, and where nothing of it is left.
    pub fn start_ends(&self) -> (f32, f32) {
        let half = self.shape.face as f32 * 0.5 * VOXEL_M;
        let r = self.land.plan.radius;
        (r * 0.86, (r * 1.3).min(half - 1.5))
    }

    /// (first free layer, what a neighbour can lean on, climate)
    fn top(&self, face: usize, x: i32, z: i32, near: &[usize]) -> (i32, i32, Climate) {
        let up = self.up(face, x, z);
        let w = weights(self.seed, up, self.radius);
        let mut climate = strongest(self.seed, &w, up * self.radius);
        let mut h = self.wild(up, &w);

        if face == START {
            let v = self.shape.atlas(face, IVec3::new(x, 0, z));
            let cell = self.land.frame.cell(IVec2::new(v.x, v.z));
            let p = middle_of(cell);
            let (begin, end) = self.start_ends();
            if p.length() < end {
                if let Some((floor, level)) = terrain::pond_column(&self.land.pond, cell) {
                    let lift = self.land.frame.lift;
                    return (floor + lift, level + lift, Climate::Meadow);
                }
                let t = smooth((end - p.length()) / (end - begin));
                h += (self.land.height(p) - crate::plan::SEA_M - h) * t;
                if t > 0.5 {
                    climate = Climate::Meadow;
                }
            }
        }

        // From here on in layers, so that level ground is really level.
        let mut h = self.sea as f32 + h / VOXEL_M;
        let mut water = None;
        for &n in near {
            let s = &self.sites[n];
            let d = self.apart(up, s.up);
            if d >= s.flat + s.fade {
                continue;
            }
            let t = smooth((s.flat + s.fade - d) / s.fade);
            match s.shape {
                Shape::Flat => h += (s.level as f32 - h) * t,
                Shape::Lake { depth } => {
                    // The shore winds a little.
                    let d = d + hills3(self.seed, up * self.radius, 6.0, 2196) * 3.0;
                    if d < s.flat {
                        let q = d / s.flat;
                        h = s.level as f32 - (1.0 + depth as f32 * (1.0 - q * q));
                        water = Some(s.level);
                    } else {
                        // A bank all around, one voxel above the water.
                        h += (s.level as f32 + 1.0 - h) * t;
                        if d < s.flat + 1.5 {
                            h = s.level as f32 + 1.0;
                        }
                    }
                }
                Shape::Chimney { depth, rise } => {
                    if d < s.flat {
                        h = (s.level - depth) as f32;
                    } else {
                        let rough = hills3(self.seed, up * self.radius, 7.0, 2195) * 26.0 * self.high;
                        let rim = (s.level + rise) as f32 + rough * 0.6;
                        let t = smooth((s.flat + s.fade - d) / (s.fade - 2.0));
                        h += (rim - h) * t + rough * t * (1.0 - t) * 2.0;
                    }
                }
            }
        }
        let top = ((h + 0.5).floor() as i32).clamp(8, self.shape.layers - 8);
        match water {
            Some(level) => (top.min(level - 1), level, climate),
            // The cold sea is solid ice.
            None if climate == Climate::Frost => (top, top.max(self.sea), climate),
            None => (top, top, climate),
        }
    }

    /// Heights of all columns. The work of several threads, the result is always the same.
    pub fn tops(&self) -> Tops {
        let n = self.shape.face;
        let tiles = n / CHUNK_V;
        let made = each_row(6 * tiles * tiles, |i| {
            let (face, tx, tz) = ((i / (tiles * tiles)) as usize, i % tiles, i / tiles % tiles);
            let near = self.near(face, tx, tz);
            let mut out = Vec::with_capacity((CHUNK_V * CHUNK_V) as usize);
            for z in 0..CHUNK_V {
                for x in 0..CHUNK_V {
                    out.push(self.top(face, tx * CHUNK_V + x, tz * CHUNK_V + z, &near));
                }
            }
            out
        });
        let all = (6 * n * n) as usize;
        let mut t = Tops { face: n, tops: vec![0; all], level: vec![0; all], climates: vec![0; all] };
        for (i, tile) in made.into_iter().enumerate() {
            let i = i as i32;
            let (face, tx, tz) = ((i / (tiles * tiles)) as usize, i % tiles, i / tiles % tiles);
            for (k, (top, level, climate)) in tile.into_iter().enumerate() {
                let k = k as i32;
                let at = t.index(face, tx * CHUNK_V + k % CHUNK_V, tz * CHUNK_V + k / CHUNK_V);
                t.tops[at] = top as i16;
                t.level[at] = level as i16;
                t.climates[at] = climate.face() as u8;
            }
        }
        t
    }

    /// The sites that can touch a tile of 32 x 32 columns.
    fn near(&self, face: usize, tx: i32, tz: i32) -> Vec<usize> {
        let at = self.up(face, tx * CHUNK_V + CHUNK_V / 2, tz * CHUNK_V + CHUNK_V / 2);
        (0..self.sites.len())
            .filter(|&i| {
                let s = &self.sites[i];
                self.apart(at, s.up) < s.flat + s.fade + 9.0
            })
            .collect()
    }

    fn column(&self, tops: &Tops, face: usize, x: i32, z: i32, near: &[usize]) -> Column {
        let v = self.shape.atlas(face, IVec3::new(x, 0, z));
        let i = tops.index(face, x, z);
        let (mut top, level) = (tops.tops[i] as i32, tops.level[i] as i32);
        let climate = Climate::ALL[tops.climates[i] as usize];
        let mut drop = 0;
        for d in 0..9 {
            let d = IVec3::new(d % 3 - 1, 0, d / 3 - 1);
            if let Some(there) = tops.level(&self.shape, v + d) {
                drop = drop.max(top - there);
            }
        }
        let up = self.up(face, x, z);
        let p = up * self.radius;
        let (seed, m, g, sea) = (self.seed, &self.mats, &self.grounds, self.sea);
        let dark = sea - 20 + (hills3(seed, p, 24.0, 2200) * 24.0) as i32;
        let glow = value3(seed, p / 5.0, 2201) > 0.7;
        let mut c = Column {
            top,
            surface: m.grass,
            soil: m.dirt,
            soil_depth: 6,
            rock: m.stone,
            bands: m.stone,
            dark,
            water: if level > top { level } else { 0 },
            glow,
            dry: false,
        };

        // The start country has its own rules.
        if face == START {
            let cell = self.land.frame.cell(IVec2::new(v.x, v.z));
            let q = middle_of(cell);
            let (begin, end) = self.start_ends();
            if q.length() < (begin + end) * 0.5 {
                let lift = self.land.frame.lift;
                let old = terrain::column(&self.land, m, cell, q, top - lift, drop);
                (c.surface, c.soil, c.soil_depth) = old.ground();
                return c;
            }
        }

        let firm = drop <= 1;
        let h = (top - sea) as f32 * VOXEL_M;
        let speckle = value3(seed, p / 1.7, 2210);
        let patch = value3(seed, p / 7.0, 2211);
        let lake = near.iter().map(|&n| &self.sites[n]).find(|s| {
            matches!(s.shape, Shape::Lake { .. }) && self.apart(up, s.up) < s.flat + 4.0
        });
        let shaft = near.iter().map(|&n| (&self.sites[n], self.apart(up, self.sites[n].up))).find(|(s, d)| {
            matches!(s.shape, Shape::Chimney { .. }) && *d < s.flat + 0.6
        });

        match climate {
            Climate::Dunes => {
                (c.rock, c.bands) = (g.red_rock, g.pale_rock);
                if drop >= 3 || (h > 13.0 * self.high && patch > 0.35) {
                    (c.surface, c.soil, c.soil_depth) = (g.red_rock, g.red_rock, 0);
                } else if firm {
                    (c.surface, c.soil, c.soil_depth) = (m.sand, m.sand, 5);
                } else {
                    (c.surface, c.soil, c.soil_depth) = (g.pale_rock, g.pale_rock, 3);
                }
            }
            Climate::Jungle => {
                c.surface = if patch > 0.72 && speckle > 0.4 { m.dirt } else { g.lush };
                if drop >= 4 {
                    // Steep rock, green in its upper part.
                    let green = speckle > 0.55;
                    (c.surface, c.soil, c.soil_depth) = (if green { g.lush } else { m.stone }, m.stone, 0);
                }
            }
            Climate::Meadow => {
                if drop >= 3 || (patch > 0.8 && h > 6.0 && speckle > 0.5) {
                    (c.surface, c.soil, c.soil_depth) = (m.stone, m.stone, 0);
                } else if drop == 2 && speckle < 0.45 || speckle > 0.955 && patch > 0.62 {
                    c.surface = m.dirt;
                }
            }
            Climate::Lagoon => {
                (c.surface, c.soil, c.soil_depth) = if h > 1.4 && firm {
                    (g.lush, m.dirt, 4)
                } else if firm {
                    (m.sand, m.sand, 3)
                } else {
                    (g.pale_rock, g.pale_rock, 2)
                };
            }
            Climate::Ashland => {
                (c.rock, c.bands) = (g.basalt, g.basalt);
                let crack = (value3(seed, p / 9.0, 2220) - 0.5).abs() < 0.014 + 0.012 * speckle;
                (c.surface, c.soil, c.soil_depth) = if crack && h > 0.5 && h < 18.0 * self.high {
                    (g.ember, g.ember, 3)
                } else if drop >= 3 || patch > 0.63 {
                    (g.basalt, g.basalt, 0)
                } else {
                    (g.ash, g.ash, 4)
                };
            }
            Climate::Frost => {
                (c.surface, c.soil, c.soil_depth) = if drop >= 4 {
                    (m.stone, m.stone, 0)
                } else {
                    (g.snow, g.snow, 3)
                };
            }
        }

        // The shore and the floor of the sea.
        let cold = climate == Climate::Frost;
        if shaft.is_some() {
            // See below.
        } else if top < sea && cold {
            // Frozen down to the floor, here and there with snow on it.
            let surface = if patch > 0.55 { g.snow } else { g.ice };
            (c.surface, c.soil, c.soil_depth) = (surface, g.ice, sea - top);
            (top, c.water) = (sea, 0);
        } else if top < sea {
            let reef = climate == Climate::Lagoon && patch > 0.5 && h < -0.7;
            (c.surface, c.soil, c.soil_depth) = if reef {
                (g.reef, g.reef, 2)
            } else if climate == Climate::Ashland {
                (g.basalt, g.basalt, 0)
            } else if firm {
                (m.sand, m.sand, 3)
            } else {
                (c.rock, c.rock, 0)
            };
        } else if h < 0.4 + patch * 1.5 && matches!(climate, Climate::Meadow | Climate::Jungle) && lake.is_none() {
            (c.surface, c.soil, c.soil_depth) = if firm { (m.sand, m.sand, 3) } else { (m.dirt, m.dirt, 4) };
        }

        if let Some(s) = lake {
            if c.water > 0 && cold {
                (c.surface, c.soil, c.soil_depth, c.water) = (g.ice, g.ice, s.level - top, 0);
                top = s.level;
            } else if c.water > 0 {
                (c.surface, c.soil, c.soil_depth) = (m.clay, m.clay, 5);
            } else if top <= s.level + 2 {
                // Green around the water of the hot land, bare rock in the ash.
                (c.surface, c.soil, c.soil_depth) = match climate {
                    Climate::Dunes => (g.lush, m.dirt, 4),
                    Climate::Ashland => (g.basalt, g.basalt, 0),
                    _ => (c.surface, c.soil, c.soil_depth),
                };
            }
        }
        if let Some((s, d)) = shaft {
            // The floor of the shaft glows, and so do veins in its wall.
            let ember = d < s.flat - 1.0 && patch > 0.45;
            (c.surface, c.soil, c.soil_depth) = (if ember { g.ember } else { g.basalt }, g.basalt, 0);
            c.dry = d < s.flat;
            if speckle > 0.6 {
                c.bands = g.ember;
            }
        }
        c.top = top;
        c
    }

    /// Writes the ground into the grid, area by area.
    pub fn write(&self, w: &mut VoxelGrid, tops: &Tops) {
        const N: usize = CHUNK_V as usize;
        let n = self.shape.face / CHUNK_V;
        let made = each_row(6 * n * n, |i| {
            let (face, tx, tz) = ((i / (n * n)) as usize, i % n, i / n % n);
            let near = self.near(face, tx, tz);
            let columns: Vec<Column> = (0..CHUNK_V * CHUNK_V)
                .map(|k| self.column(tops, face, tx * CHUNK_V + k % CHUNK_V, tz * CHUNK_V + k / CHUNK_V, &near))
                .collect();
            let base = self.shape.atlas(face, IVec3::new(tx, 0, tz) * CHUNK_V) / CHUNK_V;
            let high = columns.iter().fold(self.sea, |a, c| a.max(c.top).max(c.water));
            let mut out = Vec::new();
            for cy in 0..self.shape.layers / CHUNK_V {
                if cy * CHUNK_V >= high {
                    break;
                }
                let mut bricks = Vec::with_capacity(64);
                for b in 0..64i32 {
                    let at = IVec3::new(b & 3, b >> 4, b >> 2 & 3) * BRICK_V;
                    let y0 = cy * CHUNK_V + at.y;
                    let mut own = [&columns[0]; 64];
                    for (k, c) in own.iter_mut().enumerate() {
                        *c = &columns[(at.x as usize + k % 8) + (at.z as usize + k / 8) * N];
                    }
                    bricks.push(self.brick(&own, y0));
                }
                if let Ok(bricks) = <Box<[Brick; 64]>>::try_from(bricks.into_boxed_slice()) {
                    out.push((base.with_y(cy), bricks));
                }
            }
            out
        });
        for (chunk, bricks) in made.into_iter().flatten() {
            w.set_chunk(chunk, bricks);
        }
    }

    fn brick(&self, columns: &[&Column; 64], y0: i32) -> Brick {
        let y1 = y0 + BRICK_V;
        let (mut low, mut high, mut dark) = (i32::MAX, 0, i32::MAX);
        for c in columns {
            low = low.min(c.top - c.soil_depth.max(1));
            high = high.max(c.top).max(c.water);
            dark = dark.min(c.dark);
        }
        if y0 >= high.max(self.sea) {
            return Brick::EMPTY;
        }
        if y0 >= 8 && y1 <= low && y1 <= dark {
            return Brick::Uniform(self.mats.dark_stone);
        }
        let mut mats = [0u8; 512];
        for (i, c) in columns.iter().enumerate() {
            for y in 0..BRICK_V {
                mats[i + 64 * y as usize] = self.at(c, y0 + y).0;
            }
        }
        Brick::from_mats(&mats)
    }

    fn at(&self, c: &Column, y: i32) -> Mat {
        if y >= c.top {
            if y < c.water {
                Mat::WATER
            } else if y < self.sea && !c.dry {
                Mat::SEA
            } else {
                Mat::AIR
            }
        } else if y < 3 && c.glow {
            self.grounds.ember
        } else if y == c.top - 1 {
            c.surface
        } else if y >= c.top - c.soil_depth {
            c.soil
        } else if y < c.dark {
            self.mats.dark_stone
        } else if y.rem_euclid(13) < 3 {
            c.bands
        } else {
            c.rock
        }
    }
}

/// Layers of the plan of the start country are lifted by this much.
pub fn lift(sea: i32) -> i32 {
    sea - SEA_LAYER
}
