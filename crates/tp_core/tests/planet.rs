//! The round planet: addresses, neighbours, reading and writing over seams, rays, pieces.

use glam::{DVec3, IVec3, UVec3, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tp_core::*;

const SHAPE: PlanetShape = PlanetShape::TEST;
/// In direction (1, 1, 1) three faces meet.
const POINT: Vec3 = Vec3::splat(0.577_350_3);

struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 += 1;
        hash01(7, self.0, IVec3::ZERO, 0)
    }
    fn int(&mut self, below: i32) -> i32 {
        ((self.next() * below as f32) as i32).min(below - 1)
    }
    fn dir(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.next(), self.next(), self.next()) * 2.0 - 1.0;
            if v.length() < 1.0 && v.length() > 0.1 {
                return v.normalize();
            }
        }
    }
    /// Any true address, every second one close to an edge or a corner of a face.
    fn voxel(&mut self, s: &PlanetShape) -> IVec3 {
        let f = self.int(6) as usize;
        let on = |d: &mut Dice| match d.int(4) {
            0 => d.int(3),
            1 => s.face - 1 - d.int(3),
            _ => d.int(s.face),
        };
        let (x, z) = (on(self), on(self));
        let y = self.int(s.layers);
        s.atlas(f, IVec3::new(x, y, z))
    }
}

fn stone() -> Mat {
    testkit::mat(&testkit::materials(), "stone")
}

#[test]
fn planet_addresses_and_places() {
    let mut dice = Dice(0);
    for s in [PlanetShape::BIG, PlanetShape::SMALL, SHAPE] {
        let info = *VoxelGrid::planet(s).info();
        let (mut thin, mut wide) = (f32::MAX, 0.0f32);
        for _ in 0..60_000 {
            let v = dice.voxel(&s);
            assert_eq!(info.canon(v), Some(v));
            let p = info.center(v);
            assert_eq!(info.voxel_at(p), v, "{p}");
            assert!((info.address(p) - v.as_dvec3() - 0.5).abs().max_element() < 1e-2);
            assert!((info.height(p) - (v.y as f32 + 0.5) * VOXEL_M).abs() < 1e-3);
            assert!(info.up_at(p).dot(p.normalize()) > 0.99999);
            // Neighbours: mutual, one voxel away in space, and "down" is toward the middle.
            for d in Down::ALL {
                let Some((n, turn)) = info.step_turned(v, d.step()) else {
                    assert!(v.y == 0 || v.y == s.layers - 1);
                    continue;
                };
                assert_eq!(info.step(n, turn.dir(-d.step())), Some(v));
                let way = info.center(n) - p;
                if d.axis() == 1 {
                    assert!((way.length() - VOXEL_M).abs() < 1e-3);
                    assert!(way.normalize().dot(info.up_at(p)) * d.step().y as f32 > 0.999);
                } else if v.y == s.natural_sea() {
                    (thin, wide) = (thin.min(way.length()), wide.max(way.length()));
                }
            }
        }
        if thin < f32::MAX {
            assert!(thin > 0.17 && wide < 0.26, "{thin} to {wide} m");
        }
        assert_eq!(info.areas().len() as i32, 6 * (s.face / 32) * (s.face / 32));
    }
}

#[test]
fn planet_all_areas_from_near_to_far() {
    let mut g = VoxelGrid::planet(SHAPE);
    g.set_sea_level(SHAPE.natural_sea());
    let here = POINT * 45.0;
    let list = g.info().areas_from(here);
    assert_eq!(list.len(), g.info().areas().len());
    assert!(list.windows(2).all(|w| w[0].1 <= w[1].1));
    // Around a point where three faces meet the nearest areas are on three faces.
    let faces: HashSet<usize> = list[..3]
        .iter()
        .map(|(a, _)| SHAPE.split(IVec3::new(a.x * 32, 0, a.z * 32)).unwrap().0)
        .collect();
    assert_eq!(faces.len(), 3);
    let v = g.info().voxel_at(here);
    assert!(list[..3].iter().any(|(a, _)| g.info().area_of(v) == Some(*a)));
}

