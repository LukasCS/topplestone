//! Sand, water, sea and fire on the round planet, above all over the seams between its faces
//! and at the eight points where three faces meet.

mod common;
use common::*;
use glam::{IVec3, Vec3};
use tp_cells::{douse_ball, ignite_ball, pour, scoop};
use tp_core::{Edits, Mat, PlanetShape, VoxelGrid, testkit};

/// Small, so that a whole look at it takes little time: 32 x 32 m on each of the six faces.
const BALL: PlanetShape = PlanetShape { face: 128, layers: 128, core: 40 };
const GROUND: i32 = 48;

fn ball() -> Room {
    let t = testkit::materials();
    let mut w = VoxelGrid::planet(BALL);
    for face in 0..6 {
        let corner = BALL.atlas(face, IVec3::ZERO);
        w.fill_box(corner, corner + IVec3::new(128, GROUND, 128), testkit::mat(&t, "stone"));
    }
    Room::new(w)
}

/// Every voxel in the layers `y0..y1` within so many steps of a voxel, counted along the ground.
fn disk(w: &VoxelGrid, middle: IVec3, steps: i32, y0: i32, y1: i32) -> Vec<IVec3> {
    let mut seen = std::collections::BTreeSet::from([middle.to_array()]);
    let mut edge = vec![middle];
    for _ in 0..steps {
        let mut next = Vec::new();
        for v in edge {
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                let n = w.info().step(v, d).unwrap();
                if seen.insert(n.to_array()) {
                    next.push(n);
                }
            }
        }
        edge = next;
    }
    let all = seen.into_iter().map(IVec3::from_array);
    all.flat_map(|v| (y0..y1).map(move |y| v.with_y(y))).collect()
}

fn put(r: &mut Room, voxels: &[IVec3], m: Mat) {
    let mut e = Edits::new();
    for &v in voxels {
        e.set(&mut r.w, v, m);
    }
    r.finish(e);
}

