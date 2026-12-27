//! Blows and shots: what they meet first, a creature or a wall, and what happens there.

use crate::beasts::{Body, Critter};
use crate::bag::Slot;
use crate::defs::Rules;
use crate::gear::Blow;
use crate::{World, ray};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The first thing on the line of a blow or a shot.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Struck {
    Nothing,
    /// A solid voxel of the world. The simulation breaks it with the power of the tool.
    World { at: Vec3, distance: f32 },
    /// Number in the list of creatures, and the voxel of a body part.
    Critter { index: usize, spot: Option<(usize, IVec3)>, at: Vec3, distance: f32 },
}

/// Looks along a line. A creature behind a wall is safe.
pub fn first_on_line(
    rules: &Rules,
    bodies: &BTreeMap<String, Body>,
    w: &dyn World,
    critters: &[Critter],
    from: Vec3,
    dir: Vec3,
    reach: f32,
) -> Struck {
    let wall = ray(w, from, dir, reach);
    let max = wall.map_or(reach, |p| p.0);
    let hit = critters
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let def = rules.beasts.get(&c.key)?;
            let (d, spot) = c.hit_by_ray(def, bodies.get(&c.key), w, from, dir, max)?;
            Some((d, i, spot))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match (hit, wall) {
        (Some((distance, index, spot)), _) => {
            Struck::Critter { index, spot, at: from + dir * distance, distance }
        }
        (None, Some((distance, at))) => Struck::World { at, distance },
        (None, None) => Struck::Nothing,
    }
}

/// A stone or a spear in the air.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// What flies. It lies on the ground afterwards if it is a thing, not a material.
    pub what: Option<Slot>,
    pub at: Vec3,
    pub vel: Vec3,
    pub gravity: f32,
    pub hurt: f32,
    pub power: f32,
    pub radius: f32,
    pub push: f32,
    pub seconds: f32,
}

/// A shot flies at most this long.
const MAX_SECONDS: f32 = 8.0;

impl Shot {
    pub fn blow(&self) -> Blow {
        Blow {
            power: self.power,
            radius: self.radius,
            hurt: self.hurt,
            push: self.push,
            ..Default::default()
        }
    }

    /// Flies on. `None` = still in the air.
    pub fn step(
        &mut self,
        rules: &Rules,
        bodies: &BTreeMap<String, Body>,
        w: &dyn World,
        critters: &[Critter],
        dt: f32,
    ) -> Option<Struck> {
        self.seconds += dt;
        if self.seconds > MAX_SECONDS || w.wet(self.at) {
            return Some(Struck::Nothing);
        }
        self.vel += w.down(self.at) * self.gravity * dt;
        let way = self.vel * dt;
        let far = way.length();
        if far < 1e-5 {
            return None;
        }
        let struck = first_on_line(rules, bodies, w, critters, self.at, way / far, far);
        self.at += way;
        match struck {
            Struck::Nothing => None,
            s => Some(s),
        }
    }
}

/// Damage of a blast at a distance: full in the inner third, nothing at one and a half
/// times its radius. A wall between takes three quarters away.
pub fn blast_hurt(power: f32, radius: f32, distance: f32, behind_wall: bool) -> f32 {
    let far = radius.max(0.1) * 1.5;
    let share = (1.0 - (distance - radius / 3.0) / (far - radius / 3.0)).clamp(0.0, 1.0);
    power * 0.8 * share * if behind_wall { 0.25 } else { 1.0 }
}

/// Damage by a falling piece: it grows with the root of its energy, so a roof hurts and a
/// tower is the end, but a small board only stings.
pub fn piece_hurt(mass_kg: f32, speed: f32) -> f32 {
    if speed < 2.0 {
        return 0.0;
    }
    let joule = 0.5 * mass_kg.max(0.0) * speed * speed;
    (joule / 60.0).sqrt()
}
