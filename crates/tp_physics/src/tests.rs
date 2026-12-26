//! Tests of chapter 18 that belong to this crate, and more. All without a window.

use super::*;
use std::collections::BTreeSet;
use tp_core::testkit::{block, flat, flat_64, mat, materials, tower};
use tp_core::{Cause, Mat, hash01, voxel_at, voxel_center};

fn piece(grid: VoxelGrid, origin: IVec3) -> Piece {
    Piece { grid, origin, burning: Vec::new(), cause: Cause::Cut }
}

fn small(t: &MatTable) -> VoxelGrid {
    flat(t, glam::UVec3::splat(16), 32)
}

struct Lab {
    t: MatTable,
    w: VoxelGrid,
    b: Bodies,
    out: PhysOut,
}

impl Lab {
    fn new() -> Lab {
        let t = materials();
        Lab { w: small(&t), t, b: Bodies::new(Caps::DESKTOP), out: PhysOut::default() }
    }

    fn step(&mut self, e: &Edits) {
        self.b.step(&self.w, &self.t, e, &mut self.out);
    }

    fn run(&mut self, steps: usize) {
        for _ in 0..steps {
            self.step(&Edits::new());
        }
    }

    fn add(&mut self, g: VoxelGrid, pos: Vec3, rot: Quat) -> BodyId {
        self.b.add_at(&self.t, piece(g, IVec3::ZERO), pos, rot, Vec3::ZERO, Vec3::ZERO).unwrap()
    }

    /// Runs until something rests. Panics after 30 seconds.
    fn until_rest(&mut self) -> BodyId {
        for _ in 0..1800 {
            self.step(&Edits::new());
            if let Some(&id) = self.out.rested.first() {
                return id;
            }
        }
        panic!("nothing came to rest");
    }
}

/// Voxels of `at` that hang on the ground through faces.
fn held(w: &VoxelGrid, t: &MatTable, at: &[Change]) -> usize {
    let new: BTreeSet<[i32; 3]> = at.iter().map(|c| c.at.to_array()).collect();
    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let mut open: Vec<IVec3> = Vec::new();
    let mut seen = BTreeSet::new();
    for c in at {
        let on_ground = sides.iter().any(|&s| {
            t.is_solid(w.get(c.at + s)) && !new.contains(&(c.at + s).to_array())
        });
        if on_ground && seen.insert(c.at.to_array()) {
            open.push(c.at);
        }
    }
    while let Some(v) = open.pop() {
        for s in sides {
            let n = (v + s).to_array();
            if new.contains(&n) && seen.insert(n) {
                open.push(v + s);
            }
        }
    }
    seen.len()
}

/// The first hour test of design chapter 6.7. The time limit counts only in a release build.
#[test]
fn phys_64_bodies() {
    let t = materials();
    let w = flat_64(&t);
    let mut b = Bodies::new(Caps::DESKTOP);
    let stone = mat(&t, "stone");
    let sizes = [IVec3::splat(8), IVec3::new(2, 16, 16), IVec3::new(4, 16, 8), IVec3::new(16, 4, 8)];
    for i in 0..64 {
        let at = Vec3::new((i % 3) as f32, (i / 9) as f32, (i / 3 % 3) as f32) * 6.0;
        let turn = Quat::from_axis_angle(Vec3::new(1.0, 0.3, 0.5).normalize(), i as f32 * 0.7);
        let g = block(sizes[i % 4], stone);
        assert_eq!(g.solid_count(), 512);
        b.add_at(&t, piece(g, IVec3::ZERO), Vec3::new(26.0, 12.0, 26.0) + at, turn, Vec3::ZERO, Vec3::ZERO)
            .unwrap();
    }
    assert!(!b.has_room());
    assert!(b.add(&t, piece(block(IVec3::splat(2), stone), IVec3::ZERO), Vec3::ZERO, Vec3::ZERO).is_none());
    let mut out = PhysOut::default();
    let start = std::time::Instant::now();
    for _ in 0..600 {
        b.step(&w, &t, &Edits::new(), &mut out);
        assert!(out.lost.is_empty());
    }
    let ms = start.elapsed().as_secs_f64() * 1e3 / 600.0;
    println!("64 bodies: {ms:.2} ms per step");
    assert!(cfg!(debug_assertions) || ms <= 8.0, "{ms:.2} ms per step");
    for id in b.ids() {
        let (lo, _) = b.bounds(id).unwrap();
        assert!(lo.y > 7.8, "body {id:?} is in the ground: {lo}");
    }
}

