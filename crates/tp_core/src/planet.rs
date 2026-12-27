//! The round planet: how voxel addresses map to places on a real ball (docs/PLANET.md).
//!
//! The ball has six faces, like a cube that was blown up. Borders of voxels along the ground
//! are planes through the middle of the ball, layers are spheres. So every wall is flat and
//! upright, every floor has the same height everywhere, and "down" is always one layer lower.
//!
//! All six faces lie side by side in **one** [`crate::VoxelGrid`], the atlas, so an address is
//! still one `IVec3`: x and z along the ground, y is the layer. Around each face runs a gutter
//! of [`GUTTER`] voxels. An address in the gutter is a second name for a voxel of the
//! neighbour face. [`PlanetShape::canon`] gives the one true address.
//!
//! Only plus, minus, times, divide and square root are used, so that every computer gets the
//! same numbers.

use crate::{BRICK_V, CHUNK_V, LEAF_V, VOXEL_M};
use glam::{DVec3, IVec3, UVec3};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Voxels between a face and the end of its part of the atlas.
pub const GUTTER: i32 = CHUNK_V;
const VOX: f64 = VOXEL_M as f64;

// ---- turns ----

/// Quarter turns around "up". One turn sends (x, z) to (z, -x), like `BlockShape::mask`.
/// Over a seam the directions of two faces differ by such a turn.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Turn(u8);

impl Turn {
    pub const NONE: Turn = Turn(0);

    pub const fn new(quarters: u8) -> Turn {
        Turn(quarters & 3)
    }

    /// 0 to 3.
    pub const fn quarters(self) -> u8 {
        self.0
    }

    pub const fn back(self) -> Turn {
        Turn((4 - self.0) & 3)
    }

    /// A direction or a difference of two addresses.
    pub fn dir(self, d: IVec3) -> IVec3 {
        match self.0 {
            0 => d,
            1 => IVec3::new(d.z, d.y, -d.x),
            2 => IVec3::new(-d.x, d.y, -d.z),
            _ => IVec3::new(-d.z, d.y, d.x),
        }
    }

    /// A place inside a cube of `n` cells, each number from 0 to `n - 1`.
    pub fn inside(self, p: IVec3, n: i32) -> IVec3 {
        let m = n - 1;
        match self.0 {
            0 => p,
            1 => IVec3::new(p.z, p.y, m - p.x),
            2 => IVec3::new(m - p.x, p.y, m - p.z),
            _ => IVec3::new(m - p.z, p.y, p.x),
        }
    }

    /// Turns the 64 bits of a leaf mask (or of the bricks of a chunk).
    pub fn mask(self, m: u64) -> u64 {
        if self.0 == 0 || m == 0 || m == u64::MAX {
            return m;
        }
        let (mut left, mut out) = (m, 0);
        while left != 0 {
            let b = left.trailing_zeros() as i32;
            left &= left - 1;
            let p = self.inside(IVec3::new(b & 3, b >> 4, b >> 2 & 3), 4);
            out |= 1 << crate::leaf_bit(p.x, p.y, p.z);
        }
        out
    }
}

// ---- the six faces ----

type V3 = [i32; 3];

