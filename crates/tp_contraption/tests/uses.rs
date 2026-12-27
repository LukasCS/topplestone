//! What the player can build and use, and what the game tells him when it cannot work.
mod common;
use common::{G, Lab, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::*;

fn m(x: i32) -> f32 {
    x as f32 * VOXEL_M
}

fn start(l: &mut Lab, id: PartId) -> Result<(), Refused> {
    l.act(|m, s, n| m.start(s, id, None, n))
}

#[test]
fn a_door_that_touches_floor_and_frame_opens_too() {
    let mut l = Lab::new(IVec3::new(96, 64, 96));
    // A wall of stone with a hole that the door fills completely.
    l.fill([20, 0, 40], [24, 14, 2], "stone");
    l.dig([28, 0, 40], [6, 9, 2]);
    let h = l.part("hinge", [27, 5, 41], IVec3::X, Vec3::Z, false);
    l.fill([29, 0, 41], [5, 9, 1], "planks");
    l.fill([31, 4, 42], [1, 1, 1], "iron");
    l.settled();
    let before = l.w.hash();
    let eye = Vec3::new(m(30), m(G + 6), m(60));
    l.use_it(h, eye, Vec3::NEG_Z).expect("opens");
    let b = l.arm_body(h);
    println!("{} voxels move, {:?}", l.bodies.piece(b).unwrap().grid.solid_count(), l.m.part(h).unwrap().room);
    l.run(3.0);
    let angle = l.m.angle_of(&l.bodies, h).unwrap();
    println!("angle {:.0}", angle.to_degrees());
    assert!(angle.abs() > 1.2);
    l.use_it(h, eye, Vec3::NEG_Z).unwrap();
    l.run(4.0);
    assert_eq!(l.bodies.len(), 0);
    assert_eq!(l.w.hash(), before, "also the voxels that were put away are back");
}

#[test]
fn a_trapdoor_and_a_drawbridge() {
    let mut l = Lab::new(IVec3::new(128, 96, 96));
    // Trapdoor: a hinge with a lying axis on the edge of a shaft.
    l.fill([20, 10, 20], [2, 2, 12], "stone");
    l.fill([20, 0, 20], [2, 10, 2], "stone");
    let h = l.part("strong_hinge", [21, 10, 26], IVec3::X, Vec3::Z, true);
    l.fill([23, 10, 22], [8, 1, 9], "planks");
    l.settled();
    start(&mut l, h).expect("trapdoor");
    let b = l.arm_body(h);
    // Without a goal the motor of the hinge holds it shut.
    l.run(0.2);
    let eye = l.bodies.center(b) + Vec3::Y * 3.0;
    l.use_it(h, eye, Vec3::NEG_Y).unwrap();
    l.run(3.0);
    let angle = l.m.angle_of(&l.bodies, h).unwrap();
    let c = l.bodies.center(b);
    println!("trapdoor {:.0} degrees, middle at {c}", angle.to_degrees());
    assert!(angle.abs() > 1.0 && c.y < m(G + 10), "it opens downward, away from the player");

    // Drawbridge: a hinge at its foot, a rope to a winch in the tower above.
    let mut l = Lab::new(IVec3::new(128, 96, 96));
    l.fill([20, 0, 30], [4, 24, 12], "stone");
    let h = l.part("strong_hinge", [23, 2, 36], IVec3::X, Vec3::Z, true);
    l.fill([25, 2, 32], [16, 1, 9], "planks");
    l.fill([25, 2, 32], [16, 1, 1], "oak_log");
    l.fill([25, 2, 40], [16, 1, 1], "oak_log");
    l.fill([44, 0, 30], [6, 2, 12], "stone");
    l.fill([41, 0, 32], [3, 3, 9], "stone");
    let w = l.part("winch", [23, 20, 36], IVec3::X, Vec3::Z, false);
    l.rope([25, 20, 36], IVec3::X, [39, 2, 36], IVec3::Y, None);
    l.dig([41, 0, 32], [9, 3, 9]);
    l.settled();
    l.use_it(w, Vec3::ZERO, Vec3::X).expect("the winch lifts the bridge");
    let b = l.arm_body(h);
    let low = l.bodies.center(b).y;
    l.run(3.0);
    let high = l.bodies.center(b).y;
    println!("bridge from {low:.2} to {high:.2}, angle {:.2}, rope {:?}", l.m.angle_of(&l.bodies, h).unwrap(), l.m.ropes().map(|r| (r.1.length, r.1.load)).collect::<Vec<_>>());
    assert!(high > low + 0.8, "the bridge goes up");
}

#[test]
fn the_game_says_why_something_does_not_move() {
    let mut l = Lab::new(IVec3::new(256, 64, 96));
    l.fill([10, 0, 10], [4, 12, 4], "stone");
    let h = l.part("hinge", [13, 5, 11], IVec3::X, Vec3::Z, false);
    l.settled();
    assert_eq!(start(&mut l, h), Err(Refused::Nothing));
    // A stone arm that is part of a stone wall which stands on the ground.
    l.fill([15, 5, 11], [6, 2, 1], "stone");
    l.fill([21, -2, 8], [3, 14, 8], "stone");
    let r = start(&mut l, h);
    let Err(Refused::Held(way)) = &r else { panic!("{r:?}") };
    println!("held by {} voxels, from {} to {}", way.len(), way[0], way[way.len() - 1]);
    assert!(way.len() > 6 && way[way.len() - 1].y < G, "the way ends in the ground");
    assert!(way.windows(2).all(|w| (w[0] - w[1]).abs().element_sum() == 1), "without gaps");
    assert_eq!(l.bodies.len(), 0);

    // Longer than 32 m.
    l.fill([10, 0, 40], [4, 12, 4], "stone");
    let h = l.part("hinge", [13, 5, 41], IVec3::X, Vec3::Z, false);
    l.fill([15, 5, 41], [140, 2, 1], "oak_log");
    assert_eq!(start(&mut l, h), Err(Refused::TooBig));

    // Two halves of a gate that touch each other.
    l.fill([10, 0, 60], [4, 12, 4], "stone");
    l.fill([30, 0, 60], [4, 12, 4], "stone");
    let a = l.part("hinge", [13, 5, 61], IVec3::X, Vec3::Z, false);
    l.part("hinge", [30, 5, 61], IVec3::NEG_X, Vec3::Z, false);
    l.fill([15, 2, 61], [14, 8, 1], "planks");
    let r = start(&mut l, a);
    assert!(matches!(r, Err(Refused::Crossed(_))), "{r:?}");

    // A lid in a tight box has no room to open.
    let texts: Vec<&str> = [
        Refused::Nothing,
        Refused::Held(vec![]),
        Refused::TooBig,
        Refused::Crossed(vec![]),
        Refused::Tight,
        Refused::TooMany,
        Refused::NoRoom(vec![]),
        Refused::Already,
        Refused::Unknown,
    ]
    .iter()
    .map(|r| r.text())
    .collect();
    assert!(texts.iter().all(|t| t.ends_with('.') && t.len() < 90));
}

#[test]
fn a_box_decides_what_moves() {
    let mut l = Lab::new(IVec3::new(96, 64, 96));
    l.fill([10, 0, 10], [4, 12, 4], "stone");
    let h = l.part("hinge", [13, 5, 11], IVec3::X, Vec3::Z, false);
    // All of the same stone, and it touches the ground.
    l.fill([15, 0, 11], [8, 9, 1], "stone");
    l.settled();
    let lo = IVec3::new(15, G + 1, 11);
    l.act(|m, s, n| m.start(s, h, Some((lo, IVec3::new(23, G + 9, 12))), n)).expect("with a box");
    let b = l.arm_body(h);
    let n = l.bodies.piece(b).unwrap().grid.solid_count();
    println!("{n} voxels");
    assert!((48..=64).contains(&n));
}

#[test]
fn a_cart_steers_and_parks_where_it_stands() {
    let mut l = Lab::new(IVec3::new(256, 48, 256));
    let c = rigs::cart(&mut l, 60, 120);
    l.settled();
    start(&mut l, c.wheels[0]).unwrap();
    let bed = l.host_body(c.wheels[0]);
    let count: u32 = l.bodies.ids().map(|b| l.bodies.piece(b).unwrap().grid.solid_count()).sum();
    let from = l.bodies.pose(bed).1;
    l.m.set_cart_drive(Host::Body(bed), 0.5, 0.8);
    let mut turned = 0.0f32;
    let mut steps = 0;
    while turned < 1.5 && steps < 1200 {
        l.step();
        turned = (from.inverse() * l.bodies.pose(bed).1).to_scaled_axis().length();
        steps += 1;
    }
    println!("turned {:.0} degrees in {:.1} s, at {}", turned.to_degrees(), steps as f32 / 60.0, l.bodies.center(bed));
    assert!(turned >= 1.5, "it steers");
    l.m.set_cart_drive(Host::Body(bed), 0.0, 0.0);
    l.run(5.0);
    let speed = l.bodies.velocity(bed).0.length();
    let before = l.bodies.center(bed);
    l.run(1.0);
    assert!(l.bodies.center(bed).distance(before) < 0.01, "it stands, {speed} m/s");
    let at = l.bodies.center(bed);
    l.act(|m, s, n| m.park(s, c.wheels[0], n)).expect("parks");
    assert_eq!(l.bodies.len(), 0);
    l.run(1.0);
    assert_eq!(l.bodies.len(), 0, "nothing of it falls");
    assert_eq!(l.m.parts().count(), 4, "it still has its axles");
    let mut ground = 0;
    let v = (at / VOXEL_M).as_ivec3();
    for y in 0..14 {
        for z in -20..20 {
            for x in -20..20 {
                let at = IVec3::new(v.x + x, G + y, v.z + z);
                ground += l.t.is_solid(l.w.get(at)) as u32;
            }
        }
    }
    assert_eq!(ground, count, "each voxel is there, only turned");
    // And it drives again.
    l.use_it(c.wheels[1], Vec3::ZERO, Vec3::Z).expect("starts again");
    l.run(3.0);
    let b = l.host_body(c.wheels[1]);
    println!("now at {} speed {}", l.bodies.center(b), l.bodies.velocity(b).0);
    assert!(l.bodies.velocity(b).0.length() > 1.5);
}

#[test]
fn a_windmill_drives_a_winch_with_a_wire() {
    let mut l = Lab::new(IVec3::new(160, 96, 160));
    let mill = rigs::windmill(&mut l, 50, 50);
    l.fill([90, 0, 60], [2, 24, 2], "stone");
    l.fill([90, 24, 60], [14, 2, 2], "iron");
    let w = l.part("winch", [100, 24, 60], IVec3::NEG_Y, Vec3::X, false);
    l.fill([99, 2, 59], [4, 4, 4], "planks");
    let r = l.rope([100, 22, 60], IVec3::NEG_Y, [100, 5, 60], IVec3::Y, None);
    assert!(l.m.wire(mill.axle, w));
    l.settled();
    l.use_it(mill.axle, Vec3::ZERO, Vec3::Z).unwrap();
    l.act(|m, s, n| m.start(s, r, None, n)).unwrap();
    let long = l.m.rope(r).unwrap().length;
    l.run(1.0);
    assert!((l.m.rope(r).unwrap().length - long).abs() < 0.01, "no wind, no work");
    l.wind = Vec3::new(0.0, 0.0, 10.0);
    l.run(8.0);
    let now = l.m.rope(r).unwrap().length;
    println!("rope {long:.2} -> {now:.2} m");
    assert!((now - long).abs() > 1.0);
}

#[test]
fn placing_shows_first_and_refuses_what_is_not_free() {
    let mut l = Lab::new(IVec3::new(64, 64, 64));
    l.fill([20, 0, 20], [4, 8, 4], "stone");
    let fit = |l: &Lab, key: &str, on: [i32; 3], n| {
        l.m.fit(&l.w, &l.t, key, IVec3::from(on) + IVec3::Y * G, n, Vec3::X, false)
    };
    let f = fit(&l, "contraptions:hinge", [23, 4, 21], IVec3::X).unwrap();
    assert!(f.free && f.cells.len() == 2);
    assert_eq!((f.out, f.axis), (Vec3::X, Vec3::Y));
    assert_eq!(f.at, Vec3::new(m(25), m(G + 5), m(21) + 0.125));
    assert!(fit(&l, "contraptions:rail", [23, 4, 21], IVec3::X).is_none(), "rails lie on top");
    assert!(fit(&l, "contraptions:nothing", [23, 4, 21], IVec3::X).is_none());
    l.fill([24, 5, 21], [1, 1, 1], "stone");
    let f = fit(&l, "contraptions:hinge", [23, 4, 21], IVec3::X).unwrap();
    assert!(!f.free);
    l.act(|m, s, _| assert!(m.place(s, &f).is_none()));
    // Every part of the pack can be placed on the ground or on a wall.
    let keys: Vec<String> = l.m.defs().all.iter().map(|d| d.key.clone()).collect();
    assert_eq!(keys.len(), 10);
    for (i, k) in keys.iter().enumerate() {
        l.fill([4 + i as i32 * 6 - 4, 0, 40], [4, 1, 4], "stone");
        let f = l.m.fit(&l.w, &l.t, k, IVec3::new(1 + i as i32 * 6, G, 41), IVec3::Y, Vec3::X, false).unwrap();
        assert!(f.free, "{k}");
        l.act(|m, s, _| assert!(m.place(s, &f).is_some()));
    }
    // A mistake in a file names the line, and the other parts still work.
    let text = "[[part]]\nkey = \"a\"\nname = \"A\"\nkind = \"hinge\"\nsize = [1, 2, 1]\nmats = [\"iron\"]\n\n[[part]]\nkey = \"b\"\nname = \"B\"\nkind = \"hinge\"\nsize = [1, 2, 1]\nmats = [\"cheese\"]\n";
    let mut p = Parts::default();
    let bad = p.read("mine", "mine/machines/parts.machine", text, &l.t);
    println!("{}", bad[0]);
    assert_eq!((bad.len(), bad[0].line, p.all.len()), (1, 8, 1));
    assert!(p.get("mine:a").is_some());
}

#[test]
fn more_machines_than_allowed_are_refused_and_nothing_is_lost() {
    let mut l = Lab::new(IVec3::new(400, 48, 128));
    let mut doors = Vec::new();
    for i in 0..45 {
        let (x, z) = (4 + i % 15 * 25, 10 + i / 15 * 30);
        l.fill([x, 0, z], [2, 10, 2], "stone");
        doors.push(l.part("hinge", [x + 1, 4, z], IVec3::X, Vec3::Z, false));
        l.fill([x + 3, 2, z], [6, 6, 1], "planks");
    }
    l.settled();
    let mut refused = 0;
    for &d in &doors {
        let before = l.w.hash();
        match start(&mut l, d) {
            Ok(()) => {}
            Err(Refused::TooMany) => {
                refused += 1;
                assert_eq!(l.w.hash(), before, "a refused door stays as it is");
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    println!("{} doors move, {refused} refused", l.bodies.len());
    assert_eq!((l.bodies.len(), refused), (40, 5));
}
