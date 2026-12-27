//! Each contraption of the design works: gate, windmill, crane, wrecking ball, carts.
mod common;
use common::{G, Lab, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::VOXEL_M;

fn m(x: i32) -> f32 {
    x as f32 * VOXEL_M
}

#[test]
fn a_gate_opens_away_from_the_player_and_shuts_to_the_same_voxels() {
    let mut l = Lab::new(IVec3::new(128, 64, 128));
    let g = rigs::gate(&mut l, 40, 60);
    l.settled();
    let before = l.w.hash();
    // The player stands in front (+z) and uses the switch: both wings go to -z.
    let eye = Vec3::new(m(52), m(G + 6), m(75));
    l.use_it(g.switch, eye, Vec3::NEG_Z).expect("starts");
    assert_eq!(l.bodies.len(), 2, "two wings");
    l.run(4.0);
    for h in [g.hinges[0], g.hinges[1]] {
        let b = l.arm_body(h);
        let c = l.bodies.center(b);
        let angle = l.m.angle_of(&l.bodies, h).unwrap();
        println!("wing at {c}, angle {:.0} degrees, room {:?}", angle.to_degrees(), l.m.part(h).unwrap().room);
        assert!(c.z < m(60) - 0.3, "the wing goes away from the player");
        assert!(angle.abs() > 1.4, "it opens wide");
    }
    // Free way through the middle.
    let ray = l.bodies.raycast(&l.t, Vec3::new(m(52), m(G + 6), m(70)), Vec3::NEG_Z, 6.0);
    assert!(ray.is_none(), "the way is free: {ray:?}");
    l.use_it(g.switch, eye, Vec3::NEG_Z).expect("shuts");
    l.run(5.0);
    assert_eq!(l.bodies.len(), 0, "it is ground again");
    assert_eq!(l.w.hash(), before, "each voxel is back at its place");
    assert!(!l.saw(|e| matches!(e, Event::LetGo { .. } | Event::Broke { .. })), "{:?}", l.events);
}

#[test]
fn a_windmill_turns_in_the_wind_and_stops_without() {
    let mut l = Lab::new(IVec3::new(128, 128, 128));
    let w = rigs::windmill(&mut l, 50, 50);
    l.settled();
    let before = l.w.hash();
    l.use_it(w.axle, Vec3::ZERO, Vec3::Z).expect("starts");
    let b = l.arm_body(w.axle);
    l.run(2.0);
    let calm = l.bodies.velocity(b).1.length();
    l.wind = Vec3::new(2.0, 0.0, -9.0);
    l.run(20.0);
    let windy = l.bodies.velocity(b).1.length();
    println!("spin without wind {calm:.3}, with wind {windy:.3} rad/s, mass {:.0} kg", l.bodies.mass(b));
    assert!(calm < 0.02 && windy > 0.6);
    // Parking turns it back to where it was built.
    l.act(|m, s, n| m.park(s, w.axle, n)).expect("comes home");
    l.wind = Vec3::ZERO;
    l.run(12.0);
    assert_eq!(l.bodies.len(), 0);
    assert_eq!(l.w.hash(), before);
}

#[test]
fn a_crane_lifts_a_crate_and_puts_it_down_elsewhere() {
    let mut l = Lab::new(IVec3::new(192, 96, 192));
    let c = rigs::crane(&mut l, 90, 90);
    l.settled();
    let eye = Vec3::ZERO;
    let crate_was = l.w.get(IVec3::new(115, G + 2, 92));
    assert_eq!(crate_was, l.mat("planks"));
    // Rope down until the clamp touches the crate.
    l.use_it(c.motor, eye, Vec3::X).expect("the jib gets free");
    l.m.set_drive(c.motor, 0.0);
    l.use_it(c.winch, eye, Vec3::X).expect("winch");
    l.m.set_drive(c.winch, -1.0);
    l.run(0.7);
    l.m.set_drive(c.winch, 0.0);
    l.run(1.5);
    println!("hook at {}", l.m.place_of(&l.bodies, c.clamp).unwrap());
    l.use_it(c.clamp, eye, Vec3::X).expect("grabs");
    l.m.set_drive(c.winch, 1.0);
    l.run(3.0);
    l.m.set_drive(c.winch, 0.0);
    let load = l.arm_body(c.clamp);
    let high = l.bodies.center(load);
    println!("crate of {:.0} kg at {high}, rope {:.0} N", l.bodies.mass(load), l.m.rope(c.rope).unwrap().load);
    assert!(high.y > m(G + 3) + 2.0, "it hangs in the air");
    // A quarter turn.
    l.m.set_drive(c.motor, 1.0);
    l.run(2.6);
    l.m.set_drive(c.motor, 0.0);
    l.run(5.0);
    let there = l.bodies.center(load);
    println!("then at {there}");
    assert!(there.distance(high) > 4.0, "the crane has turned");
    l.m.set_drive(c.winch, -1.0);
    l.run(4.5);
    l.m.set_drive(c.winch, 0.0);
    l.run(1.0);
    let there = l.bodies.center(load);
    l.use_it(c.clamp, eye, Vec3::X).expect("lets go");
    l.m.set_drive(c.winch, 1.0);
    l.run(5.0);
    let ground = l.w.get(IVec3::new((there.x / 0.25) as i32, G + 1, (there.z / 0.25) as i32));
    println!("on the ground there: {ground:?}, bodies {}", l.bodies.len());
    assert!(!l.bodies.contains(load), "the crate is ground again");
    assert!(l.t.is_solid(ground));
}

#[test]
fn a_wrecking_ball_breaks_a_wall() {
    let mut l = Lab::new(IVec3::new(128, 96, 128));
    let b = rigs::wrecking_ball(&mut l, 40, 60);
    l.fill([69, 0, 50], [3, 20, 21], "brick");
    l.settled();
    let solid = |l: &Lab| {
        let mut n = 0;
        for y in 0..20 {
            for z in 50..71 {
                n += (l.w.get(IVec3::new(70, G + y, z)) == l.mat("brick")) as u32;
            }
        }
        n
    };
    let before = solid(&l);
    l.use_it(b.clamp, Vec3::ZERO, Vec3::X).expect("lets go");
    assert!(l.saw(|e| matches!(e, Event::LetGo { .. })));
    let mut fastest = 0.0f32;
    let mut loads = 0.0f32;
    for _ in 0..360 {
        l.step();
        if let Some(r) = l.m.rope(b.ropes[0]) {
            loads = loads.max(r.load);
            if let Host::Body(x) = r.ends[1].spot.host {
                fastest = fastest.max(l.bodies.velocity(x).0.length());
            }
        }
    }
    let after = solid(&l);
    println!("ball up to {fastest:.1} m/s, rope up to {loads:.0} N, wall {before} -> {after}, crushed {}", l.crushed);
    assert!(fastest > 3.0);
    assert!(after < before - 10, "the wall has a hole");
    assert_eq!(l.m.ropes().count(), 2, "both ropes hold");
}

#[test]
fn a_cart_rolls_drives_and_climbs_a_step() {
    let mut l = Lab::new(IVec3::new(320, 48, 96));
    let c = rigs::cart(&mut l, 20, 40);
    // A step of one voxel, and a ramp.
    l.fill([100, 0, 20], [220, 1, 60], "stone");
    for i in 0..6 {
        l.fill([140 + i * 6, 1 + i, 20], [180 - i * 6, 1, 60], "stone");
    }
    l.settled();
    l.use_it(c.wheels[0], Vec3::ZERO, Vec3::X).expect("starts");
    let b = l.host_body(c.wheels[0]);
    assert_eq!(l.bodies.len(), 5, "a bed and four wheels");
    let from = l.bodies.center(b);
    let (mut shake, mut last) = (0.0f32, l.bodies.velocity(b).0.y);
    for i in 0..600 {
        l.step();
        let v = l.bodies.velocity(b).0;
        if i > 60 && l.bodies.center(b).x < m(80) {
            shake = shake.max((v.y - last).abs() * 60.0);
        }
        last = v.y;
        if i % 60 == 0 {
            let (p, r) = l.bodies.pose(b);
            println!("{:4.1} s at {:6.2} {:5.2} {:5.2} speed {:5.2} lean {:.2}", i as f32 / 60.0, p.x, p.y, p.z, v.length(), (r * Vec3::Y).y);
        }
    }
    let to = l.bodies.center(b);
    println!("way {:.1} m, up {:.2} m, shake {shake:.1} m/s²", to.x - from.x, to.y - from.y);
    assert!(to.x - from.x > 25.0, "it drives");
    assert!(to.y - from.y > 1.0, "it climbs");
    assert_eq!(l.m.parts().count(), 4);
}

#[test]
fn a_mine_cart_runs_round_the_rails() {
    let mut l = Lab::new(IVec3::new(160, 48, 128));
    let r = rigs::mine_cart(&mut l, 16, 16, 14, 8);
    l.settled();
    let joints = l.m.rail_joints(&l.w);
    assert_eq!(joints.len(), r.rails.len());
    assert!(joints.values().all(|&n| n == 2), "a closed round: {joints:?}");
    l.use_it(r.bogies[0], Vec3::ZERO, Vec3::X).expect("starts");

    let b = l.host_body(r.bogies[0]);
    let start = l.bodies.center(b);
    let (mut far, mut rounds, mut out) = (0.0f32, 0, false);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for i in 0..60 * 30 {
        l.step();
        let c = l.bodies.center(b);
        far = far.max(c.distance(start));
        (low, high) = (low.min(c.y), high.max(c.y));
        let near = c.distance(start) < 1.0;
        if near && out {
            rounds += 1;
        }
        out = !near;
        if i % 120 == 0 {
            let v = l.bodies.velocity(b).0.length();
            println!("{:4.1} s at {:6.2} {:5.2} {:6.2} speed {v:.2}", i as f32 / 60.0, c.x, c.y, c.z);
        }
    }
    println!("far {far:.1} m, height {low:.2} to {high:.2}, rounds {rounds}, events {:?}", l.events);
    assert!(rounds >= 2 && high - low > 1.2);
    assert!(!l.saw(|e| matches!(e, Event::Derailed { .. })));
}