const NORMALS: [V3; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
const ALONG_X: [V3; 6] = [[0, 1, 0], [0, 0, 1], [1, 0, 0], [0, 0, 1], [1, 0, 0], [0, 1, 0]];

const fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
const fn dot(a: V3, b: V3) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
const fn times(a: V3, s: i32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Directions in space of x, up and z in the middle of each face.
const AXES: [[V3; 3]; 6] = {
    let mut out = [[[0; 3]; 3]; 6];
    let mut f = 0;
    while f < 6 {
        out[f] = [ALONG_X[f], NORMALS[f], cross(ALONG_X[f], NORMALS[f])];
        f += 1;
    }
    out
};

/// For each face and side (-x, +x, -z, +z): the face behind it, and the turn that changes
/// directions of the first face into directions of the second one.
const SEAMS: [[(u8, u8); 4]; 6] = {
    let mut out = [[(0, 0); 4]; 6];
    let mut f = 0;
    while f < 6 {
        let [a, n, b] = AXES[f];
        let mut side = 0;
        while side < 4 {
            let sign = if side & 1 == 0 { -1 } else { 1 };
            let toward = times(if side < 2 { a } else { b }, sign);
            // Walking over the seam goes on straight, and that is "down" of the first face.
            let ahead = times(n, -sign);
            let mut g = 0;
            while dot(NORMALS[g], toward) != 1 {
                g += 1;
            }
            let (x, z) = (dot(ahead, AXES[g][0]), dot(ahead, AXES[g][2]));
            let mut d = if side < 2 { (1, 0) } else { (0, 1) };
            let mut t = 0;
            while !(d.0 == x && d.1 == z) {
                d = (d.1, -d.0);
                t += 1;
            }
            out[f][side] = (g as u8, t);
            side += 1;
        }
        f += 1;
    }
    out
};

/// Side of the face (0..n in x and z) on which a cell lies. `Err` in the missing quarters
/// beyond a corner, where only three faces meet.
fn side_of(n: i32, x: i32, z: i32) -> Result<Option<usize>, ()> {
    let out = |v: i32| (v < 0) as usize + 2 * (v >= n) as usize;
    match (out(x), out(z)) {
        (0, 0) => Ok(None),
        (s, 0) => Ok(Some(s - 1)),
        (0, s) => Ok(Some(s + 1)),
        _ => Err(()),
    }
}

/// Carries a place that is counted on over `side` to the face behind it. Works for cells
/// (`plus` = 1, whole numbers) and for points (`plus` = 0).
macro_rules! carry {
    ($face:expr, $side:expr, $n:expr, $plus:expr, $x:expr, $z:expr) => {{
        let (n, plus) = ($n, $plus);
        let (g, t) = SEAMS[$face][$side];
        let (mut a, mut b) = ($x + $x + plus - n, $z + $z + plus - n);
        match $side {
            0 => a += n + n,
            1 => a -= n + n,
            2 => b += n + n,
            _ => b -= n + n,
        }
        for _ in 0..t {
            (a, b) = (b, -a);
        }
        (g as usize, a + n - plus, b + n - plus, Turn(t))
    }};
}

macro_rules! carry_back {
    ($face:expr, $side:expr, $n:expr, $plus:expr, $x:expr, $z:expr) => {{
        let (n, plus) = ($n, $plus);
        let t = SEAMS[$face][$side].1;
        let (mut a, mut b) = ($x + $x + plus - n, $z + $z + plus - n);
        for _ in 0..(4 - t) & 3 {
            (a, b) = (b, -a);
        }
        match $side {
            0 => a -= n + n,
            1 => a += n + n,
            2 => b -= n + n,
            _ => b += n + n,
        }
        (a + n - plus, b + n - plus)
    }};
}

/// The true face and place of a cell that is counted from `face`, `n` cells on an edge.
/// Right up to `n` cells beside the face.
fn unfold(face: usize, n: i32, v: IVec3) -> Option<(usize, IVec3, Turn)> {
    let Some(side) = side_of(n, v.x, v.z).ok()? else { return Some((face, v, Turn::NONE)) };
    let (g, x, z, t) = carry!(face, side, n, 1, v.x, v.z);
    let cell = IVec3::new(x / 2, v.y, z / 2);
    (side_of(n, cell.x, cell.z) == Ok(None)).then_some((g, cell, t))
}

/// The reverse of [`unfold`]: the cell of face `g`, counted from `face`. `None` = `g` lies
/// on the other side of the planet.
fn fold(face: usize, n: i32, g: usize, v: IVec3) -> Option<(IVec3, Turn)> {
    if g == face {
        return Some((v, Turn::NONE));
    }
    let side = SEAMS[face].iter().position(|s| s.0 as usize == g)?;
    let (x, z) = carry_back!(face, side, n, 1, v.x, v.z);
    Some((IVec3::new(x / 2, v.y, z / 2), Turn(SEAMS[face][side].1).back()))
}

// ---- numbers that are the same on every computer ----

/// Tangent of `u * 45 degrees`, for `u` from -1.4 to 1.4.
fn tan45(u: f64) -> f64 {
    let x = u * std::f64::consts::FRAC_PI_4;
    let q = x * x;
    let (mut s, mut c) = (0.0, 0.0);
    // The usual series of sine and cosine, from the smallest part to the largest one.
    let mut k = 11;
    while k > 0 {
        let n = (2 * k) as f64;
        s = (1.0 - s) * q / (n * (n + 1.0));
        c = (1.0 - c) * q / (n * (n - 1.0));
        k -= 1;
    }
    x * (1.0 - s) / (1.0 - c)
}

/// The reverse of [`tan45`], for tangents from -1.1 to 1.1 (larger ones are less exact).
fn atan45(t: f64) -> f64 {
    let big = t.abs() > 0.414;
    let y = if big { (t.abs() - 1.0) / (t.abs() + 1.0) } else { t.abs() };
    let q = y * y;
    let mut s = 0.0;
    let mut k = 24;
    while k >= 0 {
        s = 1.0 / (2 * k + 1) as f64 - q * s;
        k -= 1;
    }
    let a = y * s * std::f64::consts::FRAC_2_PI * 2.0 + if big { 1.0 } else { 0.0 };
    a.copysign(t)
}

// ---- the planet ----

/// Size of a round planet. All numbers are voxels.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlanetShape {
    /// Edge of one face. A multiple of 32, at most 1280. Once around = 4 faces.
    pub face: i32,
    /// Layers of voxels between the hollow middle and the sky. A multiple of 32.
    pub layers: i32,
    /// Radius of the hollow middle, counted in layers of 25 cm.
    pub core: i32,
}

impl PlanetShape {
    /// Desktop: 407 m across at the sea (layer 512), 1280 m once around, sky 64 m above the sea.
    pub const BIG: PlanetShape = PlanetShape { face: 1280, layers: 768, core: 303 };
    /// Browser: 204 m across at the sea (layer 256), 640 m once around, sky 48 m above the sea.
    pub const SMALL: PlanetShape = PlanetShape { face: 640, layers: 448, core: 151 };
    /// For tests: 81 m across at the sea (layer 96), 256 m once around.
    pub const TEST: PlanetShape = PlanetShape { face: 256, layers: 192, core: 67 };

    /// Can a grid of this size exist?
    pub fn is_valid(&self) -> bool {
        let ok = |v: i32, max: i32| v >= CHUNK_V && v <= max && v % CHUNK_V == 0;
        ok(self.face, 1280) && ok(self.layers, 4096) && (1..=65_536).contains(&self.core)
    }

    /// The layer at which a voxel in the middle of a face is as wide as it is high. The
    /// natural place for the sea. A multiple of 8 for the three sizes above.
    pub fn natural_sea(&self) -> i32 {
        let round = self.face as f64 * std::f64::consts::FRAC_2_PI;
        ((round as i32 - self.core + 4) / BRICK_V) * BRICK_V
    }

    /// Size of the atlas. Faces 0, 1, 2 lie side by side, faces 3, 4, 5 behind them.
    pub fn size_bricks(&self) -> UVec3 {
        let p = self.pitch();
        (IVec3::new(3 * p, self.layers, 2 * p) / BRICK_V).as_uvec3()
    }

    fn pitch(&self) -> i32 {
        self.face + 2 * GUTTER
    }

    /// Metres from the middle of the planet to the lower side of a layer.
    pub fn radius(&self, layer: i32) -> f64 {
        (self.core + layer) as f64 * VOX
    }

    // ---- addresses ----

    /// Atlas address of a place that is counted from the corner of a face (0 to 5).
    pub fn atlas(&self, face: usize, local: IVec3) -> IVec3 {
        let f = face as i32;
        local + IVec3::new(f % 3 * self.pitch() + GUTTER, 0, f / 3 * self.pitch() + GUTTER)
    }

    /// Face and place on it. In the gutter the place is below 0 or not below `face`.
    pub fn split(&self, v: IVec3) -> Option<(usize, IVec3)> {
        self.split_by(v, 1)
    }

    /// The same for cells of `u` voxels (4 = leaves, 8 = bricks, 32 = chunks).
    fn split_by(&self, v: IVec3, u: i32) -> Option<(usize, IVec3)> {
        let (p, g) = (self.pitch() / u, GUTTER / u);
        let (fx, fz) = (v.x.div_euclid(p), v.z.div_euclid(p));
        let ok = (0..3).contains(&fx) && (0..2).contains(&fz) && (0..self.layers / u).contains(&v.y);
        ok.then(|| ((fx + 3 * fz) as usize, IVec3::new(v.x - fx * p - g, v.y, v.z - fz * p - g)))
    }

    fn canon_by(&self, v: IVec3, u: i32) -> Option<(IVec3, Turn)> {
        let (f, local) = self.split_by(v, u)?;
        let (g, cell, t) = unfold(f, self.face / u, local)?;
        if t == Turn::NONE && g == f {
            return Some((v, t));
        }
        let (p, gutter) = (self.pitch() / u, GUTTER / u);
        let g = g as i32;
        Some((cell + IVec3::new(g % 3 * p + gutter, 0, g / 3 * p + gutter), t))
    }

    /// The one true address of a voxel. `None` = outside: above, below, or in the empty
    /// quarter of the gutter beyond a corner, where only three faces meet.
    pub fn canon(&self, v: IVec3) -> Option<IVec3> {
        self.canon_by(v, 1).map(|c| c.0)
    }

    /// Like [`Self::canon`], with the turn from directions at `v` to directions at the result.
    pub fn canon_turned(&self, v: IVec3) -> Option<(IVec3, Turn)> {
        self.canon_by(v, 1)
    }

    /// The same for leaves (1 m blocks). Masks turn too: `turn.mask(bits)`.
    pub fn canon_leaf(&self, leaf: IVec3) -> Option<(IVec3, Turn)> {
        self.canon_by(leaf, LEAF_V)
    }

    pub fn canon_brick(&self, brick: IVec3) -> Option<(IVec3, Turn)> {
        self.canon_by(brick, BRICK_V)
    }

    pub fn canon_chunk(&self, chunk: IVec3) -> Option<(IVec3, Turn)> {
        self.canon_by(chunk, CHUNK_V)
    }

    /// Does every voxel of the box from `lo` up to, but not including, `hi` exist? Such a box
    /// lies on one face and may reach over one of its borders, by up to 32 voxels.
    pub fn fits(&self, lo: IVec3, hi: IVec3) -> bool {
        let (Some((f, a)), Some((g, b))) = (self.split(lo), self.split(hi - 1)) else { return false };
        let over = |a: i32, b: i32| a < 0 || b >= self.face;
        f == g && a.cmple(b).all() && !(over(a.x, b.x) && over(a.z, b.z))
    }

    /// Is this chunk part of a face, and not of the gutter?
    pub fn is_face_chunk(&self, chunk: IVec3) -> bool {
        self.canon_chunk(chunk).is_some_and(|c| c.0 == chunk)
    }

    /// For each face and side (-x, +x, -z, +z): the face behind it and the quarter turns.
    /// For shaders. In Rust use [`Self::canon`].
    pub fn seams() -> [[(u8, u8); 4]; 6] {
        SEAMS
    }

    /// Directions in space of x, up and z in the middle of a face.
    pub fn axes(face: usize) -> [DVec3; 3] {
        AXES[face].map(|a| IVec3::from_array(a).as_dvec3())
    }

    // ---- places ----

    fn tan_of(&self, x: f64) -> f64 {
        // Corners and middles of voxels are asked for all the time.
        static HALVES: LazyLock<Vec<f64>> =
            LazyLock::new(|| (0..=2560).map(|i| tan45(i as f64 / 1280.0 - 1.0)).collect());
        let n = x * 2560.0 / self.face as f64;
        if (0.0..=2560.0).contains(&n) && n.fract() == 0.0 {
            return HALVES[n as usize];
        }
        tan45(2.0 * x / self.face as f64 - 1.0)
    }

    fn index_of(&self, tan: f64) -> f64 {
        (atan45(tan) + 1.0) * 0.5 * self.face as f64
    }

    /// Direction from the middle of the planet, for a place counted from the corner of a face.
    fn direction(&self, face: usize, x: f64, z: f64) -> DVec3 {
        let [a, n, b] = Self::axes(face);
        (a * self.tan_of(x) + n + b * self.tan_of(z)).normalize()
    }

    /// Metres from the middle of the planet. `cell` says which voxel the point belongs to.
    fn point_on(&self, face: usize, cell: IVec3, p: DVec3) -> DVec3 {
        let n = self.face as f64;
        let (g, x, z) = match side_of(self.face, cell.x, cell.z) {
            Ok(None) => (face, p.x, p.z),
            Ok(Some(side)) => {
                let (g, x, z, _) = carry!(face, side, n, 0.0, p.x, p.z);
                (g, x * 0.5, z * 0.5)
            }
            // The missing quarter: go on over the first seam only.
            Err(()) => {
                let side = (cell.x >= 0) as usize;
                let (g, x, z, _) = carry!(face, side, n, 0.0, p.x, p.z);
                (g, x * 0.5, z * 0.5)
            }
        };
        self.direction(g, x, z) * ((self.core as f64 + p.y) * VOX)
    }

    /// The place of an address with fractions, in metres from the middle of the planet.
    pub fn point(&self, a: DVec3) -> DVec3 {
        self.point_of(a.floor().as_ivec3(), a)
    }

    /// Like [`Self::point`]; `cell` is the voxel whose side or corner the point is. The two
    /// differ only for points on a seam, and there not in the result, but in the way.
    pub fn point_of(&self, cell: IVec3, a: DVec3) -> DVec3 {
        let p = self.pitch();
        let f = IVec3::new(cell.x.div_euclid(p).clamp(0, 2), 0, cell.z.div_euclid(p).clamp(0, 1));
        let corner = f * p + IVec3::new(GUTTER, 0, GUTTER);
        self.point_on((f.x + 3 * f.z) as usize, cell - corner, a - corner.as_dvec3())
    }

    /// Face, and the place on it with fractions. The reverse of `point`.
    pub fn locate(&self, p: DVec3) -> (usize, DVec3) {
        let q = p.abs();
        let face = if q.x >= q.y && q.x >= q.z {
            (p.x < 0.0) as usize
        } else if q.y >= q.z {
            2 + (p.y < 0.0) as usize
        } else {
            4 + (p.z < 0.0) as usize
        };
        let [a, n, b] = Self::axes(face).map(|v| p.dot(v));
        // In the exact middle every direction is right.
        let (a, b) = if n > 0.0 { (a / n, b / n) } else { (0.0, 0.0) };
        let edge = self.face as f64;
        let on = |t: f64| self.index_of(t).clamp(0.0, edge);
        (face, DVec3::new(on(a), p.length() / VOX - self.core as f64, on(b)))
    }

    /// Atlas address with fractions of a point in metres from the middle of the planet.
    pub fn address(&self, p: DVec3) -> DVec3 {
        let (f, a) = self.locate(p);
        a + self.atlas(f, IVec3::ZERO).as_dvec3()
    }

    /// Face and voxel at a point. The layer can be below 0 or above the sky.
    fn cell_at(&self, p: DVec3) -> (usize, IVec3) {
        let (f, a) = self.locate(p);
        let v = a.floor().as_ivec3();
        (f, IVec3::new(v.x.min(self.face - 1), v.y, v.z.min(self.face - 1)))
    }

    /// True atlas address of the voxel at a point. Above the sky and in the hollow middle the
    /// address lies outside the grid.
    pub fn voxel_at(&self, p: DVec3) -> IVec3 {
        let (f, v) = self.cell_at(p);
        self.atlas(f, v)
    }

    /// The smallest patch around these leaves (true addresses), and its size in leaves. It
    /// counts from the face that holds most of them. Leaves on the far side of the planet,
    /// which no real piece has, are left out. `None` for an empty list.
    pub fn patch_around(&self, leaves: impl Iterator<Item = IVec3> + Clone) -> Option<(Patch, UVec3)> {
        let mut on = [0u32; 6];
        for l in leaves.clone() {
            on[self.split_by(l, LEAF_V)?.0] += 1;
        }
        let face = (0..6).max_by_key(|&f| (on[f], 5 - f))?;
        let mut size: Option<(IVec3, IVec3)> = None;
        for l in leaves {
            let (g, cell) = self.split_by(l, LEAF_V)?;
            if let Some((l, _)) = fold(face, self.face / LEAF_V, g, cell) {
                size = Some(size.map_or((l, l + 1), |b| (b.0.min(l), b.1.max(l + 1))));
            }
        }
        let (lo, hi) = size?;
        let patch = Patch { planet: *self, face: face as u8, corner: lo * LEAF_V };
        Some((patch, (hi - lo).as_uvec3()))
    }
}

// ---- pieces of the planet ----

/// Where a loose piece was cut out of the planet. The voxels of the piece keep the bent shape
/// of this place, so nothing jumps at the moment it comes loose, and the shape stays the same
/// while it moves. Addresses in the piece go on straight over a seam.
///
/// Metres of the piece: the axes of the world, starting at the corner of its voxel (0, 0, 0).
/// So a piece that has not moved yet has the pose (`Patch::home_point`, no turn).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Patch {
    pub planet: PlanetShape,
    /// The face from which the addresses are counted.
    pub face: u8,
    /// Voxel (0, 0, 0) of the piece, counted from the corner of the face. It can lie outside
    /// of the face. A multiple of 4 on each axis is faster for rays.
    pub corner: IVec3,
}

