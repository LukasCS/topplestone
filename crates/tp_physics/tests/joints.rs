//! Hinges, wheels, ropes and rails without a window.

use glam::{IVec3, Quat, UVec3, Vec3};
use tp_core::testkit::{block, flat, mat, materials};
use tp_core::*;
use tp_physics::{Bodies, PhysOut, STEP};

struct Lab {
    t: MatTable,
    w: VoxelGrid,
    b: Bodies,
    out: PhysOut,
}

impl Lab {
    fn new() -> Lab {
        let t = materials();
        let w = flat(&t, UVec3::splat(16), 32);
        Lab { w, t, b: Bodies::new(Caps::DESKTOP), out: PhysOut::default() }
    }

    fn block(&mut self, size: IVec3, m: &str, pos: Vec3) -> BodyId {
        let grid = block(size, mat(&self.t, m));
        let p = Piece { grid, origin: IVec3::ZERO, burning: Vec::new(), cause: Cause::Cut };
        self.b.add_at(&self.t, p, pos, Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO).unwrap()
    }

    fn run(&mut self, seconds: f32) -> bool {
        let mut rested = false;
        for _ in 0..(seconds / STEP) as usize {
            self.b.step(&self.w, &self.t, &Edits::new(), &mut self.out);
            rested |= !self.out.rested.is_empty();
        }
        rested
    }

    fn join(&mut self, first: JointEnd, second: BodyId, at: Vec3, axis: Vec3, kind: JointKind) -> JointId {
        let j = self.b.joint_here(first, second, at, axis, kind).unwrap();
        self.b.add_joint(j).unwrap()
    }
}

#[test]
fn joint_gate_hangs_and_opens() {
    let mut l = Lab::new();
    // A gate of 1.5 x 2 m whose hinge stands at its left edge, 1 m above the ground.
    let gate = l.block(IVec3::new(6, 8, 1), "planks", Vec3::new(16.0, 9.0, 16.0));
    let hinge = l.join(
        JointEnd::World,
        gate,
        Vec3::new(16.0, 10.0, 16.125),
        Vec3::Y,
        JointKind::Pivot { limits: Some([-1.6, 0.0]) },
    );
    assert!(!l.run(3.0), "a gate in its hinge never becomes ground");
    let s = l.b.joint_state(hinge).unwrap();
    assert!(s.value.abs() < 0.03 && l.b.center(gate).y > 9.9, "{s:?} {}", l.b.center(gate));
    let weight = l.b.mass(gate) * 9.81;
    assert!((s.load / weight - 1.0).abs() < 0.1, "{} of {weight}", s.load);
    // Somebody pushes it open. It stops at its limit.
    let edge = Vec3::new(17.4, 10.0, 16.1);
    l.b.push(gate, edge, Vec3::new(0.0, 0.0, l.b.mass(gate) * 3.0));
    l.run(3.0);
    let open = l.b.joint_state(hinge).unwrap().value;
    assert!((-1.7..-0.5).contains(&open), "{open}");
    // Without the hinge it falls.
    assert!(l.b.remove_joint(hinge).is_some());
    l.run(2.0);
    assert!(l.b.center(gate).y < 9.3, "{}", l.b.center(gate));
}

#[test]
fn joint_windmill_turns_by_motor() {
    let mut l = Lab::new();
    let sail = l.block(IVec3::new(24, 2, 1), "planks", Vec3::new(13.0, 12.0, 16.0));
    let hub = l.b.center(sail);
    let j = l.join(JointEnd::World, sail, hub, Vec3::Z, JointKind::Pivot { limits: None });
    l.b.set_motor(j, Some(Motor { speed: 1.5, strength: 20_000.0 }));
    l.run(4.0);
    let spin = l.b.velocity(sail).1;
    assert!((spin.z - 1.5).abs() < 0.1, "{spin}");
    assert!(l.b.center(sail).distance(hub) < 0.05);
    l.b.set_motor(j, Some(Motor { speed: 0.0, strength: 20_000.0 }));
    l.run(2.0);
    assert!(l.b.velocity(sail).1.length() < 0.1);
}

#[test]
fn joint_rope_and_winch() {
    let mut l = Lab::new();
    let ball = l.block(IVec3::splat(4), "stone", Vec3::new(16.0, 13.0, 16.0));
    let top = Vec3::new(19.0, 20.0, 16.5);
    let hook = l.b.center(ball) + Vec3::Y * 0.5;
    let mut j = l.b.joint_here(JointEnd::World, ball, top, Vec3::Y, JointKind::Rope { length: 7.0 }).unwrap();
    let (pos, rot) = l.b.pose(ball);
    j.on_second.at = rot.inverse() * (hook - pos);
    let j = l.b.add_joint(j).unwrap();
    // It swings under its hook and never gets further away than the rope is long.
    for _ in 0..10 {
        l.run(0.5);
        assert!(l.b.joint_state(j).unwrap().value < 7.2);
    }
    assert!(l.b.center(ball).y > 11.5);
    l.b.set_rope(j, 4.0);
    l.run(6.0);
    let s = l.b.joint_state(j).unwrap();
    assert!(s.value < 4.2 && l.b.center(ball).y > 14.5, "{s:?} {}", l.b.center(ball));
}

#[test]
fn joint_rail_and_what_ends_a_joint() {
    let mut l = Lab::new();
    let cart = l.block(IVec3::new(4, 2, 4), "planks", Vec3::new(10.0, 8.5, 16.0));
    let from = l.b.center(cart);
    let rail = JointKind::Slide { limits: Some([0.0, 8.0]) };
    let j = l.join(JointEnd::World, cart, from, Vec3::X, rail);
    l.b.set_motor(j, Some(Motor { speed: 2.0, strength: 5_000.0 }));
    l.run(2.0);
    let way = l.b.joint_state(j).unwrap().value;
    assert!((3.0..4.5).contains(&way), "{way}");
    l.run(4.0);
    let end = l.b.center(cart) - from;
    assert!((end.x - 8.0).abs() < 0.2 && end.y.abs() + end.z.abs() < 0.1, "{end}");

    // A wheel on the cart. Removing the cart ends both joints and says so once.
    let wheel = l.block(IVec3::new(3, 3, 1), "oak_log", l.b.center(cart) + Vec3::Z * 0.7);
    let axle = l.join(JointEnd::Body(cart), wheel, l.b.center(wheel), Vec3::Z, JointKind::Pivot { limits: None });
    assert_eq!(l.b.joints_of(cart), [j, axle]);
    assert_eq!(l.b.joint_here(JointEnd::Body(cart), cart, from, Vec3::X, JointKind::Ball), None);
    // The description goes into a save and back.
    let text = *l.b.joint(axle).unwrap();
    l.b.remove(cart);
    l.run(STEP * 1.5);
    assert_eq!(l.out.ended, [j, axle]);
    l.run(STEP * 1.5);
    assert!(l.out.ended.is_empty() && l.b.joints().count() == 0);
    assert_eq!(l.b.add_joint(text), None, "the cart is gone");
}