#[test]
fn planet_reads_and_writes_beside_a_face() {
    let mut dice = Dice(500);
    let mut g = VoxelGrid::planet(SHAPE);
    let s = g.size_voxels();
    let mut plain: BTreeMap<[i32; 3], u8> = BTreeMap::new();
    let mut e = Edits::new();
    // Write with any address, also with addresses beside a face and with useless ones.
    for i in 0..60_000 {
        let v = if i % 3 == 0 {
            IVec3::new(dice.int(s.x), dice.int(16), dice.int(s.z))
        } else {
            let v = dice.voxel(&SHAPE);
            IVec3::new(v.x + dice.int(41) - 20, v.y & 15, v.z + dice.int(41) - 20)
        };
        let m = Mat(dice.int(4) as u8);
        let before = v.cmpge(IVec3::ZERO).all().then(|| SHAPE.canon(v)).flatten();
        let old = if i % 2 == 0 { g.set(v, m) } else { e.set(&mut g, v, m) };
        assert_eq!(g.contains(v), before.is_some());
        match before {
            Some(at) => {
                let was = plain.insert(at.to_array(), m.0).unwrap_or(0);
                assert_eq!(old.0, was);
                assert_eq!((g.get(v), g.get(at)), (m, m));
            }
            None => assert_eq!((old, g.get(v)), (Mat::AIR, Mat::AIR)),
        }
    }
    assert!(e.changes.iter().all(|c| SHAPE.canon(c.at) == Some(c.at)));
    assert!(e.changes.iter().all(|c| e.bricks.contains(&g.brick_index(c.at >> 3).unwrap())));
    let filled = plain.values().filter(|&&m| m != 0).count();
    assert_eq!(g.solid_count() as usize, filled);
    assert_eq!(g.filled().count(), filled);
    assert!(g.filled().all(|(v, m)| plain[&v.to_array()] == m.0));

    // Whole leaves, bricks and chunks look the same as voxel by voxel, in every place.
    let l = g.size_leaves();
    for z in 0..l.z {
        for x in 0..l.x {
            for y in 0..4 {
                let leaf = IVec3::new(x, y, z);
                let (mut all, mut ones) = (0u64, 0u64);
                for b in 0..64 {
                    let m = g.get(leaf * 4 + IVec3::new(b & 3, b >> 4, b >> 2 & 3)).0;
                    all |= ((m != 0) as u64) << b;
                    ones |= ((m == 1) as u64) << b;
                }
                assert_eq!(g.leaf_mask(leaf), all, "{leaf}");
                assert_eq!(g.leaf_mask_of(leaf, |m| m.0 == 1), ones, "{leaf}");
                match g.info().canon_leaf(leaf) {
                    Some((to, turn)) => assert_eq!(turn.mask(all), g.leaf_mask(to)),
                    None => assert_eq!(all, 0),
                }
            }
        }
    }
    for z in 0..s.z / 8 {
        for x in 0..s.x / 8 {
            let b = IVec3::new(x, 1, z);
            let copy = g.brick_copy(b);
            assert!((0..64).all(|n| {
                let v = b * 8 + IVec3::new(n & 7, n % 5, n >> 3);
                copy.get(v) == g.get(v)
            }));
            assert_eq!(
                g.chunk_mask(b >> 2) >> leaf_bit(x & 3, 1, z & 3) & 1 == 1,
                !copy.is_empty()
            );
        }
    }

    // Bricks and boxes written beside a face arrive turned on the next face.
    let mut h = VoxelGrid::planet(SHAPE);
    let at = SHAPE.atlas(4, IVec3::new(SHAPE.face - 10, 100, 40));
    h.fill_box(at, at + IVec3::new(30, 5, 9), Mat(9));
    assert_eq!(h.solid_count(), 30 * 5 * 9);
    for (n, v) in [(0, at), (1, at + IVec3::new(29, 4, 8)), (2, at + IVec3::new(12, 0, 0))] {
        assert_eq!((n, h.get(v)), (n, Mat(9)));
    }
    assert_eq!(h.get(at + IVec3::new(30, 0, 0)), Mat::AIR);

    // Undo gives the same world again.
    let mut undo = Edits::new();
    let full = h.hash();
    let mut more = Edits::new();
    for i in 0..60 {
        more.set(&mut h, at + IVec3::new(i, 2, 3), Mat(5));
    }
    assert_ne!(h.hash(), full);
    more.undo(&mut h, &mut undo);
    assert_eq!(h.hash(), full);
}

