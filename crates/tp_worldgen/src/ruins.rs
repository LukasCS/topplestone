//! Small places left by the builders: a hut, a broken keep, a row of arches, a ring of
//! stones, a fallen obelisk. Each hides a chest. The frame of the builder has its middle on
//! level ground, and layer 0 is the first free one.

use crate::build::Build;
use crate::climate::{Climate, Grounds};
use glam::{IVec2, IVec3};
use tp_core::{Fixture, Mat, hash_u64, hash01};

/// Metres of level ground that a ruin needs.
pub const ROOM: f32 = 7.5;

fn dice(b: &Build<'_>, x: i32, z: i32, salt: u32) -> f32 {
    hash01(b.seed, 0, IVec3::new(x, b.frame.lift, z), salt)
}

/// Builds the ruin number `n` of a climate. Returns its fixtures.
pub fn build(b: &mut Build<'_>, g: &Grounds, climate: Climate, n: u32, gives: Vec<String>) -> Vec<Fixture> {
    let kind = (hash_u64(b.seed, 0, IVec3::new(climate.face() as i32, 0, 0), 2400) + n as u64) % 4;
    let wall = match climate {
        Climate::Dunes => g.pale_rock,
        Climate::Ashland => g.basalt,
        Climate::Meadow | Climate::Lagoon => b.mats.old_stone,
        Climate::Jungle | Climate::Frost => b.mats.stone,
    };
    match (kind, climate) {
        // Thatch does not stand in ash and snow.
        (0, Climate::Meadow | Climate::Jungle | Climate::Lagoon) => b.hut(IVec2::ZERO, 0, gives).into(),
        (0 | 1, _) => vec![keep(b, wall, gives)],
        (2, _) => vec![arches(b, wall, gives)],
        _ => vec![ring(b, wall, g, gives)],
    }
}

/// Four walls of different height, one tower stump, a floor and a hearth that still glows.
fn keep(b: &mut Build<'_>, wall: Mat, gives: Vec<String>) -> Fixture {
    let r = 13;
    b.fill([-r, -1, -r], [r, 0, r], b.mats.old_stone);
    for i in -r..r {
        for side in 0..4 {
            // Whole blocks of 1 m broke out, so the wall steps down in blocks.
            let tall = 3 + (dice(b, i.div_euclid(4), side, 2410) * 13.0) as i32;
            let (x, z) = match side {
                0 => (i, -r),
                1 => (i, r - 2),
                2 => (-r, i),
                _ => (r - 2, i),
            };
            let (dx, dz) = if side < 2 { (1, 2) } else { (2, 1) };
            b.fill([x, 0, z], [x + dx, tall, z + dz], wall);
        }
    }
    // The way in.
    b.fill([-3, 0, -r], [3, 9, -r + 2], Mat::AIR);
    // The stump of a corner tower, with a stair of rubble.
    b.fill([r - 8, 0, r - 8], [r, 18, r], wall);
    b.fill([r - 6, 0, r - 6], [r - 2, 18, r - 2], Mat::AIR);
    b.fill([r - 8, 0, r - 5], [r - 6, 8, r - 2], Mat::AIR);
    for k in 0..8 {
        let cut = (dice(b, k, 9, 2411) * 7.0) as i32;
        b.fill([r - 8 + k, 18 - cut, r - 8], [r - 7 + k, 18, r - 6], Mat::AIR);
    }
    // A hearth in the middle.
    b.fill([-2, 0, -2], [2, 1, 2], b.mats.brick);
    b.fill([-1, 1, -1], [1, 2, 1], b.mats.lamp);
    b.chest(-9, 0, 5, 1, gives)
}

/// Five pillars that carry four round arches. The last arch has fallen.
fn arches(b: &mut Build<'_>, wall: Mat, gives: Vec<String>) -> Fixture {
    for i in 0..5 {
        let x = -26 + i * 11;
        let tall = if i == 4 { 10 } else { 18 };
        b.fill([x, -3, -3], [x + 4, tall, 3], wall);
        if i < 3 {
            for k in 0..7 {
                // A round arch of 7 voxels between two pillars.
                let d = k - 3;
                let low = 18 - (d * d) / 3;
                b.fill([x + 4 + k, low - 1, -2], [x + 5 + k, 20, 2], wall);
            }
            b.fill([x, 18, -3], [x + 11, 20, 3], wall);
        }
    }
    b.fill([-26 + 33, 18, -3], [-26 + 37, 20, 3], wall);
    // What fell lies below, half in the ground.
    for (x, z, s) in [(13, 4, 4), (12, -7, 3), (19, 6, 3), (4, 7, 2)] {
        b.fill([x, -1, z], [x + s, s - 1, z + s], wall);
    }
    b.chest(-20, 0, -1, 1, gives)
}

/// Eight standing stones around a low mound with a lamp on it, and one that has fallen.
fn ring(b: &mut Build<'_>, wall: Mat, g: &Grounds, gives: Vec<String>) -> Fixture {
    for (n, (x, z)) in
        [(20, 0), (14, 14), (0, 20), (-14, 14), (-20, 0), (-14, -14), (0, -20)].into_iter().enumerate()
    {
        let tall = 9 + (dice(b, n as i32, 0, 2420) * 8.0) as i32;
        b.fill([x - 2, -3, z - 1], [x + 2, tall, z + 2], wall);
        b.fill([x - 1, tall, z - 1], [x + 1, tall + 1, z + 1], wall);
    }
    // The fallen one.
    b.fill([8, -1, -16], [20, 2, -13], wall);
    b.fill([-6, 0, -6], [6, 1, 6], b.mats.old_stone);
    b.fill([-4, 1, -4], [4, 2, 4], b.mats.old_stone);
    // The needle in the middle, broken off, with a crystal on the stump.
    b.fill([-1, 2, 1], [2, 9, 4], wall);
    b.fill([0, 9, 2], [1, 11, 3], g.crystal);
    b.chest(-2, 2, -4, 1, gives)
}
