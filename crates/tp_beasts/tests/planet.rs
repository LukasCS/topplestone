//! The creature on the round planet: it grazes on every side of it, over the seams, runs along
//! the ground and finds the wall in its way.

mod common;

use common::tumbleback;
use glam::{IVec3, Vec3};
use tp_beasts::{Beast, Mood, SWIM_SECONDS, Senses};
use tp_core::testkit::{ground_at, mat, materials, planet};
use tp_core::{Mat, MatKind, MatTable, PlanetShape, VoxelGrid, Walker};

const SHAPE: PlanetShape = PlanetShape::TEST;

fn solid(w: &VoxelGrid, t: &MatTable, p: Vec3) -> bool {
    t.is_solid(w.get(w.info().voxel_at(p)))
}

/// A simple stand-in for `tp_physics::move_box` with a free up: walls, steps, gravity, water.
fn move_box(w: &VoxelGrid, t: &MatTable, b: &mut Walker, wish: Vec3, dt: f32) {
    b.bumped = 0.0;
    b.up = w.info().up_at(b.pos);
    let up = b.up;
    let side = wish - up * wish.dot(up);
    let start = b.pos;
    let next = b.pos + side * dt;
    let front = next + side.normalize_or_zero() * (b.width * 0.5);
    if solid(w, t, front + up * (b.step + 0.1)) || solid(w, t, front + up * (b.height - 0.1)) {
        b.bumped = side.length();
    } else {
        b.pos = next;
    }
    let mut speed = b.vel.dot(up) - b.gravity * dt;
    b.pos += up * speed * dt;
    b.on_ground = false;
    let mut climbed = 0.0;
    while solid(w, t, b.pos) && climbed < 0.6 {
        b.pos += up * 0.01;
        climbed += 0.01;
        (b.on_ground, speed) = (true, 0.0);
    }
    let inside = w.get(w.info().voxel_at(b.pos + up * (b.height * 0.5)));
    b.wet = if matches!(t.kind(inside), MatKind::Sea | MatKind::Liquid) { 1.0 } else { 0.0 };
    let moved = (b.pos - start) / dt;
    b.vel = moved - up * moved.dot(up) + up * speed;
    b.jump = false;
}

/// A ball of stone with grass on it, up to 8 voxels over the sea level.
fn meadow(t: &MatTable) -> VoxelGrid {
    let mut w = VoxelGrid::planet(SHAPE);
    for f in 0..6 {
        let at = |y: i32, n: i32| SHAPE.atlas(f, IVec3::new(n, y, n));
        w.fill_box(at(0, 0), at(103, SHAPE.face), mat(t, "stone"));
        w.fill_box(at(103, 0), at(104, SHAPE.face), mat(t, "grass"));
    }
    w
}

fn sides() -> Vec<Vec3> {
    [[0.0, 1.0, 0.0], [1.0, 0.02, 1.0], [-1.0, 0.1, 0.0], [0.0, -1.0, 0.0], [-1.0, -0.95, 1.0], [0.1, 0.0, -1.0]]
        .map(|p| Vec3::from(p).normalize())
        .into()
}

fn beast_at(w: &VoxelGrid, t: &MatTable, up: Vec3, number: u32) -> Beast {
    let feet = up * (SHAPE.radius(ground_at(w, t, up * 40.0).y) as f32 + 0.01);
    Beast::new(&tumbleback(), number, feet)
}

#[test]
fn it_grazes_on_every_side_of_the_planet() {
    let (t, def) = (materials(), tumbleback());
    let w = meadow(&t);
    for (n, up) in sides().into_iter().enumerate() {
        let mut b = beast_at(&w, &t, up, n as u32 + 1);
        let home = b.home;
        for step in 0..60 * 60 {
            b.step(&def, &w, &t, &Senses::default(), move_box, step, 5);
            assert!(b.facing.dot(b.walker.up).abs() < 0.01, "it looks along the ground");
            assert_eq!(b.mood, Mood::Graze);
        }
        assert!(b.walked > 6.0, "it walked only {} m at {up}", b.walked);
        assert!(b.walker.pos.distance(home) < 24.0, "it stays near its home");
        // The feet of the drawn parts stand on the ground.
        let low = b
            .poses(&def)
            .iter()
            .zip(&def.parts)
            .filter(|(_, p)| p.name.starts_with("leg"))
            .map(|((at, turn), _)| (*at + *turn * Vec3::ZERO).length())
            .fold(f32::MAX, f32::min);
        assert!((low - b.walker.pos.length()).abs() < 0.3, "legs {low}, feet {}", b.walker.pos.length());
    }
}