#[test]
fn planet_buildings_that_fit_lose_nothing() {
    let mut dice = Dice(77);
    let mut g = VoxelGrid::planet(SHAPE);
    let (mut good, mut bad) = (0, 0);
    for i in 0..3000 {
        // Mostly beside a border of a face, a third of them beside one of the eight points.
        let n = SHAPE.face;
        let edge = |d: &mut Dice| if d.int(2) == 0 { -d.int(24) } else { n - d.int(24) };
        let x = edge(&mut dice);
        let z = if i % 3 == 0 { edge(&mut dice) } else { dice.int(n) };
        let lo = SHAPE.atlas(i % 6, IVec3::new(x, dice.int(SHAPE.layers + 8) - 4, z));
        let hi = lo + 1 + IVec3::new(dice.int(40), dice.int(6), dice.int(40));
        // What really arrives when the box is written.
        let before = g.solid_count();
        g.fill_box(lo, hi, Mat(3));
        let written = (g.solid_count() - before) as i32;
        let fits = g.info().fits(lo, hi);
        // Further than 32 voxels beside a face the atlas goes on with another face, so the
        // rest of the box would arrive somewhere else.
        let part = SHAPE.size_bricks().as_ivec3().with_y(1 << 20) * 8 / IVec3::new(3, 1, 2);
        let one_part = lo.div_euclid(part) == (hi - 1).div_euclid(part);
        assert_eq!(fits, one_part && written == (hi - lo).element_product(), "{lo} {hi}");
        g.fill_box(lo, hi, Mat::AIR);
        assert_eq!(g.solid_count(), 0, "{lo} {hi}");
        if fits { good += 1 } else { bad += 1 }
    }
    assert!(good > 500 && bad > 500, "{good} {bad}");
    let far = SHAPE.atlas(0, IVec3::splat(20));
    assert!(!g.info().fits(far, far) && !g.info().fits(far, SHAPE.atlas(1, IVec3::splat(20))));
    let island = VoxelGrid::new(UVec3::splat(4));
    assert!(island.info().fits(IVec3::ZERO, IVec3::splat(32)));
    assert!(!island.info().fits(IVec3::ZERO, IVec3::splat(33)));
}

/// A slow ray that looks at a point every 2 mm.
fn slow_ray(g: &VoxelGrid, from: Vec3, dir: Vec3, max: f32) -> Option<(IVec3, f32)> {
    let mut last = IVec3::MIN;
    for i in 0..(max / 0.002) as i32 {
        let t = i as f32 * 0.002;
        let v = g.info().voxel_at(from + dir * t);
        if v != last && !g.get(v).is_air() {
            return Some((v, t));
        }
        last = v;
    }
    None
}

fn compare_rays(g: &VoxelGrid, rays: impl Iterator<Item = (Vec3, Vec3)>, max: f32) -> (i32, i32) {
    let (mut hits, mut corners) = (0, 0);
    for (from, dir) in rays {
        let fast = g.raycast_where(from, dir, max, |_| true);
        let slow = slow_ray(g, from, dir, max);
        // The slow ray can step over a corner thinner than 2 mm, but never the fast one.
        match (fast, slow) {
            (None, None) => {}
            (Some(f), Some((v, t))) if f.voxel == v => {
                hits += 1;
                assert!((f.distance - t).abs() < 0.004, "{from} {dir}: {f:?} {t}");
                assert_eq!(f.mat, g.get(v));
                if f.normal != IVec3::ZERO {
                    assert_eq!(f.normal.abs().element_sum(), 1);
                    // The free voxel in front is where the ray comes from.
                    let before = g.info().voxel_at(from + dir * (f.distance - 0.001));
                    let front = g.info().canon(f.before()).unwrap_or(f.before());
                    if g.info().canon(before).is_some() && front != before {
                        corners += 1;
                    }
                }
            }
            (Some(f), s) => {
                corners += 1;
                assert!(s.is_none_or(|s| s.1 > f.distance), "{from} {dir}: {f:?} {s:?}");
                // It really touches the voxel at the place it names.
                let a = g.info().address(from + dir * f.distance);
                let gap = (a - f.voxel.as_dvec3() - 0.5).abs().max_element();
                assert!(gap < 0.52 || SHAPE.canon(f.before()) != Some(f.before()), "{gap}");
            }
            (None, Some(s)) => panic!("{from} {dir}: the fast ray missed {s:?}"),
        }
    }
    (hits, corners)
}

