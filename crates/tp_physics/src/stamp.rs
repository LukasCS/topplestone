//! How a resting body becomes ground again (design chapter 6.6).

use crate::bent::bricks_near;
use glam::{DVec3, IVec3, Mat3, Quat, Vec3};
use std::collections::BTreeSet;
use tp_core::{BRICK_V, Caps, Change, Mat, VOXEL_M, VoxelGrid, WorldInfo, voxel_at, voxel_center};

/// A body that lies almost straight is put exactly straight if no voxel moves more than this.
const STRAIGHTEN: f32 = 0.12;

pub(crate) struct Pose<'a> {
    pub grid: &'a VoxelGrid,
    pub pos: Vec3,
    pub rot: Quat,
    /// Centre of mass in the body's own metres.
    pub com: Vec3,
    /// Distance from there to the furthest voxel.
    pub radius: f32,
    /// It swims, so it needs no ground.
    pub afloat: bool,
}

/// Turns a nearly straight pose into a straight one on the voxel lattice.
/// The shape then lands without a single wrong voxel.
fn straighten(b: &Pose, up: Vec3) -> (Vec3, Quat) {
    let m = Mat3::from_quat(b.rot);
    let mut best = m;
    for c in 0..3 {
        let v = m.col(c);
        let a = v.abs();
        let axis = if a.x >= a.y && a.x >= a.z { 0 } else if a.y >= a.z { 1 } else { 2 };
        let mut unit = Vec3::ZERO;
        unit[axis] = v[axis].signum();
        *best.col_mut(c) = unit;
    }
    if best.determinant() < 0.5 {
        return (b.pos, b.rot);
    }
    let rot = Quat::from_mat3(&best).normalize();
    if 2.0 * (rot * b.rot.inverse()).xyz().length() * b.radius > STRAIGHTEN {
        return (b.pos, b.rot);
    }
    let pos = b.pos + b.rot * b.com - rot * b.com;
    // On the lattice, a little rather up than down, so that nothing sinks into the ground.
    (((pos / VOXEL_M + up * 0.2).round()) * VOXEL_M, rot)
}

/// Finds the number of a brick quickly: the planet is far too large for a list of all bricks,
/// and this is asked for thousands of voxels.
struct Table {
    /// Brick and its number, `u32::MAX` = free. The length is a power of two.
    slots: Vec<(IVec3, u32)>,
    count: u32,
}

impl Table {
    fn new(bricks: impl ExactSizeIterator<Item = IVec3>) -> Table {
        let mut t = Table { slots: Vec::new(), count: 0 };
        t.slots.resize((bricks.len() * 3).next_power_of_two().max(64), (IVec3::ZERO, u32::MAX));
        bricks.for_each(|b| {
            t.put(b);
        });
        t
    }

    fn slot(&self, b: IVec3) -> usize {
        let mask = self.slots.len() - 1;
        let n = (b.x as u32).wrapping_mul(0x9e37_79b1)
            ^ (b.y as u32).wrapping_mul(0x85eb_ca77)
            ^ (b.z as u32).wrapping_mul(0xc2b2_ae3d);
        let mut at = (n ^ n >> 15) as usize & mask;
        while self.slots[at].1 != u32::MAX && self.slots[at].0 != b {
            at = (at + 1) & mask;
        }
        at
    }

    fn get(&self, b: IVec3) -> Option<usize> {
        let n = self.slots[self.slot(b)].1;
        (n != u32::MAX).then_some(n as usize)
    }

    /// Returns true if the brick is new.
    fn put(&mut self, b: IVec3) -> bool {
        if (self.count as usize + 1) * 2 > self.slots.len() {
            let old = std::mem::take(&mut self.slots);
            self.slots.resize(old.len() * 2, (IVec3::ZERO, u32::MAX));
            for s in old.into_iter().filter(|s| s.1 != u32::MAX) {
                let at = self.slot(s.0);
                self.slots[at] = s;
            }
        }
        let at = self.slot(b);
        let new = self.slots[at].1 == u32::MAX;
        if new {
            self.slots[at] = (b, self.count);
            self.count += 1;
        }
        new
    }
}

