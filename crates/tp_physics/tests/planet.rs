//! Bodies and walkers on the round planet: falling, landing, walking over the seams, and a hole
//! through the whole ball.

use glam::{DVec3, IVec3, Quat, Vec3};
use tp_core::testkit::{block, ground_at, mat, materials, planet, tower};
use tp_core::{Caps, Cause, Edits, LEAF_V, Mat, MatTable, Piece, PlanetShape, VoxelGrid, Walker, leaf_bit};
use tp_physics::{Bodies, PhysOut, STEP, move_box};

const SHAPE: PlanetShape = PlanetShape::TEST;
const FLOOR: i32 = 100;

/// A smooth ball of stone up to layer [`FLOOR`], without a sea.
fn smooth(t: &MatTable) -> VoxelGrid {
    let mut w = VoxelGrid::planet(SHAPE);
    let stone = mat(t, "stone");
    for f in 0..6 {
        let lo = SHAPE.atlas(f, IVec3::ZERO);
        w.fill_box(lo, SHAPE.atlas(f, IVec3::new(SHAPE.face, FLOOR, SHAPE.face)), stone);
    }
    w
}

/// Directions that matter: middles of faces, middles of seams, beside the eight points.
fn places() -> Vec<Vec3> {
    let mut all = Vec::new();
    for n in 0..27 {
        let d = Vec3::new((n % 3) as f32 - 1.0, (n / 3 % 3) as f32 - 1.0, (n / 9) as f32 - 1.0);
        if d != Vec3::ZERO {
            all.push((d + Vec3::new(0.031, 0.017, -0.023)).normalize());
        }
    }
    all
}

fn floor_radius() -> f32 {
    SHAPE.radius(FLOOR) as f32
}

/// Takes voxels out of the world and gives the loose piece, bent as it was.
fn cut_out(w: &mut VoxelGrid, e: &mut Edits, voxels: &[IVec3]) -> Piece {
    let mut leaves: std::collections::BTreeMap<[i32; 3], u64> = Default::default();
    for &v in voxels {
        let v = w.info().canon(v).unwrap();
        let (l, p): (IVec3, IVec3) = (v >> 2, v & (LEAF_V - 1));
        *leaves.entry(l.to_array()).or_default() |= 1 << leaf_bit(p.x, p.y, p.z);
    }
    let list: Vec<_> = leaves.into_iter().map(|(l, m)| (IVec3::from_array(l), m)).collect();
    let (grid, origin) = w.copy_out(&list);
    for &v in voxels {
        e.set(w, v, Mat::AIR);
    }
    Piece { grid, origin, burning: Vec::new(), cause: Cause::Cut }
}

/// A box of voxels standing on the floor, its middle column under `up`.
fn stand(w: &VoxelGrid, up: Vec3, size: IVec3, lift: i32) -> Vec<IVec3> {
    let foot = w.info().voxel_at(up * (floor_radius() + 0.1));
    let lo = foot - IVec3::new(size.x / 2, -lift, size.z / 2);
    (0..size.element_product())
        .map(|n| lo + IVec3::new(n % size.x, n / (size.x * size.z), n / size.x % size.z))
        .filter(|&v| w.info().canon(v).is_some())
        .collect()
}

/// Runs until the body rests. Returns the seconds.
fn settle(b: &mut Bodies, w: &VoxelGrid, t: &MatTable, seconds: u32) -> Option<f32> {
    let (mut out, none) = (PhysOut::default(), Edits::new());
    for n in 0..seconds * 60 {
        b.step(w, t, &none, &mut out);
        assert!(out.lost.is_empty(), "nothing gets lost from a planet");
        if !out.rested.is_empty() {
            return Some(n as f32 * STEP);
        }
    }
    None
}

