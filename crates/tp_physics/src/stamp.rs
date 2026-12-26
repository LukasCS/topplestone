//! How a resting body becomes ground again (design chapter 6.6).

use glam::{IVec3, Mat3, Quat, Vec3};
use tp_core::{Caps, Change, Mat, VOXEL_M, VoxelGrid, voxel_at, voxel_center};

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

struct Cells {
    lo: IVec3,
    size: IVec3,
    mats: Vec<Mat>,
}

impl Cells {
    fn index(&self, v: IVec3) -> Option<usize> {
        let p = v - self.lo;
        (p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all())
            .then(|| (p.x + self.size.x * (p.z + self.size.z * p.y)) as usize)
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

/// `down` is one voxel step. The result only fills world voxels that are not solid.
pub(crate) fn plan(b: &Pose, w: &VoxelGrid, solid: &[bool; 256], down: IVec3) -> Option<Vec<Change>> {
    let (pos, rot) = straighten(b, -down.as_vec3());
    let (glo, ghi) = b.grid.bounds()?;
    let mid = pos + rot * ((glo + ghi).as_vec3() * 0.5 * VOXEL_M);
    let m = Mat3::from_quat(rot);
    let h = (ghi - glo).as_vec3() * 0.5 * VOXEL_M;
    let half = m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z;
    // One voxel of border, so that connecting voxels fit too.
    let lo = voxel_at(mid - half) - 1;
    let size = voxel_at(mid + half) + 2 - lo;
    let mut cells = Cells { lo, size, mats: vec![Mat::AIR; size.element_product() as usize] };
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
    if !touches && !b.afloat {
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
    for (n, &v) in list.iter().enumerate() {
        if let Some(i) = cells.index(v) {
            number[i] = n as u32 + 1;
        }
    }
    // The group number of a place: ground, a voxel of the list, or nothing.
    let of = |cells: &Cells, number: &[u32], v: IVec3| {
        if ground(v) {
            return Some(0);
        }
        cells.index(v).map(|i| number[i]).filter(|&n| n != 0)
    };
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
    for (n, &v) in list.iter().enumerate() {
        for f in FACES {
            if let Some(o) = of(cells, &number, v + f) {
                left = unite(&mut parent, n as u32 + 1, o);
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
    let first = list.len();
    for d in near(1) {
        for n in 0..first {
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
    let of = |cells: &Cells, number: &[u32], v: IVec3| {
        if solid[w.get(v).0 as usize] {
            return Some(0);
        }
        cells.index(v).map(|i| number[i]).filter(|&n| n != 0)
    };
    let v = list[n];
    let Some(o) = of(cells, number, v + d) else { return };
    if root(parent, n as u32 + 1) == root(parent, o) {
        return;
    }
    let (mat, mut at, mut last) = (cells.get(v), v, n as u32 + 1);
    for axis in [1, 0, 2] {
        for _ in 0..d[axis].abs() {
            at[axis] += d[axis].signum();
            let now = match of(cells, number, at) {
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