/// The voxels of the world around the body: a box on the island, bricks on the planet.
struct Cells {
    lo: IVec3,
    size: IVec3,
    /// Only on the planet: the world, and the place of each brick (`voxel >> 3`) in `mats`.
    bricks: Option<(WorldInfo, Table)>,
    mats: Vec<Mat>,
}

impl Cells {
    fn index(&self, v: IVec3) -> Option<usize> {
        if let Some((_, bricks)) = &self.bricks {
            let (b, p): (IVec3, IVec3) = (v >> 3, v & 7);
            return bricks.get(b).map(|n| n * 512 + (p.x + 8 * p.z + 64 * p.y) as usize);
        }
        let p = v - self.lo;
        (p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all())
            .then(|| (p.x + self.size.x * (p.z + self.size.z * p.y)) as usize)
    }

    /// The voxel that lies `d` away from another one. `None` = outside of the planet. On the
    /// planet it goes there step by step, because the directions can turn on the way.
    fn go(&self, v: IVec3, d: IVec3) -> Option<IVec3> {
        let Some((info, _)) = &self.bricks else { return Some(v + d) };
        let at = v.with_y(v.y + d.y);
        if (d.x, d.z) == (0, 0) {
            return info.canon(at);
        }
        // Up to four steps sideways stay in the gutter. Around one of the eight points the way
        // over one corner can be missing. Then there is nothing that must be held together.
        info.canon(at + d.with_y(0))
    }

    /// Is the neighbour in direction `f` surely one of [`Self::step`] away in `mats`?
    fn is_near(&self, v: IVec3, f: IVec3) -> bool {
        if self.bricks.is_some() {
            return v >> 3 == (v + f) >> 3;
        }
        let p = v + f - self.lo;
        p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all()
    }

    /// Place in `mats` of the neighbour in direction `FACES[k]`.
    fn step(&self, i: usize, k: usize) -> usize {
        let s = if self.bricks.is_some() { IVec3::splat(8) } else { self.size };
        let wide = [1, s.x * s.z, s.x][k >> 1] as usize;
        if k & 1 == 0 { i + wide } else { i - wide }
    }

    /// Makes room for one more brick of the planet.
    fn take_in(&mut self, brick: IVec3) {
        if let Some((_, bricks)) = &mut self.bricks {
            if bricks.put(brick) {
                self.mats.resize(self.mats.len() + 512, Mat::AIR);
            }
        }
    }

    fn get(&self, v: IVec3) -> Mat {
        self.index(v).map_or(Mat::AIR, |i| self.mats[i])
    }
}

