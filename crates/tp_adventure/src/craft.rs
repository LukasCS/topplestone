//! Crafting: which recipes a player knows, what can be made here and now, and the work that
//! is going on. Stations stand in the world as voxels; one whose voxels are broken stops
//! working.

use crate::bag::{Bag, Slot};
use crate::defs::{Rules, StationDef};
use crate::{VOXEL_M, World, level, sides, up_at};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A station that stands in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub key: String,
    /// Middle of its foot, in metres.
    pub at: Vec3,
    /// Level direction of its front.
    pub front: Vec3,
    /// Things inside, for chests.
    pub inside: Bag,
}

impl Station {
    /// Middles of its voxels in the world, with their materials. On a planet the boxes are
    /// turned to the ground at this place.
    pub fn voxels<'r>(&self, w: &dyn World, def: &'r StationDef) -> Vec<(Vec3, &'r str)> {
        let up = up_at(w, self.at);
        let front = level(self.front, up).normalize_or(sides(up).0);
        let left = up.cross(front);
        let mut out: Vec<(Vec3, &str)> = Vec::new();
        for b in &def.boxes {
            for y in 0..b.size[1] {
                for z in 0..b.size[2] {
                    for x in 0..b.size[0] {
                        let v = Vec3::new(
                            (b.min[0] + x) as f32 + 0.5,
                            (b.min[1] + y) as f32 + 0.5,
                            (b.min[2] + z) as f32 + 0.5,
                        ) * VOXEL_M;
                        out.push((self.at + left * v.x + up * v.y + front * v.z, &b.mat));
                    }
                }
            }
        }
        out
    }

    /// Where it shines from, and how far. Add this to `Adventure::lamps` when the voxels are
    /// written, and take it away when they are broken. `None` = it gives no light.
    pub fn lamp(&self, w: &dyn World, def: &StationDef) -> Option<(Vec3, f32)> {
        if def.light <= 0.0 {
            return None;
        }
        let up = up_at(w, self.at);
        let glowing: Vec<Vec3> =
            self.voxels(w, def).into_iter().filter(|v| v.1 == "core:lamp").map(|v| v.0).collect();
        let middle = glowing.iter().sum::<Vec3>() / glowing.len().max(1) as f32;
        let from = if glowing.is_empty() { self.at } else { middle };
        // The first free place above the glow.
        let free = (0..12).map(|i| from + up * (i as f32 * 0.125)).find(|p| !w.solid(*p));
        Some((free.unwrap_or(from) + up * 0.06, def.light))
    }

    /// Share of its voxels that still stand.
    pub fn whole(&self, w: &dyn World, def: &StationDef) -> f32 {
        let all = self.voxels(w, def);
        let there = all.iter().filter(|(p, m)| w.material(*p) == Some(*m)).count();
        there as f32 / all.len().max(1) as f32
    }
}

/// Work that is going on. The costs were paid at the start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub recipe: String,
    pub seconds_left: f32,
    pub paid: Vec<Slot>,
}

/// Why something cannot be made.
#[derive(Clone, Debug, PartialEq)]
pub enum CannotMake {
    NoSuchRecipe,
    /// Name of the station that is not near.
    Station(String),
    /// Names, and voxels or pieces that are missing.
    Missing(Vec<(String, u32)>),
    /// Already working at `MAX_JOBS` things.
    Busy,
}

pub const MAX_JOBS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workshop {
    /// Things and materials that were ever in the bag. They decide which recipes are shown.
    pub seen: BTreeSet<String>,
    pub jobs: Vec<Job>,
}

impl Workshop {
    /// Remembers a thing. Returns the recipes that are known for the first time now.
    pub fn see<'r>(&mut self, rules: &'r Rules, key: &str) -> Vec<&'r str> {
        if self.seen.contains(key) {
            return Vec::new();
        }
        let before: Vec<bool> = rules.recipes.iter().map(|r| self.knows(rules, r)).collect();
        self.seen.insert(key.into());
        rules
            .recipes
            .iter()
            .zip(before)
            .filter(|(r, was)| !was && self.knows(rules, r))
            .map(|(r, _)| r.key.as_str())
            .collect()
    }

    /// A recipe is known when one of its parts was found. So the list grows by playing, and
    /// a new player sees a short one.
    pub fn knows(&self, rules: &Rules, r: &crate::defs::RecipeDef) -> bool {
        r.needs.keys().any(|n| match n.strip_prefix('#') {
            None => self.seen.contains(n),
            Some(_) => self.seen.iter().any(|s| rules.fits(s, n)),
        })
    }

    /// `near` = names of the stations around the player.
    pub fn can_make(
        &self,
        rules: &Rules,
        bag: &Bag,
        near: &[&str],
        recipe: &str,
    ) -> Result<(), CannotMake> {
        let r = rules.recipe(recipe).ok_or(CannotMake::NoSuchRecipe)?;
        if let Some(s) = &r.station
            && !near.contains(&s.as_str())
        {
            return Err(CannotMake::Station(s.clone()));
        }
        let missing = bag.missing(rules, &r.needs);
        if !missing.is_empty() {
            return Err(CannotMake::Missing(missing));
        }
        if self.jobs.len() >= MAX_JOBS {
            return Err(CannotMake::Busy);
        }
        Ok(())
    }

    /// Pays and starts the work.
    pub fn make(
        &mut self,
        rules: &Rules,
        bag: &mut Bag,
        near: &[&str],
        recipe: &str,
    ) -> Result<(), CannotMake> {
        self.can_make(rules, bag, near, recipe)?;
        let r = rules.recipe(recipe).ok_or(CannotMake::NoSuchRecipe)?;
        let paid = bag.pay(rules, &r.needs).ok_or(CannotMake::Missing(Vec::new()))?;
        self.jobs.push(Job { recipe: recipe.into(), seconds_left: r.seconds, paid });
        Ok(())
    }

    /// Stops one job and gives the costs back.
    pub fn cancel(&mut self, at: usize) -> Vec<Slot> {
        if at < self.jobs.len() { self.jobs.remove(at).paid } else { Vec::new() }
    }

    /// One thing is worked at after the other. Returns what is ready. Work at a station
    /// rests while the player is not near it.
    pub fn step(&mut self, rules: &Rules, near: &[&str], dt: f32) -> Option<Slot> {
        let job = self.jobs.first_mut()?;
        let Some(r) = rules.recipe(&job.recipe) else {
            // A mod was taken away. The parts come back one by one.
            let part = job.paid.pop();
            if job.paid.is_empty() {
                self.jobs.remove(0);
            }
            return part;
        };
        if r.station.as_ref().is_some_and(|s| !near.contains(&s.as_str())) {
            return None;
        }
        job.seconds_left -= dt;
        if job.seconds_left > 0.0 {
            return None;
        }
        self.jobs.remove(0);
        Some(Slot::new(&r.makes, rules.count(&r.makes, r.amount)))
    }
}
