//! Adventure rules (design chapter 9.3, 10 "Later" and 20 step 5), without any drawing:
//! collecting by breaking, a bag, crafting, tools that wear and get better, health, falling,
//! food, fights in which walls, ground and shells break, day and night, and creatures.
//!
//! **Free building is its own mode.** In [`Mode::Free`] every material is unlimited, nothing
//! costs anything, nothing hurts and nothing hostile comes. No rule in here can lock it.
//!
//! How it fits into the game:
//! - The world is seen only through the small trait [`World`]. Points are metres and "down" is
//!   a free direction that is asked for at every point, so a flat island and a round planet
//!   work the same way.
//! - Nothing in here changes the world. The rules answer with [`Event`]s, for example "break
//!   this ball with this power", and the simulation carries them out.
//! - Creatures only say where they want to go ([`beasts::Wish`]). The physics moves them and
//!   writes back what really happened ([`beasts::Motion`]).
//! - Everything with a number or a name in it comes from pack files (`packs/adventure`).
//! - Same inputs, same results: the only chance comes from [`roll`].

pub mod adventure;
pub mod bag;
pub mod beasts;
pub mod built;
pub mod clock;
pub mod craft;
pub mod defs;
pub mod fight;
pub mod gear;
pub mod grow;
#[cfg(feature = "joined")]
pub mod joined;
pub mod light;
pub mod pack;
pub mod shell;
pub mod spawn;
pub mod tame;
pub mod vitals;
pub mod yard;

pub use adventure::{Adventure, Event, Input, Mode};
pub use bag::{Bag, Slot};
pub use clock::{Clock, Phase};
pub use defs::Rules;
pub use pack::{PackText, Trouble};

use glam::Vec3;

/// Edge of a voxel in metres. The same number as in `tp_core`; a test compares them.
pub const VOXEL_M: f32 = 0.25;
/// Voxels in one block of 1 m. Materials are counted in voxels and shown in blocks.
pub const BLOCK: u32 = 64;

/// All that the rules see of the world. Points are metres.
pub trait World {
    /// Unit vector to the ground at this point.
    fn down(&self, at: Vec3) -> Vec3;
    /// Metres that grow away from the ground: y on the island, the distance from the centre
    /// on a planet.
    fn height(&self, at: Vec3) -> f32;
    /// Something that stops a body.
    fn solid(&self, at: Vec3) -> bool;
    /// Water or sea.
    fn wet(&self, at: Vec3) -> bool;
    /// Name of the material here, for example "core:stone". `None` for air.
    fn material(&self, at: Vec3) -> Option<&str>;
}

/// Unit vector away from the ground.
pub fn up_at(w: &dyn World, at: Vec3) -> Vec3 {
    -w.down(at)
}

/// The part of `v` that lies along the ground.
pub fn level(v: Vec3, up: Vec3) -> Vec3 {
    v - up * v.dot(up)
}

/// Two unit vectors that span the ground.
pub fn sides(up: Vec3) -> (Vec3, Vec3) {
    let a = if up.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let x = level(a, up).normalize_or(Vec3::X);
    (x, up.cross(x))
}

/// Distance between two looks along a line.
const LOOK_M: f32 = 0.0625;

/// The first solid point on a line: distance and point.
pub fn ray(w: &dyn World, from: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3)> {
    let steps = (max / LOOK_M).ceil().clamp(0.0, 4096.0) as u32;
    (0..=steps).map(|i| (i as f32 * LOOK_M).min(max)).map(|d| (d, from + dir * d)).find(|p| w.solid(p.1))
}

/// Is the line between two points free? The last 0.4 m do not count, because a lamp or a
/// block that one looks at is solid itself.
pub fn sees(w: &dyn World, from: Vec3, to: Vec3) -> bool {
    let way = to - from;
    let long = way.length();
    long <= 0.4 || ray(w, from, way / long, long - 0.4).is_none()
}

/// The top of the ground under a point, looked for from `above` metres over it to `below`
/// metres under it. `None` if there is no ground, water on the way, or no air at the start.
pub fn ground(w: &dyn World, at: Vec3, above: f32, below: f32) -> Option<Vec3> {
    let up = up_at(w, at);
    let start = at + up * above;
    if w.solid(start) {
        return None;
    }
    let steps = ((above + below) / LOOK_M).ceil() as u32;
    for i in 1..=steps {
        let p = start - up * (i as f32 * LOOK_M);
        if w.wet(p) {
            return None;
        }
        if w.solid(p) {
            return Some(p + up * LOOK_M);
        }
    }
    None
}

/// The only source of chance: a number from 0 up to, but not including, 1. The same inputs
/// always give the same number.
pub fn roll(seed: u64, a: u64, b: u64) -> f32 {
    fn mix(mut z: u64) -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    const G: u64 = 0x9e37_79b9_7f4a_7c15;
    let h = mix(mix(mix(seed.wrapping_add(G)) ^ a.wrapping_add(G)) ^ b.wrapping_mul(G));
    (h >> 40) as f32 / (1u32 << 24) as f32
}
