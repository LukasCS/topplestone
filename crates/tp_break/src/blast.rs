use glam::{IVec3, Vec3};
use tp_core::{
    Blast, Change, Crush, Mat, MatTable, NEVER_BREAKS, VoxelGrid, WorldShape, voxel_at, voxel_center,
};

/// Larger blasts are cut down to this, so that a mistake in a pack cannot freeze the game.
pub const MAX_BLAST_M: f32 = 16.0;

/// Calls `f` for every voxel that is not air and whose middle is closer than `radius` metres.
fn ball(g: &VoxelGrid, at: Vec3, radius: f32, mut f: impl FnMut(IVec3, Mat, f32)) {
    if !(radius > 0.0 && at.is_finite()) {
        return;
    }
    if g.info().shape != WorldShape::Flat {
        for (v, distance) in g.ball(at, radius) {
            let m = g.get(v);
            if !m.is_air() {
                f(v, m, distance);
            }
        }
        return;
    }
    let lo = voxel_at(at - radius).max(IVec3::ZERO);
    let hi = voxel_at(at + radius).min(g.size_voxels() - 1);
    for y in lo.y..=hi.y {
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let v = IVec3::new(x, y, z);
                let square = voxel_center(v).distance_squared(at);
                if square < radius * radius {
                    let m = g.get(v);
                    if !m.is_air() {
                        f(v, m, square.sqrt());
                    }
                }
            }
        }
    }
}

pub fn blast(g: &VoxelGrid, t: &MatTable, b: &Blast) -> Vec<Change> {
    let e = &b.effect;
    let radius = e.radius.clamp(0.0, MAX_BLAST_M);
    let mut plan = Vec::new();
    ball(g, b.at, radius, |at, old, distance| {
        let new = if t.breaks(old, e.power * (1.0 - distance / radius)) {
            Mat::AIR
        } else if t.toughness(old) == NEVER_BREAKS {
            return;
        } else {
            match e.convert.iter().find(|c| c.0 == old) {
                Some(&(_, new)) => new,
                None => return,
            }
        };
        if new != old {
            plan.push(Change { at, old, new });
        }
    });
    plan
}

pub fn crush(g: &VoxelGrid, t: &MatTable, c: &Crush) -> Vec<Change> {
    let radius = (c.radius_voxels * tp_core::VOXEL_M).clamp(0.0, MAX_BLAST_M);
    let mut plan = Vec::new();
    ball(g, c.at, radius, |at, old, _| {
        if t.breaks(old, c.power) {
            plan.push(Change { at, old, new: Mat::AIR });
        }
    });
    plan
}