impl Patch {
    pub fn is_valid(&self) -> bool {
        let n = self.planet.face;
        let near = |v: i32| (-n..2 * n).contains(&v);
        self.planet.is_valid() && self.face < 6 && near(self.corner.x) && near(self.corner.z)
            && (-CHUNK_V..self.planet.layers).contains(&self.corner.y)
    }

    /// True atlas address of the place where this voxel of the piece was at home, with the
    /// turn from directions in the piece to directions there.
    pub fn home_turned(&self, v: IVec3) -> Option<(IVec3, Turn)> {
        let (g, cell, t) = unfold(self.face as usize, self.planet.face, self.corner + v)?;
        (0..self.planet.layers).contains(&cell.y).then(|| (self.planet.atlas(g, cell), t))
    }

    pub fn home(&self, v: IVec3) -> Option<IVec3> {
        self.home_turned(v).map(|h| h.0)
    }

    /// The reverse: which voxel of the piece was at this true atlas address? The answer can
    /// lie outside of the piece's grid. The turn goes from there to the piece.
    pub fn from_home(&self, v: IVec3) -> Option<(IVec3, Turn)> {
        let (g, cell) = self.planet.split(v)?;
        let (p, t) = fold(self.face as usize, self.planet.face, g, cell)?;
        Some((p - self.corner, t))
    }