#[test]
fn phys_land_merge() {
    let turns = [
        Quat::IDENTITY,
        Quat::from_rotation_y(0.6),
        Quat::from_euler(glam::EulerRot::XYZ, 0.5, 0.3, 0.9),
        Quat::from_euler(glam::EulerRot::XYZ, 1.2, 0.8, 0.1),
    ];
    // A cube, a flat plate and a thin wall that touches itself only at edges when it is turned.
    for (n, size) in [IVec3::splat(8), IVec3::new(12, 3, 9), IVec3::new(1, 10, 12)].into_iter().enumerate() {
        for (k, turn) in turns.into_iter().enumerate() {
            let mut l = Lab::new();
            let g = block(size, mat(&l.t, "planks"));
            let count = g.solid_count() as usize;
            l.add(g, Vec3::new(15.0, 12.0, 15.0), turn);
            let id = l.until_rest();
            let plan = l.b.stamp(id, &l.w).expect("it lies on the ground");
            assert!(plan.len() * 10 >= count * 9, "case {n} {k}: {} of {count} voxels", plan.len());
            assert!(plan.len() * 10 <= count * 14, "case {n} {k}: {} of {count} voxels", plan.len());
            assert!(plan.iter().all(|c| !l.t.is_solid(c.old) && l.t.is_solid(c.new)));
            assert_eq!(held(&l.w, &l.t, &plan), plan.len(), "case {n} {k}: loose crumbs");
            let mut e = Edits::new();
            assert_eq!(e.apply(&mut l.w, &plan), plan.len());
            assert_eq!(l.b.remove(id).unwrap().grid.solid_count() as usize, count);
            // Five more seconds: no body, and nothing else happens.
            l.step(&e);
            l.run(300);
            assert!(l.b.is_empty() && l.out.hits.is_empty());
            if turn == Quat::IDENTITY {
                assert_eq!(plan.len(), count, "a straight body lands without any error");
            }
        }
    }
}

/// Between two walls there can be nothing below for many metres. The piece must still become
/// ground, or it would use up one of the places for bodies for ever.
#[test]
fn phys_wedged_piece_lands() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    // Two walls with a gap of 4 voxels.
    l.w.fill_box(IVec3::new(40, 32, 40), IVec3::new(44, 80, 60), stone);
    l.w.fill_box(IVec3::new(48, 32, 40), IVec3::new(52, 80, 60), stone);
    let at = Vec3::new(44.0, 70.0, 48.0) * VOXEL_M;
    let id = l.add(block(IVec3::new(4, 3, 3), stone), at, Quat::IDENTITY);
    let plan = l.b.stamp(id, &l.w).expect("it touches both walls");
    assert_eq!(plan.len(), 36);
    assert_eq!(held(&l.w, &l.t, &plan), 36);
    // In free air it stays a body.
    let id = l.add(block(IVec3::splat(3), stone), at + Vec3::new(0.0, 0.0, 6.0), Quat::IDENTITY);
    assert!(l.b.stamp(id, &l.w).is_none());
}

/// Thin sticks in all directions, one end in the ground: no voxel may be left hanging.
#[test]
fn phys_sticks_leave_nothing_in_the_air() {
    for n in 0..2000u64 {
        let mut l = Lab::new();
        let g = block(IVec3::new(1, 1, 7), mat(&l.t, "planks"));
        let r = |k| hash01(5, n, IVec3::ZERO, k) * std::f32::consts::TAU;
        let turn = Quat::from_euler(glam::EulerRot::XYZ, r(1), r(2), r(3));
        let id = l.add(g, Vec3::new(8.0, 8.0 + r(4) * 0.03, 8.0), turn);
        let Some(plan) = l.b.stamp(id, &l.w) else { continue };
        assert_eq!(held(&l.w, &l.t, &plan), plan.len(), "stick {n}");
    }
}

/// Light pieces roll on the water all the time. After a while they are part of its surface.
#[test]
fn phys_bobbing_pieces_come_to_rest() {
    let mut l = Lab::new();
    l.w.fill_box(IVec3::new(20, 20, 20), IVec3::new(100, 32, 100), Mat::SEA);
    let leaves = mat(&l.t, "leaves");
    for (k, size) in [IVec3::new(2, 2, 3), IVec3::new(5, 2, 1), IVec3::new(3, 3, 3)].into_iter().enumerate() {
        l.add(block(size, leaves), Vec3::new(8.0 + 3.0 * k as f32, 10.0, 14.0), Quat::from_rotation_x(0.7));
    }
    let mut done = BTreeSet::new();
    for _ in 0..60 * 25 {
        l.step(&Edits::new());
        done.extend(l.out.rested.iter().copied());
    }
    let fastest = l.b.ids().map(|id| l.b.velocity(id).0.length()).fold(0.0, f32::max);
    assert!(fastest < 0.5, "it still jumps at {fastest} m/s");
    assert_eq!(done.len(), 3);
}

