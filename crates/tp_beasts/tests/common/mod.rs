//! A simple stand-in for `tp_physics::move_box` and a test Tumbleback.
//! The real movement belongs to the physics crate; this one does only what the tests need:
//! walls, floors, one step up, gravity, wet, bumped.

// Each test file uses only a part of this.
#![allow(dead_code)]

use glam::{IVec3, Vec3};
use tp_core::{MatKind, MatTable, VoxelGrid, Walker, testkit, voxel_at};
use tp_data::{CreatureDef, CreaturePart};

fn hits(w: &VoxelGrid, t: &MatTable, b: &Walker, feet: Vec3) -> bool {
    let half = b.width * 0.5 - 0.001;
    let lo = voxel_at(feet + Vec3::new(-half, 0.001, -half));
    let hi = voxel_at(feet + Vec3::new(half, b.height - 0.001, half));
    (lo.y..=hi.y).any(|y| {
        (lo.z..=hi.z).any(|z| (lo.x..=hi.x).any(|x| t.is_solid(w.get(IVec3::new(x, y, z)))))
    })
}

pub fn move_box(w: &VoxelGrid, t: &MatTable, b: &mut Walker, wish: Vec3, dt: f32) {
    b.bumped = 0.0;
    let mut vy = b.vel.y - b.gravity * dt;
    let start = b.pos;
    for axis in [0, 2] {
        let mut next = b.pos;
        next[axis] += wish[axis] * dt;
        if !hits(w, t, b, next) {
            b.pos = next;
        } else if b.on_ground && !hits(w, t, b, next + Vec3::Y * b.step) {
            b.pos = next + Vec3::Y * b.step;
        } else {
            b.bumped = b.bumped.max(wish[axis].abs());
        }
    }
    let mut next = b.pos;
    next.y += vy * dt;
    b.on_ground = false;
    if !hits(w, t, b, next) {
        b.pos = next;
    } else {
        if vy <= 0.0 {
            b.on_ground = true;
            // Onto the top of the voxel below.
            let top = (next.y / 0.25).floor() * 0.25 + 0.25;
            if top <= b.pos.y {
                b.pos.y = top;
            }
        }
        vy = 0.0;
    }
    let inside = w.get(voxel_at(b.pos + Vec3::Y * (b.height * 0.5)));
    b.wet = if matches!(t.kind(inside), MatKind::Sea | MatKind::Liquid) { 1.0 } else { 0.0 };
    b.vel = Vec3::new((b.pos.x - start.x) / dt, vy, (b.pos.z - start.z) / dt);
    b.jump = false;
}

/// A calf-sized grazer with the values of design chapter 10.
pub fn tumbleback() -> CreatureDef {
    let t = testkit::materials();
    let stone = testkit::mat(&t, "stone");
    let voxel_m = 0.0625;
    let part = |name: &str, size: IVec3, joint: [f32; 3], pivot: [f32; 3]| CreaturePart {
        name: name.to_string(),
        grid: testkit::block(size, stone),
        joint: Vec3::from(joint),
        pivot: Vec3::from(pivot),
    };
    let leg = IVec3::new(4, 8, 4);
    let leg_pivot = [0.125, 0.5, 0.125];
    CreatureDef {
        key: "core:tumbleback".into(),
        name: "Tumbleback".into(),
        voxel_m,
        parts: vec![
            part("body", IVec3::new(16, 14, 20), [0.0, 0.4, 0.0], [0.5, 0.0, 0.625]),
            part("head", IVec3::new(8, 8, 9), [0.0, 0.8, 0.55], [0.25, 0.25, 0.0]),
            part("leg_fl", leg, [0.32, 0.5, 0.4], leg_pivot),
            part("leg_fr", leg, [-0.32, 0.5, 0.4], leg_pivot),
            part("leg_bl", leg, [0.32, 0.5, -0.4], leg_pivot),
            part("leg_br", leg, [-0.32, 0.5, -0.4], leg_pivot),
        ],
        width: 1.0,
        height: 1.25,
        mass: 220.0,
        walk_speed: 1.0,
        charge_speed: 8.0,
        charge_seconds: 4.0,
        curl_seconds: 2.0,
        dizzy_seconds: 3.0,
        alert_radius: 16.0,
        ram_radius_voxels: 3.0,
        ram_power: 70.0,
    }
}