    /// World place of the corner of voxel (0, 0, 0), in metres from the middle of the planet.
    pub fn home_point(&self) -> DVec3 {
        self.planet.point_on(self.face as usize, self.corner, self.corner.as_dvec3())
    }

    /// World place at home of an address of the piece. `cell` as in [`PlanetShape::point_of`].
    pub fn point_at_home(&self, cell: IVec3, a: DVec3) -> DVec3 {
        self.planet.point_on(self.face as usize, cell + self.corner, a + self.corner.as_dvec3())
    }

    /// The reverse of [`Self::point_at_home`]. `None` on the other side of the planet.
    pub fn address_at_home(&self, p: DVec3) -> Option<DVec3> {
        let (g, a) = self.planet.locate(p);
        let (f, n) = (self.face as usize, self.planet.face as f64);
        let (x, z) = if g == f {
            (a.x, a.z)
        } else {
            let side = SEAMS[f].iter().position(|s| s.0 as usize == g)?;
            let (x, z) = carry_back!(f, side, n, 0.0, a.x, a.z);
            (x * 0.5, z * 0.5)
        };
        Some(DVec3::new(x, a.y, z) - self.corner.as_dvec3())
    }
}

// ---- rays ----

/// Walks along a straight ray through the voxels of the planet. Every border is cut exactly.
pub(crate) struct BentRay {
    shape: PlanetShape,
    from: DVec3,
    dir: DVec3,
    /// Metres since the start.
    pub now: f64,
    pub face: usize,
    /// Voxel on the face.
    pub cell: IVec3,
    /// Out of the side that was crossed last, in directions of `face`.
    pub normal: IVec3,
}