#[test]
fn phys_walk() {
    let t = materials();
    let stone = mat(&t, "stone");
    let mut w = small(&t);
    let from = Vec3::new(10.0, 8.0, 10.0);
    // Walls across the way at x = 12 m: 0.5, 0.75 and 1 m high.
    for (z, high) in [(32, 2), (48, 3), (64, 4)] {
        w.fill_box(IVec3::new(48, 32, z), IVec3::new(100, 32 + high, z + 16), stone);
    }
    let walk = |z: f32, jump: bool| {
        let mut b = Walker::player(from.with_z(z));
        for i in 0..90 {
            b.jump = jump && i == 14;
            move_box(&w, &t, &mut b, Vec3::X * 4.5, STEP);
        }
        b
    };
    let low = walk(10.0, false);
    assert!((low.pos.y - 8.5).abs() < 0.01 && low.pos.x > 14.0 && low.on_ground, "{low:?}");
    let high = walk(14.0, false);
    assert!((high.pos.x - 11.7).abs() < 0.01 && (high.pos.y - 8.0).abs() < 0.01, "{high:?}");
    assert!(high.bumped > 0.5, "it presses against the wall: {}", high.bumped);
    let jump = walk(18.0, true);
    assert!((jump.pos.y - 9.0).abs() < 0.01 && jump.pos.x > 12.5, "{jump:?}");
    // Down again: follows the step without flying.
    let mut b = low;
    for _ in 0..90 {
        move_box(&w, &t, &mut b, Vec3::NEG_X * 4.5, STEP);
        assert!(b.on_ground, "it left the ground at {}", b.pos);
    }
    assert!((b.pos.y - 8.0).abs() < 0.01);
}

#[test]
fn phys_jump_height() {
    let t = materials();
    let w = small(&t);
    for dt in [STEP, 1.0 / 144.0, 1.0 / 30.0] {
        let mut b = Walker::player(Vec3::new(10.0, 8.0, 10.0));
        move_box(&w, &t, &mut b, Vec3::ZERO, dt);
        b.jump = true;
        let mut top = 0.0f32;
        for _ in 0..200 {
            move_box(&w, &t, &mut b, Vec3::ZERO, dt);
            assert!(!b.jump);
            top = top.max(b.pos.y - 8.0);
        }
        assert!((top - 1.25).abs() < 0.03, "jump of {top} m at {dt} s");
        assert!(b.on_ground && (b.pos.y - 8.0).abs() < 0.01);
    }
}

/// 10,000 random moves through random rubble, with edits, jumps and flying in between.
#[test]
fn phys_walk_random() {
    let t = materials();
    let stone = mat(&t, "stone");
    let mut w = small(&t);
    for n in 0..60_000 {
        let v = IVec3::new(n % 100 + 14, n / 5000 + 32, n / 100 % 50 + 14);
        if hash01(5, 0, v, 0) < 0.07 {
            w.set(v, stone);
        }
    }
    let mut b = Walker::player(Vec3::new(14.0, 12.0, 9.0));
    let mut stuck_after_edit = 0;
    for i in 0..10_000u64 {
        let r = |salt| hash01(9, i / 20, IVec3::ZERO, salt) * 2.0 - 1.0;
        b.flying = i / 400 % 5 == 4;
        b.jump = i % 37 == 0;
        let home = (Vec3::new(14.0, 9.0, 9.0) - b.pos) * 0.15;
        let speed = if i % 1000 > 950 { 60.0 } else { 7.0 };
        if i % 97 == 0 {
            // Someone builds on the player.
            w.set(voxel_at(b.center() + Vec3::new(r(4), r(5), r(6)) * 0.3), stone);
            stuck_after_edit += walk::stuck(&w, &t, &b, b.pos) as u32;
        }
        move_box(&w, &t, &mut b, Vec3::new(r(1), r(2), r(3)) * speed + home, STEP);
        assert!(!walk::stuck(&w, &t, &b, b.pos), "move {i} ended inside something at {}", b.pos);
        // The same, checked the slow way and without the code above.
        for k in 0..1000 {
            let p = Vec3::new((k % 10) as f32, (k / 100) as f32, (k / 10 % 10) as f32) / 9.0;
            let inner = Vec3::new(0.594, 1.794, 0.594);
            let at = b.pos + Vec3::new(-0.297, 0.003, -0.297) + p * inner;
            if i % 25 == 0 {
                assert!(!t.is_solid(w.get(voxel_at(at))), "move {i}: {at} is inside a voxel");
            }
        }
    }
    assert!(stuck_after_edit > 20, "the test built on the player only {stuck_after_edit} times");
}

#[test]
fn phys_swim_and_fly() {
    let t = materials();
    let mut w = small(&t);
    w.fill_box(IVec3::new(20, 20, 20), IVec3::new(80, 32, 80), Mat::AIR);
    w.fill_box(IVec3::new(20, 20, 20), IVec3::new(80, 31, 80), Mat::WATER);
    let mut b = Walker::player(Vec3::new(10.0, 5.0, 10.0));
    for _ in 0..600 {
        move_box(&w, &t, &mut b, Vec3::ZERO, STEP);
    }
    let eye = b.eye().y;
    assert!(eye > 7.75 && b.wet > 0.5 && b.vel.length() < 0.1, "the head stays out: {b:?}");
    for _ in 0..60 {
        move_box(&w, &t, &mut b, Vec3::NEG_Y * 4.0, STEP);
    }
    assert!(b.eye().y < eye - 1.0 && b.wet > 0.99, "it dives");
    // Swims to the shore and climbs out.
    for i in 0..600 {
        b.jump = i > 200 && i % 30 == 0;
        let wish = if b.pos.x < 22.0 { Vec3::X * 4.5 } else { Vec3::ZERO };
        move_box(&w, &t, &mut b, wish, STEP);
    }
    assert!(b.pos.x > 20.5 && b.wet == 0.0, "it gets out: {b:?}");
    b.flying = true;
    let from = b.pos;
    for _ in 0..60 {
        move_box(&w, &t, &mut b, Vec3::Y * 8.0, STEP);
    }
    assert!(b.pos.y - from.y > 7.0 && !b.on_ground, "from {from} to {b:?}");
}

