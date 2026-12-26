use glam::{IVec3, UVec3, Vec3};
use tp_core::*;

/// Small stand-in for a random generator, built on the game's own random source.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 += 1;
        hash01(99, self.0, IVec3::ZERO, 0)
    }
    fn int(&mut self, below: i32) -> i32 {
        (self.next() * below as f32) as i32
    }
    fn vec(&mut self, lo: f32, hi: f32) -> Vec3 {
        Vec3::new(self.next(), self.next(), self.next()) * (hi - lo) + lo
    }
}

fn check_all(g: &VoxelGrid, plain: &[u8], s: IVec3) {
    let at = |v: IVec3| plain[(v.x + s.x * (v.z + s.z * v.y)) as usize];
    let filled = plain.iter().filter(|&&m| m != 0).count() as u32;
    assert_eq!(g.solid_count(), filled);
    assert_eq!(g.filled().count() as u32, filled);
    assert!(g.filled().all(|(v, m)| at(v) == m.0));
    let l = g.size_leaves();
    for y in 0..l.y {
        for z in 0..l.z {
            for x in 0..l.x {
                let leaf = IVec3::new(x, y, z);
                let mut want = 0u64;
                for b in 0..64 {
                    let v = leaf * 4 + IVec3::new(b & 3, b >> 4, b >> 2 & 3);
                    assert_eq!(g.get(v).0, at(v), "{v}");
                    want |= ((at(v) != 0) as u64) << b;
                }
                assert_eq!(g.leaf_mask(leaf), want, "leaf {leaf}");
                let odd = g.leaf_mask_of(leaf, |m| m.0 % 2 == 1);
                assert_eq!(odd & !want, 0);
                for b in 0..64 {
                    let v = leaf * 4 + IVec3::new(b & 3, b >> 4, b >> 2 & 3);
                    assert_eq!(odd >> b & 1 == 1, at(v) % 2 == 1);
                }
            }
        }
    }
    for i in 0..g.brick_count() {
        let p = g.brick_pos(i);
        assert_eq!(g.brick_index(p), Some(i));
        let bit = leaf_bit(p.x & 3, p.y & 3, p.z & 3);
        assert_eq!(g.chunk_mask(p >> 2) >> bit & 1 == 1, !g.brick(i).is_empty());
        let mats = g.brick(i).to_mats();
        let uniform = mats.iter().all(|&m| m == mats[0]);
        assert_eq!(matches!(g.brick(i), Brick::Uniform(_)), uniform, "brick {p}");
    }
}

#[test]
fn core_set_get() {
    // Not a multiple of a chunk on purpose.
    let mut g = VoxelGrid::new(UVec3::new(3, 2, 5));
    let s = g.size_voxels();
    let mut plain = vec![0u8; s.element_product() as usize];
    let mut dice = Dice(0);
    for i in 0..10_000 {
        let v = IVec3::new(dice.int(s.x), dice.int(s.y), dice.int(s.z));
        let m = if dice.next() < 0.4 { 0 } else { dice.int(5) as u8 };
        let slot = &mut plain[(v.x + s.x * (v.z + s.z * v.y)) as usize];
        assert_eq!(g.set(v, Mat(m)).0, *slot);
        *slot = m;
        if i % 2500 == 0 {
            check_all(&g, &plain, s);
        }
    }
    check_all(&g, &plain, s);

    // Bricks that fill up and empty again, voxel by voxel, become uniform.
    for m in [3u8, 7, 0] {
        for y in 0..8 {
            for z in 0..8 {
                for x in 0..8 {
                    g.set(IVec3::new(x, y, z), Mat(m));
                    plain[(x + s.x * (z + s.z * y)) as usize] = m;
                }
            }
        }
        assert_eq!(g.brick(0), &Brick::Uniform(Mat(m)));
        check_all(&g, &plain, s);
    }

    // Boxes, also partly outside.
    for _ in 0..200 {
        let lo = IVec3::new(dice.int(30) - 4, dice.int(20) - 4, dice.int(44) - 4);
        let hi = lo + IVec3::new(dice.int(20), dice.int(20), dice.int(20));
        let m = dice.int(4) as u8;
        g.fill_box(lo, hi, Mat(m));
        for y in lo.y.max(0)..hi.y.min(s.y) {
            for z in lo.z.max(0)..hi.z.min(s.z) {
                for x in lo.x.max(0)..hi.x.min(s.x) {
                    plain[(x + s.x * (z + s.z * y)) as usize] = m;
                }
            }
        }
    }
    check_all(&g, &plain, s);

    // Outside is air and stays air.
    for v in [IVec3::splat(-1), s, IVec3::new(0, s.y, 0), IVec3::splat(i32::MIN)] {
        assert_eq!(g.set(v, Mat(1)), Mat::AIR);
        assert_eq!(g.get(v), Mat::AIR);
        assert_eq!(g.leaf_mask(v), 0);
    }

    // Through a save file and back.
    let bytes = postcard::to_stdvec(&g).unwrap();
    let back: VoxelGrid = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, g);
    assert_eq!(back.hash(), g.hash());
    let v = IVec3::new(1, 2, 3);
    g.set(v, Mat(g.get(v).0 + 1));
    assert_ne!(back.hash(), g.hash());
}