#[test]
fn a_piece_that_did_not_move_lands_on_its_own_voxels() {
    let t = materials();
    let mut w = smooth(&t);
    let brick = mat(&t, "old_stone");
    for up in places() {
        let voxels = stand(&w, up, IVec3::new(9, 14, 7), 0);
        let mut e = Edits::new();
        for &v in &voxels {
            e.set(&mut w, v, brick);
        }
        let mut home: Vec<IVec3> = voxels.iter().map(|&v| w.info().canon(v).unwrap()).collect();
        let p = cut_out(&mut w, &mut e, &voxels);
        assert_eq!(p.grid.solid_count() as usize, home.len());
        let mut b = Bodies::new(Caps::DESKTOP);
        let id = b.add(&t, p, Vec3::ZERO, Vec3::ZERO).unwrap();
        let mut plan: Vec<IVec3> = b.stamp(id, &w).unwrap().iter().map(|c| c.at).collect();
        let key = |v: &IVec3| v.to_array();
        plan.sort_unstable_by_key(key);
        home.sort_unstable_by_key(key);
        assert_eq!(plan, home, "at {up}");
        // And it stays there: the ground carries it.
        let seconds = settle(&mut b, &w, &t, 6).expect("it rests");
        let moved = b.pose(id).0.distance(b.piece(id).unwrap().home_point());
        assert!(moved < 0.03, "moved {moved} m in {seconds} s at {up}");
    }
}