impl BentRay {
    /// `dir` has the length 1. Starts at the time `start`; if that point is outside of the
    /// planet or in the hollow middle, at the first voxel after it.
    pub fn new(shape: PlanetShape, from: DVec3, dir: DVec3, start: f64) -> Option<BentRay> {
        let mut ray =
            BentRay { shape, from, dir, now: start, face: 0, cell: IVec3::ZERO, normal: IVec3::ZERO };
        let r = (from + dir * start).length();
        let sky = shape.radius(shape.layers);
        if r >= sky {
            let (first, _) = ray.sphere(sky)?;
            if first < start {
                return None;
            }
            ray.enter(first, shape.layers - 1, IVec3::Y);
        } else if r < shape.radius(0) {
            let (_, last) = ray.sphere(shape.radius(0))?;
            ray.enter(last, 0, IVec3::NEG_Y);
        } else {
            (ray.face, ray.cell) = shape.cell_at(from + dir * start);
            ray.cell.y = ray.cell.y.clamp(0, shape.layers - 1);
        }
        Some(ray)
    }

    /// Times at which the ray cuts a sphere around the middle of the planet.
    fn sphere(&self, radius: f64) -> Option<(f64, f64)> {
        let b = self.from.dot(self.dir);
        let q = b * b - (self.from.length_squared() - radius * radius);
        (q >= 0.0).then(|| (-b - q.sqrt(), -b + q.sqrt()))
    }

