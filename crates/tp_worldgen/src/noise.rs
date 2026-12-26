//! Smooth noise from `hash_u64`. Only plus, minus, times and whole numbers, so every
//! computer gives the same values.

use glam::{IVec3, Vec2};
use tp_core::hash_u64;

fn lattice(seed: u64, x: i32, z: i32, salt: u32) -> f32 {
    (hash_u64(seed, 0, IVec3::new(x, 0, z), salt) >> 40) as f32 / (1u32 << 24) as f32
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// One octave: 0 to 1, one hill per unit of `p`.
pub fn value(seed: u64, p: Vec2, salt: u32) -> f32 {
    let base = p.floor();
    let (x, z) = (base.x as i32, base.y as i32);
    let t = p - base;
    let (tx, tz) = (ease(t.x), ease(t.y));
    let a = lattice(seed, x, z, salt);
    let b = lattice(seed, x + 1, z, salt);
    let c = lattice(seed, x, z + 1, salt);
    let d = lattice(seed, x + 1, z + 1, salt);
    let near = a + (b - a) * tx;
    let far = c + (d - c) * tx;
    near + (far - near) * tz
}

/// Three octaves, from -0.5 to 0.5. `size` is the width of the largest hills in metres.
pub fn hills(seed: u64, p: Vec2, size: f32, salt: u32) -> f32 {
    let p = p / size;
    let sum = value(seed, p, salt)
        + 0.5 * value(seed, p * 2.0, salt + 1)
        + 0.25 * value(seed, p * 4.0, salt + 2);
    sum / 1.75 - 0.5
}