const FACES: [IVec3; 6] =
    [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

/// The 27 places from (-1, -1, -1) to (1, 1, 1).
fn around(n: i32) -> IVec3 {
    IVec3::new(n % 3, n / 9, n / 3 % 3) - 1
}

fn root(parent: &mut [u32], mut a: u32) -> u32 {
    while parent[a as usize] != a {
        parent[a as usize] = parent[parent[a as usize] as usize];
        a = parent[a as usize];
    }
    a
}

/// Puts a piece of the planet that lies almost straight exactly on the voxels under it. The
/// voxels there are a little wider or narrower than at its home, so only the middle fits.
fn straighten_bent(b: &Pose, info: &WorldInfo) -> (Vec3, Quat) {
    let own = b.grid.info();
    // Voxel edges as three directions at right angles. Up stays exact.
    let axes = |info: &WorldInfo, v: IVec3| {
        let f = info.frame(v);
        let up = f.y.normalize_or(Vec3::Y);
        let x = f.x.reject_from(up).normalize_or(Vec3::X);
        Mat3::from_cols(x, up, x.cross(up))
    };
    let middle = own.voxel_at(b.com);
    let there = info.voxel_at(b.pos + b.rot * b.com);
    let (ground, piece) = (axes(info, there), axes(own, middle));
    let seen = Pose { grid: b.grid, rot: Quat::from_mat3(&(ground.transpose() * Mat3::from_quat(b.rot) * piece)), ..*b };
    let (_, turned) = straighten(&seen, Vec3::ZERO);
    if turned == seen.rot {
        return (b.pos, b.rot);
    }
    let rot = Quat::from_mat3(&(ground * Mat3::from_quat(turned) * piece.transpose())).normalize();
    // A little rather up than down, so that nothing sinks into the ground.
    let here = b.pos + b.rot * b.com + rot * (own.center(middle) - b.com);
    let target = info.voxel_at(here + ground.y_axis * (0.2 * VOXEL_M));
    (info.center(target) - rot * own.center(middle), rot)
}

/// Finds for every world voxel near the body the voxel of the body that lies there now.
/// Gives the world voxel, its place in the list of bricks and the material, brick by brick.
fn look_up(b: &Pose, pos: Vec3, rot: Quat, w: &VoxelGrid, bricks: &[IVec3]) -> Vec<Vec<(IVec3, usize, Mat)>> {
    let look = |part: &[(usize, IVec3)]| {
        let mut out = Vec::new();
        look_up_some(b, pos, rot, w, part, |v, place, mat| out.push((v, place, mat)));
        out
    };
    let all: Vec<(usize, IVec3)> = bricks.iter().copied().enumerate().collect();
    // The landing of a tower is the longest single step of the game, and each brick stands for
    // itself. The order of the parts stays the same.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        all.par_chunks(24).map(look).collect()
    }
    #[cfg(target_arch = "wasm32")]
    all.chunks(24).map(look).collect()
}

fn look_up_some(
    b: &Pose,
    pos: Vec3,
    rot: Quat,
    w: &VoxelGrid,
    bricks: &[(usize, IVec3)],
    mut found: impl FnMut(IVec3, usize, Mat),
) {
    let (info, own, back) = (w.info(), b.grid.info(), rot.inverse());
    let size = b.grid.size_voxels().as_dvec3();
    let there = |v: IVec3| own.address(back * (info.center(v) - pos));
    for &(number, brick) in bricks {
        let base = brick * BRICK_V;
        let place = |x: i32, first: IVec3| number * 512 + (x + 8 * first.z + 64 * first.y) as usize;
        // The address in the body changes evenly over a brick, so its corners are enough and
        // the middle shows whether that is true here. Beside a seam it is not.
        let corner: [DVec3; 8] =
            std::array::from_fn(|i| there(base + IVec3::new(i as i32 & 1, i as i32 >> 2, i as i32 >> 1 & 1) * 7));
        let mix = |p: DVec3| {
            let row = |i: usize| corner[i].lerp(corner[i + 1], p.x);
            row(0).lerp(row(2), p.z).lerp(row(4).lerp(row(6), p.z), p.y)
        };
        let even = [IVec3::splat(3), IVec3::new(3, 0, 3), IVec3::new(0, 4, 3), IVec3::new(4, 4, 7)]
            .iter()
            .all(|&p| (mix(p.as_dvec3() / 7.0) - there(base + p)).abs().max_element() < 0.12);
        if even {
            let (lo, hi) = corner.iter().fold((corner[0], corner[0]), |b, c| (b.0.min(*c), b.1.max(*c)));
            if (hi + 0.2).cmplt(DVec3::ZERO).any() || (lo - 0.2).cmpgt(size).any() {
                continue;
            }
        }
        for row in 0..64 {
            let first = IVec3::new(0, row >> 3, row & 7);
            if even {
                // Along a row it is one step after the other.
                let a = mix(first.as_dvec3() / 7.0);
                let step = (mix(first.with_x(7).as_dvec3() / 7.0) - a) / 7.0;
                let end = a + step * 7.0;
                if a.max(end).cmplt(DVec3::ZERO).any() || a.min(end).cmpge(size).any() {
                    continue;
                }
                for x in 0..8 {
                    let mat = b.grid.get((a + step * x as f64).floor().as_ivec3());
                    if !mat.is_air() {
                        found(base + first.with_x(x), place(x, first), mat);
                    }
                }
                continue;
            }
            for x in 0..8 {
                let v = base + first.with_x(x);
                let mat = b.grid.get(there(v).floor().as_ivec3());
                if !mat.is_air() {
                    found(v, place(x, first), mat);
                }
            }
        }
    }
}

