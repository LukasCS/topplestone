//! Turns boxes, balls, cylinders and cones into voxels. A voxel belongs to a round shape
//! when its middle is inside. Only plus, minus, times, divide and square root are used, so
//! every computer builds the same voxels.

use crate::{PartShape, PrefabPart};
use glam::{IVec3, Vec3};
use tp_core::VoxelGrid;

/// Longest edge of a built shape, in voxels.
pub const MAX_EDGE: i32 = 128;

/// The box around one shape: first voxel and one past the last.
pub fn bounds(shape: &PartShape) -> (IVec3, IVec3) {
    let round = |base: Vec3, radius: f32, down: f32, up: f32| {
        let r = Vec3::new(radius, 0.0, radius);
        let lo = (base - r - Vec3::Y * down).floor().as_ivec3();
        let hi = (base + r + Vec3::Y * up).ceil().as_ivec3();
        (lo, hi)
    };
    match *shape {
        PartShape::Box { min, size } => (min, min.saturating_add(size)),
        PartShape::Ball { center, radius } => round(center, radius, radius, radius),
        PartShape::Cylinder { base, radius, height } | PartShape::Cone { base, radius, height } => {
            round(base, radius, 0.0, height)
        }
    }
}

/// The box around all parts that add something (carving parts do not widen it).
pub fn bounds_all(parts: &[PrefabPart]) -> Option<(IVec3, IVec3)> {
    parts.iter().filter(|p| !p.mat.is_air()).map(|p| bounds(&p.shape)).reduce(|a, b| {
        (a.0.min(b.0), a.1.max(b.1))
    })
}

fn inside(shape: &PartShape, v: IVec3) -> bool {
    let c = v.as_vec3() + 0.5;
    match *shape {
        PartShape::Box { .. } => true,
        PartShape::Ball { center, radius } => (c - center).length_squared() <= radius * radius,
        PartShape::Cylinder { base, radius, height } => {
            let d = c - base;
            d.y >= 0.0 && d.y < height && d.x * d.x + d.z * d.z <= radius * radius
        }
        PartShape::Cone { base, radius, height } => {
            let d = c - base;
            if d.y < 0.0 || d.y >= height {
                return false;
            }
            let r = radius * (1.0 - d.y / height);
            d.x * d.x + d.z * d.z <= r * r
        }
    }
}

/// Builds the parts into their own grid. The second value is the place of the grid's corner
/// in the numbers of the parts. Too large shapes give an empty grid.
pub fn build(parts: &[PrefabPart]) -> (VoxelGrid, IVec3) {
    let empty = (VoxelGrid::for_voxels(IVec3::ONE), IVec3::ZERO);
    let Some((lo, hi)) = bounds_all(parts) else { return empty };
    let size = hi.saturating_sub(lo);
    if size.cmpgt(IVec3::splat(MAX_EDGE)).any() || size.cmplt(IVec3::ONE).any() {
        return empty;
    }
    let mut g = VoxelGrid::for_voxels(size);
    for part in parts {
        let (a, b) = bounds(&part.shape);
        let (a, b) = (a.max(lo), b.min(hi));
        for y in a.y..b.y {
            for z in a.z..b.z {
                for x in a.x..b.x {
                    let v = IVec3::new(x, y, z);
                    let at = v - lo;
                    if inside(&part.shape, v) && !(part.only_empty && !g.get(at).is_air()) {
                        g.set(at, part.mat);
                    }
                }
            }
        }
    }
    (g, lo)
}