#[test]
fn planet_rays() {
    let mut dice = Dice(9_000);
    let mut g = VoxelGrid::planet(SHAPE);
    // Loose voxels and walls around a point where three faces meet, an edge and a middle.
    for (n, place) in [POINT, Vec3::new(0.0, 0.707, 0.707), Vec3::Y].into_iter().enumerate() {
        for _ in 0..900 {
            let p = place * 40.0 + dice.dir() * (dice.next() * 6.0);
            g.set(g.info().voxel_at(p), Mat(1 + n as u8));
        }
    }
    let info = *g.info();
    let mut rays = Vec::new();
    for i in 0..900 {
        let place = [POINT, Vec3::new(0.0, 0.707, 0.707), Vec3::Y][i % 3] * 40.0;
        let from = place + dice.dir() * (dice.next() * 9.0);
        let dir = (place + dice.dir() * 4.0 - from).normalize_or(Vec3::X);
        rays.push((from, dir));
    }
    let (hits, corners) = compare_rays(&g, rays.into_iter(), 18.0);
    assert!(hits > 450 && corners < 30, "{hits} hits, {corners} corners");

    // From space, through the hollow middle, to the other side.
    let mut g = VoxelGrid::planet(SHAPE);
    let down = SHAPE.voxel_at(DVec3::new(0.3, -60.0, 0.2));
    g.set(down, stone());
    let hit = g.raycast_where(Vec3::new(0.3, 90.0, 0.2), Vec3::NEG_Y, 200.0, |_| true).unwrap();
    assert_eq!((hit.voxel, hit.normal), (down, IVec3::NEG_Y));
    assert_eq!(g.raycast_where(Vec3::Y * 90.0, Vec3::Y, 200.0, |_| true), None);
    assert_eq!(g.raycast_where(Vec3::new(70.0, 90.0, 0.0), Vec3::NEG_Y, 300.0, |_| true), None);
    // Straight down onto the ground.
    let t = testkit::materials();
    let g = testkit::planet(&t, SHAPE, 3);
    for _ in 0..500 {
        let up = dice.dir();
        let hit = g.raycast(&t, up * 80.0, -up, 200.0).unwrap();
        assert_eq!(hit.normal, IVec3::Y);
        assert_eq!(hit.before(), testkit::ground_at(&g, &t, up));
        let p = info.corner(hit.voxel).length() + VOXEL_M;
        assert!((80.0 - hit.distance - p).abs() < 1e-3);
    }
}

#[test]
fn planet_ball_finds_every_voxel() {
    let mut dice = Dice(70_000);
    let g = VoxelGrid::planet(SHAPE);
    for i in 0..24 {
        let up = if i % 3 == 0 { POINT } else { dice.dir() };
        let at = up * (18.0 + dice.next() * 45.0) + dice.dir();
        let radius = [0.4, 1.5, 3.0][i % 3];
        let ball = g.ball(at, radius);
        // The slow way: every voxel that a fine raster of points meets.
        let mut slow = BTreeSet::new();
        let n = (radius / 0.03) as i32 + 1;
        for x in -n..=n {
            for y in -n..=n {
                for z in -n..=n {
                    let v = g.info().voxel_at(at + IVec3::new(x, y, z).as_vec3() * 0.03);
                    if g.contains(v) && g.info().center(v).distance(at) < radius {
                        slow.insert(v.to_array());
                    }
                }
            }
        }
        let fast: BTreeSet<_> = ball.iter().map(|b| b.0.to_array()).collect();
        assert_eq!(fast.len(), ball.len(), "no voxel twice");
        assert!(fast.is_superset(&slow), "{at} {radius}: {} {}", fast.len(), slow.len());
        assert!(ball.iter().all(|b| g.info().canon(b.0) == Some(b.0) && b.1 < radius));
        assert!((g.info().center(ball[0].0).distance(at) - ball[0].1).abs() < 1e-5);
    }
    assert!(g.ball(Vec3::ZERO, 5.0).is_empty(), "the middle is hollow");
    assert_eq!(g.ball(Vec3::NAN, 5.0).len(), 0);
    // The same function on the island.
    let w = VoxelGrid::new(UVec3::splat(4));
    let all = w.ball(Vec3::splat(4.0), 1.0);
    assert!((all.len() as f32 - 268.0).abs() < 25.0, "{}", all.len());
}

