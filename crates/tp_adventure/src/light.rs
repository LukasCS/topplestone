//! How bright a place is, for creatures that fear light. This is a rule, not a picture: the
//! drawing has its own light, but both use the same lamps.

use crate::defs::Rules;
use crate::{Clock, World, ray, sees, up_at};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A lamp, a fire, a torch in a hand, an awake Heart.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    pub at: Vec3,
    /// Metres. At this distance the light ends.
    pub radius: f32,
}

/// Size of the boxes in which lamps are looked up.
const CELL_M: f32 = 8.0;
/// Longest radius of a lamp.
pub const MAX_RADIUS: f32 = 40.0;

/// All lamps that stand in the world. The simulation adds one when a glowing voxel is placed
/// and removes it when the voxel breaks. It is not saved: it can be read from the world.
#[derive(Clone, Debug, Default)]
pub struct Lamps {
    cells: BTreeMap<[i32; 3], Vec<Lamp>>,
    largest: f32,
    /// Lamps that move or burn only now: the torch in the hand, burning wood. Set every step.
    pub moving: Vec<Lamp>,
}

fn cell(p: Vec3) -> IVec3 {
    (p / CELL_M).floor().as_ivec3()
}

impl Lamps {
    pub fn add(&mut self, at: Vec3, radius: f32) {
        if !at.is_finite() || self.cells.get(&cell(at).to_array()).is_some_and(|c| c.iter().any(|l| near(l.at, at))) {
            return;
        }
        let radius = radius.clamp(0.0, MAX_RADIUS);
        self.largest = self.largest.max(radius);
        self.cells.entry(cell(at).to_array()).or_default().push(Lamp { at, radius });
    }

    pub fn remove(&mut self, at: Vec3) {
        let key = cell(at).to_array();
        if let Some(c) = self.cells.get_mut(&key) {
            c.retain(|l| !near(l.at, at));
            if c.is_empty() {
                self.cells.remove(&key);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.cells.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Light of the lamps at a point, 0 to 1. Walls stop it. The strongest lamp counts:
    /// many weak ones do not add up to a bright one.
    pub fn at(&self, w: &dyn World, p: Vec3) -> f32 {
        let mut found: Vec<(f32, Vec3)> = Vec::new();
        let mut look = |l: &Lamp| {
            let d = l.at.distance(p);
            if d < l.radius {
                found.push((1.0 - d / l.radius, l.at));
            }
        };
        self.moving.iter().for_each(&mut look);
        if !self.cells.is_empty() {
            let (lo, hi) = (cell(p - self.largest), cell(p + self.largest));
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        self.cells.get(&[x, y, z]).into_iter().flatten().for_each(&mut look);
                    }
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        // The first one that is not behind a wall is the strongest.
        found.into_iter().take(12).find(|(_, at)| sees(w, p, *at)).map_or(0.0, |(l, _)| l)
    }
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance_squared(b) < 0.02
}

/// How far up one looks for a roof.
const SKY_M: f32 = 24.0;

/// Is there nothing above this point?
pub fn open_sky(w: &dyn World, at: Vec3) -> bool {
    ray(w, at, up_at(w, at), SKY_M).is_none()
}

/// Brightness of a place, 0 to 1: the sky or the strongest lamp.
pub fn brightness(rules: &Rules, w: &dyn World, clock: &Clock, lamps: &Lamps, at: Vec3) -> f32 {
    let day = clock.daylight(rules, up_at(w, at));
    let sky = if day <= 0.0 {
        0.0
    } else if open_sky(w, at) {
        day
    } else {
        // A little light comes in everywhere by day.
        day * 0.15
    };
    if sky > 0.95 { sky } else { sky.max(lamps.at(w, at)) }
}