    fn enter(&mut self, now: f64, layer: i32, normal: IVec3) {
        self.now = now.max(self.now);
        (self.face, self.cell) = self.shape.cell_at(self.from + self.dir * self.now);
        self.cell.y = layer;
        self.normal = normal;
    }

    /// Leaves the box of `size` voxels around the voxel (4, 8 or 32, or 1). False = out in the sky.
    pub fn leave(&mut self, size: i32) -> bool {
        let lo = self.cell & -size;
        let [a, n, b] = PlanetShape::axes(self.face);
        let (na, nn, nb) = (self.from.dot(a), self.from.dot(n), self.from.dot(b));
        let (da, dn, db) = (self.dir.dot(a), self.dir.dot(n), self.dir.dot(b));
        let mut best = (f64::INFINITY, IVec3::ZERO);
        let mut try_plane = |at: i32, sign: f64, (o, d): (f64, f64), step: IVec3| {
            let tan = self.shape.tan_of(at as f64);
            let speed = sign * (d - tan * dn);
            if speed > 0.0 {
                let t = -sign * (o - tan * nn) / speed;
                if t < best.0 {
                    best = (t, step);
                }
            }
        };
        try_plane(lo.x, -1.0, (na, da), IVec3::NEG_X);
        try_plane(lo.x + size, 1.0, (na, da), IVec3::X);
        try_plane(lo.z, -1.0, (nb, db), IVec3::NEG_Z);
        try_plane(lo.z + size, 1.0, (nb, db), IVec3::Z);
        // Inside of the upper sphere there is always a way out. Rounding can miss it by a hair.
        let up = self.sphere(self.shape.radius(lo.y + size)).map_or(self.now, |s| s.1);
        if up < best.0 {
            best = (up, IVec3::Y);
        }
        if let Some((t, _)) = self.sphere(self.shape.radius(lo.y))
            && t >= self.now - 1e-9
            && t < best.0
        {
            best = (t, IVec3::NEG_Y);
        }
        let (t, step) = best;
        self.now = t.max(self.now);
        let p = self.from + self.dir * self.now;
        let (pn, inside) = (p.dot(n), |v: i32, l: i32| v.clamp(l, l + size - 1));
        let along = |q: f64| self.shape.index_of(q / pn).floor() as i32;
        let layer = (p.length() / VOX).floor() as i32 - self.shape.core;
        let mut v = IVec3::new(
            inside(along(p.dot(a)), lo.x),
            inside(layer, lo.y),
            inside(along(p.dot(b)), lo.z),
        );
        self.normal = -step;
        for axis in 0..3 {
            match step[axis] {
                1 => v[axis] = lo[axis] + size,
                -1 => v[axis] = lo[axis] - 1,
                _ => {}
            }
        }
        if v.y >= self.shape.layers {
            return false;
        }
        if v.y < 0 {
            let out = self.sphere(self.shape.radius(0)).map_or(self.now, |s| s.1);
            self.enter(out, 0, IVec3::NEG_Y);
            return true;
        }
        if let Some((g, cell, t)) = unfold(self.face, self.shape.face, v) {
            (self.face, self.cell) = (g, cell);
            self.normal = t.dir(self.normal);
        }
        true
    }