#[test]
fn phys_hit() {
    let mut l = Lab::new();
    let g = block(IVec3::splat(4), mat(&l.t, "stone"));
    let id = l.add(g, Vec3::new(15.0, 13.0, 15.0), Quat::IDENTITY);
    assert!((l.b.mass(id) - 2500.0).abs() < 1.0);
    assert!((l.b.center(id) - Vec3::new(15.5, 13.5, 15.5)).length() < 1e-3);
    let mut hits = Vec::new();
    for _ in 0..180 {
        l.run(1);
        hits.extend_from_slice(&l.out.hits);
        if !l.out.hits.is_empty() {
            assert!(l.b.velocity_before(id).0.y < -9.0, "the speed before the hit is known");
        }
    }
    // Free fall from 5 m: v = sqrt(2 * 9.81 * 5) = 9.9 m/s.
    let h = hits[0];
    assert_eq!((h.body, h.other), (id, Struck::World));
    assert!((h.speed - 9.9).abs() < 0.25, "{h:?}");
    assert!((h.energy - 0.5 * 2500.0 * h.speed * h.speed).abs() < 10.0);
    assert!((h.at.y - 8.0).abs() < 0.1 && h.normal.y > 0.99);
    assert_eq!(hits.len(), 1, "one landing is one hit: {hits:?}");
    assert!((l.b.center(id).y - 8.5).abs() < 0.02, "it lies on the ground: {}", l.b.center(id));
}

#[test]
fn phys_bodies_hit_each_other() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    let below = l.add(block(IVec3::splat(8), stone), Vec3::new(15.0, 8.0, 15.0), Quat::IDENTITY);
    let above = l.add(block(IVec3::splat(4), stone), Vec3::new(15.5, 14.0, 15.5), Quat::IDENTITY);
    let mut found = None;
    for _ in 0..120 {
        l.run(1);
        found = found.or(l.out.hits.iter().copied().find(|h| h.other == Struck::Body(above)));
    }
    let h = found.expect("a hit between the two");
    assert_eq!(h.body, below);
    assert!(h.normal.y < -0.99, "from the other to the body: {}", h.normal);
    assert!((h.energy - 0.5 * 2500.0 * h.speed * h.speed).abs() < 10.0, "the lighter mass counts");
    // Take the lower one away: the upper one must not stay in the air.
    l.run(300);
    l.b.remove(below);
    l.run(120);
    assert!((l.b.center(above).y - 8.5).abs() < 0.05, "{}", l.b.center(above));
}

#[test]
fn phys_wake_near_edit() {
    let mut l = Lab::new();
    let g = block(IVec3::splat(4), mat(&l.t, "stone"));
    let id = l.add(g, Vec3::new(15.0, 8.0, 15.0), Quat::IDENTITY);
    l.run(400);
    assert!(l.b.rigid(id).unwrap().is_sleeping());
    // Water that moves next to it wakes nobody.
    let mut e = Edits::new();
    e.set(&mut l.w, IVec3::new(58, 32, 60), Mat::WATER);
    l.step(&e);
    assert!(l.b.rigid(id).unwrap().is_sleeping());
    let mut e = Edits::new();
    for n in 0..36 * 8 {
        e.set(&mut l.w, IVec3::new(59 + n % 6, 24 + n / 36, 59 + n / 6 % 6), Mat::AIR);
    }
    l.step(&e);
    l.run(120);
    assert!((l.b.center(id).y - 6.5).abs() < 0.05, "it fell into the hole: {}", l.b.center(id));
}

/// The ground collider must always be equal to the world, whatever is dug, built or unloaded.
#[test]
fn phys_ground_follows() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    let mut ids = Vec::new();
    for i in 0..6 {
        let at = Vec3::new(6.0 + 4.0 * i as f32, 10.0, 8.0 + 3.0 * (i % 3) as f32);
        ids.push(l.add(block(IVec3::splat(3), stone), at, Quat::from_rotation_x(i as f32)));
    }
    for tick in 0..240u64 {
        let mut e = Edits::new();
        for n in 0..40 {
            let r = |s| hash01(tick, n, IVec3::ZERO, s);
            let v = IVec3::new((r(0) * 128.0) as i32, 24 + (r(1) * 14.0) as i32, (r(2) * 128.0) as i32);
            e.set(&mut l.w, v, [Mat::AIR, stone, Mat::WATER][(r(3) * 3.0) as usize]);
        }
        if tick % 20 == 0 {
            let id = ids[tick as usize / 20 % 6];
            l.b.push(id, l.b.center(id), Vec3::new(3.0, 5.0, 2.0) * l.b.mass(id));
        }
        l.step(&e);
        if tick % 20 == 19 {
            let n = l.b.ground.check(&l.b.p, &l.w, &l.b.solid).unwrap();
            assert!(n > 1000, "only {n} voxels near the bodies");
        }
    }
    for id in ids {
        l.b.remove(id);
    }
    l.run(60 * 12);
    assert_eq!(l.b.ground_bricks(), 0, "unused ground is taken out");
}

