//! Everything can be broken, also while it moves, and nothing is left hanging.
mod common;
use common::{G, Lab, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::*;

fn m(x: i32) -> f32 {
    x as f32 * VOXEL_M
}

/// Every part and rope is in a grid that exists, and every joint too.
fn check(l: &Lab) {
    let there = |h: Host| match h {
        Host::World => true,
        Host::Body(b) => l.bodies.contains(b),
    };
    for (id, p) in l.m.parts() {
        assert!(there(p.host), "{id:?} {} is on a body that is gone", p.key);
        assert!(p.at.is_finite() && !p.cells.is_empty());
        if let Some(a) = &p.arm {
            assert!(there(a.host) && a.host != p.host, "{id:?} {} holds a body that is gone", p.key);
        }
    }
    for (id, r) in l.m.ropes() {
        assert!(r.ends.iter().all(|e| there(e.spot.host)), "rope {id:?}");
    }
    for (j, _) in l.bodies.joints() {
        assert!(l.bodies.joint_state(j).is_some());
    }
}

#[test]
fn a_broken_hinge_drops_the_wing() {
    let mut l = Lab::new(IVec3::new(128, 64, 128));
    let g = rigs::gate(&mut l, 40, 60);
    l.settled();
    l.use_it(g.hinges[0], Vec3::new(m(52), m(G), m(80)), Vec3::NEG_Z).unwrap();
    l.run(2.0);
    assert_eq!(l.bodies.len(), 1);
    // One of two hinges: it still hangs.
    let hinge = |l: &Lab, i: usize| l.m.part(g.hinges[i]).unwrap().cells.clone();
    let cells = hinge(&l, 0);
    for (v, _) in cells {
        l.dig([v.x, v.y - G, v.z], [1, 1, 1]);
    }
    l.run(1.0);
    check(&l);
    assert!(l.m.part(g.hinges[0]).is_none(), "the hinge is broken");
    assert_eq!(l.bodies.len(), 1, "the other one holds");
    assert!(l.saw(|e| matches!(e, Event::Broke { .. })));
    let cells = hinge(&l, 2);
    for (v, _) in cells {
        l.dig([v.x, v.y - G, v.z], [1, 1, 1]);
    }
    l.run(6.0);
    check(&l);
    assert_eq!(l.bodies.len(), 0, "the wing lies on the ground and is ground");
}

#[test]
fn a_mill_without_its_foot_falls_with_everything_on_it() {
    let mut l = Lab::new(IVec3::new(160, 128, 160));
    let w = rigs::windmill(&mut l, 60, 60);
    l.settled();
    l.wind = Vec3::new(0.0, 0.0, 9.0);
    l.use_it(w.axle, Vec3::ZERO, Vec3::Z).unwrap();
    l.run(3.0);
    l.dig([60, 0, 64], [14, 7, 12]);
    let mut seen = 0;
    for _ in 0..900 {
        l.step();
        check(&l);
        seen = seen.max(l.bodies.len());
    }
    println!("up to {seen} bodies, then {}, parts {}, crushed {}", l.bodies.len(), l.m.parts().count(), l.crushed);
    assert!(seen >= 2, "tower and sails");
}

#[test]
fn a_cut_rope_drops_the_crate_and_fire_burns_it() {
    for fire in [false, true] {
        let mut l = Lab::new(IVec3::new(64, 64, 64));
        l.fill([10, 0, 30], [2, 30, 2], "stone");
        l.fill([10, 30, 30], [20, 2, 2], "iron");
        l.fill([25, 12, 29], [4, 4, 4], "planks");
        let r = l.rope([27, 30, 31], IVec3::NEG_Y, [27, 15, 31], IVec3::Y, None);
        l.settled();
        l.act(|m, s, n| m.start(s, r, None, n)).unwrap();
        l.run(2.0);
        let Host::Body(b) = l.m.rope(r).unwrap().ends[1].spot.host else { panic!("not free") };
        let hangs = l.bodies.center(b).y;
        let load = l.m.rope(r).unwrap().load;
        let weight = l.bodies.mass(b) * 9.81;
        println!("load {load:.0} N, weight {weight:.0} N");
        assert!((load - weight).abs() < weight * 0.1, "the load of a hanging rope is its weight");
        if fire {
            for i in 0..200 {
                let lit = l.m.ropes().count() == 1;
                assert!(lit || i > 110, "it takes two seconds");
                l.act(|m, s, n| m.burn(s.bodies, &|p| p.y > hangs + 1.5, 1.0 / 60.0, Vec3::NEG_Y, n));
                l.step();
            }
        } else {
            let from = Vec3::new(m(27) + 0.1, m(G + 24), m(50));
            let hit = l.m.rope_on_ray(&l.bodies, from, Vec3::NEG_Z, 10.0, Vec3::NEG_Y);
            assert_eq!(hit.map(|h| h.0), Some(r));
            assert!(l.m.rope_on_ray(&l.bodies, from + Vec3::X, Vec3::NEG_Z, 10.0, Vec3::NEG_Y).is_none());
            l.act(|m, s, n| m.cut(s.bodies, r, n));
        }
        assert_eq!(l.m.ropes().count(), 0);
        assert!(l.saw(|e| matches!(e, Event::RopeSnapped { .. })));
        l.run(5.0);
        assert_eq!(l.bodies.len(), 0, "it has landed");
    }
}

#[test]
fn too_much_weight_tears_a_hinge_and_a_rope() {
    let mut l = Lab::new(IVec3::new(128, 96, 128));
    l.fill([20, 0, 40], [4, 40, 4], "dark_stone");
    // 13 t on one small hinge of 9 t.
    let h = l.part("hinge", [23, 30, 41], IVec3::X, Vec3::Z, false);
    l.fill([25, 26, 41], [9, 9, 9], "stone");
    l.settled();
    l.act(|m, s, n| m.start(s, h, None, n)).unwrap();
    println!("{:.0} kg", l.bodies.mass(l.arm_body(h)));
    l.run(3.0);
    assert!(l.saw(|e| matches!(e, Event::LetGo { .. })), "{:?}", l.events);
    check(&l);

    let mut l = Lab::new(IVec3::new(128, 96, 128));
    l.fill([20, 0, 40], [4, 60, 4], "dark_stone");
    l.fill([20, 60, 40], [40, 4, 4], "iron");
    // 160 t of iron on a rope of 90 t.
    l.fill([40, 20, 36], [11, 11, 11], "iron");
    let r = l.rope([45, 60, 41], IVec3::NEG_Y, [45, 30, 41], IVec3::Y, None);
    l.settled();
    l.act(|m, s, n| m.start(s, r, None, n)).unwrap();
    l.run(1.0);
    assert!(l.saw(|e| matches!(e, Event::RopeSnapped { .. })), "{:?}", l.events);
}

#[test]
fn a_cart_without_two_wheels_falls_on_its_side() {
    let mut l = Lab::new(IVec3::new(128, 48, 96));
    let c = rigs::cart(&mut l, 40, 40);
    l.settled();
    l.act(|m, s, n| m.start(s, c.wheels[0], None, n)).unwrap();
    l.run(2.0);
    let bed = l.host_body(c.wheels[0]);
    let flat = (l.bodies.pose(bed).1 * Vec3::Y).y;
    // Both wheels of one side.
    for w in [c.wheels[0], c.wheels[1]] {
        let wheel = l.arm_body(w);
        let grid = &l.bodies.piece(wheel).unwrap().grid;
        let all: Vec<Change> = grid.filled().map(|(at, old)| Change { at, old, new: Mat::AIR }).collect();
        l.damage(wheel, &all);
    }
    l.run(2.0);
    check(&l);
    let lean = (l.bodies.pose(bed).1 * Vec3::Y).y;
    println!("upright {flat:.4}, then {lean:.4}");
    assert!(flat > 0.9999 && lean < 0.998, "one side drops");
    assert!(l.m.part(c.wheels[0]).unwrap().arm.is_none());
}

#[test]
fn a_gap_in_the_rails_throws_the_cart_off() {
    let mut l = Lab::new(IVec3::new(160, 48, 128));
    let r = rigs::mine_cart(&mut l, 16, 16, 14, 8);
    l.settled();
    l.use_it(r.bogies[0], Vec3::ZERO, Vec3::X).unwrap();
    l.run(0.5);
    let b = l.host_body(r.bogies[0]);
    // Two rails in front of it are gone.
    l.dig([48, 0, 16], [8, 1, 4]);
    l.run(4.0);
    check(&l);
    let (_, rot) = l.bodies.pose(b);
    println!("bodies {}, rails left {}, up {:.2}", l.bodies.len(), l.m.parts().count() - 2, (rot * Vec3::Y).y);
    let at = l.m.part(r.bogies[0]).map(|p| p.host);
    println!("cart {at:?} events {:?}", l.events.len());
    assert_eq!(l.m.rail_joints(&l.w).len(), r.rails.len() - 2);
    if let Some(Host::Body(b)) = at {
        assert!(l.bodies.velocity(b).0.length() < 0.5, "it does not go on running");
    }
}

/// All five machines beside each other, and explosions at places that a dice chooses.
fn war(seed: u64) -> (u64, usize, usize, u32) {
    let mut l = Lab::new(IVec3::new(256, 96, 256));
    let g = rigs::gate(&mut l, 20, 20);
    let w = rigs::windmill(&mut l, 60, 20);
    let c = rigs::crane(&mut l, 120, 30);
    let b = rigs::wrecking_ball(&mut l, 30, 90);
    let k = rigs::cart(&mut l, 20, 130);
    let r = rigs::mine_cart(&mut l, 100, 80, 14, 8);
    l.settled();
    l.wind = Vec3::new(3.0, 0.0, 8.0);
    let eye = Vec3::new(m(30), m(G), m(60));
    for id in [g.switch, w.axle, c.motor, c.winch, b.clamp, k.wheels[0], r.bogies[0]] {
        l.use_it(id, eye, Vec3::X).unwrap();
    }
    for i in 0..900u64 {
        l.step();
        if i % 45 == 20 {
            let dice = |n| hash01(seed, i, IVec3::ZERO, n);
            let at = Vec3::new(m(10) + dice(1) * m(150), m(G) + dice(2) * 7.0, m(10) + dice(3) * m(130));
            let radius = 1.0 + dice(4) * 2.0;
            let boom = Crush { at, radius_voxels: radius * 4.0, power: 150.0 };
            let plan = tp_break::crush(&l.w, &l.t, &boom);
            l.edits.apply(&mut l.w, &plan);
            for b in l.bodies.near(at, radius) {
                l.crush_body(b, &boom);
            }
            l.act(|m, s, n| m.blast(s.bodies, at, radius, Vec3::NEG_Y, n));
        }
        check(&l);
    }
    (l.w.hash(), l.bodies.len(), l.m.parts().count(), (l.slowest.as_micros() as u32))
}

#[test]
fn explosions_break_everything_and_two_equal_runs_are_equal() {
    for seed in [1, 2, 3] {
        let a = war(seed);
        println!("seed {seed}: {} bodies, {} parts left, slowest step of the machines {} us", a.1, a.2, a.3);
        let b = war(seed);
        assert_eq!((a.0, a.1, a.2), (b.0, b.1, b.2), "the same again");
    }
}
