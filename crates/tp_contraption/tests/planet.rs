//! The same machines on the round planet: on each side of it and over the seams.
mod common;
use common::{G, Lab, mats, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::testkit::{ground_at, mat};
use tp_core::*;

const SHAPE: PlanetShape = PlanetShape::TEST;
const FLOOR: i32 = 100;

/// A smooth ball of stone with grass on top.
fn ball() -> Lab {
    let t = mats();
    let mut w = VoxelGrid::planet(SHAPE);
    for f in 0..6 {
        w.fill_box(SHAPE.atlas(f, IVec3::ZERO), SHAPE.atlas(f, IVec3::new(SHAPE.face, FLOOR, SHAPE.face)), mat(&t, "stone"));
    }
    Lab::with(t, w)
}

/// Middles of all faces, places beside them, and places right at seams.
fn places() -> Vec<Vec3> {
    let mut all = Vec::new();
    for d in [Vec3::Y, Vec3::NEG_Y, Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
        let side = d.any_orthonormal_vector();
        all.push((d + side * 0.05).normalize());
        // The seam is at 45 degrees.
        all.push((d + side * 0.97).normalize());
    }
    all
}

fn stamp(build: fn(&mut Lab)) -> Stamp {
    let mut l = Lab::new(IVec3::new(128, 128, 128));
    build(&mut l);
    l.m.copy(&l.w, &l.t, &l.bodies, IVec3::new(0, G, 0), IVec3::splat(128)).unwrap()
}

fn paste(l: &mut Lab, s: &Stamp, up: Vec3) -> Result<Pasted, Refused> {
    let foot = ground_at(&l.w, &l.t, up * SHAPE.radius(FLOOR + 1) as f32);
    let r = l.act(|m, site, _| m.paste(site, s, foot, false));
    l.settled();
    r
}

fn find(l: &Lab, p: &Pasted, key: &str) -> PartId {
    *p.parts.iter().find(|&&i| l.m.part(i).unwrap().key.ends_with(key)).unwrap()
}

#[test]
fn a_gate_opens_and_shuts_on_every_side_of_the_planet() {
    let s = stamp(|l| drop(rigs::gate(l, 40, 40)));
    let mut done = 0;
    for up in places() {
        let mut l = ball();
        let p = match paste(&mut l, &s, up) {
            Ok(p) => p,
            Err(e) => panic!("{up}: {}", e.text()),
        };
        let before = l.w.hash();
        let k = find(&l, &p, "switch");
        let (at, out) = (l.m.part(k).unwrap().at, l.m.part(k).unwrap().out);
        let eye = at + out * 5.0;
        l.use_it(k, eye, -out).unwrap_or_else(|e| panic!("{up}: {}", e.text()));
        l.run(3.0);
        assert_eq!(l.bodies.len(), 2, "{up}");
        let h = find(&l, &p, "strong_hinge");
        let angle = l.m.angle_of(&l.bodies, h).unwrap();
        // Near the eight points voxels are slanted, and a wing meets its post earlier.
        assert!(angle.abs() > 0.9, "{up}: {angle}");
        assert!(!l.saw(|e| matches!(e, Event::LetGo { .. })));
        l.use_it(k, eye, -out).unwrap();
        l.run(4.0);
        assert_eq!((l.bodies.len(), l.w.hash() == before), (0, true), "{up}");
        done += 1;
    }
    println!("{done} places");
}

#[test]
fn a_windmill_turns_and_a_crane_lifts_on_the_planet() {
    let mill = stamp(|l| drop(rigs::windmill(l, 40, 40)));
    let crane = stamp(|l| drop(rigs::crane(l, 40, 40)));
    for up in [Vec3::new(0.05, 1.0, 0.03), Vec3::new(1.0, 0.1, -0.12), Vec3::new(0.1, 0.05, -1.0)] {
        let mut l = ball();
        let p = paste(&mut l, &mill, up.normalize()).expect("mill");
        let a = find(&l, &p, ":axle");
        l.wind = l.m.part(a).unwrap().out * 9.0;
        l.use_it(a, Vec3::ZERO, Vec3::X).expect("turns");
        l.run(6.0);
        let b = l.arm_body(a);
        let spin = l.bodies.velocity(b).1.length();
        println!("{up}: spin {spin:.2}");
        assert!(spin > 0.8);

        let mut l = ball();
        let p = paste(&mut l, &crane, up.normalize()).expect("crane");
        let (motor, winch) = (find(&l, &p, "motor"), find(&l, &p, "winch"));
        l.use_it(motor, Vec3::ZERO, Vec3::X).expect("motor");
        l.use_it(winch, Vec3::ZERO, Vec3::X).expect("winch");
        let hook = find(&l, &p, "clamp");
        let high = l.m.place_of(&l.bodies, hook).unwrap().length();
        l.run(2.5);
        let now = l.m.place_of(&l.bodies, hook).unwrap().length();
        println!("{up}: hook {:.2} m up", now - high);
        assert!(now > high + 1.0);
        l.run(3.0);
        assert!(!l.saw(|e| matches!(e, Event::LetGo { .. } | Event::RopeSnapped { .. })), "{:?}", l.events);
    }
}

#[test]
fn a_cart_drives_over_a_seam() {
    let s = stamp(|l| drop(rigs::cart(l, 40, 40)));
    let mut crossed = 0;
    for up in [Vec3::new(0.7, 1.0, 0.1), Vec3::new(1.0, 0.1, 0.75), Vec3::new(-0.8, 0.1, -1.0)] {
        let mut l = ball();
        let p = paste(&mut l, &s, up.normalize()).expect("cart");
        let w = find(&l, &p, "wheel_axle");
        let from = l.m.place_of(&l.bodies, w).unwrap();
        let face = |p: Vec3| p.abs().max_position();
        l.act(|m, s, n| m.start(s, w, None, n)).expect("rolls");
        let bed = l.host_body(w);
        l.m.set_cart_drive(Host::Body(bed), 1.0, 0.0);
        let (mut faces, mut low, mut high) = (std::collections::BTreeSet::new(), f32::MAX, 0.0f32);
        for i in 0..1500 {
            l.step();
            let c = l.bodies.center(bed);
            faces.insert(face(c));
            let lean = (l.bodies.pose(bed).1 * from.normalize()).dot(c.normalize());
            if i > 60 {
                low = low.min(c.length());
                high = high.max(c.length());
            }
            assert!(lean > 0.95, "{up}: it fell over after {i} steps");
        }
        let far = l.bodies.center(bed).distance(from);
        println!("{up}: {far:.1} m away, height {low:.2} to {high:.2}, faces {faces:?}");
        assert!(far > 15.0 && high - low < 0.7);
        crossed += (faces.len() > 1) as u32;
    }
    assert!(crossed > 0, "none has crossed a seam");
}

#[test]
fn rails_run_round_on_the_planet_and_over_a_seam() {
    let s = stamp(|l| drop(rigs::mine_cart(l, 16, 16, 14, 8)));
    for up in [Vec3::new(0.05, 1.0, 0.03), Vec3::new(1.0, 0.1, 0.9)] {
        let mut l = ball();
        let p = paste(&mut l, &s, up.normalize()).expect("rails");
        let joints = l.m.rail_joints(&l.w);
        assert!(joints.values().all(|&n| n == 2), "a closed round: {joints:?}");
        let b = find(&l, &p, "bogie");
        l.use_it(b, Vec3::ZERO, l.m.part(b).unwrap().axis).expect("drives");
        let from = l.m.place_of(&l.bodies, b).unwrap();
        let (mut rounds, mut away) = (0, false);
        for _ in 0..1800 {
            l.step();
            let Some(now) = l.m.place_of(&l.bodies, b) else { break };
            let d = now.distance(from);
            if d > 6.0 {
                away = true;
            } else if d < 1.0 && away {
                away = false;
                rounds += 1;
            }
        }
        println!("{up}: {rounds} rounds");
        assert!(!l.saw(|e| matches!(e, Event::Derailed { .. })));
        assert!(rounds >= 2);
    }
}