/// Slow and simple: tests every filled voxel against the ray.
fn slow_ray(g: &VoxelGrid, from: Vec3, dir: Vec3, max: f32) -> Option<(f64, Vec<IVec3>)> {
    let from = from.as_dvec3() / VOXEL_M as f64;
    let dir = dir.as_dvec3().normalize();
    let mut best = (max as f64 / VOXEL_M as f64, Vec::new());
    for (v, _) in g.filled() {
        let a = (v.as_dvec3() - from) / dir;
        let b = ((v + 1).as_dvec3() - from) / dir;
        let enter = a.min(b).max_element().max(0.0);
        let leave = a.max(b).min_element();
        if enter <= leave && enter <= best.0 + 1e-9 {
            if enter < best.0 - 1e-9 {
                best = (enter, vec![v]);
            } else {
                best.1.push(v);
            }
        }
    }
    (!best.1.is_empty()).then_some(best)
}

#[test]
fn core_ray() {
    let t = testkit::materials();
    let stone = testkit::mat(&t, "stone");
    let mut dice = Dice(1_000_000);
    let mut g = VoxelGrid::new(UVec3::new(7, 6, 9));
    let s = g.size_voxels();
    for _ in 0..600 {
        let at = IVec3::new(dice.int(s.x), dice.int(s.y), dice.int(s.z));
        g.set(at, stone);
    }
    g.fill_box(IVec3::new(8, 0, 8), IVec3::new(26, 17, 24), stone);
    g.fill_box(IVec3::new(12, 4, 10), IVec3::new(26, 14, 20), Mat::AIR);

    let (mut hits, mut inside) = (0, 0);
    for i in 0..1_000 {
        let from = dice.vec(-3.0, 19.0);
        let mut dir = if i % 4 != 0 { dice.vec(2.0, 5.0) - from } else { dice.vec(-1.0, 1.0) };
        if i % 10 == 0 {
            dir = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z][i / 10 % 6];
        }
        let fast = g.raycast(&t, from, dir, 40.0);
        let slow = slow_ray(&g, from, dir, 40.0);
        assert_eq!(fast.is_some(), slow.is_some(), "ray {i}: {fast:?} {slow:?}");
        let (Some(fast), Some((time, voxels))) = (fast, slow) else { continue };
        hits += 1;
        assert!(voxels.contains(&fast.voxel), "ray {i}: {fast:?} {voxels:?}");
        assert!((fast.distance as f64 - time * VOXEL_M as f64).abs() < 1e-4);
        assert_eq!(fast.mat, stone);
        if fast.normal == IVec3::ZERO {
            inside += 1;
            assert_eq!(voxel_at(from), fast.voxel);
        } else {
            assert_eq!(fast.normal.abs().element_sum(), 1);
            assert!(fast.normal.as_dvec3().dot(dir.as_dvec3()) < 0.0);
            // The point of the hit lies on the side that the normal names.
            let p = (from.as_dvec3() + dir.as_dvec3().normalize() * fast.distance as f64) * 4.0;
            let mid = fast.voxel.as_dvec3() + 0.5 + fast.normal.as_dvec3() * 0.5;
            assert!(((p - mid) * fast.normal.as_dvec3()).abs().element_sum() < 1e-3);
        }
    }
    assert!(hits > 600 && inside > 5, "{hits} hits, {inside} from inside");

    // Water is passed by the normal ray and found by the bucket's ray.
    let mut pond = testkit::flat(&t, UVec3::splat(4), 8);
    pond.fill_box(IVec3::new(0, 8, 0), IVec3::new(32, 12, 32), Mat::WATER);
    let eye = Vec3::new(4.1, 6.0, 4.1);
    let ground = pond.raycast(&t, eye, Vec3::NEG_Y, 10.0).unwrap();
    assert_eq!((ground.voxel.y, ground.normal, ground.distance), (7, IVec3::Y, 4.0));
    let top = pond.raycast_where(eye, Vec3::NEG_Y, 10.0, |m| t.is_liquid(m)).unwrap();
    assert_eq!((top.voxel.y, top.mat), (11, Mat::WATER));
    assert_eq!(pond.raycast(&t, eye, Vec3::NEG_Y, 3.9), None);
    assert_eq!(pond.raycast(&t, eye, Vec3::ZERO, 9.0), None);
}

