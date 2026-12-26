//! What a creature sees of the voxels around it. Nothing here assumes that down is minus Y.

use glam::{IVec3, Vec3};
use tp_core::{MatKind, MatTable, VOXEL_M, VoxelGrid, Walker, voxel_at, voxel_center};

/// The first thing under a point, looking from `above` to `below` metres over it.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Under {
    /// Solid ground: its top, as a height along up, and its material.
    Ground(f32, tp_core::Mat),
    Sea,
    Nothing,
}

fn under(w: &VoxelGrid, t: &MatTable, b: &Walker, at: Vec3, above: f32, below: f32) -> Under {
    let down = b.down.step();
    let up = b.down.up();
    let mut v = voxel_at(at + up * (above - VOXEL_M * 0.5));
    let steps = ((above + below) / VOXEL_M).round() as i32;
    for _ in 0..=steps {
        let m = w.get(v);
        match t.kind(m) {
            MatKind::Sea => return Under::Sea,
            MatKind::Solid | MatKind::Grain => {
                return Under::Ground(voxel_center(v).dot(up) + VOXEL_M * 0.5, m);
            }
            _ => {}
        }
        v += down;
    }
    Under::Nothing
}

/// May it take a step this way? Not over a drop of more than 1 m, not into the sea,
/// not against a wall higher than its step.
pub(crate) fn safe(w: &VoxelGrid, t: &MatTable, b: &Walker, dir: Vec3) -> bool {
    let up = b.down.up();
    let half = b.width * 0.5;
    let front = b.pos + dir * (half + 0.35);
    let side = up.cross(dir) * (half * 0.8);
    [front, front + side, front - side].iter().all(|&p| {
        match under(w, t, b, p, b.step, 1.0) {
            Under::Ground(..) => {}
            Under::Sea | Under::Nothing => return false,
        }
        // Room for the body above the step.
        let mut h = b.step + VOXEL_M * 0.5;
        while h < b.height {
            if t.is_solid(w.get(voxel_at(p + up * h))) {
                return false;
            }
            h += VOXEL_M;
        }
        true
    })
}

/// A place to walk to: 2 to 7 m away, on grass if one of the tries finds grass, and not
/// far from home. `rand(try, salt)` gives numbers from 0 to 1.
pub(crate) fn grass_spot(
    w: &VoxelGrid,
    t: &MatTable,
    b: &Walker,
    home: Vec3,
    home_radius: f32,
    rand: impl Fn(u32, u32) -> f32,
) -> Vec3 {
    let up = b.down.up();
    let [x, z] = b.down.sides().map(IVec3::as_vec3);
    let grass = t.find("core:grass");
    let homeward = home - b.pos - up * (home - b.pos).dot(up);
    let far = homeward.length() > home_radius;
    let mut other = None;
    for i in 0..8 {
        let angle = rand(i, 0) * std::f32::consts::TAU;
        let mut dir = x * angle.cos() + z * angle.sin();
        if far && dir.dot(homeward) < 0.0 {
            dir = -dir;
        }
        let spot = b.pos + dir * (2.0 + 5.0 * rand(i, 1));
        // The first metres of the way must be open, or it only bumps.
        if !safe(w, t, b, dir) {
            continue;
        }
        match under(w, t, b, spot, 2.0, 3.0) {
            Under::Ground(_, m) if Some(m) == grass => return spot,
            Under::Ground(..) => other = other.or(Some(spot)),
            _ => {}
        }
    }
    other.unwrap_or(home)
}

/// The solid voxel in the middle of those that stop a box which goes on in `dir`. Only
/// voxels above the step height count: lower ones are climbed.
///
/// The plain average would not do: around an earlier hole it is the middle of the hole,
/// and a blow there breaks nothing.
pub(crate) fn wall_ahead(w: &VoxelGrid, t: &MatTable, b: &Walker, dir: Vec3) -> Option<Vec3> {
    let up = b.down.up();
    let half = b.width * 0.5;
    let [x, z] = b.down.sides().map(IVec3::as_vec3);
    let reach = b.width * 0.5 + 0.5;
    let mut gone = 0.0;
    while gone <= reach {
        let at = b.pos + dir * gone;
        let lo = at - (x + z) * half + up * (b.step + 0.02);
        let hi = at + (x + z) * half + up * (b.height - 0.02);
        let (lo, hi) = (voxel_at(lo.min(hi)), voxel_at(lo.max(hi)));
        let mut found = Vec::new();
        for vy in lo.y..=hi.y {
            for vz in lo.z..=hi.z {
                for vx in lo.x..=hi.x {
                    let v = IVec3::new(vx, vy, vz);
                    if t.is_solid(w.get(v)) {
                        found.push(voxel_center(v));
                    }
                }
            }
        }
        if !found.is_empty() {
            let mean = found.iter().sum::<Vec3>() / found.len() as f32;
            return found.into_iter().min_by(|a, b| {
                a.distance_squared(mean).total_cmp(&b.distance_squared(mean))
            });
        }
        gone += VOXEL_M * 0.5;
    }
    None
}
