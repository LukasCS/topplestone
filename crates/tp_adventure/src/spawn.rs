//! When and where night creatures come: at night, in the dark, out of sight, never many.

use crate::beasts::Senses;
use crate::light::brightness;
use crate::{Phase, World, ground, roll, sees, sides, up_at};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spawner {
    /// Nights that this player has seen begin.
    pub nights: u32,
    /// Seconds of this night so far. 0 = day.
    dark_for: f32,
    /// Seconds until the next one may come.
    wait: f32,
    tries: u32,
}

impl Spawner {
    /// How many may be there in this night.
    pub fn most(&self, s: &Senses) -> u32 {
        let n = &s.rules.numbers.night;
        let more = (self.nights.saturating_sub(1) as f32 * n.more_each_night) as u32;
        (n.first_night + more).min(n.at_most)
    }

    /// Returns a place for a new one. `there` = how many live now.
    pub fn step(&mut self, s: &Senses, there: u32) -> Option<Vec3> {
        let n = &s.rules.numbers.night;
        let player = s.player?;
        if s.clock.phase(s.rules, up_at(s.w, player.feet)) != Phase::Night {
            self.dark_for = 0.0;
            return None;
        }
        if self.dark_for == 0.0 {
            self.nights += 1;
            self.wait = n.wait;
        }
        self.dark_for += s.dt;
        self.wait -= s.dt;
        if self.wait > 0.0 || there >= self.most(s) || n.beast.is_empty() {
            return None;
        }
        // One look at one place each time.
        self.wait = 0.5;
        self.tries = self.tries.wrapping_add(1);
        let r = |salt: u64| roll(s.seed, self.tries as u64 | 1 << 40, salt);
        let up = up_at(s.w, player.feet);
        let (x, z) = sides(up);
        let angle = r(1) * TAU;
        let far = n.nearest + (n.farthest - n.nearest) * r(2);
        let aim = player.feet + (x * angle.cos() + z * angle.sin()) * far;
        let at = place(s.w, aim)?;
        if at.distance(player.feet) < n.nearest * 0.9 {
            return None;
        }
        let head = at + up_at(s.w, at) * 1.2;
        // Not where it is bright, and not before the eyes of the player.
        if brightness(s.rules, s.w, s.clock, s.lamps, head) > n.light_below {
            return None;
        }
        if at.distance(player.feet) < 24.0 && sees(s.w, player.middle, head) {
            return None;
        }
        self.wait = n.every * (0.7 + 0.6 * r(3));
        Some(at)
    }
}

/// Ground near a point with room for a creature above it.
pub fn place(w: &dyn World, aim: Vec3) -> Option<Vec3> {
    for above in [3.0, 8.0, 14.0] {
        let Some(g) = ground(w, aim, above, 16.0) else { continue };
        let up = up_at(w, g);
        if (1..=8).all(|i| !w.solid(g + up * (i as f32 * 0.25))) {
            return Some(g);
        }
    }
    None
}