/// Voxels that hang together, counted from one of them.
fn connected(g: &VoxelGrid, start: IVec3) -> usize {
    let mut seen = HashSet::from([start]);
    let mut todo = vec![start];
    while let Some(v) = todo.pop() {
        for d in Down::ALL {
            if let Some(n) = g.info().step(v, d.step())
                && !g.get(n).is_air()
                && seen.insert(n)
            {
                todo.push(n);
            }
        }
    }
    seen.len()
}

#[test]
fn planet_piece_keeps_its_shape() {
    let mut dice = Dice(80_000);
    for (n, place) in [POINT, Vec3::new(0.0, 0.707_1, 0.707_1), Vec3::Y, -POINT].iter().enumerate() {
        // A plate with a pillar, in parts on up to three faces.
        let mut g = VoxelGrid::planet(SHAPE);
        let middle = *place * 41.0;
        for (v, _) in g.ball(middle, 4.0) {
            if (g.info().height(g.info().center(v)) - 24.0).abs() < 0.7 {
                g.set(v, stone());
            }
        }
        for (v, _) in g.ball(middle * 1.03, 1.2) {
            g.set(v, Mat::RUBBLE);
        }
        let all: Vec<(IVec3, Mat)> = g.filled().collect();
        assert_eq!(connected(&g, all[0].0), all.len());

        let mut leaves: BTreeMap<[i32; 3], u64> = BTreeMap::new();
        for (v, _) in &all {
            let leaf = leaf_of_voxel(*v).to_array();
            *leaves.entry(leaf).or_default() |= 1 << leaf_bit(v.x & 3, v.y & 3, v.z & 3);
        }
        let leaves: Vec<(IVec3, u64)> =
            leaves.into_iter().map(|(l, m)| (IVec3::from_array(l), m)).collect();
        let (piece, _) = g.copy_out(&leaves);
        let WorldShape::Patch(patch) = piece.info().shape else { panic!("not a patch") };
        assert_eq!(piece.solid_count() as usize, all.len(), "place {n}");
        assert_eq!(patch.corner & 3, IVec3::ZERO);

        // Every voxel is still where it was, corner by corner.
        let home = patch.home_point().as_vec3();
        for (v, m) in piece.filled() {
            let (at, turn) = patch.home_turned(v).unwrap();
            assert_eq!(g.get(at), m);
            assert_eq!(patch.from_home(at).unwrap(), (v, turn.back()));
            assert!((home + piece.info().center(v)).distance(g.info().center(at)) < 1e-4);
            assert_eq!(piece.info().voxel_at(piece.info().center(v)), v);
            let mut a = piece.info().box_corners(v, v + 1).map(|c| home + c).to_vec();
            for b in g.info().box_corners(at, at + 1) {
                let i = a.iter().position(|a| a.distance(b) < 1e-4).expect("the same corner");
                a.swap_remove(i);
            }
        }
        // It hangs together in its own grid too, also around the point of three faces.
        let first = piece.filled().next().unwrap().0;
        assert_eq!(connected(&piece, first), all.len(), "place {n}");

        // Rays hit the piece like the world.
        let rays: Vec<(Vec3, Vec3)> = (0..200)
            .map(|_| {
                let from = middle + dice.dir() * 9.0;
                (from - home, (middle + dice.dir() * 2.0 - from).normalize())
            })
            .collect();
        for &(from, dir) in &rays {
            let a = piece.raycast_where(from, dir, 30.0, |_| true);
            let b = g.raycast_where(from + home, dir, 30.0, |_| true);
            assert_eq!(a.is_some(), b.is_some(), "{from} {dir}");
            let (Some(a), Some(b)) = (a, b) else { continue };
            // Metres are rounded differently, so a ray along a corner may take the voxel beside.
            assert!((a.distance - b.distance).abs() < 2e-3, "{a:?} {b:?}");
            if patch.home(a.voxel) == Some(b.voxel) {
                assert_eq!(patch.home_turned(a.voxel).unwrap().1.dir(a.normal), b.normal);
            }
        }
        assert!(compare_rays(&piece, rays.into_iter().take(60), 16.0).0 > 30);

        // Through a save and back, and a part of the piece is a piece again.
        let bytes = postcard::to_stdvec(&piece).unwrap();
        assert_eq!(postcard::from_bytes::<VoxelGrid>(&bytes).unwrap(), piece);
        let half: Vec<(IVec3, u64)> = (0..piece.size_leaves().element_product())
            .map(|i| {
                let l = piece.size_leaves();
                IVec3::new(i % l.x, i / (l.x * l.z), i / l.x % l.z)
            })
            .filter(|l| l.x > piece.size_leaves().x / 2)
            .map(|l| (l, piece.leaf_mask(l)))
            .collect();
        let (part, origin) = piece.copy_out(&half);
        assert!(part.solid_count() > 0 && part.solid_count() < piece.solid_count());
        for (v, m) in part.filled() {
            assert_eq!(piece.get(v + origin), m);
            let there = piece.info().corner(origin) + part.info().center(v);
            assert!(there.distance(piece.info().center(v + origin)) < 1e-4);
        }
    }
}

