#![allow(dead_code)]
use tp_core::glam::{IVec3, UVec3, Vec3};
use tp_core::{Mat, VoxelGrid, testkit};
use tp_sim::scenes::Robot;
use tp_sim::{Landmarks, PackSet, Sim, SimConfig, WorldSize};

pub fn cfg(seed: u64) -> SimConfig {
    SimConfig { seed, size: WorldSize::Test, ..SimConfig::default() }
}

pub fn island(seed: u64) -> Robot {
    Robot::new(cfg(seed), PackSet::builtin())
}

/// 64 x 64 x 64 m, flat, grass at voxel layer 31. The player stands at (32, 8, 32).
pub fn flat(change: impl FnOnce(&mut VoxelGrid, &PackSet)) -> Robot {
    let packs = PackSet::builtin();
    let mut w = testkit::flat(&packs.mats, UVec3::splat(32), 32);
    change(&mut w, &packs);
    let marks = Landmarks { player: Vec3::new(32.0, 8.0, 32.0), player_look: Vec3::new(40.0, 9.0, 32.0), ..Landmarks::default() };
    Robot::with(Sim::with_world(cfg(1), packs, w, marks))
}

pub fn count(w: &VoxelGrid, m: Mat) -> usize {
    w.filled().filter(|v| v.1 == m).count()
}

pub fn v(x: i32, y: i32, z: i32) -> IVec3 {
    IVec3::new(x, y, z)
}
