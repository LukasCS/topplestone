//! The stone on four legs, on flat ground and without physics: the body goes where it is told.

use glam::{IVec3, Quat, Vec3};
use tp_beasts::Strider;
use tp_core::testkit::{mat, materials};
use tp_core::{Mat, MatTable, VoxelGrid};

const FOOT: i32 = 8;

fn field(t: &MatTable) -> VoxelGrid {
    let mut w = VoxelGrid::for_voxels(IVec3::new(256, 96, 256));
    w.fill_box(IVec3::ZERO, IVec3::new(256, FOOT, 256), mat(t, "stone"));
    w
}

/// Four legs, a plate and a Heart on it, in the middle of the field.
fn stone(w: &mut VoxelGrid, t: &MatTable) -> IVec3 {
    let (c, m) = (IVec3::new(128, FOOT, 128), mat(t, "brick"));
    for (x, z) in [(8, 8), (-12, 8), (8, -12), (-12, -12)] {
        w.fill_box(c + IVec3::new(x, 0, z), c + IVec3::new(x + 4, 16, z + 4), m);
    }
    w.fill_box(c + IVec3::new(-12, 16, -12), c + IVec3::new(12, 20, 12), m);
    w.fill_box(c + IVec3::new(-1, 20, -1), c + IVec3::new(1, 22, 1), Mat::HEART);
    c + IVec3::new(-1, 20, -1)
}

/// Walks for some seconds. Returns the places, one for each second.
fn walk(s: &mut Strider, w: &VoxelGrid, t: &MatTable, seconds: u32) -> Vec<Vec3> {
    let (mut pos, mut rot) = (Vec3::ZERO, Quat::IDENTITY);
    let local = s.place() + Vec3::Y * 4.0;
    let mut out = vec![s.place()];
    for n in 1..=seconds * 60 {
        let (vel, spin) = s.step(w, t, (pos, rot), pos + rot * local);
        let center = pos + rot * local + vel / 60.0;
        rot = (Quat::from_scaled_axis(spin / 60.0) * rot).normalize();
        pos = center - rot * local;
        if n % 60 == 0 {
            let up = rot * Vec3::Y;
            assert!(up.y > 0.99, "it stays upright: {up}");
            out.push(s.place());
            let there = pos + rot * out[0];
            assert!(there.distance(s.place()) < 2.0, "second {}: the body is at {there} and not at {}", n / 60, s.place());
        }
    }
    out
}

#[test]
fn strider_walks_around_its_place() {
    let t = materials();
    let mut w = field(&t);
    let heart = stone(&mut w, &t);
    let (mut s, leaves) = Strider::wake(&w, &t, heart, FOOT).expect("four legs");
    let count: u32 = leaves.iter().map(|l| l.1.count_ones()).sum();
    assert_eq!(count, 4 * 16 * 16 + 24 * 24 * 4 + 8, "the ground does not come along");
    for (l, m) in &leaves {
        for v in 0..64 {
            if m >> v & 1 == 1 {
                w.set(*l * 4 + IVec3::new(v & 3, v >> 4, v >> 2 & 3), Mat::AIR);
            }
        }
    }
    let way = walk(&mut s, &w, &t, 90);
    let long: f32 = way.windows(2).map(|p| p[0].distance(p[1])).sum();
    let far = way.iter().map(|p| p.distance(way[0])).fold(0.0, f32::max);
    assert!(long > 20.0, "{long} m in 90 seconds");
    assert!((4.0..9.0).contains(&far), "{far} m from its place");
    assert!(way.iter().all(|p| (p.y - way[0].y).abs() < 0.3), "on the ground");
}

#[test]
fn strider_turns_back_at_a_wall() {
    let t = materials();
    let mut w = field(&t);
    let heart = stone(&mut w, &t);
    let (mut s, leaves) = Strider::wake(&w, &t, heart, FOOT).unwrap();
    for (l, m) in &leaves {
        for v in (0..64).filter(|v| m >> v & 1 == 1) {
            w.set(*l * 4 + IVec3::new(v & 3, v >> 4, v >> 2 & 3), Mat::AIR);
        }
    }
    // A wall 7 m away on all sides: the ring that it wants to walk is too wide.
    let (c, m) = (IVec3::new(128, FOOT, 128), mat(&t, "stone"));
    for n in -28..28 {
        for (x, z) in [(n, -28), (n, 27), (-28, n), (27, n)] {
            w.fill_box(c + IVec3::new(x, 0, z), c + IVec3::new(x + 1, 12, z + 1), m);
        }
    }
    let way = walk(&mut s, &w, &t, 120);
    let long: f32 = way.windows(2).map(|p| p[0].distance(p[1])).sum();
    let far = way.iter().map(|p| (*p - way[0]).abs().max_element()).fold(0.0, f32::max);
    assert!(long > 8.0, "it keeps walking: {long}");
    // Its feet reach 3 m from the middle, the wall is 7 m away. A stride that has begun is finished.
    assert!(far < 7.0, "it does not walk through the wall: {far}");
}

#[test]
fn strider_needs_four_legs() {
    let t = materials();
    let mut w = field(&t);
    let heart = stone(&mut w, &t);
    let (mut s, _) = Strider::wake(&w, &t, heart, FOOT).unwrap();
    s.born(Vec3::ZERO);
    assert!(s.has_legs(&w), "the world is the body here");
    w.fill_box(IVec3::new(136, FOOT + 4, 136), IVec3::new(140, FOOT + 8, 140), Mat::AIR);
    assert!(!s.has_legs(&w));
    w.fill_box(IVec3::new(136, FOOT, 136), IVec3::new(140, FOOT + 16, 140), Mat::AIR);
    assert!(Strider::wake(&w, &t, heart, FOOT).is_none(), "three legs");
    // A plain tower does not walk.
    let mut w = field(&t);
    w.fill_box(IVec3::new(120, FOOT, 120), IVec3::new(140, 60, 140), mat(&t, "stone"));
    assert!(Strider::wake(&w, &t, IVec3::new(130, 59, 130), FOOT).is_none_or(|(s, _)| s.has_legs(&w)));
}
