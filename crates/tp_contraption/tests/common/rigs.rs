//! The example contraptions, built like a player builds them. `examples/write_pack.rs` copies
//! them into the files of the pack.

use super::Lab;
use glam::{IVec3, Vec3};
use tp_contraption::PartId;

const UP: IVec3 = IVec3::Y;

/// A castle gate with two wings. It opens to both sides.
pub struct Gate {
    pub hinges: [PartId; 4],
    pub switch: PartId,
}

pub fn gate(l: &mut Lab, x: i32, z: i32) -> Gate {
    // Two towers and the wall above.
    for px in [x, x + 21] {
        l.fill([px, 0, z], [4, 18, 4], "old_stone");
        l.fill([px, 18, z], [4, 1, 4], "dark_stone");
        for (a, b) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
            l.fill([px + a, 19, z + b], [1, 1, 1], "old_stone");
        }
    }
    l.fill([x + 4, 14, z + 1], [17, 4, 2], "old_stone");
    for i in 0..5 {
        l.fill([x + 5 + i * 3, 18, z + 1], [2, 1, 2], "old_stone");
    }
    l.fill([x + 11, 14, z + 3], [3, 3, 1], "wool_red");
    // Wings of planks in a frame of logs.
    for wing in [x + 5, x + 13] {
        l.fill([wing, 1, z + 1], [7, 12, 1], "planks");
        for h in [2, 11] {
            l.fill([wing, h, z + 1], [7, 1, 1], "oak_log");
        }
        l.fill([wing, 6, z + 1], [7, 1, 1], "iron");
    }
    let mut h = Vec::new();
    for y in [3, 9] {
        h.push(l.part("strong_hinge", [x + 3, y, z + 1], IVec3::X, Vec3::Z, false));
        h.push(l.part("strong_hinge", [x + 21, y, z + 1], IVec3::NEG_X, Vec3::Z, false));
    }
    // Beside the gate, to open both wings at the same time.
    let switch = l.part("switch", [x + 1, 5, z + 3], IVec3::Z, Vec3::NEG_Z, false);
    l.m.wire(switch, h[0]);
    l.m.wire(switch, h[1]);
    Gate { hinges: [h[0], h[1], h[2], h[3]], switch }
}

pub struct Windmill {
    pub axle: PartId,
}

/// A tower mill. The sails look to +z.
pub fn windmill(l: &mut Lab, x: i32, z: i32) -> Windmill {
    // A tower that gets thinner upward.
    for (y, h, inset) in [(0, 8, 0), (8, 8, 1), (16, 14, 2)] {
        let e = 14 - inset * 2;
        l.fill([x + inset, y, z + inset], [e, h, e], "old_stone");
        l.fill([x + inset + 2, y, z + inset + 2], [e - 4, h, e - 4], "air");
    }
    l.fill([x + 5, 0, z + 11], [4, 8, 3], "air");
    l.fill([x + 5, 8, z + 11], [4, 1, 2], "oak_log");
    // Floor and roof.
    l.fill([x + 1, 30, z + 1], [12, 1, 12], "oak_log");
    for k in 0..6 {
        l.fill([x + 1 + k, 31 + k, z + 1 + k], [12 - 2 * k, 1, 12 - 2 * k], "thatch");
    }
    l.fill([x + 5, 22, z + 10], [4, 6, 2], "oak_log");
    let axle = l.part("axle", [x + 6, 24, z + 11], IVec3::Z, Vec3::NEG_Z, false);
    // The axle is 2 wide: x + 6, x + 7 and 24, 25. The sails turn around x + 7, 25.
    let (cx, cy, s) = (x + 7, 25, z + 14);
    l.fill([cx - 1, cy - 1, s], [2, 2, 1], "iron");
    l.fill([cx - 11, cy - 1, s], [10, 1, 1], "oak_log");
    l.fill([cx + 1, cy, s], [10, 1, 1], "oak_log");
    l.fill([cx - 1, cy + 1, s], [1, 10, 1], "oak_log");
    l.fill([cx, cy - 11, s], [1, 10, 1], "oak_log");
    // Cloth on one side of each arm, all in the same direction around. Wool reaches 3 m only.
    for (k, long, c) in [(3, 3, "wool_white"), (6, 3, "wool_red"), (9, 2, "wool_white")] {
        l.fill([cx - k - long, cy, s], [long, 3, 1], c);
        l.fill([cx + k, cy - 3, s], [long, 3, 1], c);
        l.fill([cx, cy + k, s], [3, long, 1], c);
        l.fill([cx - 3, cy - k - long, s], [3, long, 1], c);
    }
    Windmill { axle }
}

