//! Saving in the middle of motion and going on after loading; and the parts of one body.
mod common;
use common::{Lab, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::*;
use tp_physics::Bodies;

/// Writes the machines as bytes, reads them back, and builds all bodies new with other numbers.
fn save_and_load(l: &mut Lab) {
    let bytes = postcard::to_stdvec(&l.m).unwrap();
    let mut back: Machines = postcard::from_bytes(&bytes).unwrap();
    back.set_defs(common::parts(&l.t));
    let mut bodies = Bodies::new(Caps::DESKTOP);
    // One more body first, so that the numbers are not the same by luck.
    let g = testkit::block(IVec3::splat(3), l.mat("stone"));
    let p = Piece { grid: g, origin: IVec3::ZERO, burning: vec![], cause: Cause::Cut };
    let extra = bodies.add_at(&l.t, p, Vec3::new(2.0, 14.0, 2.0), glam::Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO);
    let mut new = std::collections::BTreeMap::new();
    for id in l.bodies.ids().collect::<Vec<_>>() {
        let ((pos, rot), (vel, spin)) = (l.bodies.pose(id), l.bodies.velocity(id));
        let piece = l.bodies.piece(id).unwrap().clone();
        new.insert(id, bodies.add_at(&l.t, piece, pos, rot, vel, spin).unwrap());
    }
    bodies.remove(extra.unwrap());
    back.renumber(|b| new.get(&b).copied());
    println!("{} bytes", bytes.len());
    l.bodies = bodies;
    l.m = back;
}

#[test]
fn a_gate_that_is_half_open_goes_on_after_loading() {
    let mut l = Lab::new(IVec3::new(96, 64, 96));
    let g = rigs::gate(&mut l, 30, 40);
    l.settled();
    let before = l.w.hash();
    let eye = Vec3::new(10.0, 6.0, 18.0);
    l.use_it(g.switch, eye, Vec3::NEG_Z).unwrap();
    l.run(0.7);
    let half = l.m.angle_of(&l.bodies, g.hinges[0]).unwrap();
    save_and_load(&mut l);
    l.step();
    let now = l.m.angle_of(&l.bodies, g.hinges[0]).unwrap();
    println!("angle {half:.3}, after loading {now:.3}");
    assert!((now - half).abs() < 0.05);
    l.run(2.5);
    assert!(l.m.angle_of(&l.bodies, g.hinges[0]).unwrap().abs() > 1.2);
    save_and_load(&mut l);
    l.use_it(g.switch, eye, Vec3::NEG_Z).unwrap();
    l.run(4.0);
    assert_eq!((l.bodies.len(), l.w.hash()), (0, before));
}

#[test]
fn a_crane_with_its_load_and_a_train_go_on_after_loading() {
    let mut l = Lab::new(IVec3::new(192, 96, 192));
    let c = rigs::crane(&mut l, 90, 90);
    let r = rigs::mine_cart(&mut l, 16, 16, 14, 8);
    l.settled();
    let eye = Vec3::ZERO;
    l.use_it(r.bogies[0], eye, Vec3::X).unwrap();
    l.use_it(c.motor, eye, Vec3::X).unwrap();
    l.m.set_drive(c.motor, 0.0);
    l.use_it(c.winch, eye, Vec3::X).unwrap();
    l.m.set_drive(c.winch, -1.0);
    l.run(0.7);
    l.m.set_drive(c.winch, 0.0);
    l.run(1.5);
    l.use_it(c.clamp, eye, Vec3::X).unwrap();
    l.m.set_drive(c.winch, 1.0);
    l.run(2.0);
    l.m.set_drive(c.winch, 0.0);
    l.run(1.0);
    let load = l.bodies.center(l.arm_body(c.clamp));
    l.events.clear();
    save_and_load(&mut l);
    l.run(3.0);
    let now = l.bodies.center(l.arm_body(c.clamp));
    println!("load at {load}, 3 s after loading at {now}");
    assert!(now.distance(load) < 0.6, "it hangs where it hung");
    assert!(!l.saw(|e| matches!(e, Event::LetGo { .. } | Event::RopeSnapped { .. } | Event::Derailed { .. })), "{:?}", l.events);
    let b = l.host_body(r.bogies[0]);
    assert!(l.bodies.velocity(b).0.length() > 3.0, "the train runs on");
}

#[test]
fn a_body_that_is_not_in_the_save_takes_its_joints_along() {
    let mut l = Lab::new(IVec3::new(160, 96, 160));
    let w = rigs::windmill(&mut l, 60, 60);
    l.settled();
    l.use_it(w.axle, Vec3::ZERO, Vec3::Z).unwrap();
    l.run(0.5);
    l.bodies = Bodies::new(Caps::DESKTOP);
    l.m.renumber(|_| None);
    l.run(0.5);
    assert!(l.m.part(w.axle).unwrap().arm.is_none());
    assert!(l.m.body_numbers().is_empty());
}

#[test]
fn many_machines_cost_little() {
    // 8 mills, 8 gates and 8 carts: 24 machines, and all bodies that the caps allow.
    let mut l = Lab::new(IVec3::new(512, 96, 256));
    let mut mills = Vec::new();
    for i in 0..8 {
        mills.push(rigs::windmill(&mut l, 10 + i * 40, 10).axle);
    }
    for i in 0..4 {
        let g = rigs::gate(&mut l, 20 + i * 40, 100);
        mills.push(g.switch);
        mills.push(rigs::cart(&mut l, 20 + i * 50, 160).wheels[0]);
    }
    l.settled();
    l.wind = Vec3::new(0.0, 0.0, 9.0);
    for id in mills {
        if let Err(e) = l.use_it(id, Vec3::ZERO, Vec3::X) {
            println!("{}", e.text());
        }
    }
    l.run(1.0);
    (l.slowest, l.total) = Default::default();
    let start = std::time::Instant::now();
    l.run(5.0);
    println!(
        "{} bodies: Machines::step {:.0} us on average, slowest {} us; the whole step {:.0} us",
        l.bodies.len(),
        l.total.as_secs_f64() * 1e6 / 300.0,
        l.slowest.as_micros(),
        start.elapsed().as_secs_f64() * 1e6 / 300.0
    );
    assert!(l.bodies.len() >= 30);
    // A budget with much room: the test computer is shared.
    assert!(l.total.as_secs_f64() / 300.0 < 0.003);
}
