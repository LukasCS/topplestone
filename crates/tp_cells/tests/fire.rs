//! Fire.

mod common;
use common::Room;
use glam::{IVec3, Vec3};
use tp_cells::{CellState, douse_ball, ignite, ignite_ball, take_fire};
use tp_core::{Burn, Caps, Edits, Mat, MatDef, MatKind, voxel_center};

/// A hut of 4 x 4 m: plank walls with a door, a thatched roof and a wool rug.
fn hut(r: &mut Room) -> (IVec3, IVec3) {
    let (lo, hi) = (IVec3::new(120, 32, 120), IVec3::new(136, 52, 136));
    let (planks, thatch) = (r.mat("planks"), r.mat("thatch"));
    r.fill([120, 32, 120], [136, 43, 136], planks);
    r.fill([121, 32, 121], [135, 43, 135], Mat::AIR);
    r.fill([126, 32, 120], [130, 40, 121], Mat::AIR);
    for i in 0..8 {
        r.fill([120, 43 + i, 120 + i], [136, 44 + i, 136 - i], thatch);
        r.fill([121, 43 + i, 121 + i], [135, 44 + i, 135 - i], Mat::AIR);
    }
    r.fill([121, 32, 124], [132, 33, 132], r.mat("wool_red"));
    (lo, hi)
}

/// Voxels of the largest part of the hut that nothing carries any more. Two 1 m blocks hold
/// each other if at least 3 voxel pairs touch, like the grip rule for wood in the design (6.3).
/// (The real break rules live in `tp_break`. Here they do not take anything away.)
fn largest_loose_part(r: &Room, lo: IVec3, hi: IVec3) -> u32 {
    let (lo, hi) = (lo >> 2, hi >> 2);
    let filled = |leaf: IVec3| r.w.leaf_solid_mask(&r.t, leaf);
    let mut seen = std::collections::HashSet::new();
    let mut flood = |start: Vec<IVec3>| {
        let mut todo: Vec<IVec3> = start.into_iter().filter(|&l| filled(l) != 0 && seen.insert(l)).collect();
        let mut voxels = 0;
        while let Some(leaf) = todo.pop() {
            voxels += filled(leaf).count_ones();
            for axis in 0..3 {
                let stride = [1, 16, 4][axis];
                let low: u64 = [0x1111_1111_1111_1111, 0xffff, 0x000f_000f_000f_000f][axis];
                for sign in [-1, 1] {
                    let mut p = leaf;
                    p[axis] += sign;
                    if p.cmplt(lo).any() || p.cmpge(hi).any() {
                        continue;
                    }
                    let (near, far) = if sign == 1 { (filled(leaf), filled(p)) } else { (filled(p), filled(leaf)) };
                    let pairs = (near >> (3 * stride)) & far & low;
                    if pairs.count_ones() >= 3 && seen.insert(p) {
                        todo.push(p);
                    }
                }
            }
        }
        voxels
    };
    let layer = |y: i32| (lo.z..hi.z).flat_map(move |z| (lo.x..hi.x).map(move |x| IVec3::new(x, y, z)));
    flood(layer(lo.y).collect());
    (lo.y + 1..hi.y).flat_map(layer).map(|l| flood(vec![l])).max().unwrap_or(0)
}

#[test]
fn fire_house() {
    let mut r = Room::flat();
    let (lo, hi) = hut(&mut r);
    let wood = r.w.filled().filter(|c| r.t.get(c.1).burn.is_some()).count();
    assert!(ignite(&mut r.s, &r.w, &r.t, IVec3::new(131, 33, 120)));
    let (mut most, mut largest, mut ticks) = (0, 0, 0);
    while !r.s.burning().is_empty() {
        r.tick();
        ticks += 1;
        most = most.max(r.s.burning().len());
        if ticks % 4 == 1 {
            largest = largest.max(largest_loose_part(&r, lo, hi));
        }
        assert!(ticks < 20 * 120, "the fire does not end");
    }
    let left = r.w.filled().filter(|c| r.t.get(c.1).burn.is_some()).count();
    println!(
        "hut of {wood}: burnt out after {:.1} s, at most {most} burning, {left} left, largest loose part {largest}",
        ticks as f32 / 20.0
    );
    assert!(left * 20 < wood, "{left} of {wood} did not burn");
    assert!(largest >= 8, "a loose part appears");
    assert!((200..2400).contains(&ticks), "{ticks} ticks");
    // The ground did not burn.
    assert_eq!(r.count(r.mat("grass")), 256 * 256);
}

#[test]
fn fire_climbs() {
    let mut r = Room::flat();
    let planks = r.mat("planks");
    r.fill([100, 60, 100], [104, 161, 104], planks);
    let mid = IVec3::new(101, 110, 101);
    assert!(ignite(&mut r.s, &r.w, &r.t, mid));
    r.run(20 * 8);
    let (up, down) = r.s.burning().iter().fold((0, 0), |(u, d), v| (u.max(v.y - 110), d.max(110 - v.y)));
    println!("after 8 s: {up} voxels up, {down} down");
    assert!(up > down, "{up} up, {down} down");
}