/// The result only fills world voxels that are not solid.
pub(crate) fn plan(b: &Pose, w: &VoxelGrid, solid: &[bool; 256]) -> Option<Vec<Change>> {
    let down = IVec3::NEG_Y;
    if w.info().is_planet() {
        return plan_bent(b, w, solid);
    }
    let (pos, rot) = straighten(b, -down.as_vec3());
    let (glo, ghi) = b.grid.bounds()?;
    let mid = pos + rot * ((glo + ghi).as_vec3() * 0.5 * VOXEL_M);
    let m = Mat3::from_quat(rot);
    let h = (ghi - glo).as_vec3() * 0.5 * VOXEL_M;
    let half = m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z;
    // One voxel of border, so that connecting voxels fit too.
    let lo = voxel_at(mid - half) - 1;
    let size = voxel_at(mid + half) + 2 - lo;
    let mut cells = Cells { lo, size, bricks: None, mats: vec![Mat::AIR; size.element_product() as usize] };
    let mut list = Vec::new();
    let back = rot.inverse();
    let solid_at = |v: IVec3| solid[w.get(v).0 as usize];
    let mut touches = false;
    for y in 1..size.y - 1 {
        for z in 1..size.z - 1 {
            // Walk along x in the body's own space instead of turning every single point.
            let start = back * (voxel_center(lo + IVec3::new(0, y, z)) - pos);
            let along = back * Vec3::new(VOXEL_M, 0.0, 0.0);
            for x in 1..size.x - 1 {
                let mat = b.grid.get(voxel_at(start + along * x as f32));
                if mat.is_air() {
                    continue;
                }
                let v = lo + IVec3::new(x, y, z);
                if solid_at(v) {
                    touches = true;
                } else if w.contains(v) {
                    list.push(v);
                    if let Some(i) = cells.index(v) {
                        cells.mats[i] = mat;
                    }
                }
            }
        }
    }
    finish(cells, list, touches || b.afloat, w, solid)
}

fn plan_bent(b: &Pose, w: &VoxelGrid, solid: &[bool; 256]) -> Option<Vec<Change>> {
    let (pos, rot) = straighten_bent(b, w.info());
    let mut near: BTreeSet<u32> = BTreeSet::new();
    let own = b.grid.info();
    for brick in 0..b.grid.brick_count() {
        if b.grid.brick(brick).is_empty() {
            continue;
        }
        let v = b.grid.brick_pos(brick) * BRICK_V;
        let c = own.box_corners(v, v + BRICK_V);
        let middle = c.iter().sum::<Vec3>() / 8.0;
        let r = c.iter().map(|c| c.distance(middle)).fold(0.0, f32::max);
        bricks_near(w, pos + rot * middle, r + 0.3, |i| {
            near.insert(i);
        });
    }
    let near: Vec<IVec3> = near.into_iter().map(|i| w.brick_pos(i)).collect();
    let bricks = Some((*w.info(), Table::new(near.iter().copied())));
    let mats = vec![Mat::AIR; near.len() * 512];
    let mut cells = Cells { lo: IVec3::ZERO, size: IVec3::ZERO, bricks, mats };
    let (mut touches, mut list) = (false, Vec::new());
    for (v, i, mat) in look_up(b, pos, rot, w, &near).into_iter().flatten() {
        if solid[w.get(v).0 as usize] {
            touches = true;
        } else {
            list.push(v);
            cells.mats[i] = mat;
        }
    }
    finish(cells, list, touches || b.afloat, w, solid)
}

