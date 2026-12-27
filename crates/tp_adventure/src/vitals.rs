//! Health, falling, food and breath of the player.

use crate::bag::Slot;
use crate::defs::{FoodDef, Rules};
use serde::{Deserialize, Serialize};

/// What hurt. For the message and the sound.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Fall,
    Water,
    Fire,
    Blast,
    /// A falling piece.
    Piece,
    Beast,
}

/// Food that is still working.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Meal {
    heals_per_second: f32,
    seconds: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub health: f32,
    /// 100 = full, 0 = hungry. Hunger never kills.
    pub food: f32,
    /// Seconds of air left.
    pub breath: f32,
    meals: Vec<Meal>,
    /// Seconds since the last blow.
    calm: f32,
    /// Seconds in which another blow does not count.
    mercy: f32,
}

/// What a landing did.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Landing {
    pub hurt: f32,
    /// Power and radius in metres of the hole in the ground under the feet.
    pub breaks: Option<(f32, f32)>,
}

impl Vitals {
    pub fn new(rules: &Rules) -> Vitals {
        Vitals {
            health: rules.numbers.health.max,
            food: rules.numbers.food.start,
            breath: rules.numbers.health.breath_seconds,
            meals: Vec::new(),
            calm: 1000.0,
            mercy: 0.0,
        }
    }

    pub fn fainted(&self) -> bool {
        self.health <= 0.0
    }

    /// Walking speed, 1 = normal.
    pub fn speed(&self, rules: &Rules) -> f32 {
        if self.food <= 0.0 { rules.numbers.food.empty_speed } else { 1.0 }
    }

    /// Takes damage. Returns what really counted. Blows that follow at once do not count,
    /// so several creatures together cannot kill in one moment. Damage that comes a little
    /// in every step (fire, water) must use [`Vitals::burn`].
    pub fn hurt(&mut self, rules: &Rules, amount: f32) -> f32 {
        if self.mercy > 0.0 || amount <= 0.0 || self.fainted() {
            return 0.0;
        }
        self.mercy = rules.numbers.health.mercy;
        self.burn(amount)
    }

    /// Damage without the pause between blows.
    pub fn burn(&mut self, amount: f32) -> f32 {
        let real = amount.clamp(0.0, self.health.max(0.0));
        if real > 0.0 {
            self.health -= real;
            self.calm = 0.0;
        }
        real
    }

    /// The body stopped after falling with this speed (metres per second, down). It depends
    /// on the speed, not on the height, so it is also right where things fall more slowly.
    pub fn landing(rules: &Rules, speed: f32, ground: Option<&str>, wet: bool) -> Landing {
        let n = &rules.numbers.health;
        if wet || speed <= n.safe_fall {
            return Landing::default();
        }
        let soft = ground.is_some_and(|m| rules.fits_any(m, &n.soft));
        let share = if soft { n.soft_share } else { 1.0 };
        let breaks = (speed >= n.fall_breaks)
            .then(|| (speed * 2.0, (0.25 + (speed - n.fall_breaks) * 0.04).min(1.0)));
        Landing { hurt: (speed - n.safe_fall) * n.fall_hurt * share, breaks }
    }

    /// Eats one piece. False if the player is full and the food does not heal either.
    pub fn eat(&mut self, rules: &Rules, food: &FoodDef) -> bool {
        let needs_health = self.health < rules.numbers.health.max && food.heals > 0.0;
        if self.food >= 99.0 && !needs_health {
            return false;
        }
        self.food = (self.food + food.fills).min(100.0);
        if food.heals > 0.0 {
            // Three meals work at the same time; more push the oldest away.
            if self.meals.len() >= 3 {
                self.meals.remove(0);
            }
            self.meals.push(Meal { heals_per_second: food.heals / food.seconds, seconds: food.seconds });
        }
        true
    }

    /// Hunger, healing and breath. `effort` is 1 for walking and more for running and
    /// working. Returns the damage by water.
    pub fn step(&mut self, rules: &Rules, under_water: bool, effort: f32, dt: f32) -> f32 {
        let n = &rules.numbers;
        self.mercy = (self.mercy - dt).max(0.0);
        self.calm += dt;
        self.food = (self.food - 100.0 / n.food.lasts_seconds * effort * dt).max(0.0);
        let mut more = 0.0;
        for m in &mut self.meals {
            more += m.heals_per_second * dt.min(m.seconds);
            m.seconds -= dt;
        }
        self.meals.retain(|m| m.seconds > 0.0);
        if self.food >= n.food.well_fed && self.calm >= n.health.heal_wait {
            more += n.health.heals * dt;
        }
        if !self.fainted() {
            self.health = (self.health + more).min(n.health.max);
        }
        if !under_water {
            // Four times as fast as it went.
            self.breath = (self.breath + 4.0 * dt).min(n.health.breath_seconds);
            return 0.0;
        }
        self.breath -= dt;
        if self.breath > 0.0 {
            return 0.0;
        }
        self.breath = 0.0;
        self.burn(n.health.drown_hurt * dt)
    }

    /// Awake again after fainting.
    pub fn wake(&mut self, rules: &Rules) {
        let food = self.food.max(rules.numbers.food.well_fed + 10.0).min(100.0);
        *self = Vitals { food, health: rules.numbers.health.max * 0.6, ..Vitals::new(rules) };
    }
}

/// A shield takes its share of a blow from the front and wears. Returns what comes through.
/// The slot is empty afterwards if the shield broke.
pub fn shield(rules: &Rules, slot: &mut Option<Slot>, amount: f32) -> f32 {
    let Some(s) = slot else { return amount };
    let Some(g) = rules.items.get(&s.key).and_then(|i| i.guard) else { return amount };
    let left = (g.lasts - s.wear as f32).max(0.0);
    let taken = (amount * g.share).min(left);
    s.wear += taken.ceil() as u32;
    if s.wear as f32 >= g.lasts {
        s.count -= 1;
        s.wear = 0;
        if s.count == 0 {
            *slot = None;
        }
    }
    amount - taken
}
