//! Pictures of the example contraptions while they work, made on the processor. No window, no
//! graphics card. `cargo run --release -p tp_contraption --example machine_pictures -- <folder>`

#[path = "../tests/common/draw.rs"]
mod draw;
#[path = "../tests/common/mod.rs"]
mod common;

use common::{G, Lab, rigs};
use draw::{Picture, View};
use glam::{IVec3, Vec3};
use std::path::Path;
use tp_core::*;

fn at(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y + G as f32, z) * VOXEL_M
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(dir) = args.get(1).map(Path::new) else {
        eprintln!("the folder for the pictures is missing");
        return;
    };
    std::fs::create_dir_all(dir).unwrap();
    let only = args.get(2).map(String::as_str).unwrap_or("");
    let mut all: Vec<(&str, fn() -> Picture)> = Vec::new();
    all.push(("1_gate", gate));
    all.push(("2_windmill", windmill));
    all.push(("3_crane", crane));
    all.push(("4_wrecking_ball", ball));
    all.push(("5_cart", cart));
    all.push(("6_mine_cart", mine));
    all.push(("7_planet", planet));
    for (name, f) in all {
        if name.contains(only) {
            let start = std::time::Instant::now();
            std::fs::write(dir.join(format!("{name}.png")), f().png()).unwrap();
            println!("{name} in {:.1?}", start.elapsed());
        }
    }
}

fn gate() -> Picture {
    let mut l = Lab::new(IVec3::new(160, 64, 128));
    let g = rigs::gate(&mut l, 60, 50);
    l.settled();
    let v = View::new(at(52.0, 9.0, 88.0), at(71.0, 7.0, 52.0), 50.0);
    let eye = at(72.0, 6.0, 70.0);
    let mut p = Picture::strip(4);
    p.add(&l, &v);
    l.use_it(g.switch, eye, Vec3::NEG_Z).unwrap();
    l.run(0.8);
    p.add(&l, &v);
    l.run(2.5);
    p.add(&l, &v);
    p.add(&l, &View::new(at(66.0, 11.0, 58.0), at(62.0, 10.0, 50.0), 55.0));
    p
}

fn windmill() -> Picture {
    let mut l = Lab::new(IVec3::new(160, 96, 160));
    let w = rigs::windmill(&mut l, 60, 60);
    l.settled();
    let v = View::new(at(105.0, 14.0, 125.0), at(67.0, 22.0, 70.0), 50.0);
    let mut p = Picture::strip(4);
    p.add(&l, &v);
    l.use_it(w.axle, Vec3::ZERO, Vec3::Z).unwrap();
    l.wind = Vec3::new(0.0, 0.0, -8.0);
    l.run(4.0);
    p.add(&l, &v);
    l.run(0.6);
    p.add(&l, &v);
    p.add(&l, &View::new(at(80.0, 27.0, 90.0), at(67.0, 24.0, 72.0), 55.0));
    p
}

fn crane() -> Picture {
    let mut l = Lab::new(IVec3::new(192, 96, 192));
    let c = rigs::crane(&mut l, 90, 90);
    l.settled();
    let v = View::new(at(150.0, 22.0, 150.0), at(98.0, 15.0, 90.0), 45.0);
    let mut p = Picture::strip(4);
    p.add(&l, &v);
    let e = Vec3::ZERO;
    l.use_it(c.motor, e, Vec3::X).unwrap();
    l.m.set_drive(c.motor, 0.0);
    l.use_it(c.winch, e, Vec3::X).unwrap();
    l.m.set_drive(c.winch, -1.0);
    l.run(0.7);
    l.m.set_drive(c.winch, 0.0);
    l.run(1.5);
    l.use_it(c.clamp, e, Vec3::X).unwrap();
    l.m.set_drive(c.winch, 1.0);
    l.run(3.0);
    l.m.set_drive(c.winch, 0.0);
    p.add(&l, &v);
    l.m.set_drive(c.motor, 0.6);
    l.run(2.5);
    p.add(&l, &v);
    let hook = l.m.place_of(&l.bodies, c.clamp).unwrap();
    p.add(&l, &View::new(hook + Vec3::new(3.5, 1.0, 4.0), hook + Vec3::Y * 0.4, 50.0));
    p
}