pub struct Crane {
    pub motor: PartId,
    pub winch: PartId,
    pub clamp: PartId,
    pub rope: PartId,
}

/// A tower crane with a hook that grabs. The jib looks to +x.
pub fn crane(l: &mut Lab, x: i32, z: i32) -> Crane {
    l.fill([x - 2, 0, z - 2], [8, 2, 8], "stone");
    // A mast of four posts with crossbars.
    for (a, b) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
        l.fill([x + a, 2, z + b], [1, 26, 1], "oak_log");
    }
    for y in (3..28).step_by(4) {
        l.fill([x, y, z], [4, 1, 4], "planks");
        l.fill([x + 1, y, z + 1], [2, 1, 2], "air");
    }
    l.fill([x, 28, z], [4, 1, 4], "dark_stone");
    let motor = l.part("motor", [x + 1, 28, z + 1], UP, Vec3::X, false);
    // Cabin, jib and counterweight on top of the motor (2 high).
    l.fill([x, 31, z], [4, 1, 4], "oak_log");
    l.fill([x, 32, z], [4, 4, 4], "wool_yellow");
    l.fill([x + 3, 33, z + 1], [1, 2, 2], "glass");
    l.fill([x + 4, 31, z + 1], [22, 1, 2], "oak_log");
    for i in 0..6 {
        l.fill([x + 4 + i * 4, 32, z + 1], [1, 1, 2], "iron");
    }
    l.fill([x + 4, 33, z + 1], [21, 1, 2], "oak_log");
    l.fill([x - 9, 31, z + 1], [9, 1, 2], "oak_log");
    l.fill([x - 9, 31, z], [4, 4, 4], "stone");
    let winch = l.part("winch", [x + 25, 31, z + 1], IVec3::NEG_Y, Vec3::X, false);
    // The hook hangs above a crate.
    let hx = x + 25;
    l.fill([hx, 9, z + 1], [2, 2, 2], "iron");
    let clamp = l.part("clamp", [hx, 9, z + 1], IVec3::NEG_Y, Vec3::X, false);
    l.fill([hx - 2, 0, z - 1], [6, 6, 6], "planks");
    for (a, b) in [(0, 0), (5, 0), (0, 5), (5, 5)] {
        l.fill([hx - 2 + a, 0, z - 1 + b], [1, 6, 1], "oak_log");
    }
    let rope = l.rope([x + 25, 29, z + 1], IVec3::NEG_Y, [hx, 10, z + 1], UP, None);
    Crane { motor, winch, clamp, rope }
}

pub struct Ball {
    pub clamp: PartId,
    pub ropes: [PartId; 2],
}

/// An iron ball on two ropes, pulled back and held by a clamp. It swings to +x.
pub fn wrecking_ball(l: &mut Lab, x: i32, z: i32) -> Ball {
    // The gallows: two frames beside the way of the ball.
    for side in [z - 7, z + 6] {
        for px in [x + 18, x + 29] {
            l.fill([px, 0, side], [2, 41, 2], "oak_log");
        }
        l.fill([x + 18, 39, side], [13, 2, 2], "oak_log");
        l.fill([x + 18, 14, side], [13, 1, 2], "oak_log");
    }
    l.fill([x + 23, 41, z - 7], [3, 2, 15], "oak_log");
    l.fill([x + 23, 40, z - 7], [3, 1, 15], "iron");
    // The post that holds the ball back.
    l.fill([x - 8, 0, z - 1], [3, 23, 3], "dark_stone");
    let clamp = l.part("clamp", [x - 6, 20, z], IVec3::X, Vec3::X, false);
    // A ball of 9 voxels, its middle in the voxel (x, 12, z).
    let c = Vec3::new(x as f32, 20.0, z as f32);
    for dy in -4..=4 {
        for dz in -4..=4 {
            for dx in -4..=4 {
                let d = Vec3::new(dx as f32, dy as f32, dz as f32);
                if d.length() < 4.2 {
                    let v = c + d;
                    l.fill([v.x as i32, v.y as i32, v.z as i32], [1, 1, 1], "iron");
                }
            }
        }
    }
    let a = l.rope([x + 24, 40, z - 2], IVec3::NEG_Y, [x, 24, z], UP, None);
    let b = l.rope([x + 24, 40, z + 2], IVec3::NEG_Y, [x, 24, z], UP, None);
    Ball { clamp, ropes: [a, b] }
}