#[test]
fn blocks_fall_to_the_ground_on_every_side() {
    let t = materials();
    let w = smooth(&t);
    let stone = mat(&t, "old_stone");
    for (n, up) in places().into_iter().enumerate() {
        let mut b = Bodies::new(Caps::DESKTOP);
        // Straight pieces can fall onto the planet too, for example things from a pack.
        let p = Piece { grid: block(IVec3::new(6, 4, 8), stone), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
        let rot = Quat::from_rotation_x(n as f32);
        let id = b.add_at(&t, p, up * (floor_radius() + 4.0), rot, Vec3::ZERO, Vec3::ZERO).unwrap();
        settle(&mut b, &w, &t, 15).unwrap_or_else(|| panic!("no rest at {up}"));
        let at = b.center(id);
        let high = at.length() - floor_radius();
        assert!((0.4..1.1).contains(&high), "middle {high} m above the ground at {up}");
        assert!(at.normalize().distance(up) * at.length() < 5.0, "it fell down and not away at {up}");
        let plan = b.stamp(id, &w).expect("it lies on the ground");
        assert!((150..260).contains(&plan.len()), "{} of 192 voxels at {up}", plan.len());
        // Some of them stand on the floor.
        assert!(plan.iter().any(|c| c.at.y == FLOOR), "nothing on the floor at {up}");
        assert!(plan.iter().all(|c| c.at.y >= FLOOR));
    }
}

#[test]
fn a_tower_topples_over_a_seam_and_becomes_ground() {
    let t = materials();
    let brick = mat(&t, "brick");
    for (up, name) in [
        (Vec3::Y, "face"),
        (Vec3::new(0.99, 1.0, 0.1), "seam"),
        (Vec3::new(0.9, 1.0, 0.88), "eight point"),
    ] {
        let mut w = smooth(&t);
        let up = up.normalize();
        let size = IVec3::new(12, 48, 12);
        let voxels: Vec<IVec3> = stand(&w, up, size, 0)
            .into_iter()
            .filter(|&v| {
                let foot = w.info().voxel_at(up * (floor_radius() + 0.1));
                let p = v - foot + IVec3::new(6, 0, 6);
                !((3..9).contains(&p.x) && (3..9).contains(&p.z))
            })
            .collect();
        let mut e = Edits::new();
        for &v in &voxels {
            e.set(&mut w, v, brick);
        }
        let p = cut_out(&mut w, &mut e, &voxels);
        let count = p.grid.solid_count();
        let mut b = Bodies::new(Caps::DESKTOP);
        let side = up.cross(Vec3::new(0.3, 0.1, 1.0)).normalize();
        let id = b.add(&t, p, side * 3.0, up.cross(side) * 0.6).unwrap();
        let (mut out, none, mut hits) = (PhysOut::default(), Edits::new(), 0);
        let mut rested = false;
        for _ in 0..25 * 60 {
            b.step(&w, &t, &none, &mut out);
            hits += out.hits.len();
            if !out.rested.is_empty() {
                rested = true;
                break;
            }
        }
        assert!(rested, "{name}: no rest, speed {:?}", b.velocity(id));
        assert!(hits > 0, "{name}: a tower hits hard");
        let high = b.center(id).length() - floor_radius();
        assert!((0.8..2.6).contains(&high), "{name}: it lies, middle {high} m high");
        let plan = b.stamp(id, &w).unwrap();
        // High up the voxels are wider than on the ground, so space is compared and not numbers.
        let space = |info: &tp_core::WorldInfo, v: IVec3| {
            let f = info.frame(v);
            f.x.cross(f.y).dot(f.z).abs()
        };
        let body = b.piece(id).unwrap().grid.filled();
        let had: f32 = body.map(|(v, _)| space(b.piece(id).unwrap().grid.info(), v)).sum();
        let has: f32 = plan.iter().map(|c| space(w.info(), c.at)).sum();
        assert!((0.88..1.15).contains(&(has / had)), "{name}: {has} of {had} cubic metres");
        println!("{name}: {count} voxels, {} landed", plan.len());
        // Fire finds its place again.
        let v = b.piece(id).unwrap().grid.filled().next().unwrap().0;
        let there = w.info().center(b.world_voxel(id, v));
        let (pos, rot) = b.pose(id);
        let want = pos + rot * b.piece(id).unwrap().grid.info().center(v);
        assert!(there.distance(want) < 0.25);
    }
}

#[test]
fn an_edit_opens_the_ground_under_a_body() {
    let t = materials();
    let mut w = smooth(&t);
    let up = Vec3::new(1.0, 1.0, 0.05).normalize();
    let mut b = Bodies::new(Caps::DESKTOP);
    let p = Piece { grid: block(IVec3::splat(5), mat(&t, "stone")), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
    let id = b.add_at(&t, p, up * (floor_radius() + 1.0), Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO).unwrap();
    settle(&mut b, &w, &t, 10).expect("it lies");
    let before = b.center(id).length();
    let (mut out, mut e) = (PhysOut::default(), Edits::new());
    for (v, _) in w.ball(up * (floor_radius() - 0.5), 3.0) {
        e.set(&mut w, v, Mat::AIR);
    }
    b.step(&w, &t, &e, &mut out);
    settle(&mut b, &w, &t, 10).expect("it lies again");
    let after = b.center(id).length();
    assert!(before - after > 1.5, "from {before} to {after}");
}

/// A round hole from one side to the other.
fn hole(w: &mut VoxelGrid, dir: Vec3, r: f32) {
    let mut far = 0.0;
    while far < floor_radius() + 1.0 {
        for s in [far, -far] {
            for (v, _) in w.ball(dir * s, r) {
                w.set(v, Mat::AIR);
            }
        }
        far += 0.5;
    }
}

#[test]
fn a_body_falls_through_the_planet_and_comes_back() {
    let t = materials();
    let mut w = smooth(&t);
    let dir = Vec3::new(0.2, 1.0, 0.1).normalize();
    hole(&mut w, dir, 2.2);
    let mut b = Bodies::new(Caps::DESKTOP);
    let p = Piece { grid: block(IVec3::splat(4), mat(&t, "stone")), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
    let id = b.add_at(&t, p, dir * (floor_radius() - 3.0), Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO).unwrap();
    let (mut out, none) = (PhysOut::default(), Edits::new());
    let (mut low, mut high, mut turns, mut last) = (0.0f32, 0.0f32, 0, 1.0f32);
    for _ in 0..40 * 60 {
        b.step(&w, &t, &none, &mut out);
        assert!(out.lost.is_empty() && out.rested.is_empty());
        let along = b.center(id).dot(dir);
        assert!((b.center(id) - dir * along).length() < 2.6 + SHAPE.radius(0) as f32 * 0.3);
        if along * last < 0.0 {
            turns += 1;
        }
        last = along;
        (low, high) = (low.min(along), high.max(along));
        assert!(b.velocity(id).0.length() < 60.0);
    }
    println!("swings from {high} to {low}, {turns} times through the middle");
    assert!(low < -floor_radius() * 0.5, "it came out far on the other side: {low}");
    assert!(turns >= 6, "it swings to and fro: {turns}");
}

fn walk(w: &VoxelGrid, t: &MatTable, b: &mut Walker, dir: &mut Vec3, speed: f32) {
    // Straight on along the ground, as somebody who holds one key.
    *dir = (*dir - b.up * dir.dot(b.up)).normalize();
    move_box(w, t, b, *dir * speed, STEP);
}

fn is_free(w: &VoxelGrid, t: &MatTable, b: &Walker) -> bool {
    [0.05, 0.9, 1.75].iter().all(|&h| !t.is_solid(w.get(w.info().voxel_at(b.pos + b.up * h))))
}

#[test]
fn a_walk_around_the_whole_planet() {
    let t = materials();
    let w = smooth(&t);
    // Over the middles of the seams, and close past the eight points.
    for (start, way) in [
        (Vec3::Y, Vec3::X),
        (Vec3::Y, Vec3::Z),
        (Vec3::X, Vec3::Z),
        (Vec3::Y, Vec3::new(1.0, 0.0, 1.0)),
        (Vec3::Y, Vec3::new(1.0, 0.0, -0.97)),
        (Vec3::Y, Vec3::new(0.6, 0.0, 1.0)),
    ] {
        let mut b = Walker::player(start * (floor_radius() + 0.01));
        let mut dir = way.normalize();
        let axis = start.cross(dir).normalize();
        let (mut angle, mut steps, mut last) = (0.0, 0, b.pos);
        while angle < std::f32::consts::TAU {
            walk(&w, &t, &mut b, &mut dir, 4.5);
            steps += 1;
            let high = b.pos.length() - floor_radius();
            assert!(high.abs() < 0.01, "step {steps}: {high} m above the floor, at {}", b.pos);
            assert!(steps < 5 || b.on_ground, "step {steps} at {}", b.pos);
            assert!(is_free(&w, &t, &b));
            angle += last.angle_between(b.pos);
            last = b.pos;
            assert!(steps < 60 * 80, "stuck at {}", b.pos);
        }
        let meters = std::f32::consts::TAU * floor_radius();
        let speed = meters / (steps as f32 * STEP);
        let off = b.pos.dot(axis).abs();
        println!("{way}: {speed:.2} m/s, {off:.2} m beside the start");
        assert!((4.3..4.7).contains(&speed), "{speed} m/s");
        // It is a straight line in space, so he comes back to the start.
        assert!(b.pos.distance(start * floor_radius()) < 1.5, "{way}: ended at {}", b.pos);
    }
}

#[test]
fn steps_walls_and_jumps_on_the_round_ground() {
    let t = materials();
    let mut w = smooth(&t);
    let stone = mat(&t, "stone");
    // A wall over the seam between two faces, with a step of two voxels before it.
    let seam = Vec3::new(1.0, 1.0, 0.1).normalize();
    let foot = w.info().voxel_at(seam * (floor_radius() + 0.1));
    for z in -14..14 {
        for y in 0..2 {
            w.set(foot + IVec3::new(2, y, z), stone);
            w.set(foot + IVec3::new(3, y, z), stone);
            w.set(foot + IVec3::new(4, y, z), stone);
        }
        for y in 0..12 {
            w.set(foot + IVec3::new(5, y, z), stone);
        }
    }
    let f = w.info().frame(foot);
    let mut b = Walker::player(w.info().corner(foot - IVec3::new(8, 0, 0)));
    let mut dir = f.x.normalize();
    for _ in 0..180 {
        walk(&w, &t, &mut b, &mut dir, 3.0);
        assert!(is_free(&w, &t, &b));
    }
    let high = b.pos.length() - floor_radius();
    assert!((high - 0.5).abs() < 0.02, "he stands on the step: {high}");
    assert!(b.bumped > 0.9, "the wall stops him: {}", b.bumped);
    let before = b.pos.length();
    b.jump = true;
    let mut most = 0.0f32;
    for _ in 0..60 {
        move_box(&w, &t, &mut b, Vec3::ZERO, STEP);
        most = most.max(b.pos.length() - before);
    }
    assert!((1.15..1.35).contains(&most), "jumped {most} m");
    // Built in: he comes out.
    let mut e = Edits::new();
    for (v, _) in w.ball(b.center(), 1.5) {
        e.set(&mut w, v, stone);
    }
    move_box(&w, &t, &mut b, Vec3::ZERO, STEP);
    assert!(is_free(&w, &t, &b));
}

#[test]
fn digging_through_the_whole_planet_on_foot() {
    let t = materials();
    let mut w = smooth(&t);
    let dir = Vec3::new(-0.3, 0.2, 1.0).normalize();
    let mut b = Walker::player(dir * (floor_radius() + 0.01));
    // He digs below his feet all the way down, and falls after it.
    let mut steps = 0;
    while b.pos.length() > SHAPE.radius(0) as f32 - 3.0 {
        for (v, _) in w.ball(b.pos - b.up * 0.4, 1.1) {
            w.set(v, Mat::AIR);
        }
        for _ in 0..6 {
            move_box(&w, &t, &mut b, Vec3::ZERO, STEP);
            assert!(is_free(&w, &t, &b) || b.pos.length() < SHAPE.radius(2) as f32);
        }
        steps += 1;
        assert!(steps < 400, "stuck {} m from the middle", b.pos.length());
    }
    // Through the hollow middle to the other side, where the ground is still whole.
    let (mut far, mut turn) = (0.0f32, 0.0f32);
    for _ in 0..600 {
        let up = b.up;
        move_box(&w, &t, &mut b, Vec3::ZERO, STEP);
        turn = turn.max(up.angle_between(b.up));
        far = far.min(b.pos.dot(dir));
        assert!(b.pos.is_finite() && b.pos.length() < SHAPE.radius(1) as f32 + 0.1 || b.pos.dot(dir) > 0.0);
    }
    assert!(turn < 0.2, "the picture must not jump: {turn} rad in one step");
    assert!(far < -5.0, "he fell past the middle: {far}");
    // Now a hole on the other side, right there, and he digs his way out by flying up.
    b.flying = true;
    let mut n = 0;
    while b.pos.length() < floor_radius() + 0.5 {
        let up = b.up;
        for (v, _) in w.ball(b.pos + up * 1.6, 1.4) {
            w.set(v, Mat::AIR);
        }
        move_box(&w, &t, &mut b, up * 6.0, STEP);
        n += 1;
        assert!(n < 60 * 20, "stuck at {} m", b.pos.length());
    }
    b.flying = false;
    for _ in 0..120 {
        let side = b.up.any_orthonormal_vector();
        move_box(&w, &t, &mut b, side * 4.0, STEP);
    }
    assert!(b.on_ground, "he stands on the ground again");
    assert!((b.pos.length() - floor_radius()).abs() < 0.02 || !is_free(&w, &t, &b));
}

#[test]
fn walkers_push_bodies_and_stand_on_them() {
    let t = materials();
    let w = smooth(&t);
    let up = Vec3::new(-1.0, 0.95, 0.1).normalize();
    let mut b = Bodies::new(Caps::DESKTOP);
    let p = Piece { grid: block(IVec3::new(8, 3, 8), mat(&t, "stone")), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
    let rot = Quat::from_rotation_arc(Vec3::Y, up);
    let id = b.add_at(&t, p, up * (floor_radius() + 0.02) - rot * Vec3::new(1.0, 0.0, 1.0), rot, Vec3::ZERO, Vec3::ZERO).unwrap();
    let mut you = Walker::player(up * (floor_radius() + 2.0));
    let (mut out, none) = (PhysOut::default(), Edits::new());
    let mut stood = 0;
    for _ in 0..180 {
        b.set_walkers(&[you]);
        b.step(&w, &t, &none, &mut out);
        stood += b.push_walker(0, &w, &t, &mut you) as u32;
        move_box(&w, &t, &mut you, Vec3::ZERO, STEP);
    }
    let high = you.pos.length() - floor_radius();
    assert!((0.7..0.8).contains(&high), "he stands on the plate: {high} m");
    assert!(stood > 100, "{stood} steps");
    // From the side a light box moves before him.
    let light = Piece { grid: block(IVec3::splat(4), mat(&t, "leaves")), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
    b.remove(id);
    let side = up.any_orthonormal_vector();
    let near = (up * floor_radius() + side * 2.5).normalize();
    let turn = Quat::from_rotation_arc(Vec3::Y, near);
    let id = b.add_at(&t, light, near * (floor_radius() + 0.05) - turn * Vec3::new(0.5, 0.0, 0.5), turn, Vec3::ZERO, Vec3::ZERO).unwrap();
    let start = b.center(id);
    let mut dir = side;
    for _ in 0..180 {
        b.set_walkers(&[you]);
        b.step(&w, &t, &none, &mut out);
        b.push_walker(0, &w, &t, &mut you);
        walk(&w, &t, &mut you, &mut dir, 3.0);
    }
    assert!(b.center(id).distance(start) > 1.0, "pushed {} m", b.center(id).distance(start));
}

#[test]
fn swimming_and_floating_in_the_round_sea() {
    let t = materials();
    let w = planet(&t, SHAPE, 5);
    let sea = SHAPE.natural_sea();
    // The deepest of many places.
    let deep = (0..400)
        .map(|n| {
            let a = n as f64 * 2.399963;
            let y = 1.0 - (n as f64 + 0.5) / 200.0;
            let r = (1.0 - y * y).sqrt();
            DVec3::new(r * a.cos(), y, r * a.sin()).as_vec3()
        })
        .min_by_key(|&d| ground_at(&w, &t, d * 40.0).y)
        .unwrap();
    assert!(ground_at(&w, &t, deep * 40.0).y < sea - 12);
    let top = SHAPE.radius(sea) as f32;
    let mut you = Walker::player(deep * (top - 2.0));
    for _ in 0..400 {
        move_box(&w, &t, &mut you, Vec3::ZERO, STEP);
    }
    let under = top - you.pos.length();
    assert!((0.9..1.8).contains(&under), "his feet are {under} m under water");
    let mut b = Bodies::new(Caps::DESKTOP);
    let mut raft = |m: &str, n: f32| {
        let p = Piece { grid: block(IVec3::new(8, 3, 8), mat(&t, m)), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
        let rot = Quat::from_rotation_arc(Vec3::Y, deep);
        let at = deep * (top + 0.5) + deep.any_orthonormal_vector() * n;
        b.add_at(&t, p, at, rot, Vec3::ZERO, Vec3::ZERO).unwrap()
    };
    let (wood, stone) = (raft("planks", 2.0), raft("stone", -3.0));
    let (mut out, none) = (PhysOut::default(), Edits::new());
    for _ in 0..600 {
        b.step(&w, &t, &none, &mut out);
    }
    let high = b.center(wood).length() - top;
    assert!((-0.5..0.4).contains(&high), "wood swims: {high}");
    assert!(b.center(stone).length() < top - 2.0, "stone sinks");
    assert!(b.stamp(wood, &w).is_some(), "it can become part of the water surface");
}

#[test]
fn two_equal_runs_on_the_planet_are_equal() {
    let t = materials();
    let w = planet(&t, SHAPE, 9);
    let run = || {
        let mut b = Bodies::new(Caps::DESKTOP);
        let mut g = VoxelGrid::for_voxels(IVec3::new(8, 24, 8));
        tower(&mut g, IVec3::ZERO, 8, 24, 2, mat(&t, "brick"));
        for n in 0..12 {
            let up = Vec3::new(1.0, 1.0, n as f32 * 0.09).normalize();
            let p = Piece { grid: g.clone(), origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
            let at = up * (SHAPE.radius(190) as f32 - 4.0 + (n % 3) as f32 * 3.0);
            b.add_at(&t, p, at, Quat::from_rotation_z(n as f32), Vec3::ZERO, Vec3::ZERO);
        }
        let (mut out, none) = (PhysOut::default(), Edits::new());
        for _ in 0..500 {
            b.step(&w, &t, &none, &mut out);
        }
        b.ids().map(|id| (b.pose(id), b.velocity(id))).collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}