/// The places that every test uses: the middle of a face, a seam, and one of the eight points.
fn places() -> [(&'static str, IVec3); 4] {
    [
        ("middle", BALL.atlas(2, IVec3::new(64, GROUND, 64))),
        ("seam", BALL.atlas(0, IVec3::new(127, GROUND, 50))),
        ("other seam", BALL.atlas(4, IVec3::new(70, GROUND, 0))),
        ("point", BALL.atlas(2, IVec3::new(0, GROUND, 0))),
    ]
}

#[test]
fn planet_pond_gets_flat() {
    for (name, middle) in places() {
        let mut r = ball();
        // A round basin, 3 m deep. Water is poured in on one side.
        let basin = disk(&r.w, middle, 16, GROUND - 12, GROUND);
        put(&mut r, &basin, Mat::AIR);
        let full = basin.len() / 12;
        let water: Vec<_> = disk(&r.w, middle, 4, GROUND + 4, GROUND + 64);
        put(&mut r, &water, Mat::WATER);
        let amount = water.len();
        let ticks = r.run_until_quiet(3000);
        assert_eq!(r.count(Mat::WATER), amount, "{name}: no water is lost");
        let (lo, hi) = r.bounds(Mat::WATER);
        let tops = basin.iter().filter(|v| v.y == lo.y);
        let heights: Vec<i32> = tops
            .map(|v| (lo.y..=hi.y).rev().find(|&y| r.w.get(v.with_y(y)) == Mat::WATER).unwrap_or(0))
            .collect();
        let (low, high) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
        println!("{name}: {amount} voxels in a basin of {full} columns, flat after {ticks} ticks, tops {low} to {high}");
        assert!(high - low <= 1, "{name}: {low} to {high}");
        r.nothing_hangs(Mat::WATER);
    }
}

#[test]
fn planet_pond_runs_out_over_a_seam() {
    let (_, middle) = places()[1];
    let mut r = ball();
    // A bank of clay around water that lies on both sides of the seam.
    let clay = r.mat("clay");
    let (bank, pond) = (disk(&r.w, middle, 14, GROUND, GROUND + 8), disk(&r.w, middle, 11, GROUND, GROUND + 8));
    put(&mut r, &bank, clay);
    put(&mut r, &pond, Mat::WATER);
    r.settle(5);
    // A hole on the far face, 2 voxels above the ground.
    let hole: Vec<IVec3> = (0..16)
        .flat_map(|x| (2..5).map(move |y| middle + IVec3::new(x, y, 0)))
        .filter(|&v| r.w.get(v) == clay)
        .collect();
    assert!(!hole.is_empty() && hole.iter().all(|v| r.w.info().canon(*v) != Some(*v)));
    put(&mut r, &hole, Mat::AIR);
    let before = pond.len();
    r.run_until_quiet(4000);
    assert_eq!(r.count(Mat::WATER), before);
    let inside = pond.iter().filter(|&&v| r.w.get(v) == Mat::WATER).count();
    let layer = before / 8;
    assert!(inside >= layer * 2 && inside < layer * 3, "{inside} of {before} left");
}

#[test]
fn planet_sand_makes_a_heap() {
    for (name, middle) in places() {
        let mut r = ball();
        let sand = r.mat("sand");
        let column = disk(&r.w, middle, 5, GROUND + 6, GROUND + 40);
        put(&mut r, &column, sand);
        let ticks = r.run_until_quiet(2000);
        assert_eq!(r.count(sand), column.len(), "{name}");
        r.nothing_hangs(sand);
        // About equally wide to all sides, measured in metres.
        let top = r.w.info().center(middle);
        let far: Vec<(Vec3, f32)> = r.w.filled().filter(|f| f.1 == sand)
            .map(|f| (r.w.info().center(f.0) - top, r.w.info().center(f.0).distance(top)))
            .collect();
        let up = r.w.info().up_at(top);
        let [a, b] = tp_core::sides_of(up);
        let reach = [a, -a, b, -b].map(|s| far.iter().map(|f| f.0.dot(s)).fold(0.0, f32::max));
        println!("{name}: heap of {} grains after {ticks} ticks, reaches {reach:.1?} m", far.len());
        let (least, most) = (reach.iter().copied().fold(9e9, f32::min), reach.iter().copied().fold(0.0, f32::max));
        assert!(least > 1.5 && most < least * 1.5, "{name}: {reach:?}");
    }
}

/// The sea is dug out to an inland basin on another face and fills it, not higher than itself.
#[test]
fn planet_sea_goes_over_a_seam() {
    let mut r = ball();
    r.w.set_sea_level(GROUND);
    let start = BALL.atlas(3, IVec3::new(110, GROUND, 40));
    let basin = disk(&r.w, start, 10, GROUND - 8, GROUND);
    put(&mut r, &basin, Mat::SEA);
    r.settle(10);
    // A channel of 9 m that leads over the seam at x = 128.
    let channel: Vec<IVec3> = (8..36)
        .flat_map(|x| (1..5).flat_map(move |y| (0..3).map(move |z| start + IVec3::new(x, -y, z))))
        .collect();
    put(&mut r, &channel, Mat::AIR);
    r.run_until_quiet(500);
    assert!(channel.iter().all(|&v| r.w.get(v) == Mat::SEA));
    assert!(r.w.filled().all(|(v, m)| m != Mat::SEA || v.y < GROUND));
}

#[test]
fn planet_fire_and_bucket_over_a_seam() {
    for (name, middle) in places() {
        let mut r = ball();
        let planks = r.mat("planks");
        let wood = disk(&r.w, middle, 7, GROUND, GROUND + 6);
        put(&mut r, &wood, planks);
        let place = r.w.info().center(middle);
        let (w, t) = (r.w.clone(), r.t.clone());
        let lit = ignite_ball(&mut r.s, &w, &t, place, 0.6);
        assert!(lit > 10 && r.s.burning().iter().all(|&v| w.info().canon(v) == Some(v)), "{name}: {lit}");
        // Water poured from a ball puts it out, and it can burn again.
        assert_eq!(douse_ball(&mut r.s, place, 0.6), lit);
        assert_eq!(ignite_ball(&mut r.s, &w, &t, place, 0.6), lit);
        r.run_until_quiet(4000);
        assert_eq!(r.count(planks), 0, "{name}: everything burns away");
        // One bucket out and in again.
        let mut e = Edits::new();
        assert_eq!(pour(&mut r.w, &t, middle, 64, &mut e), 64, "{name}");
        assert_eq!(r.count(Mat::WATER), 64);
        assert_eq!(scoop(&mut r.w, &t, middle, 64, &mut e), 64, "{name}");
        assert_eq!(r.count(Mat::WATER), 0);
        assert!(e.changes.iter().all(|c| w.info().canon(c.at) == Some(c.at)));
    }
}

/// Sand in a shaft right through the crust falls to the lowest layer and stops there: grains
/// never leave the world, so nothing is lost and nothing keeps running for ever.
#[test]
fn planet_shaft_through_the_crust() {
    let mut r = ball();
    let foot = BALL.atlas(1, IVec3::new(60, 0, 60));
    let shaft: Vec<IVec3> = (0..GROUND)
        .flat_map(|y| (0..16).map(move |i| foot + IVec3::new(i & 3, y, i >> 2)))
        .collect();
    put(&mut r, &shaft, Mat::AIR);
    let sand = r.mat("sand");
    let above: Vec<IVec3> = shaft.iter().map(|v| v + IVec3::Y * (GROUND + 2)).take(320).collect();
    put(&mut r, &above, sand);
    let ticks = r.run_until_quiet(2000);
    let (lo, _) = r.bounds(sand);
    println!("sand in the shaft rests at layer {} after {ticks} ticks, {} grains", lo.y, r.count(sand));
    assert_eq!((r.count(sand), lo.y), (320, 0));
}

/// A tower that lands gives one very long list of changes. `wake` takes a short way for it that
/// must wake the same voxels as many short lists do.
#[test]
fn planet_long_list_wakes_the_same() {
    for (name, at) in places() {
        let mut r = ball();
        let (stone, sand) = (r.mat("stone"), r.mat("sand"));
        // Quiet ground with sand and water in it, some of it over a seam.
        let (dry, wet) = (disk(&r.w, at, 9, GROUND - 3, GROUND), disk(&r.w, at, 4, GROUND - 2, GROUND));
        put(&mut r, &dry, sand);
        put(&mut r, &wet, Mat::WATER);
        r.run_until_quiet(400);
        let mut e = Edits::new();
        for v in disk(&r.w, at, 14, GROUND - 1, GROUND + 6) {
            let k = tp_core::hash_u64(5, 0, v, 0) % 7;
            if k != 0 {
                e.set(&mut r.w, v, [stone, stone, stone, stone, Mat::AIR, sand][k as usize - 1]);
            }
        }
        assert!(e.changes.len() > 1000);
        let mut short = r.s.clone();
        tp_cells::wake(&mut r.s, &r.w, &e);
        for part in e.changes.chunks(50) {
            let mut few = Edits::new();
            few.changes.extend_from_slice(part);
            tp_cells::wake(&mut short, &r.w, &few);
        }
        assert_eq!(r.s.active(), short.active(), "{name}");
        assert!(r.s.active() > 0, "{name}");
        let mut other = r.w.clone();
        for tick in 0..60 {
            let (mut a, mut b) = (Edits::new(), Edits::new());
            tp_cells::step(&mut r.w, &r.t, &mut r.s, 9000 + tick, 1, &mut a);
            tp_cells::step(&mut other, &r.t, &mut short, 9000 + tick, 1, &mut b);
            tp_cells::wake(&mut r.s, &r.w, &a);
            tp_cells::wake(&mut short, &other, &b);
        }
        assert_eq!(r.w.hash(), other.hash(), "{name}");
    }
}