#[test]
fn fire_and_water() {
    let mut r = Room::flat();
    let planks = r.mat("planks");
    r.fill([100, 32, 100], [120, 42, 102], planks);
    let stone = r.mat("stone");
    r.fill([97, 32, 97], [123, 44, 98], stone);
    r.fill([97, 32, 104], [123, 44, 105], stone);
    r.fill([97, 32, 97], [98, 44, 105], stone);
    r.fill([122, 32, 97], [123, 44, 105], stone);
    assert!(ignite(&mut r.s, &r.w, &r.t, IVec3::new(110, 33, 100)));
    assert!(!ignite(&mut r.s, &r.w, &r.t, IVec3::new(110, 33, 100)), "it burns already");
    assert!(!ignite(&mut r.s, &r.w, &r.t, IVec3::new(110, 31, 100)), "grass does not burn");
    assert!(!ignite(&mut r.s, &r.w, &r.t, IVec3::new(110, 50, 100)), "air does not burn");
    r.run(100);
    let before = r.s.burning().len();
    assert!(before > 50, "{before}");
    // It stands in a basin. Fill the basin from above.
    for _ in 0..12 {
        r.fill([98, 46, 98], [122, 48, 104], Mat::WATER);
        r.run(8);
    }
    println!("burning before {before}, after {}", r.s.burning().len());
    assert!(r.s.burning().is_empty());
    assert!(r.count(planks) > 200);
    // Wet wood does not catch.
    assert!(!ignite(&mut r.s, &r.w, &r.t, IVec3::new(110, 33, 101)));
}

#[test]
fn fire_cap() {
    let mut r = Room::flat();
    r.s = CellState::new(Caps { burning: 300, ..Caps::DESKTOP });
    let thatch = r.mat("thatch");
    r.fill([100, 32, 100], [116, 48, 116], thatch);
    let lit = ignite_ball(&mut r.s, &r.w, &r.t, Vec3::new(27.0, 10.0, 27.0), 3.0);
    assert_eq!(lit, 300);
    let mut ticks = 0;
    while !r.s.burning().is_empty() {
        r.tick();
        ticks += 1;
        assert!(r.s.burning().len() <= 300 && ticks < 20_000);
    }
}

#[test]
fn fire_list() {
    let mut r = Room::flat();
    let planks = r.mat("planks");
    r.fill([100, 32, 100], [108, 40, 108], planks);
    let mid = voxel_center(IVec3::new(104, 36, 104));
    assert!(ignite_ball(&mut r.s, &r.w, &r.t, mid, 10.0) == 512);
    // A part leaves the world: it takes its fire along, in the order that was asked.
    let part = [IVec3::new(107, 39, 107), IVec3::new(0, 0, 0), IVec3::new(100, 32, 100)];
    assert_eq!(take_fire(&mut r.s, part.into_iter()), [part[0], part[2]]);
    assert_eq!(r.s.burning().len(), 510);
    assert!(!r.s.is_burning(part[0]) && r.s.is_burning(IVec3::new(101, 32, 100)));
    // Digging a burning voxel away ends its fire at once.
    r.set([101, 32, 100], Mat::AIR);
    assert_eq!(r.s.burning().len(), 509);
    // The same if something else stands there now.
    r.set([102, 32, 100], r.mat("stone"));
    assert_eq!(r.s.burning().len(), 508);
    let out = douse_ball(&mut r.s, mid, 0.5);
    assert!(out > 20 && r.s.burning().len() == 508 - out, "{out}");
    assert_eq!(douse_ball(&mut r.s, mid, 50.0), 508 - out);
    assert!(r.s.burning().is_empty());
}

/// A mod can make a grain that burns, like coal dust. Its fire falls with it.
#[test]
fn fire_falls_with_grains() {
    let mut r = Room::flat();
    let burn = Some(Burn { seconds: 8.0, catch: 0.0, leaves: Mat::AIR });
    let dust = r.t.add(MatDef { kind: MatKind::Grain, burn, ..MatDef::plain("test:dust") }).unwrap();
    r.fill([100, 60, 100], [101, 64, 101], dust);
    let mut e = Edits::new();
    e.set(&mut r.w, IVec3::new(100, 70, 100), dust);
    r.finish(e);
    assert!(ignite(&mut r.s, &r.w, &r.t, IVec3::new(100, 70, 100)));
    r.run(60);
    assert_eq!(r.s.burning().len(), 1);
    let v = r.s.burning()[0];
    assert!(v.y < 37 && r.w.get(v) == dust, "the flame is at {v}");
    r.run(110);
    assert_eq!((r.s.burning().len(), r.count(dust)), (0, 4));
}

/// The same start gives the same fire.
#[test]
fn fire_same_twice() {
    let run = |seed| {
        let mut r = Room::flat();
        r.seed = seed;
        hut(&mut r);
        ignite(&mut r.s, &r.w, &r.t, IVec3::new(131, 33, 120));
        r.run(200);
        (r.w.hash(), r.s.burning().to_vec())
    };
    assert!(run(3) == run(3));
    assert!(run(3) != run(4));
}

#[test]
fn fire_leaves_charcoal() {
    let mut r = Room::flat();
    let log = r.mat("oak_log");
    r.fill([100, 32, 100], [104, 52, 104], log);
    assert!(ignite(&mut r.s, &r.w, &r.t, IVec3::new(100, 33, 100)));
    let ticks = r.run_until_quiet(20 * 120);
    println!("a trunk of 5 m turns to charcoal in {:.1} s", ticks as f32 / 20.0);
    assert_eq!((r.count(log), r.count(r.mat("charcoal"))), (0, 320));
}
