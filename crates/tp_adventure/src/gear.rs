//! The tool in the hand: what one blow does, how it wears, how it is repaired and made better.

use crate::bag::{Bag, Slot};
use crate::defs::{Costs, HAND, Rules, ToolDef};
use glam::Vec3;

/// What one blow does.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Blow {
    /// For voxels of the world, of loose pieces and of shells.
    pub power: f32,
    /// Metres.
    pub radius: f32,
    pub reach: f32,
    /// Damage to a creature.
    pub hurt: f32,
    /// Metres per second.
    pub push: f32,
    /// Seconds until the next one.
    pub pause: f32,
}

/// The tool in a slot; anything else counts as the bare hand.
pub fn tool_of<'r>(rules: &'r Rules, slot: Option<&Slot>) -> &'r ToolDef {
    slot.and_then(|s| rules.tool(&s.key)).unwrap_or_else(|| &rules.tools[HAND])
}

/// Blows until this tool is blunt. `None` = never.
pub fn uses(rules: &Rules, def: &ToolDef, level: u8) -> Option<u32> {
    let better = 1.0 + rules.numbers.tools.better_uses * level as f32;
    (def.uses > 0).then_some((def.uses as f32 * better) as u32)
}

pub fn is_blunt(rules: &Rules, slot: &Slot) -> bool {
    let all = rules.tool(&slot.key).and_then(|d| uses(rules, d, slot.level));
    all.is_some_and(|all| slot.wear >= all)
}

/// 1 = new, 0 = blunt. For the bar on the screen.
pub fn sharp(rules: &Rules, slot: &Slot) -> f32 {
    let all = rules.tool(&slot.key).and_then(|d| uses(rules, d, slot.level));
    all.map_or(1.0, |all| 1.0 - (slot.wear as f32 / all.max(1) as f32).min(1.0))
}

/// The blow of the tool in this slot, before it is known what it hits.
pub fn blow(rules: &Rules, slot: Option<&Slot>) -> Blow {
    let def = tool_of(rules, slot);
    let n = &rules.numbers.tools;
    let level = slot.filter(|_| def.key != HAND).map_or(0, |s| s.level);
    let mut more = 1.0 + n.better_power * level as f32;
    if slot.is_some_and(|s| is_blunt(rules, s)) {
        more *= n.blunt_power;
    }
    Blow {
        power: def.power * more,
        radius: def.radius,
        reach: def.reach,
        hurt: def.hurt * more,
        push: def.push,
        pause: 1.0 / def.rate,
    }
}

/// Is the tool made for this material?
pub fn good_on(rules: &Rules, def: &ToolDef, material: &str) -> bool {
    def.good_on.is_empty() || rules.fits_any(material, &def.good_on)
}

/// The power of a blow on this material. 0 = too hard for this tool: it only makes a noise
/// and nothing adds up. The game adds up the powers of fresh blows on one place and breaks
/// what is less tough than the sum.
pub fn power_on(rules: &Rules, slot: Option<&Slot>, material: &str, toughness: u16) -> f32 {
    let n = &rules.numbers.tools;
    let mut power = blow(rules, slot).power;
    if !good_on(rules, tool_of(rules, slot), material) {
        power *= n.wrong_power;
    }
    if toughness == u16::MAX || power < toughness as f32 * n.too_hard { 0.0 } else { power }
}

/// Blows until a material breaks, if the player keeps on. `None` = never with this tool.
/// Old blows are forgotten after `adds_up_seconds`, so a slow weak tool may never get there.
pub fn blows_needed(rules: &Rules, slot: Option<&Slot>, material: &str, toughness: u16) -> Option<u32> {
    let power = power_on(rules, slot, material, toughness);
    // "Breaks" means: more power than toughness.
    let n = (power > 0.0).then(|| (toughness as f32 / power).floor() as u32 + 1)?;
    let time = (n - 1) as f32 / tool_of(rules, slot).rate;
    (time <= rules.numbers.tools.adds_up_seconds).then_some(n)
}

/// Blows that hit something. True when the tool has just become blunt.
pub fn wear(rules: &Rules, slot: &mut Slot, blows: u32) -> bool {
    let Some(all) = rules.tool(&slot.key).and_then(|d| uses(rules, d, slot.level)) else {
        return false;
    };
    let before = slot.wear;
    slot.wear = slot.wear.saturating_add(blows).min(all);
    before < all && slot.wear >= all
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CannotFix {
    NotATool,
    /// It is sharp, or as good as it can get.
    NothingToDo,
    /// Something is missing in the bag.
    Costs,
}

/// Costs of making this tool sharp again. They follow the wear.
pub fn repair_costs(rules: &Rules, slot: &Slot) -> Costs {
    let share = 1.0 - sharp(rules, slot);
    match rules.tool(&slot.key) {
        Some(def) if share > 0.0 => def.repair.iter().map(|(k, v)| (k.clone(), v * share)).collect(),
        _ => Costs::new(),
    }
}

/// Makes a tool in the bag sharp again.
pub fn repair(rules: &Rules, bag: &mut Bag, at: usize) -> Result<(), CannotFix> {
    let slot = bag.get(at).ok_or(CannotFix::NotATool)?;
    if !rules.tools.contains_key(&slot.key) {
        return Err(CannotFix::NotATool);
    }
    if slot.wear == 0 {
        return Err(CannotFix::NothingToDo);
    }
    bag.pay(rules, &repair_costs(rules, slot)).ok_or(CannotFix::Costs)?;
    if let Some(s) = &mut bag.slots[at] {
        s.wear = 0;
    }
    Ok(())
}

/// Makes a tool in the bag one step better: stronger, lasts longer, and sharp again.
pub fn improve(rules: &Rules, bag: &mut Bag, at: usize) -> Result<u8, CannotFix> {
    let slot = bag.get(at).ok_or(CannotFix::NotATool)?;
    let def = rules.tool(&slot.key).ok_or(CannotFix::NotATool)?;
    if def.improve.is_empty() || slot.level >= rules.numbers.tools.best_level {
        return Err(CannotFix::NothingToDo);
    }
    bag.pay(rules, &def.improve).ok_or(CannotFix::Costs)?;
    let s = bag.slots[at].as_mut().ok_or(CannotFix::NotATool)?;
    s.level += 1;
    s.wear = 0;
    Ok(s.level)
}

/// The ball for breaking voxels lies a little inside of the thing that was hit.
pub fn bite_center(hit: Vec3, dir: Vec3, radius: f32) -> Vec3 {
    hit + dir * (radius * 0.4)
}
