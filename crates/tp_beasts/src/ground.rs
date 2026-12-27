//! What a creature sees of the voxels around it, on the island and all around the planet.

use glam::{IVec3, Vec3};
use std::collections::BTreeSet;
use tp_core::{MatKind, MatTable, VOXEL_M, VoxelGrid, Walker, sides_of, voxel_at};

/// The first thing under a point, looking from `above` to `below` metres over it.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Under {
    /// Solid ground: its top, as a height along up, and its material.
    Ground(f32, tp_core::Mat),
    Sea,
    Nothing,
}

fn under(w: &VoxelGrid, t: &MatTable, b: &Walker, at: Vec3, above: f32, below: f32) -> Under {
    let (up, info) = (b.up, w.info());
    let down = w.down_at(IVec3::ZERO).step();
    let mut v = info.voxel_at(at + up * (above - VOXEL_M * 0.5));
    let steps = ((above + below) / VOXEL_M).round() as i32;
    for _ in 0..=steps {
        let m = w.get(v);
        match t.kind(m) {
            MatKind::Sea => return Under::Sea,
            MatKind::Solid | MatKind::Grain => {
                return Under::Ground(info.center(v).dot(up) + VOXEL_M * 0.5, m);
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
    let up = b.up;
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
            if t.is_solid(w.get(w.info().voxel_at(p + up * h))) {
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
    let up = b.up;
    let [x, z] = sides_of(up);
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
    let up = b.up;
    let half = b.width * 0.5;
    let [x, z] = sides_of(up);
    let reach = b.width * 0.5 + 0.5;
    let mut gone = 0.0;
    while gone <= reach {
        let at = b.pos + dir * gone;
        let found = if w.info().is_planet() {
            solids_in_turned_box(w, t, at, [x, z], up, half, b)
        } else {
            solids_in_box(w, t, at, [x, z], up, half, b)
        };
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

/// Middles of the solid voxels in the box of a creature that stands at `at`, above its step.
fn solids_in_box(w: &VoxelGrid, t: &MatTable, at: Vec3, [x, z]: [Vec3; 2], up: Vec3, half: f32, b: &Walker) -> Vec<Vec3> {
    let lo = at - (x + z) * half + up * (b.step + 0.02);
    let hi = at + (x + z) * half + up * (b.height - 0.02);
    let (lo, hi) = (voxel_at(lo.min(hi)), voxel_at(lo.max(hi)));
    let mut found = Vec::new();
    for vy in lo.y..=hi.y {
        for vz in lo.z..=hi.z {
            for vx in lo.x..=hi.x {
                let v = IVec3::new(vx, vy, vz);
                if t.is_solid(w.get(v)) {
                    found.push(w.info().center(v));
                }
            }
        }
    }
    found
}

/// The same where the box stands at an angle to the voxels: it asks at many places in it.
fn solids_in_turned_box(w: &VoxelGrid, t: &MatTable, at: Vec3, [x, z]: [Vec3; 2], up: Vec3, half: f32, b: &Walker) -> Vec<Vec3> {
    let (low, high) = (b.step + 0.02, b.height - 0.02);
    let wide = (half * 2.0 / 0.15).ceil() as i32;
    let tall = ((high - low) / 0.2).ceil().max(1.0) as i32;
    let mut seen = BTreeSet::new();
    for n in 0..=tall {
        let level = at + up * (low + (high - low) * n as f32 / tall as f32);
        for i in 0..(wide + 1) * (wide + 1) {
            let side = |k: i32| (k as f32 / wide as f32 * 2.0 - 1.0) * half;
            let v = w.info().voxel_at(level + x * side(i % (wide + 1)) + z * side(i / (wide + 1)));
            if t.is_solid(w.get(v)) {
                seen.insert((v.y, v.z, v.x));
            }
        }
    }
    seen.into_iter().map(|(y, z, x)| w.info().center(IVec3::new(x, y, z))).collect()
}
