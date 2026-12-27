//! Day and night. The sun goes around the whole world, so on a planet it is day on one side
//! and night on the other, and a player can walk away from the night. On the island "up" is
//! the same everywhere and so is the time.

use crate::defs::Rules;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Day,
    /// The sun goes down.
    Dusk,
    Night,
    /// The sun comes up.
    Dawn,
}

/// Seconds of play since the world began.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub seconds: f64,
}

impl Clock {
    pub fn step(&mut self, dt: f32) {
        self.seconds += dt as f64;
    }

    /// Whole days plus the part of this one: 2.5 is noon of the third day (on the island).
    pub fn days(&self, rules: &Rules) -> f64 {
        let n = &rules.numbers.clock;
        self.seconds / n.day_seconds as f64 + n.start as f64
    }

    /// 1 = the first day. It changes at midnight of the island.
    pub fn day(&self, rules: &Rules) -> u32 {
        self.days(rules) as u32 + 1
    }

    /// Hour of the day on the island, 0 to 24, for the screen.
    pub fn hour(&self, rules: &Rules) -> f32 {
        (self.days(rules).fract() * 24.0) as f32
    }

    /// Unit vector from the world to the sun.
    pub fn sun(&self, rules: &Rules) -> Vec3 {
        let axis = Vec3::from(rules.numbers.clock.axis).normalize_or(Vec3::Z);
        // The highest place of the sun lies toward +Y, which is up on the island.
        let noon = crate::level(Vec3::Y, axis).normalize_or(crate::sides(axis).0);
        let angle = (self.days(rules).fract() as f32 - 0.5) * TAU;
        Quat::from_axis_angle(axis, angle) * noon
    }

    /// The moon stands opposite to the sun, a little beside, and goes around once in 8 days.
    pub fn moon(&self, rules: &Rules) -> Vec3 {
        let axis = Vec3::from(rules.numbers.clock.axis).normalize_or(Vec3::Z);
        let late = (self.days(rules) / 8.0).fract() as f32;
        Quat::from_axis_angle(axis, TAU * (0.5 + late)) * self.sun(rules)
    }

    /// Height of the sun over the ground at a place: 1 = straight above, -1 = straight below.
    pub fn sun_height(&self, rules: &Rules, up: Vec3) -> f32 {
        self.sun(rules).dot(up)
    }

    /// Light of the sky at a place, 0 to 1.
    pub fn daylight(&self, rules: &Rules, up: Vec3) -> f32 {
        let n = &rules.numbers.clock;
        let (lo, hi) = (n.night_below, n.day_above.max(n.night_below + 0.01));
        let x = ((self.sun_height(rules, up) - lo) / (hi - lo)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    }

    pub fn phase(&self, rules: &Rules, up: Vec3) -> Phase {
        let n = &rules.numbers.clock;
        let h = self.sun_height(rules, up);
        if h <= n.night_below {
            return Phase::Night;
        }
        if h >= n.day_above {
            return Phase::Day;
        }
        let soon = Clock { seconds: self.seconds + 1.0 };
        if soon.sun_height(rules, up) > h { Phase::Dawn } else { Phase::Dusk }
    }

    pub fn is_night(&self, rules: &Rules, up: Vec3) -> bool {
        self.phase(rules, up) == Phase::Night
    }
}
