//! Sand, water, sea and buckets.

mod common;
use common::*;
use glam::IVec3;
use proptest::prelude::*;
use tp_cells::{pour, scoop, wake_bricks};
use tp_core::{Caps, Edits, Mat, VoxelGrid, hash_u64};

#[test]
fn cells_water_amount() {
    let mut r = Room::flat();
    // A pit of 5 x 5 x 5 m with a step in it.
    r.fill([100, 12, 100], [120, 32, 120], Mat::AIR);
    r.fill([100, 12, 100], [106, 18, 120], r.mat("stone"));
    r.settle(10);
    // 2,000 voxels from the air above, in 10 portions, so that they pour and splash.
    for i in 0..10 {
        r.fill([105, 50, 105], [115, 52, 115], Mat::WATER);
        r.run(20);
        assert_eq!(r.count(Mat::WATER), 200 * (i + 1));
    }
    let ticks = r.run_until_quiet(1000);
    println!("water asleep after {ticks} ticks");
    assert_eq!(r.count(Mat::WATER), 2000);
    assert_eq!((r.s.active(), r.s.waiting()), (0, 0));
    // Nothing left the pit, nothing hangs in the air.
    for (v, _) in r.w.filled().filter(|c| c.1 == Mat::WATER) {
        assert!(v.y < 32 && v.x >= 100 && v.x < 120 && v.z >= 100 && v.z < 120, "water at {v}");
        assert!(!r.w.get(v - IVec3::Y).is_air(), "water hangs at {v}");
    }
    // The surface is flat: the highest and the lowest water top differ by one voxel at most.
    let (lo, hi) = r.tops(Mat::WATER, [106, 100], [120, 120]);
    assert!(hi - lo <= 1, "surface between {lo} and {hi}");
}

/// A pond on a hill behind a thin bank: one hole in the bank empties it down to the hole.
#[test]
fn cells_pond_runs_out() {
    let mut r = Room::flat();
    let clay = r.mat("clay");
    r.fill([80, 32, 80], [120, 48, 120], clay);
    r.fill([82, 40, 82], [118, 48, 118], Mat::WATER);
    r.settle(5);
    let all = r.count(Mat::WATER);
    r.fill([80, 41, 98], [82, 44, 102], Mat::AIR);
    let ticks = r.run_until_quiet(3000);
    let inside = r.w.filled().filter(|(v, m)| *m == Mat::WATER && v.y >= 40 && v.x >= 82).count();
    println!("pond of {all}: {inside} left after {ticks} ticks");
    assert_eq!(r.count(Mat::WATER), all);
    // The layer below the hole stays. Above it at most a thin rest.
    assert!(inside >= 36 * 36 && inside < 36 * 36 * 2, "{inside} left");
}

#[test]
fn cells_sea() {
    let mut r = Room::flat();
    r.w.set_sea_level(32);
    // Sea on the west side, a dry basin 10 m inland, with a tunnel that dips.
    r.fill([0, 20, 0], [60, 32, 256], Mat::SEA);
    r.fill([120, 22, 100], [150, 40, 130], Mat::AIR);
    r.settle(20);
    assert_eq!(r.count(Mat::SEA), 60 * 12 * 256, "the sea stays behind its shore");
    let before = r.count(Mat::SEA);
    r.fill([60, 24, 110], [120, 28, 114], Mat::AIR);
    let ticks = r.run_until_quiet(2000);
    println!("basin full after {ticks} ticks");
    assert_eq!(r.count(Mat::SEA), before + 60 * 4 * 4 + 30 * 10 * 30);
    assert!(r.w.filled().all(|(v, m)| m != Mat::SEA || v.y < 32), "sea above sea level");
    assert!(r.w.get(IVec3::new(149, 31, 129)) == Mat::SEA && r.w.get(IVec3::new(135, 32, 115)).is_air());
    // A bucket of sea changes nothing for long.
    let hash = r.w.hash();
    r.fill([10, 29, 10], [14, 32, 14], Mat::AIR);
    assert_ne!(r.w.hash(), hash);
    r.run_until_quiet(100);
    assert_eq!(r.w.hash(), hash);
}

#[test]
fn cells_sand_sleep() {
    let mut r = Room::flat();
    let sand = r.mat("sand");
    r.fill([120, 60, 120], [136, 76, 136], sand);
    let ticks = r.run_until_quiet(1000);
    println!("sand asleep after {ticks} ticks");
    assert_eq!(r.count(sand), 4096);
    assert_eq!((r.s.active(), r.s.waiting()), (0, 0));
    // A real heap: wider than it was, highest near the middle, and about the same on all sides.
    let (lo, hi) = r.bounds(sand);
    assert_eq!(lo.y, 32);
    let (cx, cz) = (128, 128);
    let sides = [cx - lo.x, hi.x - cx, cz - lo.z, hi.z - cz];
    println!("heap: {} high, sides {sides:?}", hi.y - lo.y);
    assert!(sides.iter().all(|&s| (12..=24).contains(&s)), "{sides:?}");
    assert!(sides.iter().max().unwrap() - sides.iter().min().unwrap() <= 3, "{sides:?}");
    // Remove a part of the foot: only then does it move again.
    r.fill([112, 32, 120], [118, 36, 136], Mat::AIR);
    assert!(r.s.active() > 0);
    r.run_until_quiet(500);
    r.nothing_hangs(sand);
}

