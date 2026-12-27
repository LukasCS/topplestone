//! The six climates of the planet and what their ground is made of.
//!
//! Each climate has its middle where one of the six axes leaves the ball. Noise bends the
//! borders, so they never look like the seams of the grid.
//!
//! The materials come from the pack `climates` (folder `pack/` of this crate). Without it
//! the materials of the base game stand in, so that a planet can always be made.

use crate::PlanetSize;
use crate::noise::{hills3, value3};
use glam::Vec3;
use tp_core::Mat;
use tp_data::PackSet;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Climate {
    /// Hot sand, dunes and tables of red rock.
    Dunes,
    /// Deep green hills, giant trees, pillars of stone.
    Jungle,
    /// Grass and oaks. The start of the game.
    Meadow,
    /// Snow, sharp mountains, a sea that is frozen to its floor.
    Frost,
    /// A warm shallow sea with islands and coral.
    Lagoon,
    /// Black rock, ash and glowing cracks.
    Ashland,
}

impl Climate {
    /// In the order of the faces of the grid: +X, -X, +Y, -Y, +Z, -Z.
    pub const ALL: [Climate; 6] = [
        Climate::Dunes,
        Climate::Jungle,
        Climate::Meadow,
        Climate::Frost,
        Climate::Lagoon,
        Climate::Ashland,
    ];

    /// The number of the face in whose middle this climate lies.
    pub fn face(self) -> usize {
        Climate::ALL.iter().position(|&c| c == self).unwrap_or(0)
    }

    /// Direction of its middle, seen from the middle of the planet.
    pub fn middle(self) -> Vec3 {
        [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z][self.face()]
    }
}

/// How much of each climate there is in direction `up` (length 1). The sum is 1.
pub fn weights(seed: u64, up: Vec3, radius: f32) -> [f32; 6] {
    let p = up * 3.0;
    let bend = Vec3::new(
        hills3(seed, p + 17.0, 1.0, 2000),
        hills3(seed, p + 31.0, 1.0, 2010),
        hills3(seed, p + 47.0, 1.0, 2020),
    );
    let q = up + bend * 0.42;
    let score = [q.x, -q.x, q.y, -q.y, q.z, -q.z];
    let best = score.iter().fold(f32::MIN, |a, &b| a.max(b));
    // The change from one climate to the next takes about 16 m.
    let wide = (11.0 / radius).max(0.1);
    let mut w = score.map(|s| {
        let t = ((s - best) / wide + 1.0).max(0.0);
        t * t
    });
    let sum: f32 = w.iter().sum();
    w.iter_mut().for_each(|w| *w /= sum);
    w
}

/// The one climate of the ground at this place. The border is ragged, not a line.
pub fn strongest(seed: u64, w: &[f32; 6], p: Vec3) -> Climate {
    let ragged = value3(seed, p / 1.3, 2030) * 0.5 + value3(seed, p / 5.0, 2031) * 0.5 - 0.5;
    let mut best = (f32::MIN, 0);
    for (i, &w) in w.iter().enumerate() {
        let w = if w > 0.0 { w + ragged * if i & 1 == 0 { 0.9 } else { -0.9 } * w } else { 0.0 };
        if w > best.0 {
            best = (w, i);
        }
    }
    Climate::ALL[best.1]
}

/// The climate at a direction from the middle of the planet, for sounds, weather and creatures.
pub fn climate_at(seed: u64, size: PlanetSize, direction: Vec3) -> Climate {
    let shape = size.shape();
    let radius = shape.radius(shape.natural_sea()) as f32;
    let up = direction.normalize_or(Vec3::Y);
    let w = weights(seed, up, radius);
    let best = (0..6).fold(0, |a, b| if w[b] > w[a] { b } else { a });
    Climate::ALL[best]
}

/// The materials that only the planet uses.
#[derive(Copy, Clone)]
pub struct Grounds {
    pub lush: Mat,
    pub snow: Mat,
    pub ice: Mat,
    pub red_rock: Mat,
    pub pale_rock: Mat,
    pub basalt: Mat,
    pub ash: Mat,
    pub ember: Mat,
    pub reef: Mat,
    pub crystal: Mat,
    pub root: Mat,
    pub leaves: Mat,
    pub moss: Mat,
}

impl Grounds {
    pub fn find(packs: &PackSet) -> Grounds {
        let first = |names: [&str; 2]| {
            names.iter().find_map(|n| packs.mats.find(n)).unwrap_or(Mat::RUBBLE)
        };
        Grounds {
            lush: first(["climates:lush_grass", "core:grass"]),
            snow: first(["climates:snow", "core:bone"]),
            ice: first(["core:ice", "core:stone"]),
            red_rock: first(["climates:red_rock", "core:clay"]),
            pale_rock: first(["climates:pale_rock", "core:clay"]),
            basalt: first(["climates:basalt", "core:dark_stone"]),
            ash: first(["climates:ash", "core:dark_stone"]),
            ember: first(["climates:ember", "core:lamp"]),
            reef: first(["climates:reef", "core:clay"]),
            crystal: first(["climates:crystal", "core:lamp"]),
            root: first(["climates:giant_log", "core:oak_log"]),
            leaves: first(["climates:giant_leaves", "core:leaves"]),
            moss: first(["core:moss", "core:leaves"]),
        }
    }
}