/// A body at the highest speed must not fly through the ground or through a thin wall.
#[test]
fn phys_fast() {
    for (n, dir) in [Vec3::NEG_Y, Vec3::new(1.0, -0.4, 0.2), Vec3::X].into_iter().enumerate() {
        for size in [IVec3::splat(2), IVec3::new(1, 6, 1), IVec3::splat(6)] {
            let mut l = Lab::new();
            let stone = mat(&l.t, "stone");
            l.w.fill_box(IVec3::new(90, 32, 0), IVec3::new(91, 128, 128), stone);
            for i in 0..5 {
                let g = block(size, stone);
                let id = l.add(g, Vec3::new(6.0 + 0.03 * i as f32, 12.0, 4.0 * i as f32 + 4.0), Quat::IDENTITY);
                l.b.set_velocity(id, dir.normalize() * 60.0, Vec3::ONE);
            }
            l.run(120);
            for id in l.b.ids() {
                let c = l.b.center(id);
                assert!(c.y > 8.0 && c.x < 22.5, "case {n} {size}: a body went through to {c}");
            }
        }
    }
}

#[test]
fn phys_hold_throw() {
    let mut l = Lab::new();
    let g = block(IVec3::new(4, 2, 2), mat(&l.t, "planks"));
    let id = l.add(g, Vec3::new(10.0, 8.0, 10.0), Quat::IDENTITY);
    let (goal, turn) = (Vec3::new(12.0, 10.0, 11.0), Quat::from_rotation_y(1.0));
    for _ in 0..240 {
        l.b.hold(id, goal, turn);
        l.run(1);
        assert!(l.out.rested.is_empty());
    }
    assert!((l.b.center(id) - goal).length() < 0.05, "held at {}", l.b.center(id));
    assert!(l.b.pose(id).1.angle_between(turn) < 0.05);
    // Pulled against a wall it stays outside.
    l.w.fill_box(IVec3::new(56, 32, 0), IVec3::new(58, 80, 128), mat(&l.t, "stone"));
    let mut l2 = Lab { b: Bodies::new(Caps::DESKTOP), ..l };
    let id = l2.add(block(IVec3::splat(2), mat(&l2.t, "planks")), goal, turn);
    for _ in 0..120 {
        l2.b.hold(id, Vec3::new(20.0, 10.0, 11.0), turn);
        l2.run(1);
    }
    assert!(l2.b.center(id).x < 14.0, "it was pulled into the wall: {}", l2.b.center(id));
    l2.b.hold(id, goal, turn);
    l2.b.release(id, Vec3::new(-8.0, 3.0, 0.0));
    assert!(l2.b.velocity(id).0.x < -4.0);
    let from = l2.b.center(id);
    l2.run(60);
    assert!(l2.b.center(id).x < from.x - 3.0, "it flies");
}

/// The feet rule of chapter 6.2: a tower that stands on less than half of itself falls to
/// the side without support, slowly at first, and it is not taken for resting.
#[test]
fn phys_topple() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    // The stump that is left after 60 % was cut away in the west.
    l.w.fill_box(IVec3::new(62, 32, 56), IVec3::new(68, 36, 72), stone);
    let mut g = VoxelGrid::for_voxels(IVec3::new(16, 60, 16));
    tower(&mut g, IVec3::ZERO, 16, 60, 2, stone);
    let id = l.b.add(&l.t, piece(g, IVec3::new(52, 36, 56)), Vec3::ZERO, Vec3::ZERO).unwrap();
    let from = l.b.center(id);
    let mut landed = false;
    for _ in 0..420 {
        l.run(1);
        landed |= !l.out.rested.is_empty();
        assert!(!landed || l.b.center(id).x < from.x - 4.0, "it rested before it fell");
    }
    let c = l.b.center(id);
    assert!(c.x < from.x - 4.0 && c.y < from.y - 4.0, "from {from} to {c}");
    assert!((c.z - from.z).abs() < 1.0, "it fell to the wrong side: {c}");
}

/// A body falls out of a hole that has exactly its own size.
#[test]
fn phys_plug() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    l.w.fill_box(IVec3::new(40, 60, 40), IVec3::new(80, 68, 80), stone);
    l.w.fill_box(IVec3::new(56, 60, 56), IVec3::new(62, 68, 62), Mat::AIR);
    let g = block(IVec3::new(6, 8, 6), stone);
    let id = l.b.add(&l.t, piece(g, IVec3::new(56, 60, 56)), Vec3::ZERO, Vec3::ZERO).unwrap();
    l.run(240);
    assert!(l.b.center(id).y < 9.5, "it hangs in the hole at {}", l.b.center(id));
}