/// Lets the voxels sink onto the ground if they hang a little above it, and joins them.
fn finish(mut cells: Cells, mut list: Vec<IVec3>, lies: bool, w: &VoxelGrid, solid: &[bool; 256]) -> Option<Vec<Change>> {
    let down = IVec3::NEG_Y;
    let solid_at = |v: IVec3| solid[w.get(v).0 as usize];
    if !lies {
        // How far down is the first ground below any voxel? 1 = already on it.
        let gap = (1..=5).find(|&k| list.iter().any(|&v| solid_at(v + down * k)));
        let beside = list.iter().any(|&v| FACES.iter().any(|&f| solid_at(v + f)));
        // Wedged between two walls or over a corner there can be nothing below. `join` holds it.
        let corner = || list.iter().any(|&v| (0..27).any(|n| solid_at(v + around(n))));
        let gap = match gap {
            Some(gap) => gap,
            None if beside || corner() => 1,
            None => return None,
        };
        if gap > 1 && !beside {
            let moved: Vec<(IVec3, Mat)> =
                list.iter().map(|&v| (v + down * (gap - 1), cells.get(v))).collect();
            if cells.bricks.is_some() {
                // Bricks below that nobody asked for yet, and nothing left at the old places.
                cells.mats.fill(Mat::AIR);
                for (v, _) in &moved {
                    cells.take_in(*v >> 3);
                }
            }
            cells.lo += down * (gap - 1);
            list.clear();
            for (v, mat) in moved {
                if w.contains(v) {
                    list.push(v);
                    if let Some(i) = cells.index(v) {
                        cells.mats[i] = mat;
                    }
                }
            }
        }
    }
    join(&mut cells, &mut list, w, solid);
    Some(list.iter().map(|&at| Change { at, old: w.get(at), new: cells.get(at) }).collect())
}

/// A thin wall that lies askew becomes a stair of voxels that touch only at their edges.
/// The next edit nearby would then break it into crumbs. A few extra voxels hold it together
/// and hold it to the ground.
fn join(cells: &mut Cells, list: &mut Vec<IVec3>, w: &VoxelGrid, solid: &[bool; 256]) {
    let ground = |v: IVec3| solid[w.get(v).0 as usize];
    // Group 0 is the ground. Group n is the voxel n - 1 of the list.
    let mut parent: Vec<u32> = (0..=list.len() as u32).collect();
    let mut number = vec![0u32; cells.mats.len()];
    let places: Vec<Option<usize>> = list.iter().map(|&v| cells.index(v)).collect();
    for (n, place) in places.iter().enumerate() {
        if let Some(i) = *place {
            number[i] = n as u32 + 1;
        }
    }
    let mut groups = list.len() as isize;
    let mut unite = |parent: &mut [u32], a: u32, b: u32| {
        let (a, b) = (root(parent, a), root(parent, b));
        if a != b {
            parent[a.max(b) as usize] = a.min(b);
            groups -= 1;
        }
        groups
    };
    let mut left = list.len() as isize;
    // The voxels of the list are never ground, so most neighbours need no look at the world,
    // and each pair of them is united once, from its lower side.
    for (n, (&v, place)) in list.iter().zip(&places).enumerate() {
        for (k, f) in FACES.into_iter().enumerate() {
            let beside = match place {
                Some(i) if cells.is_near(v, f) => Some(cells.step(*i, k)),
                _ => cells.go(v, f).and_then(|to| cells.index(to)),
            };
            let other = beside.map_or(0, |i| number[i]);
            if other == 0 {
                if cells.go(v, f).is_some_and(ground) {
                    left = unite(&mut parent, n as u32 + 1, 0);
                }
            } else if k & 1 == 0 || cells.bricks.is_some() {
                left = unite(&mut parent, n as u32 + 1, other);
            }
        }
    }
    if left == 0 {
        return;
    }
    // Places that share an edge or a corner, the nearest first.
    let near = |far: i32| {
        let wide = 2 * far + 1;
        let place = move |n: i32| IVec3::new(n % wide, n / (wide * wide), n / wide % wide) - far;
        let mut all: Vec<IVec3> = (0..wide.pow(3)).map(place).collect();
        all.retain(|d| d.abs().element_sum() > 1);
        all.sort_by_key(|d| d.abs().element_sum());
        all
    };
    // Every bridge has an end outside of the main part, so only those voxels have to look.
    let main = main_part(list, &mut parent);
    let mut alone: Vec<usize> = (0..list.len()).collect();
    alone.retain(|&n| root(&mut parent, n as u32 + 1) != main);
    for d in near(1) {
        for &n in &alone {
            bridge(cells, list, &mut number, &mut parent, w, solid, n, d);
        }
    }
    // A thin body that lies askew can miss a voxel of the world. Its tip then lies two voxels
    // away from the rest. Without a bridge it would hang in the air for ever.
    let mut main = main_part(list, &mut parent);
    let mut stray: Vec<usize> = (0..list.len()).collect();
    stray.retain(|&n| root(&mut parent, n as u32 + 1) != main);
    if stray.is_empty() {
        return;
    }
    for d in near(2) {
        for &n in &stray {
            if root(&mut parent, n as u32 + 1) != main {
                bridge(cells, list, &mut number, &mut parent, w, solid, n, d);
                main = root(&mut parent, main);
            }
        }
    }
    // What is still alone and tiny counts as crumbs.
    let parts: Vec<u32> = (1..=list.len() as u32).map(|n| root(&mut parent, n)).collect();
    let main = main_part(list, &mut parent);
    let mut voxels = vec![0u32; parent.len()];
    parts.iter().for_each(|&r| voxels[r as usize] += 1);
    let mut n = 0;
    list.retain(|_| {
        let r = parts[n];
        n += 1;
        r == main || voxels[r as usize] >= Caps::MIN_BODY_VOXELS
    });
}

