//! Fire: a list of burning voxels that light their neighbours and burn away.

use crate::CellState;
use crate::flow::{FACES, around, canon};
use crate::set::VoxelSet;
use glam::{IVec3, Vec3};
use std::collections::HashMap;
use tp_core::{
    Edits, Mat, MatTable, VOXEL_M, VoxelGrid, WorldInfo, WorldShape, hash01, voxel_at, voxel_center,
};

/// Fire runs on every fourth world tick, so 5 times per second.
pub const FIRE_EVERY: u64 = 4;
const PER_SECOND: f32 = 20.0 / FIRE_EVERY as f32;
const SALT_CATCH: u32 = 0xf13e_0000;
/// A neighbour above catches this much more easily.
const UPWARD: f32 = 1.5;

#[derive(Copy, Clone, Debug)]
struct Flame {
    /// What burns. If something else is at this place now, the fire is gone.
    mat: Mat,
    /// Fire steps until it is burnt away.
    left: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Fire {
    voxels: Vec<IVec3>,
    flames: Vec<Flame>, // same order as `voxels`
    set: VoxelSet,
    /// The world that burns, to know where in space a voxel lies.
    info: Option<WorldInfo>,
}

impl Fire {
    pub fn voxels(&self) -> &[IVec3] {
        &self.voxels
    }

    pub fn contains(&self, at: IVec3) -> bool {
        self.set.contains(at)
    }

    fn add(&mut self, w: &VoxelGrid, at: IVec3, mat: Mat, seconds: f32) {
        if self.set.insert(w, at) {
            self.info = Some(*w.info());
            self.voxels.push(at);
            self.flames.push(Flame { mat, left: (seconds * PER_SECOND).round().max(1.0) as u32 });
        }
    }

    /// Keeps the flames for which `f` is true, in the same order. Returns how many went out.
    fn keep(&mut self, mut f: impl FnMut(IVec3, &mut Flame) -> bool) -> usize {
        let before = self.voxels.len();
        let mut n = 0;
        for i in 0..before {
            let (v, mut flame) = (self.voxels[i], self.flames[i]);
            if f(v, &mut flame) {
                (self.voxels[n], self.flames[n]) = (v, flame);
                n += 1;
            } else {
                self.set.remove(v);
            }
        }
        self.voxels.truncate(n);
        self.flames.truncate(n);
        before - n
    }

    /// Fire is gone where the burning voxel was dug away, broken or replaced.
    pub fn drop_changed(&mut self, w: &VoxelGrid) {
        self.keep(|v, flame| w.get(v) == flame.mat);
    }

    /// Burning grains take their fire along when they move.
    pub fn carry(&mut self, w: &VoxelGrid, moves: &[(IVec3, IVec3)]) {
        if moves.is_empty() {
            return;
        }
        let to: HashMap<IVec3, IVec3> = moves.iter().copied().collect();
        for (from, _) in moves {
            self.set.remove(*from);
        }
        for v in &mut self.voxels {
            if let Some(&new) = to.get(v) {
                *v = new;
                self.set.insert(w, new);
            }
        }
    }
}

fn is_wet(w: &VoxelGrid, t: &MatTable, v: IVec3) -> bool {
    FACES.iter().any(|&f| t.is_liquid(w.get(v + f)))
}

/// One fire step.
pub(crate) fn run(
    w: &mut VoxelGrid,
    t: &MatTable,
    s: &mut CellState,
    tick: u64,
    seed: u64,
    e: &mut Edits,
) {
    let fire = &mut s.fire;
    if fire.voxels.is_empty() {
        return;
    }
    fire.keep(|v, flame| w.get(v) == flame.mat && !is_wet(w, t, v));

    // New flames of this step do not spread in the same step.
    let burns: [Option<(f32, f32)>; 256] =
        std::array::from_fn(|i| t.get(Mat(i as u8)).burn.map(|b| (b.catch, b.seconds)));
    let old = fire.voxels.len();
    'full: for i in 0..old {
        let v = fire.voxels[i];
        let down = w.down_at(v).step();
        for (n, o) in around().enumerate() {
            let mat = w.get(v + o);
            let Some((catch, seconds)) = burns[mat.0 as usize] else { continue };
            let Some(at) = canon(w, v + o) else { continue };
            if fire.contains(at) {
                continue;
            }
            let chance = if o.dot(down) < 0 { catch * UPWARD } else { catch };
            if hash01(seed, tick, at, SALT_CATCH + n as u32) < chance && !is_wet(w, t, at) {
                if fire.voxels.len() >= s.caps.burning {
                    break 'full;
                }
                fire.add(w, at, mat, seconds);
            }
        }
    }