    /// Time at which the ray enters a ball, and leaves it.
    pub fn ball(from: DVec3, dir: DVec3, center: DVec3, radius: f64) -> Option<(f64, f64)> {
        let o = from - center;
        let b = o.dot(dir);
        let q = b * b - (o.length_squared() - radius * radius);
        (q >= 0.0).then(|| (-b - q.sqrt(), -b + q.sqrt()))
    }
}

/// The voxel of a piece that lies at a voxel of a face, with the turn into the piece.
pub(crate) fn in_patch(p: &Patch, face: usize, cell: IVec3) -> Option<(IVec3, Turn)> {
    fold(p.face as usize, p.planet.face, face, cell).map(|(v, t)| (v - p.corner, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planet_own_tangent_is_exact() {
        for i in -1000..=1000 {
            let u = i as f64 / 1000.0;
            let want = (u * std::f64::consts::FRAC_PI_4).tan();
            assert!((tan45(u) - want).abs() < 4e-16, "{u}: {} {want}", tan45(u));
            assert!((atan45(want) - u).abs() < 1e-15, "{u}: {}", atan45(want));
        }
        assert_eq!((tan45(0.0), tan45(-0.25), atan45(0.0)), (0.0, -tan45(0.25), 0.0));
    }

    #[test]
    fn planet_seams_fit_in_space() {
        // Walking on over a seam ends at the neighbour that touches in space.
        for s in [PlanetShape::BIG, PlanetShape::SMALL, PlanetShape::TEST] {
            assert!(s.is_valid());
            let n = s.face;
            for f in 0..6 {
                for i in (0..n).step_by(7).chain([n - 1]) {
                    for (cell, out) in [
                        (IVec3::new(0, 9, i), IVec3::NEG_X),
                        (IVec3::new(n - 1, 9, i), IVec3::X),
                        (IVec3::new(i, 9, 0), IVec3::NEG_Z),
                        (IVec3::new(i, 9, n - 1), IVec3::Z),
                    ] {
                        let here = s.atlas(f, cell);
                        let (there, t) = s.canon_turned(here + out).unwrap();
                        assert_eq!(s.canon(there), Some(there));
                        // The shared side has the same corners, seen from both voxels.
                        let mid = |v: IVec3, d: IVec3, side: DVec3| {
                            s.point_of(v, v.as_dvec3() + 0.5 + d.as_dvec3() * 0.5 + side)
                        };
                        let side = IVec3::new(out.z, 0, out.x).abs();
                        for (y, w) in [(-0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                            let up = DVec3::Y * y;
                            let a = mid(here, out, side.as_dvec3() * w + up);
                            let b = mid(there, t.dir(-out), t.dir(side).as_dvec3() * w + up);
                            assert!(a.distance(b) < 1e-9, "{f} {cell} {out}: {a} {b}");
                        }
                        // And back.
                        let (home, back) = s.canon_turned(there + t.dir(-out)).unwrap();
                        assert_eq!((home, back), (here, t.back()));
                    }
                }
            }
        }
    }

    #[test]
    fn planet_turns_agree() {
        for q in 0..4 {
            let t = Turn::new(q);
            for b in 0..64 {
                let p = IVec3::new(b & 3, b >> 4, b >> 2 & 3);
                let to = t.inside(p, 4);
                assert_eq!(t.mask(1 << b), 1 << crate::leaf_bit(to.x, to.y, to.z));
                assert_eq!(t.back().inside(to, 4), p);
                // A step inside of the cube turns like a direction.
                let d = IVec3::new(1, 0, 2);
                assert_eq!(t.inside(p + d, 4) - to, t.dir(d));
            }
        }
    }
}