#[test]
fn core_edits_undo() {
    let t = testkit::materials();
    let mut w = testkit::flat_64(&t);
    let before = w.hash();
    let mut e = Edits::new();
    let at = IVec3::new(100, 31, 100);
    assert_eq!(e.set(&mut w, at, Mat::AIR), testkit::mat(&t, "grass"));
    e.set(&mut w, at, Mat::WATER);
    e.set(&mut w, at, Mat::WATER);
    e.set(&mut w, IVec3::splat(-5), Mat::WATER);
    assert_eq!((e.changes.len(), e.bricks.len()), (2, 1));
    let plan = [Change { at, old: Mat::AIR, new: Mat::RUBBLE }];
    assert_eq!(e.apply(&mut w, &plan), 0, "an outdated plan is skipped");
    let mut back = Edits::new();
    e.undo(&mut w, &mut back);
    assert_eq!(w.hash(), before);
    assert_eq!(back.changes.len(), 2);
}

#[test]
fn core_materials() {
    let mut t = testkit::materials();
    assert_eq!(t.find("core:heart"), Some(Mat::HEART));
    assert_eq!(t.get(Mat(200)).key, "core:air");
    let stone = testkit::mat(&t, "stone");
    let mut d = t.get(stone).clone();
    d.toughness = 7;
    assert_eq!(t.add(d), Some(stone), "a known name keeps its number");
    assert!(t.breaks(stone, 7.5) && !t.breaks(stone, 7.0) && !t.breaks(Mat::BEDROCK, 1e9));
    assert!((8.0 * t.voxel_mass(Mat::HEART) - 60.0).abs() < 1e-3);
    let ghost = t.add_missing("gone:thing").unwrap();
    assert_eq!(t.get(ghost).key, "gone:thing");
    while t.len() < 256 {
        t.add(MatDef::plain(&format!("x:{}", t.len()))).unwrap();
    }
    assert_eq!(t.add(MatDef::plain("x:too_many")), None);
}

#[test]
fn core_door() {
    let t = testkit::materials();
    let planks = testkit::mat(&t, "planks");
    let mut w = testkit::flat_64(&t);
    let foot = IVec3::new(40, 32, 40);
    let cells = |along: IVec3| -> Vec<(IVec3, Mat)> {
        (0..32).map(|i| (foot + along * (i % 4) + IVec3::Y * (i / 4), planks)).collect()
    };
    let mut door = Fixture {
        kind: FixtureKind::Door,
        open: false,
        shut_cells: cells(IVec3::X),
        open_cells: cells(IVec3::Z),
        links: vec![],
        gives: vec![],
    };
    let mut e = Edits::new();
    for &(at, m) in &door.shut_cells {
        e.set(&mut w, at, m);
    }
    let shut = w.hash();
    let plan = door.plan_use(&w).unwrap();
    assert_eq!(e.apply(&mut w, &plan), plan.len());
    door.open = true;
    assert!(door.works(&w) && door.owns(&w, foot + IVec3::Z * 3));
    assert_eq!(w.get(foot + IVec3::X * 3), Mat::AIR);
    let plan = door.plan_use(&w).unwrap();
    e.apply(&mut w, &plan);
    door.open = false;
    assert_eq!(w.hash(), shut);
    e.set(&mut w, foot + IVec3::Z, planks);
    assert_eq!(door.plan_use(&w), None, "something is in the way");
}

#[test]
fn core_down() {
    let w = VoxelGrid::new(UVec3::ONE);
    assert_eq!(w.down_at(IVec3::ONE), Down::NegY);
    for d in Down::ALL {
        assert_eq!(d.height(d.dir()), -1.0);
        assert_eq!(d.layer(d.step()), -1);
        assert_eq!(d.sides()[0].cross(d.sides()[1]).abs(), d.step().abs());
    }
}