/// A flat sand ceiling was made with the world. It holds until somebody touches it.
#[test]
fn cells_sand_ceiling() {
    let mut r = Room::flat();
    let sand = r.mat("sand");
    r.fill([90, 32, 90], [130, 50, 130], r.mat("stone"));
    r.fill([92, 32, 92], [128, 44, 128], Mat::AIR);
    r.fill([92, 44, 92], [128, 46, 128], sand);
    r.forget();
    r.run(100);
    assert_eq!(r.bounds(sand).0.y, 44, "nobody touched it");
    r.set([110, 44, 110], Mat::AIR);
    r.run_until_quiet(1000);
    assert_eq!(r.count(sand), 36 * 36 * 2 - 1);
    assert_eq!(r.bounds(sand).0.y, 32);
    r.nothing_hangs(sand);
}

/// Sand sinks in fresh water and in the sea. Fresh water that meets the sea joins it.
#[test]
fn cells_sand_and_water() {
    let mut r = Room::flat();
    let sand = r.mat("sand");
    r.fill([100, 20, 100], [110, 32, 110], Mat::WATER);
    r.settle(5);
    r.fill([102, 40, 102], [108, 44, 108], sand);
    r.run_until_quiet(500);
    assert_eq!((r.count(Mat::WATER), r.count(sand)), (1200, 144));
    assert_eq!(r.bounds(sand).0.y, 20, "sand lies on the bottom");

    let mut r = Room::flat();
    r.w.set_sea_level(32);
    r.fill([0, 20, 0], [60, 32, 256], Mat::SEA);
    r.settle(5);
    let hash = r.w.hash();
    // Poured on the sea and on the beach three voxels away from it.
    r.fill([30, 40, 100], [34, 44, 104], Mat::WATER);
    r.fill([63, 34, 100], [64, 36, 104], Mat::WATER);
    r.run_until_quiet(500);
    assert_eq!(r.count(Mat::WATER), 0);
    assert_eq!(r.w.hash(), hash);
    r.fill([30, 40, 100], [34, 44, 104], sand);
    r.run_until_quiet(500);
    assert_eq!(r.count(sand), 64);
    assert_eq!(r.count(Mat::SEA), 60 * 12 * 256 - 64, "no hole and no hill in the sea");
}

/// More awake voxels than the cap: everything still gets its turn, and nothing is lost.
#[test]
fn cells_cap() {
    let mut r = Room::flat();
    r.s = tp_cells::CellState::new(Caps { cells: 500, ..Caps::DESKTOP });
    let sand = r.mat("sand");
    r.fill([100, 70, 100], [120, 90, 120], sand);
    r.fill([140, 70, 100], [150, 90, 110], Mat::WATER);
    assert_eq!(r.s.active(), 500);
    assert!(r.s.waiting() > 1000);
    for _ in 0..3000 {
        let e = r.tick();
        assert!(e.changes.len() <= 1000 && r.s.active() <= 500);
        if r.s.active() == 0 {
            break;
        }
    }
    assert_eq!((r.s.active(), r.s.waiting()), (0, 0));
    assert_eq!((r.count(sand), r.count(Mat::WATER)), (8000, 2000));
    r.nothing_hangs(sand);
}

#[test]
fn cells_quiet_costs_nothing() {
    let mut r = Room::flat();
    r.w.set_sea_level(32);
    r.fill([0, 20, 0], [60, 32, 256], Mat::SEA);
    r.settle(10);
    let start = std::time::Instant::now();
    for _ in 0..100_000 {
        assert!(r.tick().is_empty());
    }
    let each = start.elapsed().as_nanos() / 100_000;
    println!("a quiet tick takes {each} ns");
    assert!(each < 20_000);
}

#[test]
fn cells_bucket() {
    let mut r = Room::flat();
    let mut e = Edits::new();
    let at = IVec3::new(100, 32, 100);
    assert_eq!(pour(&mut r.w, &r.t, at, 64, &mut e), 64);
    r.finish(e);
    r.run_until_quiet(200);
    assert_eq!(r.count(Mat::WATER), 64);
    let at = r.bounds(Mat::WATER).0;
    let puddle = r.w.filled().find(|c| c.1 == Mat::WATER).unwrap().0;
    let mut e = Edits::new();
    let got = scoop(&mut r.w, &r.t, puddle, 64, &mut e);
    assert!(got > 0, "at {at}");
    r.finish(e);
    assert_eq!(r.count(Mat::WATER), 64 - got as usize);

    // A closed hole of 10 voxels takes 10. A full pond rises.
    r.fill([100, 10, 100], [110, 11, 101], Mat::AIR);
    let mut e = Edits::new();
    assert_eq!(pour(&mut r.w, &r.t, IVec3::new(103, 10, 100), 64, &mut e), 10);
    assert_eq!(pour(&mut r.w, &r.t, IVec3::new(103, 10, 100), 64, &mut e), 0);

    // The sea gives without end and takes without end.
    r.w.set_sea_level(32);
    r.fill([200, 28, 200], [210, 32, 210], Mat::SEA);
    let hash = r.w.hash();
    let mut e = Edits::new();
    assert_eq!(scoop(&mut r.w, &r.t, IVec3::new(205, 30, 205), 64, &mut e), 64);
    assert_eq!(pour(&mut r.w, &r.t, IVec3::new(205, 30, 205), 64, &mut e), 64);
    assert!(e.is_empty() && r.w.hash() == hash);
}

