use crate::{BRICK_V, Brick, CHUNK_V, LEAF_V, Mat, MatTable, VOXEL_M, VoxelGrid};
use glam::{DVec3, IVec3, Vec3};

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Hit {
    pub voxel: IVec3,
    /// Points out of the side that was hit. Zero if the ray started inside the voxel.
    pub normal: IVec3,
    /// Metres from the start of the ray.
    pub distance: f32,
    pub mat: Mat,
}

impl Hit {
    /// The free voxel in front of the side that was hit.
    pub fn before(&self) -> IVec3 {
        self.voxel + self.normal
    }
}

/// A ray in voxel units. All grid planes it crosses get a time that depends only on the
/// ray and the plane. So big steps over empty space end in the same voxel as small steps.
struct Walk {
    from: DVec3,
    dir: DVec3,
    inv: DVec3,
    start: IVec3,
}

impl Walk {
    /// Time at which the ray crosses the plane number `k` of an axis.
    fn time(&self, axis: usize, k: i32) -> f64 {
        (k as f64 - self.from[axis]) * self.inv[axis]
    }

    /// The voxel right after crossing `plane` of `axis` at time `t`.
    /// Planes crossed at the same time count in the order x, y, z.
    fn voxel_after(&self, axis: usize, plane: i32, t: f64) -> IVec3 {
        let mut v = self.start;
        for b in 0..3 {
            let d = self.dir[b];
            if b == axis {
                v[b] = if d > 0.0 { plane } else { plane - 1 };
                continue;
            }
            if d == 0.0 {
                continue;
            }
            let passed = |k: i32| {
                let tk = self.time(b, k);
                tk < t || (tk == t && b < axis)
            };
            let mut n = (self.from[b] + d * t).floor() as i32;
            if d > 0.0 {
                n = n.max(self.start[b]);
                while passed(n + 1) {
                    n += 1;
                }
                while n > self.start[b] && !passed(n) {
                    n -= 1;
                }
            } else {
                n = n.min(self.start[b]);
                while passed(n) {
                    n -= 1;
                }
                while n < self.start[b] && !passed(n + 1) {
                    n += 1;
                }
            }
            v[b] = n;
        }
        v
    }
}

impl VoxelGrid {
    /// First solid or grain on the ray. Air, water and sea are passed.
    /// `from` and `max` are in metres; `dir` may have any length.
    pub fn raycast(&self, t: &MatTable, from: Vec3, dir: Vec3, max: f32) -> Option<Hit> {
        self.raycast_where(from, dir, max, |m| t.is_solid(m))
    }

    /// First voxel on the ray whose material `want` accepts. Air is never asked for.
    pub fn raycast_where(
        &self,
        from: Vec3,
        dir: Vec3,
        max: f32,
        want: impl Fn(Mat) -> bool,
    ) -> Option<Hit> {
        let dir = dir.as_dvec3().try_normalize()?;
        if !from.is_finite() || max.is_nan() {
            return None;
        }
        let max_t = max as f64 / VOXEL_M as f64;
        let from = from.as_dvec3() / VOXEL_M as f64;
        let size = self.size_voxels();
        let ray = Walk { from, dir, inv: dir.recip(), start: from.floor().as_ivec3() };

        let mut v = ray.start;
        let mut normal = IVec3::ZERO;
        let mut now = 0.0;
        if !self.contains(v) {
            // Jump to the side of the grid where the ray comes in.
            let mut entry: Option<(usize, i32, f64)> = None;
            for a in 0..3 {
                let plane = match v[a] {
                    n if n < 0 => 0,
                    n if n >= size[a] => size[a],
                    _ => continue,
                };
                let toward = if plane == 0 { dir[a] > 0.0 } else { dir[a] < 0.0 };
                if !toward {
                    return None;
                }
                let time = ray.time(a, plane);
                if entry.is_none_or(|e| time >= e.2) {
                    entry = Some((a, plane, time));
                }
            }
            let (a, plane, time) = entry?;
            if time > max_t {
                return None;
            }
            v = ray.voxel_after(a, plane, time);
            normal[a] = -dir[a].signum() as i32;
            now = time;
        }

        while self.contains(v) {
            // The largest box around this voxel that surely holds nothing we want.
            let empty = if self.chunk_mask(v >> 5) == 0 {
                CHUNK_V
            } else {
                let brick = self.brick(self.brick_index_of_voxel(v)?);
                match brick {
                    Brick::Uniform(m) if m.is_air() || !want(*m) => BRICK_V,
                    _ if self.leaf_mask(v >> 2) == 0 => LEAF_V,
                    _ => {
                        let mat = brick.get(v);
                        if !mat.is_air() && want(mat) {
                            let distance = (now * VOXEL_M as f64) as f32;
                            return Some(Hit { voxel: v, normal, distance, mat });
                        }
                        1
                    }
                }
            };
            let lo = v & -empty;
            let (mut axis, mut plane, mut time) = (0, 0, f64::INFINITY);
            for a in 0..3 {
                if dir[a] != 0.0 {
                    let k = if dir[a] > 0.0 { lo[a] + empty } else { lo[a] };
                    let tk = ray.time(a, k);
                    if tk < time {
                        (axis, plane, time) = (a, k, tk);
                    }
                }
            }
            if time > max_t {
                return None;
            }
            v = ray.voxel_after(axis, plane, time);
            normal = IVec3::ZERO;
            normal[axis] = -dir[axis].signum() as i32;
            now = time;
        }
        None
    }
}