#[test]
fn phys_set_grid() {
    let mut l = Lab::new();
    let g = block(IVec3::new(8, 4, 4), mat(&l.t, "stone"));
    let id = l.add(g.clone(), Vec3::new(15.0, 14.0, 15.0), Quat::from_rotation_z(0.4));
    l.b.set_velocity(id, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 2.0));
    let (pose, corner_speed) = (l.b.pose(id), l.b.rigid(id).unwrap().velocity_at_point(Vec3::ONE));
    let mut half = g;
    half.fill_box(IVec3::new(4, 0, 0), IVec3::new(8, 4, 4), Mat::AIR);
    assert!(l.b.set_grid(&l.t, id, half.clone()));
    assert!((l.b.mass(id) - 2500.0).abs() < 1.0);
    assert!((l.b.pose(id).0 - pose.0).length() < 1e-4, "it stays where it is");
    let now = l.b.rigid(id).unwrap().velocity_at_point(Vec3::ONE);
    assert!((now - corner_speed).length() < 1e-3, "the motion stays: {now} {corner_speed}");
    l.run(300);
    let (lo, hi) = l.b.bounds(id).unwrap();
    assert!((lo.y - 8.0).abs() < 0.03 && (hi.y - 9.0).abs() < 0.03, "the half lies flat: {lo} {hi}");
    half.fill_box(IVec3::ZERO, IVec3::splat(8), Mat::AIR);
    assert!(!l.b.set_grid(&l.t, id, half));
    assert!(l.b.is_empty());
    l.run(2);
}

#[test]
fn phys_float() {
    let mut l = Lab::new();
    l.w.fill_box(IVec3::new(20, 12, 20), IVec3::new(100, 32, 100), Mat::AIR);
    l.w.fill_box(IVec3::new(20, 12, 20), IVec3::new(100, 30, 100), Mat::SEA);
    let wood = l.add(
        block(IVec3::new(4, 4, 16), mat(&l.t, "oak_log")),
        Vec3::new(12.0, 10.0, 12.0),
        Quat::from_rotation_y(0.4),
    );
    let stone = l.add(block(IVec3::splat(4), mat(&l.t, "stone")), Vec3::new(18.0, 10.0, 12.0), Quat::IDENTITY);
    let mut rested = BTreeSet::new();
    for _ in 0..1500 {
        l.run(1);
        rested.extend(l.out.rested.iter().copied());
    }
    assert!((l.b.center(stone).y - 3.5).abs() < 0.05, "stone sinks: {}", l.b.center(stone));
    let c = l.b.center(wood);
    assert!(c.y > 7.0 && c.y < 7.6, "wood swims: {c}");
    assert!(rested.contains(&wood) && rested.contains(&stone), "both come to rest");
    let plan = l.b.stamp(wood, &l.w).expect("a swimming log becomes part of the surface");
    assert!(plan.len() > 230 && plan.iter().any(|c| c.old == Mat::SEA));
}

#[test]
fn phys_lost_and_keep() {
    let mut l = Lab::new();
    let g = || block(IVec3::splat(2), Mat(5));
    let out = l.add(g(), Vec3::new(40.5, 10.0, 10.0), Quat::IDENTITY);
    let kept = l.add(g(), Vec3::new(10.0, 9.0, 10.0), Quat::IDENTITY);
    let high = l.add(g(), Vec3::new(20.0, 60.0, 20.0), Quat::IDENTITY);
    l.b.set_keep(kept, true);
    l.run(1);
    assert_eq!(l.out.lost, [out], "{high:?} is only high up");
    l.b.remove(out);
    for _ in 0..1500 {
        l.run(1);
        assert!(!l.out.rested.contains(&kept));
    }
    assert!(!l.b.raycast(&l.t, Vec3::new(10.25, 20.0, 10.25), Vec3::NEG_Y, 5.0).is_some());
    let (id, hit) = l.b.raycast(&l.t, Vec3::new(10.25, 20.0, 10.25), Vec3::NEG_Y, 30.0).unwrap();
    assert_eq!((id, hit.mat), (kept, Mat::HEART));
    assert!((hit.distance - 11.5).abs() < 0.02);
    assert_eq!(l.b.near(Vec3::new(10.0, 8.0, 10.0), 1.0), [kept]);
}