/// Loading: a world is stored while sand and water are on their way. Afterwards they go on.
#[test]
fn cells_go_on_after_loading() {
    let mut r = Room::flat();
    let sand = r.mat("sand");
    r.fill([100, 60, 100], [110, 70, 110], sand);
    r.fill([120, 60, 100], [126, 66, 106], Mat::WATER);
    r.run(10);
    r.s = tp_cells::CellState::new(Caps::DESKTOP);
    r.run(5);
    assert!(r.bounds(sand).0.y > 32, "nothing is awake, so it hangs");
    let bricks: Vec<u32> = (0..r.w.brick_count()).filter(|&b| !r.w.brick(b).is_empty()).collect();
    wake_bricks(&mut r.s, &r.w, &r.t, bricks);
    r.run_until_quiet(1000);
    assert_eq!((r.count(sand), r.count(Mat::WATER)), (1000, 216));
    r.nothing_hangs(sand);
}

#[test]
fn cells_same_twice() {
    let run = |seed| {
        let mut r = Room::flat();
        r.seed = seed;
        r.fill([100, 50, 100], [112, 60, 112], r.mat("sand"));
        r.fill([110, 62, 108], [120, 70, 116], Mat::WATER);
        r.run(200);
        r.w.hash()
    };
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
}

/// Random small worlds: rock, sand, water and sea, dug and filled while everything moves.
fn random_world(seed: u64) {
    let size = IVec3::new(24, 32, 24);
    let mut r = Room::new(VoxelGrid::for_voxels(size));
    r.seed = seed;
    if seed & 1 == 1 {
        // Half of the worlds have a tiny cap, so that voxels must wait for their turn.
        r.s = tp_cells::CellState::new(Caps { cells: 80, ..Caps::DESKTOP });
    }
    let sea = (hash_u64(seed, 0, IVec3::ZERO, 9) % 16) as i32; // 0 = no sea
    if sea > 0 {
        r.w.set_sea_level(sea);
    }
    let (sand, stone) = (r.mat("sand"), r.mat("stone"));
    r.w.fill_box(IVec3::ZERO, size.with_y(1), Mat::BEDROCK);
    r.w.fill_box(IVec3::new(0, 1, 0), IVec3::new(4, sea, 24), Mat::SEA);
    let all = 0..r.w.brick_count();
    wake_bricks(&mut r.s, &r.w, &r.t, all.clone());
    let mut water_in_sea_world = false;
    for n in 0..30u64 {
        let h = |salt| hash_u64(seed, n, IVec3::ONE, salt);
        let at = IVec3::new(h(1) as i32 & 15, h(2) as i32 & 31, h(3) as i32 & 15) + IVec3::new(4, 1, 4);
        let edge = IVec3::new(h(4) as i32 & 7, h(5) as i32 & 7, h(6) as i32 & 7) + 1;
        let m = [Mat::AIR, stone, stone, sand, Mat::WATER, Mat::WATER][(h(7) % 6) as usize];
        water_in_sea_world |= sea > 0;
        let grains = r.count(sand);
        let water = r.count(Mat::WATER);
        r.fill(at.to_array(), (at + edge).to_array(), m);
        let (grains2, water2) = (r.count(sand), r.count(Mat::WATER));
        r.run((h(8) % 12) as usize);
        assert_eq!(r.count(sand), grains2, "sand is never made or lost (before the edit {grains})");
        if !water_in_sea_world {
            assert_eq!(r.count(Mat::WATER), water2, "water is never made or lost (before {water})");
        }
    }
    r.run_until_quiet(4000);
    // Now everything sleeps. Wake the whole world: if `wake` never forgot anybody, nothing moves.
    let hash = r.w.hash();
    r.forget();
    wake_bricks(&mut r.s, &r.w, &r.t, all);
    let e = r.tick();
    assert!(e.is_empty(), "forgotten: {:?}", &e.changes[..e.changes.len().min(4)]);
    assert_eq!(r.w.hash(), hash);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 150, failure_persistence: None, ..Default::default() })]
    #[test]
    fn cells_nobody_is_forgotten(seed in any::<u64>()) {
        random_world(seed);
    }
}