    let mut index = 0;
    fire.keep(|v, flame| {
        index += 1;
        if index > old {
            return true;
        }
        flame.left = flame.left.saturating_sub(1);
        if flame.left == 0 {
            e.set(w, v, t.get(flame.mat).burn.map_or(Mat::AIR, |b| b.leaves));
        }
        flame.left > 0
    });
}

/// Sets a world voxel on fire. False if it cannot burn, touches water, already burns or the
/// list is full.
pub fn ignite(s: &mut CellState, w: &VoxelGrid, t: &MatTable, at: IVec3) -> bool {
    let Some(at) = canon(w, at) else { return false };
    let mat = w.get(at);
    let Some(burn) = t.get(mat).burn else { return false };
    if s.fire.voxels.len() >= s.caps.burning || s.fire.contains(at) || is_wet(w, t, at) {
        return false;
    }
    s.fire.add(w, at, mat, burn.seconds);
    true
}

/// Sets everything on fire that can burn inside a ball (metres). Returns how many voxels.
pub fn ignite_ball(s: &mut CellState, w: &VoxelGrid, t: &MatTable, center: Vec3, radius: f32) -> usize {
    if w.info().shape != WorldShape::Flat {
        return w.ball(center, radius).into_iter().filter(|b| ignite(s, w, t, b.0)).count();
    }
    let lo = voxel_at(center - radius).max(IVec3::ZERO);
    let hi = voxel_at(center + radius).min(w.size_voxels() - 1);
    let mut lit = 0;
    for y in lo.y..=hi.y {
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let v = IVec3::new(x, y, z);
                if voxel_center(v).distance_squared(center) <= radius * radius {
                    lit += ignite(s, w, t, v) as usize;
                }
            }
        }
    }
    lit
}

/// Puts out all fire inside a ball (metres). Returns how many voxels.
pub fn douse_ball(s: &mut CellState, center: Vec3, radius: f32) -> usize {
    // Half a voxel more, so that a ball that only touches a burning voxel works too.
    let r = radius + VOXEL_M / 2.0;
    let Some(info) = s.fire.info else { return 0 };
    s.fire.keep(|v, _| info.center(v).distance_squared(center) > r * r)
}

/// Removes these voxels from the fire list and returns those that burned. The simulation
/// uses it when a burning part leaves the world and becomes a body. Call it before `wake`:
/// `wake` puts out fire at places that are empty now.
pub fn take_fire(s: &mut CellState, part: impl Iterator<Item = IVec3>) -> Vec<IVec3> {
    if s.fire.voxels.is_empty() {
        return Vec::new();
    }
    let taken: Vec<IVec3> = part.filter(|&v| s.fire.set.remove(v)).collect();
    if !taken.is_empty() {
        let mut n = 0;
        for i in 0..s.fire.voxels.len() {
            let v = s.fire.voxels[i];
            if s.fire.set.contains(v) {
                (s.fire.voxels[n], s.fire.flames[n]) = (v, s.fire.flames[i]);
                n += 1;
            }
        }
        s.fire.voxels.truncate(n);
        s.fire.flames.truncate(n);
    }
    taken
}
