//! Things that lie on the ground, and seeds that become trees.

use crate::adventure::Event;
use crate::bag::{Bag, Slot};
use crate::defs::Rules;
use crate::{World, ground, up_at};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// A heap of things that a player can walk over to pick up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pile {
    pub at: Vec3,
    pub things: Vec<Slot>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Piles {
    pub all: Vec<Pile>,
}

const MAX_PILES: usize = 256;
/// Heaps nearer than this become one.
const JOIN_M: f32 = 1.0;
pub const PICK_UP_M: f32 = 1.8;

impl Piles {
    pub fn drop(&mut self, at: Vec3, things: impl IntoIterator<Item = Slot>) {
        let things: Vec<Slot> = things.into_iter().filter(|s| s.count > 0).collect();
        if things.is_empty() {
            return;
        }
        let near = self.all.iter().position(|p| p.at.distance(at) < JOIN_M);
        // When there are too many, the nearest one takes it. Nothing is ever lost.
        let place = near.or_else(|| {
            let nearest = |a: &usize, b: &usize| {
                self.all[*a].at.distance(at).total_cmp(&self.all[*b].at.distance(at))
            };
            (self.all.len() >= MAX_PILES).then(|| (0..self.all.len()).min_by(nearest)).flatten()
        });
        let pile = match place {
            Some(i) => &mut self.all[i],
            None => {
                self.all.push(Pile { at, things: Vec::new() });
                let last = self.all.len() - 1;
                &mut self.all[last]
            }
        };
        for t in things {
            let same = |s: &&mut Slot| (&s.key, s.wear, s.level) == (&t.key, t.wear, t.level);
            match pile.things.iter_mut().find(same) {
                Some(s) => s.count += t.count,
                None => pile.things.push(t),
            }
        }
    }

    /// Picks up what lies near the feet. Returns what came into the bag.
    pub fn pick_up(&mut self, rules: &Rules, bag: &mut Bag, feet: Vec3) -> Vec<Slot> {
        let mut got = Vec::new();
        for p in self.all.iter_mut().filter(|p| p.at.distance(feet) < PICK_UP_M) {
            let things = std::mem::take(&mut p.things);
            for t in things {
                let all = t.count;
                let rest = bag.add(rules, t.clone());
                let taken = all - rest.as_ref().map_or(0, |r| r.count);
                if taken > 0 {
                    got.push(Slot { count: taken, ..t });
                }
                p.things.extend(rest);
            }
        }
        self.all.retain(|p| !p.things.is_empty());
        got
    }

    /// Heaps fall when the ground below them is dug away. One heap is looked at per step.
    pub fn step(&mut self, w: &dyn World, tick: u64) {
        let many = self.all.len() as u64;
        if many == 0 {
            return;
        }
        let p = &mut self.all[(tick % many) as usize];
        let up = up_at(w, p.at);
        if !w.solid(p.at - up * 0.15)
            && let Some(g) = ground(w, p.at + up * 0.1, 0.0, 64.0)
        {
            p.at = g;
        }
    }
}

/// A seed in the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plant {
    pub seed: String,
    /// The ground at its foot.
    pub at: Vec3,
    pub seconds_left: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CannotPlant {
    NotASeed,
    /// It does not grow on this ground.
    Ground,
    /// Something is above it, or another plant is too near.
    Room,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plants {
    pub all: Vec<Plant>,
}

impl Plants {
    /// `at` is a point on top of the ground.
    pub fn plant(&mut self, rules: &Rules, w: &dyn World, seed: &str, at: Vec3) -> Result<(), CannotPlant> {
        let def = rules.items.get(seed).and_then(|i| i.plant.as_ref()).ok_or(CannotPlant::NotASeed)?;
        let up = up_at(w, at);
        let below = w.material(at - up * 0.12);
        if !below.is_some_and(|m| rules.fits_any(m, &def.ground)) {
            return Err(CannotPlant::Ground);
        }
        let blocked = crate::ray(w, at + up * 0.15, up, def.room).is_some();
        if blocked || self.all.iter().any(|p| p.at.distance(at) < 2.0) {
            return Err(CannotPlant::Room);
        }
        self.all.push(Plant { seed: seed.into(), at, seconds_left: def.minutes * 60.0 });
        Ok(())
    }

    /// `speed` is 1 by day and less at night or without light.
    pub fn step(&mut self, rules: &Rules, w: &dyn World, speed: f32, dt: f32, out: &mut Vec<Event>) {
        self.all.retain_mut(|p| {
            let Some(def) = rules.items.get(&p.seed).and_then(|i| i.plant.as_ref()) else {
                // The mod is gone. The seed waits for it.
                return true;
            };
            p.seconds_left -= dt * speed;
            if p.seconds_left > 0.0 {
                return true;
            }
            let up = up_at(w, p.at);
            if !w.solid(p.at - up * 0.12) {
                // The ground was dug away.
                return false;
            }
            if crate::ray(w, p.at + up * 0.15, up, def.room).is_some() {
                // Somebody built over it. It waits a minute and tries again.
                p.seconds_left = 60.0;
                return true;
            }
            out.push(Event::Grow { prefab: def.prefab.clone(), at: p.at, up });
            false
        });
    }
}