#[test]
fn planet_walls_are_flat_and_upright() {
    let g = VoxelGrid::planet(PlanetShape::BIG);
    let s = PlanetShape::BIG;
    for (x, z) in [(0, 0), (640, 640), (300, 0), (17, 1200)] {
        // A wall along z on the side x = const, 60 voxels long and 40 high.
        let at = s.atlas(3, IVec3::new(x, s.natural_sea(), z));
        let c = |z, y| g.info().corner(at + IVec3::new(0, y, z)).as_dvec3();
        let normal = (c(60, 0) - c(0, 0)).cross(c(0, 40) - c(0, 0)).normalize();
        for z in 0..=60 {
            for y in 0..=40 {
                assert!((c(z, y) - c(0, 0)).dot(normal).abs() < 1e-3);
            }
        }
        let up = g.info().up_at(c(30, 0).as_vec3()).as_dvec3();
        assert!(up.dot(normal).abs() < 1e-3);
        // The floor has the same height everywhere.
        for i in 0..60 {
            let h = g.info().height(g.info().corner(at + IVec3::new(i, 0, 60 - i)));
            assert!((h - s.natural_sea() as f32 * VOXEL_M).abs() < 1e-3);
        }
    }
}

#[test]
fn planet_fall_through_the_middle() {
    let info = *VoxelGrid::planet(PlanetShape::BIG).info();
    // Thrown into a hole through the whole planet, from the sea on.
    let (mut p, mut v, mut far) = (Vec3::new(0.5, 203.75, -0.3), Vec3::ZERO, 0.0f32);
    let mut fastest_turn = 0.0f32;
    for _ in 0..60 * 60 {
        let g = info.gravity_at(p, 20.0);
        v += g / 60.0;
        p += v / 60.0;
        fastest_turn = fastest_turn.max((info.gravity_at(p, 20.0) - g).length());
        far = far.min(p.y);
    }
    assert!(p.is_finite() && far < -190.0 && far > -215.0, "{far}");
    assert!(fastest_turn < 1.0, "the pull never jumps: {fastest_turn}");
    assert_eq!(info.gravity_at(Vec3::ZERO, 20.0), Vec3::ZERO * -1.0);
    assert_eq!(info.outside(p), 0.0);
    assert!(info.is_anchor(IVec3::new(40, 3, 40)) && !info.is_anchor(IVec3::new(40, 4, 40)));
    let island = *VoxelGrid::new(UVec3::ONE).info();
    assert_eq!(island.gravity_at(Vec3::X, 10.0), Vec3::NEG_Y * 10.0);
    assert!(!island.is_anchor(IVec3::ZERO));
}