/// The ground (group 0), or the largest part if nothing touches the ground, as on water.
fn main_part(list: &[IVec3], parent: &mut [u32]) -> u32 {
    let mut voxels = vec![0u32; parent.len()];
    for n in 1..=list.len() as u32 {
        voxels[root(parent, n) as usize] += 1;
    }
    let most = (0..voxels.len()).rev().max_by_key(|&i| voxels[i]).unwrap_or(0) as u32;
    if voxels[0] > 0 { 0 } else { most }
}

/// Fills the steps between voxel `n` of the list and the place `d` away from it, if that
/// place belongs to another part or to the ground.
#[allow(clippy::too_many_arguments)]
fn bridge(
    cells: &mut Cells,
    list: &mut Vec<IVec3>,
    number: &mut [u32],
    parent: &mut Vec<u32>,
    w: &VoxelGrid,
    solid: &[bool; 256],
    n: usize,
    d: IVec3,
) {
    let of = |cells: &Cells, number: &[u32], v: IVec3, d: IVec3| {
        let v = cells.go(v, d)?;
        if solid[w.get(v).0 as usize] {
            return Some(0);
        }
        cells.index(v).map(|i| number[i]).filter(|&n| n != 0)
    };
    let v = list[n];
    let Some(o) = of(cells, number, v, d) else { return };
    if root(parent, n as u32 + 1) == root(parent, o) {
        return;
    }
    let (mat, mut gone, mut last) = (cells.get(v), IVec3::ZERO, n as u32 + 1);
    for axis in [1, 0, 2] {
        for _ in 0..d[axis].abs() {
            gone[axis] += d[axis].signum();
            let Some(at) = cells.go(v, gone) else { return };
            let now = match of(cells, number, v, gone) {
                Some(o) => o,
                None => {
                    let (Some(i), true) = (cells.index(at), w.contains(at)) else { return };
                    list.push(at);
                    cells.mats[i] = mat;
                    number[i] = list.len() as u32;
                    parent.push(list.len() as u32);
                    list.len() as u32
                }
            };
            let (a, b) = (root(parent, last), root(parent, now));
            parent[a.max(b) as usize] = a.min(b);
            last = now;
        }
    }
}