/// The player and the bodies: stand, ride, be stopped, climb over, be hit.
#[test]
fn phys_player_and_bodies() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    l.add(block(IVec3::new(12, 8, 12), stone), Vec3::new(14.0, 8.0, 14.0), Quat::from_rotation_y(0.3));
    let play = |l: &mut Lab, b: &mut Walker, wish: Vec3, steps: usize| {
        let mut hits = Vec::new();
        for _ in 0..steps {
            l.b.set_walkers(std::slice::from_ref(b));
            l.run(1);
            hits.extend(l.out.hits.iter().copied().filter(|h| h.other == Struck::Player));
            l.b.push_walker(0, &l.w, &l.t, b);
            move_box(&l.w, &l.t, b, wish, STEP);
        }
        hits
    };
    // Falls onto the block and stands there.
    let mut b = Walker::player(Vec3::new(15.5, 12.0, 15.0));
    play(&mut l, &mut b, Vec3::ZERO, 90);
    assert!((b.pos.y - 10.0).abs() < 0.04, "stands on the body: {}", b.pos);
    let still = b.pos;
    play(&mut l, &mut b, Vec3::ZERO, 60);
    assert!((b.pos - still).length() < 0.02, "does not drift: {still} {}", b.pos);
    b.jump = true;
    l.b.push_walker(0, &l.w, &l.t, &mut b);
    move_box(&l.w, &l.t, &mut b, Vec3::ZERO, STEP);
    assert!(b.vel.y > 5.0, "can jump from a body");
    // Is stopped by its side.
    let mut b = Walker::player(Vec3::new(11.0, 8.0, 15.5));
    // The side is askew, so he slides along it. Its corner is at x = 14 m, z = 14 m.
    for _ in 0..80 {
        play(&mut l, &mut b, Vec3::X * 4.5, 1);
        let side = 14.0 + (b.pos.z - 14.0) * 0.3f32.tan();
        assert!(b.pos.z > 16.5 || b.pos.x < side - 0.2, "walked into the body: {}", b.pos);
    }
    assert!(b.pos.x > 13.0 && b.pos.z > 15.8, "{}", b.pos);
    // Walks over a plank.
    let mut l = Lab::new();
    l.add(block(IVec3::new(6, 1, 12), stone), Vec3::new(14.0, 8.0, 14.0), Quat::from_rotation_y(0.2));
    let mut b = Walker::player(Vec3::new(12.0, 8.0, 15.5));
    let mut top = 0.0f32;
    for _ in 0..90 {
        play(&mut l, &mut b, Vec3::X * 4.5, 1);
        top = top.max(b.pos.y);
    }
    assert!(b.pos.x > 16.5 && top > 8.2, "climbs over a plank: {} top {top}", b.pos);
    // Is hit by a stone, and is not pushed into the ground.
    let mut l = Lab::new();
    let id = l.add(block(IVec3::splat(4), stone), Vec3::new(14.0, 8.6, 14.0), Quat::IDENTITY);
    l.b.set_velocity(id, Vec3::X * 12.0, Vec3::ZERO);
    let mut b = Walker::player(Vec3::new(17.0, 8.0, 14.5));
    let hits = play(&mut l, &mut b, Vec3::ZERO, 60);
    assert!(hits.iter().any(|h| h.speed > 8.0), "{hits:?}");
    assert!(b.pos.x > 17.3 && !walk::stuck(&l.w, &l.t, &b, b.pos), "shoved away: {}", b.pos);
}

/// Two equal runs must end in exactly the same place, down to the last bit.
#[test]
fn phys_same() {
    let run = || {
        let t = materials();
        let mut w = small(&t);
        let mut b = Bodies::new(Caps::BROWSER);
        let stone = mat(&t, "stone");
        for i in 0..20 {
            let size = IVec3::new(3 + i % 4, 2 + i % 9, 4 + i % 5);
            let at = Vec3::new((i % 3) as f32, i as f32 * 0.6, (i / 3 % 3) as f32) * 2.5;
            let turn = Quat::from_rotation_x(i as f32);
            b.add_at(&t, piece(block(size, stone), IVec3::ZERO), Vec3::new(11.0, 10.0, 11.0) + at, turn, Vec3::ZERO, Vec3::ZERO);
        }
        let mut out = PhysOut::default();
        let mut hits = 0;
        for tick in 0..400 {
            let mut e = Edits::new();
            if tick % 50 == 0 {
                let c = b.center(BodyId(1 + tick / 50));
                for n in 0..125 {
                    e.set(&mut w, voxel_at(c) + IVec3::new(n % 5 - 2, n / 25 - 6, n / 5 % 5 - 2), Mat::AIR);
                }
            }
            b.step(&w, &t, &e, &mut out);
            hits += out.hits.len();
        }
        let all: Vec<_> = b.ids().map(|i| b.pose(i)).map(|(p, r)| (p.to_array(), r.to_array())).collect();
        (hits, format!("{all:?}"))
    };
    let first = run();
    assert_eq!(first, run());
    assert!(first.0 > 10);
    let sum = first.1.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
    println!("same: {} hits, {sum:016x}", first.0);
}