fn ball() -> Picture {
    let mut l = Lab::new(IVec3::new(160, 96, 128));
    let b = rigs::wrecking_ball(&mut l, 40, 60);
    l.fill([69, 0, 50], [3, 20, 21], "brick");
    l.fill([72, 0, 50], [12, 1, 21], "planks");
    l.settled();
    let v = View::new(at(64.0, 26.0, 146.0), at(54.0, 20.0, 60.0), 44.0);
    let mut p = Picture::strip(4);
    p.add(&l, &v);
    l.use_it(b.clamp, Vec3::ZERO, Vec3::X).unwrap();
    l.run(1.2);
    p.add(&l, &v);
    l.run(0.6);
    p.add(&l, &v);
    l.run(4.0);
    p.add(&l, &View::new(at(105.0, 14.0, 96.0), at(70.0, 8.0, 60.0), 50.0));
    p
}

fn cart() -> Picture {
    let mut l = Lab::new(IVec3::new(192, 48, 96));
    let c = rigs::cart(&mut l, 24, 40);
    for i in 0..6 {
        l.fill([80 + i * 6, i, 24], [112 - i * 6, 1, 40], if i % 2 == 0 { "stone" } else { "old_stone" });
    }
    l.settled();
    let mut p = Picture::strip(4);
    p.add(&l, &View::new(at(52.0, 9.0, 66.0), at(32.0, 3.0, 42.0), 45.0));
    l.use_it(c.wheels[0], Vec3::ZERO, Vec3::X).unwrap();
    let body = l.host_body(c.wheels[0]);
    for wait in [2.8, 1.9, 1.5] {
        l.run(wait);
        let m = l.bodies.center(body);
        p.add(&l, &View::new(m + Vec3::new(5.0, 2.0, 6.0), m, 45.0));
    }
    p
}

fn mine() -> Picture {
    let mut l = Lab::new(IVec3::new(160, 48, 128));
    let r = rigs::mine_cart(&mut l, 16, 16, 14, 8);
    l.settled();
    let mut p = Picture::strip(4);
    p.add(&l, &View::new(at(86.0, 22.0, 78.0), at(44.0, 0.0, 28.0), 50.0));
    l.use_it(r.bogies[0], Vec3::ZERO, Vec3::X).unwrap();
    let body = l.host_body(r.bogies[0]);
    for wait in [1.0, 1.4, 1.1] {
        l.run(wait);
        let m = l.bodies.center(body);
        p.add(&l, &View::new(m + Vec3::new(3.6, 2.2, 5.0), m, 50.0));
    }
    p
}

/// All of them at work on the smallest round planet.
fn planet() -> Picture {
    const SHAPE: PlanetShape = PlanetShape::TEST;
    let t = common::mats();
    let mut l = Lab::with(t.clone(), testkit::planet(&t, SHAPE, 5));
    let build: [(fn(&mut Lab), [f32; 2]); 5] = [
        (|l| drop(rigs::windmill(l, 40, 40)), [-6.0, -5.0]),
        (|l| drop(rigs::gate(l, 40, 40)), [1.5, 1.0]),
        (|l| drop(rigs::cart(l, 40, 40)), [-1.0, 5.5]),
        (|l| drop(rigs::crane(l, 40, 40)), [8.5, -6.0]),
        (|l| drop(rigs::mine_cart(l, 16, 16, 14, 8)), [-13.0, 7.0]),
    ];
    let mut used = Vec::new();
    for (f, [x, z]) in build {
        let mut from = Lab::new(IVec3::splat(128));
        f(&mut from);
        let s = from.m.copy(&from.w, &from.t, &from.bodies, IVec3::new(0, G, 0), IVec3::splat(128)).unwrap();
        let foot = testkit::ground_at(&l.w, &l.t, Vec3::new(x, 42.0, z));
        let p = l.act(|m, site, _| m.paste(site, &s, foot, true));
        match p {
            Ok(p) => used.extend(p.parts),
            Err(e) => println!("{}", e.text()),
        }
    }
    l.settled();
    l.wind = Vec3::new(0.0, 0.0, 9.0);
    for key in [":switch", ":axle", ":motor", ":winch", ":wheel_axle", ":bogie"] {
        let id = used.iter().copied().find(|&i| l.m.part(i).is_some_and(|p| p.key.ends_with(key)));
        let Some(id) = id else { continue };
        if let Err(e) = l.use_it(id, Vec3::new(1.5, 44.0, 9.0), Vec3::X) {
            println!("{key}: {}", e.text());
        }
    }
    let mut p = Picture::strip(2);
    l.run(1.6);
    let r = SHAPE.radius(SHAPE.natural_sea()) as f32;
    p.add(&l, &View::new(Vec3::new(4.0, r + 13.0, 31.0), Vec3::new(0.0, r + 1.0, 0.0), 60.0));
    l.run(1.5);
    p.add(&l, &View::new(Vec3::new(-24.0, r + 10.0, 22.0), Vec3::new(-1.0, r + 1.0, 0.0), 60.0));
    p
}