#[test]
fn it_rams_a_wall_beside_a_seam() {
    let (t, def) = (materials(), tumbleback());
    for up in sides() {
        let mut w = meadow(&t);
        let mut b = beast_at(&w, &t, up, 3);
        let ahead = up.any_orthonormal_vector();
        // A wall of bricks 6 m away, right across.
        let brick = mat(&t, "brick");
        let (radius, side) = (SHAPE.radius(104) as f32, up.cross(ahead));
        let mut wall = Vec::new();
        for i in -30..=30 {
            for h in 0..16 {
                for deep in 0..4 {
                    let p = up * radius + ahead * (6.0 + deep as f32 * 0.12) + side * (i as f32 * 0.12);
                    let v = w.info().voxel_at(p.normalize() * (radius + 0.05 + h as f32 * 0.2));
                    w.set(v, brick);
                    wall.push(v);
                }
            }
        }
        let wool = Senses { player: b.walker.pos + ahead * 8.0, red_wool: true, ..Senses::default() };
        let mut crush = None;
        for step in 0..300 {
            crush = crush.or(b.step(&def, &w, &t, &wool, move_box, step, 5).crush);
        }
        let c = crush.unwrap_or_else(|| panic!("no blow at {up}, mood {:?}", b.mood));
        let near = wall.iter().map(|&v| w.info().center(v).distance(c.at)).fold(f32::MAX, f32::min);
        assert!(near < 0.4, "the blow is {near} m beside the wall at {up}");
        assert!(w.info().height(c.at) > w.info().height(up * radius) + 0.5, "it hits the wall and not the floor");
    }
}

#[test]
fn it_comes_home_from_the_middle_and_from_the_sea() {
    let (t, def) = (materials(), tumbleback());
    let mut w = meadow(&t);
    let up = Vec3::new(0.02, 1.0, 0.01).normalize();
    let mut b = beast_at(&w, &t, up, 1);
    let home = b.home;
    // A hole right through the crust.
    for h in 0..=60 {
        for (v, _) in w.ball(up * (SHAPE.radius(0) as f32 + h as f32 * 0.5), 1.6) {
            w.set(v, Mat::AIR);
        }
    }
    for step in 0..600 {
        b.step(&def, &w, &t, &Senses::default(), move_box, step, 5);
        if step > 60 && b.walker.pos.distance(home) < 1.0 {
            break;
        }
        assert!(step < 599, "it is still {} m from the middle", b.walker.pos.length());
    }
    // In the sea it swims for a while, then it is home again.
    let w = planet(&t, SHAPE, 5);
    let deep = sides().into_iter().chain([Vec3::new(0.5, 0.2, -0.8), Vec3::new(-0.3, -0.7, 0.6)]);
    let Some(sea) = deep.map(Vec3::normalize).find(|&d| ground_at(&w, &t, d * 40.0).y < SHAPE.natural_sea() - 8) else {
        panic!("no deep sea in the list");
    };
    b.walker.pos = sea * (SHAPE.radius(SHAPE.natural_sea()) as f32 - 1.5);
    b.home = home;
    let steps = (SWIM_SECONDS * 60.0) as u64 + 5;
    let mut came = false;
    for step in 0..steps {
        b.step(&def, &w, &t, &Senses::default(), |_, _, b, _, _| b.wet = 1.0, step, 5);
        came |= b.walker.pos == home;
    }
    assert!(came);
}