#[test]
fn phys_bad_numbers() {
    let mut l = Lab::new();
    let g = block(IVec3::splat(2), mat(&l.t, "stone"));
    let id = l.add(g, Vec3::new(10.0, 9.0, 10.0), Quat::IDENTITY);
    l.b.set_velocity(id, Vec3::NAN, Vec3::ZERO);
    l.b.push(id, Vec3::ZERO, Vec3::INFINITY);
    l.b.set_pose(id, Vec3::NAN, Quat::IDENTITY);
    l.b.hold(id, Vec3::NAN, Quat::IDENTITY);
    let mut b = Walker::player(Vec3::NAN);
    move_box(&l.w, &l.t, &mut b, Vec3::NAN, STEP);
    move_box(&l.w, &l.t, &mut b, Vec3::X, f32::NAN);
    assert!(b.pos.is_finite());
    l.run(60);
    assert!(l.b.center(id).is_finite() && voxel_at(l.b.center(id)).y == 32);
    assert!(l.b.add(&l.t, piece(VoxelGrid::for_voxels(IVec3::ONE), IVec3::ZERO), Vec3::ZERO, Vec3::ZERO).is_none());
    assert_eq!(l.b.world_voxel(id, IVec3::ZERO), voxel_at(l.b.pose(id).0 + l.b.pose(id).1 * voxel_center(IVec3::ZERO)));
}

/// Somebody builds a whole hill over a body: it stays there and becomes part of the hill.
#[test]
fn phys_buried() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    let id = l.add(block(IVec3::splat(4), stone), Vec3::new(15.0, 8.0, 15.0), Quat::from_rotation_y(0.4));
    l.run(30);
    let from = l.b.center(id);
    let mut e = Edits::new();
    for n in 0..20 * 20 * 12 {
        e.set(&mut l.w, IVec3::new(52 + n % 20, 32 + n / 400, 52 + n / 20 % 20), stone);
    }
    l.step(&e);
    assert_eq!(l.until_rest(), id);
    assert!((l.b.center(id) - from).length() < 0.1, "it sank to {}", l.b.center(id));
    assert!(l.b.stamp(id, &l.w).is_some());
}

/// A block slides over flat ground without catching on voxel or brick borders.
#[test]
fn phys_slide() {
    let mut l = Lab::new();
    let g = block(IVec3::new(4, 3, 4), mat(&l.t, "stone"));
    let id = l.add(g, Vec3::new(4.0, 8.0, 15.1), Quat::IDENTITY);
    l.run(20);
    l.b.set_velocity(id, Vec3::new(9.0, 0.0, 0.5), Vec3::ZERO);
    for _ in 0..120 {
        l.run(1);
        assert!((l.b.center(id).y - 8.375).abs() < 0.03, "it hopped at {}", l.b.center(id));
        assert!(l.out.hits.is_empty(), "{:?}", l.out.hits);
    }
    assert!(l.b.center(id).x > 8.0 && l.b.velocity(id).0.length() < 0.1, "{}", l.b.center(id));
}

#[test]
fn phys_stack() {
    let mut l = Lab::new();
    let stone = mat(&l.t, "stone");
    let ids: Vec<_> = (0..10)
        .map(|i| l.add(block(IVec3::splat(4), stone), Vec3::new(15.0, 8.0 + i as f32, 15.0), Quat::IDENTITY))
        .collect();
    l.run(600);
    for (i, id) in ids.into_iter().enumerate() {
        let want = Vec3::new(15.5, 8.5 + i as f32, 15.5);
        assert!((l.b.center(id) - want).length() < 0.06, "block {i} moved to {}", l.b.center(id));
    }
}

/// What the simulation does: bodies fall on a heap and become ground one after the other.
#[test]
fn phys_heap_becomes_ground() {
    let mut l = Lab::new();
    let kinds = ["stone", "planks", "wool_red"].map(|n| mat(&l.t, n));
    let before = l.w.solid_count() as i32;
    let mut sum = 0;
    for i in 0..30i32 {
        let size = IVec3::new(2 + i % 5, 2 + i * 3 % 7, 3 + i * 5 % 4);
        sum += size.element_product();
        let at = Vec3::new(13.0 + (i % 2) as f32 * 2.0, 10.0 + i as f32 * 1.4, 14.0 + (i % 3) as f32);
        l.add(block(size, kinds[i as usize % 3]), at, Quat::from_rotation_z(i as f32));
    }
    let mut e = Edits::new();
    let mut worst = 0.0f32;
    for step in 0..60 * 60 {
        l.step(&e);
        e.clear();
        for id in l.out.rested.clone() {
            if let Some(plan) = l.b.stamp(id, &l.w) {
                e.apply(&mut l.w, &plan);
                l.b.remove(id);
            }
        }
        if step > 400 {
            // Landing must not shoot its neighbours away.
            worst = l.b.ids().map(|id| l.b.velocity(id).0.length()).fold(worst, f32::max);
        }
        if l.b.is_empty() {
            break;
        }
    }
    assert!(l.b.is_empty(), "{} bodies are left", l.b.len());
    assert!(worst < 8.0, "a body was shot away with {worst} m/s");
    let now = l.w.solid_count() as i32 - before;
    println!("heap: {now} of {sum} voxels, fastest later {worst:.1} m/s");
    assert!(now * 100 >= sum * 88 && now * 100 <= sum * 125, "{now} of {sum} voxels");
}