#[test]
fn planet_free_up_and_old_saves() {
    for up in [Vec3::Y, Vec3::X, POINT, Vec3::new(-0.6, 0.0, 0.8)] {
        let [x, z] = sides_of(up);
        for (a, b) in [(x, z), (x, up), (z, up)] {
            assert!(a.dot(b).abs() < 1e-6 && (a.length() - 1.0).abs() < 1e-5);
        }
        assert!(x.cross(up).distance(z) < 1e-6, "like x, y, z");
        let mut w = Walker::player(Vec3::splat(3.0));
        w.up = up;
        let bytes = postcard::to_stdvec(&w).unwrap();
        let back: Walker = postcard::from_bytes(&bytes).unwrap();
        assert!(back.up.distance(up) < 1e-6);
        assert!((back.eye() - back.pos).dot(up) > 1.6);
    }
    assert_eq!(sides_of(Vec3::Y), [Vec3::X, Vec3::Z]);
    // The first version wrote the number of `Down::NegY`, one byte, at the end.
    let bytes = postcard::to_stdvec(&Walker::player(Vec3::ZERO)).unwrap();
    assert_eq!(bytes.last(), Some(&2));
    // An island grid still starts like before: size, shape 0.
    let g = VoxelGrid::new(UVec3::new(3, 2, 5));
    assert_eq!(postcard::to_stdvec(&g).unwrap()[..4], [3, 2, 5, 0]);
    // A damaged shape gives an error, not a crash.
    let broken = PlanetShape { face: 31, layers: 5, core: 0 };
    assert!(!broken.is_valid());
}

/// The numbers in docs/PLANET.md. `cargo test --release -p tp_core -- --ignored --nocapture`
#[test]
#[ignore = "prints sizes and times"]
fn planet_numbers() {
    let t = testkit::materials();
    for s in [PlanetShape::BIG, PlanetShape::SMALL, SHAPE] {
        let start = std::time::Instant::now();
        let empty = VoxelGrid::planet(s);
        let made = start.elapsed();
        let start = std::time::Instant::now();
        let g = testkit::planet(&t, s, 1);
        let filled = start.elapsed();
        let (mut mixed, mut dense) = (0, 0);
        for c in 0..g.chunk_count() {
            if let ChunkView::Mixed(b) = g.chunk(c) {
                mixed += 1;
                dense += b.iter().filter(|b| matches!(b, Brick::Dense(_))).count();
            }
        }
        println!(
            "{s:?}: atlas {} bricks, sea at layer {}, empty {:.1} MB in {made:.1?}, filled {:.1} MB in {filled:.1?}, {} areas, {mixed} mixed chunks, {dense} mixed bricks",
            g.size_bricks(), s.natural_sea(), empty.memory() as f64 / 1e6, g.memory() as f64 / 1e6, g.info().areas().len()
        );
        let mut dice = Dice(1);
        let start = std::time::Instant::now();
        let n = 20_000;
        let mut far = 0.0;
        for _ in 0..n {
            let up = dice.dir();
            let from = g.info().center(testkit::ground_at(&g, &t, up)) + up * 1.6;
            let dir = (sides_of(up)[0] - up * dice.next() * 0.5).normalize();
            far += g.raycast(&t, from, dir, 100.0).map_or(100.0, |h| h.distance);
        }
        println!("  {n} views from the ground: {:.2} us each, {:.1} m on average", start.elapsed().as_secs_f64() * 1e6 / n as f64, far / n as f32);
        let start = std::time::Instant::now();
        let mut sum = 0u64;
        for i in 0..2_000_000 {
            sum += g.get(IVec3::new(i * 7 % s.face + 32, s.natural_sea() - i % 9, i * 13 % s.face + 32)).0 as u64;
        }
        println!("  get: {:.1} ns ({sum})", start.elapsed().as_secs_f64() * 1e9 / 2e6);
        let start = std::time::Instant::now();
        let mut p = Vec3::ZERO;
        for i in 0..1_000_000 {
            p += g.info().center(IVec3::new(i * 7 % s.face + 32, 9, i * 13 % s.face + 32));
        }
        println!("  center: {:.0} ns ({p})", start.elapsed().as_secs_f64() * 1e3);
        let start = std::time::Instant::now();
        let ball = g.ball(Vec3::splat(s.radius(s.natural_sea()) as f32 * 0.577), 3.0).len();
        println!("  ball of 3 m: {ball} voxels in {:.2?}", start.elapsed());
    }
}