/// A wheel of 2 m: a rim, spokes and a hub. `x`, `y` is its lowest corner.
pub fn wheel(l: &mut Lab, x: i32, y: i32, z: i32) {
    for v in 0..8 {
        for u in 0..8 {
            let (a, b) = (u as f32 - 3.5, v as f32 - 3.5);
            let r = (a * a + b * b).sqrt();
            let hub = a.abs() < 1.0 && b.abs() < 1.0;
            let spoke = a.abs() < 1.0 || b.abs() < 1.0;
            let m = match r {
                r if r > 4.0 => continue,
                _ if hub => "iron",
                r if r > 2.8 => "oak_log",
                _ if spoke => "planks",
                _ => continue,
            };
            l.fill([x + u, y + v, z], [1, 1, 1], m);
        }
    }
}

pub struct Cart {
    pub wheels: [PartId; 4],
}

/// A hay wagon on four wheels. Its front looks to +x.
pub fn cart(l: &mut Lab, x: i32, z: i32) -> Cart {
    // Bed at the height of the hubs, with sides.
    l.fill([x, 3, z], [20, 2, 2], "oak_log");
    l.fill([x, 3, z + 4], [20, 2, 2], "oak_log");
    l.fill([x, 5, z], [20, 1, 6], "planks");
    for side in [z, z + 5] {
        l.fill([x, 6, side], [20, 2, 1], "planks");
        for px in [x, x + 6, x + 13, x + 19] {
            l.fill([px, 6, side], [1, 3, 1], "oak_log");
        }
    }
    l.fill([x, 6, z + 1], [1, 2, 4], "planks");
    l.fill([x + 1, 6, z + 1], [17, 3, 4], "thatch");
    l.fill([x + 3, 9, z + 1], [13, 1, 4], "thatch");
    l.fill([x + 5, 10, z + 2], [9, 1, 2], "thatch");
    // The bench of the driver.
    l.fill([x + 18, 6, z + 1], [1, 2, 4], "wool_red");
    let mut w = Vec::new();
    for (side, n) in [(z + 5, IVec3::Z), (z, IVec3::NEG_Z)] {
        for px in [x + 3, x + 15] {
            w.push(l.part("wheel_axle", [px, 3, side], n, Vec3::X, false));
            let front = if n.z > 0 { side + 2 } else { side - 2 };
            wheel(l, px - 3, 0, front);
        }
    }
    Cart { wheels: [w[0], w[1], w[2], w[3]] }
}

pub struct Mine {
    pub rails: Vec<PartId>,
    pub bogies: [PartId; 2],
}

/// A round of rails with a hill, and a mine cart. `x` and `z` must be whole metres (4 voxels).
pub fn mine_cart(l: &mut Lab, x: i32, z: i32, nx: i32, nz: i32) -> Mine {
    let mut ids = Vec::new();
    // The far side goes over a hill of up to 6 steps.
    let mut round: Vec<(i32, i32)> = (0..nx).map(|i| (i, 0)).collect();
    round.extend((1..nz).map(|k| (nx - 1, k)));
    round.extend((0..nx - 1).rev().map(|i| (i, nz - 1)));
    round.extend((1..nz - 1).rev().map(|k| (0, k)));
    for (i, k) in round {
        let far = (i.min(nx - 1 - i) - 1).clamp(0, 4);
        let h = if k == nz - 1 { [0, 1, 3, 5, 6][far as usize] } else { 0 };
        let (px, pz) = (x + i * 4, z + k * 4);
        if h > 0 {
            l.fill([px, 0, pz], [4, h, 4], "dirt");
        }
        let look = if k == 0 || k == nz - 1 { Vec3::X } else { Vec3::Z };
        ids.push(l.part("rail", [px, h - 1, pz], UP, look, false));
    }
    let cx = x + 8;
    let a = l.part("bogie", [cx, 0, z], UP, Vec3::X, false);
    let b = l.part("bogie", [cx + 8, 0, z], UP, Vec3::X, false);
    l.fill([cx, 4, z], [12, 4, 4], "planks");
    l.fill([cx + 1, 5, z + 1], [10, 3, 2], "air");
    l.fill([cx, 6, z], [12, 1, 1], "iron");
    l.fill([cx, 6, z + 3], [12, 1, 1], "iron");
    l.fill([cx + 1, 5, z + 1], [10, 2, 2], "copper");
    Mine { rails: ids, bogies: [a, b] }
}
