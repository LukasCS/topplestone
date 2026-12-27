//! What a player carries. Materials are counted in voxels, so that every carved voxel counts
//! and nothing is lost or won by breaking and building again.

use crate::BLOCK;
use crate::defs::{Costs, Rules};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One place in the bag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub key: String,
    /// Voxels of a material, pieces of a thing.
    pub count: u32,
    /// Tools: blows since it was sharp. Shields: damage taken. Torches: seconds burnt.
    pub wear: u32,
    /// Tools: how often it was made better.
    pub level: u8,
}

impl Slot {
    pub fn new(key: &str, count: u32) -> Slot {
        Slot { key: key.into(), count, wear: 0, level: 0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bag {
    pub slots: Vec<Option<Slot>>,
}

impl Bag {
    pub fn new(slots: usize) -> Bag {
        Bag { slots: vec![None; slots] }
    }

    pub fn get(&self, at: usize) -> Option<&Slot> {
        self.slots.get(at)?.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Puts a thing in. Returns what did not fit.
    pub fn add(&mut self, rules: &Rules, mut thing: Slot) -> Option<Slot> {
        if thing.count == 0 {
            return None;
        }
        let most = rules.stack(&thing.key);
        for s in self.slots.iter_mut().flatten() {
            let same = s.key == thing.key && s.wear == thing.wear && s.level == thing.level;
            if same && s.count < most {
                let n = thing.count.min(most - s.count);
                s.count += n;
                thing.count -= n;
                if thing.count == 0 {
                    return None;
                }
            }
        }
        for s in self.slots.iter_mut().filter(|s| s.is_none()) {
            let n = thing.count.min(most);
            *s = Some(Slot { count: n, ..thing.clone() });
            thing.count -= n;
            if thing.count == 0 {
                return None;
            }
        }
        Some(thing)
    }

    /// Voxels or pieces of a thing or of everything in a group.
    pub fn count(&self, rules: &Rules, want: &str) -> u32 {
        self.slots.iter().flatten().filter(|s| rules.fits(&s.key, want)).map(|s| s.count).sum()
    }

    /// Takes so much out, or nothing at all. The last slots are emptied first, so the first
    /// ones, which stand in the tool bar, keep their order.
    pub fn take(&mut self, rules: &Rules, want: &str, count: u32) -> bool {
        if self.count(rules, want) < count {
            return false;
        }
        self.pull(rules, want, count);
        true
    }

    fn pull(&mut self, rules: &Rules, want: &str, mut left: u32) -> Vec<Slot> {
        let mut out = Vec::new();
        for place in self.slots.iter_mut().rev() {
            if left == 0 {
                break;
            }
            let Some(s) = place.as_mut().filter(|s| rules.fits(&s.key, want)) else { continue };
            let n = left.min(s.count);
            out.push(Slot { count: n, ..s.clone() });
            s.count -= n;
            left -= n;
            if s.count == 0 {
                *place = None;
            }
        }
        out
    }

    /// What is missing for these costs: name and voxels or pieces. Empty = enough. One
    /// material is not counted twice when it stands alone and in a group.
    pub fn missing(&self, rules: &Rules, costs: &Costs) -> Vec<(String, u32)> {
        let mut have = self.clone();
        plan(rules, costs)
            .into_iter()
            .filter_map(|(want, count)| {
                let has = have.count(rules, &want).min(count);
                have.pull(rules, &want, has);
                (has < count).then(|| (want, count - has))
            })
            .collect()
    }

    /// Takes the costs out and returns exactly what was taken, or takes nothing.
    pub fn pay(&mut self, rules: &Rules, costs: &Costs) -> Option<Vec<Slot>> {
        if !self.missing(rules, costs).is_empty() {
            return None;
        }
        Some(plan(rules, costs).into_iter().flat_map(|(want, n)| self.pull(rules, &want, n)).collect())
    }

    /// Moves the content of one place to another: joins, swaps or puts it down.
    pub fn swap(&mut self, rules: &Rules, from: usize, to: usize) {
        if from == to || from >= self.slots.len() || to >= self.slots.len() {
            return;
        }
        if let (Some(a), Some(b)) = (self.slots[from].clone(), self.slots[to].as_mut())
            && (&a.key, a.wear, a.level) == (&b.key, b.wear, b.level)
        {
            let n = a.count.min(rules.stack(&a.key).saturating_sub(b.count));
            if n > 0 {
                b.count += n;
                self.slots[from] = (a.count > n).then(|| Slot { count: a.count - n, ..a });
                return;
            }
        }
        self.slots.swap(from, to);
    }

    /// Takes out `count` of one place, for giving, dropping or putting into a chest.
    pub fn split(&mut self, at: usize, count: u32) -> Option<Slot> {
        let place = self.slots.get_mut(at)?;
        let s = place.as_mut()?;
        let n = count.min(s.count);
        let out = Slot { count: n, ..s.clone() };
        s.count -= n;
        if s.count == 0 {
            *place = None;
        }
        (n > 0).then_some(out)
    }

    /// The first place that holds this thing.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == key))
    }

    /// Voxels of each material and pieces of each thing.
    pub fn list(&self) -> BTreeMap<&str, u32> {
        let mut out = BTreeMap::new();
        for s in self.slots.iter().flatten() {
            *out.entry(s.key.as_str()).or_default() += s.count;
        }
        out
    }

    /// Fits a bag of an older save to rules with another size. What has no room is given back.
    pub fn resize(&mut self, rules: &Rules, slots: usize) -> Vec<Slot> {
        if self.slots.len() <= slots {
            self.slots.resize(slots, None);
            return Vec::new();
        }
        let rest: Vec<Slot> = self.slots.split_off(slots).into_iter().flatten().collect();
        rest.into_iter().filter_map(|s| self.add(rules, s)).collect()
    }
}

/// Costs in voxels and pieces. Single names come before groups, so a group never eats what
/// a single name needs.
fn plan(rules: &Rules, costs: &Costs) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> =
        costs.iter().map(|(n, &a)| (n.clone(), rules.count(n, a))).collect();
    out.sort_by_key(|(n, _)| n.starts_with('#'));
    out
}

/// "2.5 blocks" or "3" for the screen.
pub fn amount_text(rules: &Rules, key: &str, count: u32) -> String {
    if rules.unit(key) == 1 {
        return count.to_string();
    }
    let blocks = count as f32 / BLOCK as f32;
    if count == 0 || blocks >= 10.0 || blocks.fract() < 0.05 {
        let word = if blocks as u32 == 1 { "block" } else { "blocks" };
        return format!("{} {word}", blocks.floor());
    }
    format!("{:.1} blocks", blocks.max(0.1))
}
