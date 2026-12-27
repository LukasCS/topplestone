//! All adventure rules of one player in one place. The simulation calls
//! [`Adventure::step`] once per step and carries out the [`Event`]s.
//!
//! Order of one step in the game:
//! 1. move the player; fill an [`Input`];
//! 2. `adventure.step(rules, world, &input, dt, &mut events)`;
//! 3. carry out the events (break, place, spawn, sound);
//! 4. move every creature by its `wish` and write its `motion`.

use crate::bag::{Bag, Slot};
use crate::beasts::{Body, Critter, Mind, Seen, Senses};
use crate::built::Built;
use crate::clock::{Clock, Phase};
use crate::craft::{CannotMake, Station, Workshop};
use crate::defs::{Behaviour, Rules, ToolKind};
use crate::fight::{Shot, Struck, first_on_line};
use crate::gear::{self, Blow};
use crate::grow::{CannotPlant, Piles, Plants};
use crate::light::{Lamp, Lamps, open_sky};
use crate::spawn::Spawner;
use crate::tame::{Cart, Tame};
use crate::vitals::{self, Cause, Vitals};
use crate::{World, sees, up_at};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a player wants to play. It can be changed at any time, in both directions.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Free building: everything unlimited, nothing hurts, nobody hunts.
    #[default]
    Free,
    Adventure,
}

/// How something came apart. It decides how much of it can be used again.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// Broken with the tool in the hand.
    Tool,
    Blast,
    /// A piece that fell and broke, and rubble.
    Fall,
    /// Taken back with undo, or carved off exactly: all of it.
    Exact,
}

/// What happened, for the simulation, the screen and the sounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    // ---- to be carried out in the world ----
    /// Break voxels in this ball that are less tough than the power.
    Crush { at: Vec3, radius: f32, power: f32 },
    /// Put a small nest on top of this voxel.
    Nest { at: Vec3, up: Vec3, material: String },
    /// Put the shape of this name on the ground here.
    Grow { prefab: String, at: Vec3, up: Vec3 },
    /// Move the player to this place: he woke up.
    Woke { at: Vec3 },
    /// Push the player, in metres per second.
    Pushed { push: Vec3 },
    // ---- creatures ----
    Came { id: u32, key: String, at: Vec3 },
    Left { id: u32 },
    /// Beaten. What it drops lies there as a pile.
    Beaten { id: u32, at: Vec3 },
    /// Voxels of a body part that broke off.
    Chipped { id: u32, part: usize, voxels: Vec<IVec3> },
    Regrown { id: u32, part: usize, voxels: Vec<IVec3> },
    /// Draw it in the colours of stone from now on.
    TurnedToStone { id: u32 },
    /// The blow of a creature reaches the player. `step` turns it into `Hurt`.
    Strike { by: u32, cause: Cause, hurt: f32, push: Vec3 },
    /// The gift of a nest. `step` puts it on the ground.
    Gift { at: Vec3, key: String, count: u32 },
    // ---- the player ----
    Got { key: String, count: u32 },
    /// The bag is full; this lies on the ground now.
    NoRoom { key: String, count: u32 },
    /// A recipe is shown from now on.
    Learnt { recipe: String },
    Made { key: String, count: u32 },
    /// The tool in the hand is blunt.
    Blunt { key: String },
    ShieldBroke,
    TorchOut,
    Hurt { cause: Cause, amount: f32 },
    Fainted { at: Vec3 },
    Phase { now: Phase },
    /// Names are listed in `packs/adventure/README.md`.
    Sound { name: &'static str, at: Vec3 },
}

/// What the player does and what the world does to him, in one step.
#[derive(Copy, Clone, Debug, Default)]
pub struct Input {
    pub feet: Vec3,
    pub eye: Vec3,
    /// Speed as the physics left it.
    pub vel: Vec3,
    pub on_ground: bool,
    /// The feet are in water: a fall does not hurt.
    pub wet: bool,
    pub head_under_water: bool,
    /// Running or working makes hungry faster.
    pub effort: bool,
    /// Stands in fire.
    pub burning: bool,
    /// Lies in a bed and wants the night to be over.
    pub sleeping: bool,
    /// The loudest thing of this step: a blast, a landing.
    pub noise: Option<Vec3>,
}

/// Numbers for the end of a day.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    pub broken_voxels: u64,
    pub placed_voxels: u64,
    pub made: u32,
    pub beaten: u32,
    pub fainted: u32,
    pub nights: u32,
    pub nests: u32,
}

/// All adventure rules of one player, and the creatures around him.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Adventure {
    pub mode: Mode,
    pub clock: Clock,
    pub vitals: Vitals,
    pub bag: Bag,
    /// Place in the bag that is in the hand.
    pub hand: usize,
    /// The shield on the arm.
    pub shield: Option<Slot>,
    pub workshop: Workshop,
    pub stations: Vec<Station>,
    pub piles: Piles,
    pub plants: Plants,
    pub built: Built,
    pub critters: Vec<Critter>,
    pub tames: Vec<Tame>,
    pub carts: Vec<Cart>,
    pub shots: Vec<Shot>,
    pub spawner: Spawner,
    /// Where the player wakes up: the last bed, or the start.
    pub wakes_at: Vec3,
    pub tally: Tally,
    /// A torch burns in the hand.
    pub torch: bool,
    seed: u64,
    tick: u64,
    next_id: u32,
    /// Seconds until the next blow.
    pause: f32,
    /// Speed downward in the last step.
    falling: f32,
    phase: Option<Phase>,
    /// Parts of voxels and pieces that are owed.
    owed: BTreeMap<String, f32>,
    /// Lamps of the world. Not saved: the simulation adds them again.
    #[serde(skip)]
    pub lamps: Lamps,
    /// Bodies of the creatures. Not saved: read from the packs.
    #[serde(skip)]
    pub bodies: BTreeMap<String, Body>,
    #[serde(skip)]
    perches: Vec<Vec3>,
}

impl Adventure {
    pub fn new(rules: &Rules, mode: Mode, seed: u64, start: Vec3) -> Adventure {
        let mut a = Adventure {
            mode,
            clock: Clock::default(),
            vitals: Vitals::new(rules),
            bag: Bag::new(rules.numbers.bag.slots),
            hand: 0,
            shield: None,
            workshop: Workshop::default(),
            stations: Vec::new(),
            piles: Piles::default(),
            plants: Plants::default(),
            built: Built::default(),
            critters: Vec::new(),
            tames: Vec::new(),
            carts: Vec::new(),
            shots: Vec::new(),
            spawner: Spawner::default(),
            wakes_at: start,
            tally: Tally::default(),
            torch: false,
            seed,
            tick: 0,
            next_id: 1,
            pause: 0.0,
            falling: 0.0,
            phase: None,
            owed: BTreeMap::new(),
            lamps: Lamps::default(),
            bodies: BTreeMap::new(),
            perches: Vec::new(),
        };
        for (key, amount) in &rules.numbers.bag.start {
            let count = rules.count(key, *amount);
            a.workshop.see(rules, key);
            a.bag.add(rules, Slot::new(key, count));
        }
        a
    }

    /// After loading: gives the creatures the voxels of their bodies back and fits the bag
    /// to the rules.
    pub fn ready(&mut self, rules: &Rules, bodies: BTreeMap<String, Body>) {
        self.bodies = bodies;
        for c in &mut self.critters {
            c.shells = match self.bodies.get(&c.key) {
                Some(b) if c.shells.len() == b.parts.len() => {
                    b.shells().into_iter().zip(&c.shells).map(|(new, old)| new.with_damage_of(old)).collect()
                }
                Some(b) => b.shells(),
                None => Vec::new(),
            };
        }
        // Creatures of a mod that is gone leave.
        self.critters.retain(|c| rules.beasts.contains_key(&c.key));
        let at = self.wakes_at;
        let rest = self.bag.resize(rules, rules.numbers.bag.slots);
        self.piles.drop(at, rest);
    }

    fn free(&self) -> bool {
        self.mode == Mode::Free
    }

    // ---- breaking and building ----

    /// The slot in the hand.
    pub fn held(&self) -> Option<&Slot> {
        self.bag.get(self.hand)
    }

    /// The blow of the tool in the hand.
    pub fn blow(&self, rules: &Rules) -> Blow {
        gear::blow(rules, self.held())
    }

    /// Something was broken by the player. `parts` = materials and voxels. What can be used
    /// comes into the bag, or lies at `at` when there is no room.
    pub fn broke(
        &mut self,
        rules: &Rules,
        how: How,
        parts: &[(&str, u32)],
        at: Vec3,
        out: &mut Vec<Event>,
    ) {
        self.tally.broken_voxels += parts.iter().map(|p| p.1 as u64).sum::<u64>();
        if self.free() {
            return;
        }
        let n = &rules.numbers.bag;
        for &(material, voxels) in parts {
            let keeps = match how {
                How::Exact => 1.0,
                How::Blast => n.blast_keeps,
                How::Fall => n.fall_keeps,
                How::Tool => {
                    let def = gear::tool_of(rules, self.held());
                    if gear::good_on(rules, def, material) { 1.0 } else { n.wrong_tool_keeps }
                }
            };
            let count = self.owe(material, voxels as f32 * keeps);
            self.give(rules, Slot::new(material, count), at, out);
            if how == How::Exact {
                continue;
            }
            for l in rules.loot.iter().filter(|l| rules.fits(material, &l.from)) {
                // Chance would give much or nothing; an account gives exactly the average.
                let blocks = voxels as f32 / crate::BLOCK as f32;
                let count = self.owe(&l.key, l.per_block * blocks * rules.unit(&l.gives) as f32);
                self.give(rules, Slot::new(&l.gives, count), at, out);
            }
        }
    }

    /// Adds a part of a piece to the account and takes the whole pieces out.
    fn owe(&mut self, name: &str, amount: f32) -> u32 {
        if amount.fract() == 0.0 && !self.owed.contains_key(name) {
            return amount as u32;
        }
        let account = self.owed.entry(name.into()).or_default();
        *account += amount;
        let whole = (*account + 1e-3).floor().max(0.0);
        *account -= whole;
        whole as u32
    }

    /// Puts a thing into the bag, or on the ground when there is no room.
    pub fn give(&mut self, rules: &Rules, thing: Slot, at: Vec3, out: &mut Vec<Event>) {
        if thing.count == 0 {
            return;
        }
        self.learn(rules, &thing.key, out);
        let (key, count) = (thing.key.clone(), thing.count);
        let rest = self.bag.add(rules, thing);
        let left = rest.as_ref().map_or(0, |r| r.count);
        if count > left {
            out.push(Event::Got { key: key.clone(), count: count - left });
        }
        if let Some(rest) = rest {
            out.push(Event::NoRoom { key, count: left });
            self.piles.drop(at, [rest]);
        }
    }

    fn learn(&mut self, rules: &Rules, key: &str, out: &mut Vec<Event>) {
        for recipe in self.workshop.see(rules, key) {
            out.push(Event::Learnt { recipe: recipe.into() });
        }
    }

    /// Voxels of a material that can still be placed. `None` = without end.
    pub fn can_place(&self, rules: &Rules, material: &str) -> Option<u32> {
        (!self.free()).then(|| self.bag.count(rules, material))
    }

    /// The player places voxels. False = he does not have enough, and nothing may be placed.
    /// In free building it is always true.
    pub fn place(&mut self, rules: &Rules, material: &str, voxels: u32) -> bool {
        let paid = self.free() || self.bag.take(rules, material, voxels);
        if paid {
            self.tally.placed_voxels += voxels as u64;
        }
        paid
    }

    /// The highest voxel of something that the player built.
    pub fn has_built(&mut self, w: &dyn World, top: Vec3) {
        self.built.add(w, top);
    }

    /// The tool in the hand hit something hard, `blows` times.
    pub fn used_tool(&mut self, rules: &Rules, blows: u32, out: &mut Vec<Event>) {
        if self.free() {
            return;
        }
        if let Some(Some(slot)) = self.bag.slots.get_mut(self.hand)
            && gear::wear(rules, slot, blows)
        {
            out.push(Event::Blunt { key: slot.key.clone() });
        }
    }

    // ---- crafting ----

    /// Names of the stations near the player that still work.
    pub fn near_stations(&self, rules: &Rules, w: &dyn World, feet: Vec3) -> Vec<&str> {
        let reach = rules.numbers.bag.station_reach;
        let mut out: Vec<&str> = Vec::new();
        for s in self.stations.iter().filter(|s| s.at.distance(feet) <= reach) {
            let Some(def) = rules.stations.get(&s.key) else { continue };
            if !out.contains(&s.key.as_str()) && s.whole(w, def) >= def.works_at {
                out.push(&s.key);
            }
        }
        out
    }

    /// Starts to make something.
    pub fn make(&mut self, rules: &Rules, w: &dyn World, feet: Vec3, recipe: &str) -> Result<(), CannotMake> {
        let near: Vec<String> = self.near_stations(rules, w, feet).iter().map(|s| s.to_string()).collect();
        let near: Vec<&str> = near.iter().map(String::as_str).collect();
        self.workshop.make(rules, &mut self.bag, &near, recipe)
    }

    pub fn cancel(&mut self, rules: &Rules, job: usize, feet: Vec3, out: &mut Vec<Event>) {
        for s in self.workshop.cancel(job) {
            self.give(rules, s, feet, out);
        }
    }

    /// Takes a station out of the bag and remembers it. The simulation then writes the
    /// voxels of `Station::voxels`. In free building nothing is needed.
    pub fn set_up(&mut self, rules: &Rules, key: &str, at: Vec3, front: Vec3) -> Option<usize> {
        let def = rules.stations.get(key)?;
        if !self.free() && !self.bag.take(rules, key, 1) {
            return None;
        }
        self.stations.push(Station { key: key.into(), at, front, inside: Bag::new(def.slots) });
        if def.bed {
            self.wakes_at = at;
        }
        Some(self.stations.len() - 1)
    }

    /// Takes a station down. It and what is inside go into the bag or on the ground.
    pub fn take_down(&mut self, rules: &Rules, index: usize, out: &mut Vec<Event>) {
        if index >= self.stations.len() {
            return;
        }
        let s = self.stations.remove(index);
        let inside = s.inside.slots.into_iter().flatten();
        for thing in inside.chain([Slot::new(&s.key, 1)]) {
            if self.free() {
                self.piles.drop(s.at, (thing.key != s.key).then_some(thing));
            } else {
                self.give(rules, thing, s.at, out);
            }
        }
    }

    // ---- food, light, seeds ----

    /// Eats one piece from this place in the bag.
    pub fn eat(&mut self, rules: &Rules, at: usize) -> bool {
        let food = self.bag.get(at).and_then(|s| rules.items.get(&s.key)).and_then(|i| i.food);
        let Some(food) = food else { return false };
        self.vitals.eat(rules, &food) && self.bag.split(at, 1).is_some()
    }

    /// Lights a torch, or puts it out. False = there is none.
    pub fn use_torch(&mut self, rules: &Rules) -> bool {
        self.torch = !self.torch && (self.free() || self.torch_slot(rules).is_some());
        self.torch
    }

    fn torch_slot(&self, rules: &Rules) -> Option<usize> {
        self.bag.slots.iter().position(|s| {
            s.as_ref().and_then(|s| rules.items.get(&s.key)).is_some_and(|i| i.light.is_some())
        })
    }

    /// Plants a seed out of the bag on top of the ground.
    pub fn plant(&mut self, rules: &Rules, w: &dyn World, seed: &str, at: Vec3) -> Result<(), CannotPlant> {
        if !self.free() && self.bag.count(rules, seed) == 0 {
            return Err(CannotPlant::NotASeed);
        }
        self.plants.plant(rules, w, seed, at)?;
        if !self.free() {
            self.bag.take(rules, seed, 1);
        }
        Ok(())
    }

    // ---- fights ----

    /// Can the next blow be struck?
    pub fn is_ready(&self) -> bool {
        self.pause <= 0.0
    }

    /// Strikes with the tool in the hand. A creature that is hit gets the blow at once. For
    /// `Struck::World` the simulation breaks voxels with [`Adventure::power_on`], tells
    /// [`Adventure::broke`] what came off and calls [`Adventure::used_tool`].
    /// `None` = not ready yet.
    pub fn strike(
        &mut self,
        rules: &Rules,
        w: &dyn World,
        eye: Vec3,
        look: Vec3,
        out: &mut Vec<Event>,
    ) -> Option<Struck> {
        if self.pause > 0.0 {
            return None;
        }
        let blow = self.blow(rules);
        self.pause = blow.pause;
        let struck = first_on_line(rules, &self.bodies, w, &self.critters, eye, look, blow.reach);
        if let Struck::Critter { index, spot, .. } = struck {
            self.hit(rules, w, index, spot, &blow, eye, out);
            self.used_tool(rules, 1, out);
        }
        Some(struck)
    }

    #[allow(clippy::too_many_arguments)]
    fn hit(
        &mut self,
        rules: &Rules,
        w: &dyn World,
        index: usize,
        spot: Option<(usize, IVec3)>,
        blow: &Blow,
        from: Vec3,
        out: &mut Vec<Event>,
    ) {
        let c = &mut self.critters[index];
        let Some(def) = rules.beasts.get(&c.key) else { return };
        c.hurt(rules, def, w, spot, blow, from, out);
        if c.is_beaten() {
            let at = c.motion.pos;
            out.push(Event::Beaten { id: c.id, at });
            out.push(Event::Sound { name: "beast_beaten", at });
            self.tally.beaten += 1;
            let drops = def.drops.iter().map(|(k, a)| Slot::new(k, rules.count(k, *a)));
            self.piles.drop(at, drops);
            self.critters.remove(index);
        }
    }

    /// Power of the tool in the hand on a material of the world. 0 = too hard for it.
    pub fn power_on(&self, rules: &Rules, material: &str, toughness: u16) -> f32 {
        gear::power_on(rules, self.held(), material, toughness)
    }

    /// Shoots with a sling or throws a spear. False = no ammunition, or not ready.
    pub fn shoot(&mut self, rules: &Rules, eye: Vec3, look: Vec3, out: &mut Vec<Event>) -> bool {
        let def = gear::tool_of(rules, self.held());
        let Some(shot) = &def.shot else { return false };
        if self.pause > 0.0 {
            return false;
        }
        let throws_itself = shot.ammo == def.key;
        if !throws_itself && !self.free() && !self.bag.take(rules, &shot.ammo, shot.amount) {
            return false;
        }
        let blow = self.blow(rules);
        self.pause = blow.pause;
        self.used_tool(rules, 1, out);
        // A thrown spear must be fetched again, as worn as it was.
        let what = (throws_itself && !self.free()).then(|| self.bag.split(self.hand, 1)).flatten();
        self.shots.push(Shot {
            what,
            at: eye + look * 0.4,
            vel: look * shot.speed,
            gravity: shot.gravity,
            hurt: blow.hurt,
            power: blow.power,
            radius: blow.radius,
            push: blow.push,
            seconds: 0.0,
        });
        out.push(Event::Sound { name: if def.kind == ToolKind::Sling { "sling" } else { "throw" }, at: eye });
        true
    }

    /// A blast hits all creatures near it.
    pub fn blast(&mut self, rules: &Rules, w: &dyn World, at: Vec3, radius: f32, power: f32, out: &mut Vec<Event>) {
        // From the last one on: beaten ones are taken out of the list.
        for i in (0..self.critters.len()).rev() {
            let c = &self.critters[i];
            let Some(def) = rules.beasts.get(&c.key) else { continue };
            let middle = c.middle(w, def);
            let far = (middle.distance(at) - def.width * 0.5).max(0.0);
            if far > radius * 1.5 {
                continue;
            }
            let hurt = crate::fight::blast_hurt(power, radius, far, !sees(w, at, middle));
            let blow = Blow { power: power * 0.6, radius: 0.5, reach: 0.0, hurt, push: hurt * 0.15, pause: 0.0 };
            let toward = (middle - at).normalize_or(up_at(w, at));
            let shell = c.hit_by_ray(def, self.bodies.get(&c.key), w, at, toward, radius * 2.0);
            self.hit(rules, w, i, shell.and_then(|s| s.1), &blow, at, out);
        }
    }

    /// Damage to the player. The shield helps when the blow comes from the front.
    pub fn hurt(&mut self, rules: &Rules, cause: Cause, amount: f32, from_front: bool, out: &mut Vec<Event>) {
        if self.free() || self.vitals.fainted() {
            return;
        }
        let mut amount = amount;
        let blockable = matches!(cause, Cause::Beast | Cause::Blast | Cause::Piece);
        if from_front && blockable && self.shield.is_some() {
            amount = vitals::shield(rules, &mut self.shield, amount);
            if self.shield.is_none() {
                out.push(Event::ShieldBroke);
            }
        }
        let real = self.vitals.hurt(rules, amount);
        if real > 0.0 {
            out.push(Event::Hurt { cause, amount: real });
        }
    }

    // ---- creatures ----

    /// Lets a creature come into the world. `None` = no such creature.
    pub fn add_critter(&mut self, rules: &Rules, w: &dyn World, key: &str, at: Vec3, out: &mut Vec<Event>) -> Option<u32> {
        let def = rules.beasts.get(key)?;
        let id = self.next_id;
        self.next_id += 1;
        let mut c = Critter::new(key, def, id, at, w);
        c.shells = self.bodies.get(key).map(Body::shells).unwrap_or_default();
        self.critters.push(c);
        out.push(Event::Came { id, key: key.into(), at });
        Some(id)
    }

    /// Kilograms of a place in the bag, for carts. `density` gives kg per cubic metre.
    pub fn slot_kg(rules: &Rules, slot: &Slot, density: impl Fn(&str) -> f32) -> f32 {
        if rules.is_thing(&slot.key) {
            slot.count as f32 * 0.5
        } else {
            slot.count as f32 / crate::BLOCK as f32 * density(&slot.key)
        }
    }

    // ---- one step ----

    pub fn step(&mut self, rules: &Rules, w: &dyn World, input: &Input, dt: f32, out: &mut Vec<Event>) {
        self.tick += 1;
        self.pause = (self.pause - dt).max(0.0);
        let up = up_at(w, input.feet);
        let middle = input.feet + up * 0.9;
        self.step_time(rules, w, up, input, dt, out);
        if !self.free() {
            self.step_body(rules, w, up, input, dt, out);
        }
        self.step_things(rules, w, up, input, dt, out);
        self.step_critters(rules, w, middle, input, dt, out);
        self.step_shots(rules, w, dt, out);
        for t in &mut self.tames {
            t.step(dt);
        }
        if self.vitals.fainted() && !self.free() {
            self.faint(rules, input.feet, out);
        }
    }

    fn step_time(&mut self, rules: &Rules, w: &dyn World, up: Vec3, input: &Input, dt: f32, out: &mut Vec<Event>) {
        let fast = input.sleeping && self.can_sleep(rules, w, input.feet);
        self.clock.step(if fast { dt * rules.numbers.clock.sleep_speed } else { dt });
        let now = self.clock.phase(rules, up);
        if self.phase != Some(now) {
            if self.phase == Some(Phase::Night) {
                self.tally.nights += 1;
            }
            if self.phase.is_some() {
                out.push(Event::Phase { now });
            }
            self.phase = Some(now);
        }
    }

    /// Sleep works in the dark near a bed under a roof, when nothing hunts nearby.
    pub fn can_sleep(&self, rules: &Rules, w: &dyn World, feet: Vec3) -> bool {
        let up = up_at(w, feet);
        if rules.numbers.clock.bed_needs_roof && open_sky(w, feet + up * 1.2) {
            return false;
        }
        let bed = |s: &Station| {
            s.at.distance(feet) < 2.5 && rules.stations.get(&s.key).is_some_and(|d| d.bed)
        };
        // Behind closed walls one sleeps well, even with something walking around the house.
        let hunted = self.critters.iter().any(|c| {
            let far = c.motion.pos.distance(feet);
            let head = c.motion.pos + up * 1.2;
            matches!(c.mind, Mind::Night { .. })
                && !c.is_stone()
                && (far < 2.5 || far < 16.0 && sees(w, feet + up * 0.9, head))
        });
        self.clock.phase(rules, up) != Phase::Day && !hunted && self.stations.iter().any(bed)
    }

    fn step_body(&mut self, rules: &Rules, w: &dyn World, up: Vec3, input: &Input, dt: f32, out: &mut Vec<Event>) {
        if input.on_ground {
            let ground = w.material(input.feet - up * 0.12);
            let l = Vitals::landing(rules, self.falling, ground, input.wet);
            if l.hurt > 0.0 {
                // A fall always counts, also just after a blow.
                let amount = self.vitals.burn(l.hurt);
                out.push(Event::Hurt { cause: Cause::Fall, amount });
            }
            if let Some((power, radius)) = l.breaks {
                out.push(Event::Crush { at: input.feet - up * 0.1, radius, power });
            }
            self.falling = 0.0;
        } else {
            self.falling = (-input.vel.dot(up)).max(0.0);
        }
        if input.burning {
            let amount = self.vitals.burn(rules.numbers.health.fire_hurt * dt);
            if amount > 0.0 {
                out.push(Event::Hurt { cause: Cause::Fire, amount });
            }
        }
        let effort = if input.effort { 1.6 } else { 1.0 };
        let amount = self.vitals.step(rules, input.head_under_water, effort, dt);
        if amount > 0.0 {
            out.push(Event::Hurt { cause: Cause::Water, amount });
        }
    }

    fn step_things(&mut self, rules: &Rules, w: &dyn World, up: Vec3, input: &Input, dt: f32, out: &mut Vec<Event>) {
        // Looking at all voxels of the stations is only needed while something is made.
        if !self.workshop.jobs.is_empty() {
            let near: Vec<String> =
                self.near_stations(rules, w, input.feet).iter().map(|s| s.to_string()).collect();
            let near: Vec<&str> = near.iter().map(String::as_str).collect();
            if let Some(made) = self.workshop.step(rules, &near, dt) {
                out.push(Event::Made { key: made.key.clone(), count: made.count });
                out.push(Event::Sound { name: "made", at: input.feet });
                self.tally.made += 1;
                self.give(rules, made, input.feet, out);
            }
        }
        self.piles.step(w, self.tick);
        if self.tick.is_multiple_of(10) {
            for s in self.piles.pick_up(rules, &mut self.bag, input.feet) {
                self.learn(rules, &s.key, out);
                out.push(Event::Got { key: s.key, count: s.count });
            }
        }
        let light = 0.25 + 0.75 * self.clock.daylight(rules, up);
        self.plants.step(rules, w, light, dt, out);
        self.step_torch(rules, input, dt, out);
    }

    fn step_torch(&mut self, rules: &Rules, input: &Input, dt: f32, out: &mut Vec<Event>) {
        self.lamps.moving.clear();
        if !self.torch {
            return;
        }
        let slot = self.torch_slot(rules);
        let light = slot
            .and_then(|i| self.bag.get(i))
            .and_then(|s| rules.items.get(&s.key))
            .and_then(|i| i.light);
        let Some(light) = light else {
            if self.free() {
                self.lamps.moving.push(Lamp { at: input.eye, radius: 8.0 });
            } else {
                self.torch = false;
            }
            return;
        };
        self.lamps.moving.push(Lamp { at: input.eye, radius: light.radius });
        if self.free() || light.seconds <= 0.0 {
            return;
        }
        // One second of burning is one step of wear. Only the burning piece is worn, so it
        // is taken out of the stack while it burns.
        let seconds = self.owe("torch", dt);
        let Some(i) = slot.filter(|_| seconds > 0) else { return };
        let Some(s) = self.bag.slots[i].as_mut() else { return };
        s.wear += seconds;
        if s.wear as f32 >= light.seconds {
            s.wear = 0;
            s.count -= 1;
            if s.count == 0 {
                self.bag.slots[i] = None;
            }
            out.push(Event::TorchOut);
            self.torch = self.torch_slot(rules).is_some();
        }
    }

    fn step_critters(&mut self, rules: &Rules, w: &dyn World, middle: Vec3, input: &Input, dt: f32, out: &mut Vec<Event>) {
        if self.tick % 120 == 1 {
            self.look_for_perches(rules, w);
        }
        let hunted = !self.free() && !self.vitals.fainted();
        let feet: BTreeMap<String, Vec<(u32, Vec3)>> = {
            let mut m: BTreeMap<String, Vec<(u32, Vec3)>> = BTreeMap::new();
            for c in &self.critters {
                m.entry(c.key.clone()).or_default().push((c.id, c.motion.pos));
            }
            m
        };
        let mut critters = std::mem::take(&mut self.critters);
        let mut events = Vec::new();
        let senses = Senses {
            rules,
            w,
            clock: &self.clock,
            lamps: &self.lamps,
            built: &self.built,
            player: hunted.then_some(Seen { feet: input.feet, middle }),
            noise: input.noise,
            perches: &self.perches,
            others: &[],
            dt,
            seed: self.seed,
            tick: self.tick,
        };
        let mut nests: Vec<Vec3> = critters.iter().filter_map(nest_of).collect();
        critters.retain_mut(|c| {
            let Some(def) = rules.beasts.get(&c.key) else { return false };
            // Nobody else wants an occupied nest.
            let own = nest_of(c);
            let free: Vec<Vec3> = self
                .perches
                .iter()
                .copied()
                .filter(|p| !nests.iter().any(|n| Some(*n) != own && n.distance(*p) < 3.0))
                .collect();
            let others: Vec<(u32, Vec3)> =
                feet[&c.key].iter().filter(|o| o.0 != c.id).copied().collect();
            let senses = Senses { perches: &free, others: &others, ..senses };
            let stays = c.step(def, &senses, &mut events);
            nests.extend(nest_of(c).filter(|n| Some(*n) != own));
            if let Some(b) = self.bodies.get(&c.key) {
                c.regrow(b, dt, self.tick, &mut events);
            }
            if !stays {
                events.push(Event::Left { id: c.id });
            }
            stays
        });
        let nights = critters.iter().filter(|c| matches!(c.mind, Mind::Night { .. })).count();
        let new = if hunted { self.spawner.step(&senses, nights as u32) } else { None };
        self.critters = critters;
        for e in events {
            match e {
                Event::Strike { cause, hurt, push, .. } => {
                    self.hurt(rules, cause, hurt, true, out);
                    out.push(Event::Pushed { push });
                }
                Event::Gift { at, key, count } => {
                    self.piles.drop(at, [Slot::new(&key, count)]);
                    out.push(Event::Gift { at, key, count });
                }
                Event::Nest { .. } => {
                    self.tally.nests += 1;
                    out.push(e);
                }
                e => out.push(e),
            }
        }
        if let Some(at) = new {
            let key = rules.numbers.night.beast.clone();
            if self.add_critter(rules, w, &key, at, out).is_some() {
                out.push(Event::Sound { name: "gloamer_near", at });
            }
        }
    }

    /// High built points with open sky, for birds.
    fn look_for_perches(&mut self, rules: &Rules, w: &dyn World) {
        self.perches.clear();
        let lowest = rules
            .beasts
            .values()
            .filter(|b| b.behaviour == Behaviour::Nester)
            .map(|b| b.min_height)
            .fold(f32::INFINITY, f32::min);
        let birds = self.critters.iter().any(|c| matches!(c.mind, Mind::Nester { .. }));
        if !birds || !lowest.is_finite() {
            return;
        }
        for (at, _) in self.built.highest(w, 24) {
            let up = up_at(w, at);
            let far = self.perches.iter().all(|p| p.distance(at) > 3.0);
            // The nest itself may already lie there.
            let open = crate::ray(w, at + up * 1.2, up, 12.0).is_none();
            if far && open && Built::above_land(w, at) >= lowest {
                self.perches.push(at);
            }
        }
    }

    fn step_shots(&mut self, rules: &Rules, w: &dyn World, dt: f32, out: &mut Vec<Event>) {
        let mut shots = std::mem::take(&mut self.shots);
        shots.retain_mut(|shot| {
            let from = shot.at;
            let Some(struck) = shot.step(rules, &self.bodies, w, &self.critters, dt) else { return true };
            let at = match struck {
                Struck::Nothing => shot.at,
                Struck::World { at, .. } => {
                    out.push(Event::Crush { at, radius: shot.radius, power: shot.power });
                    // It lies in front of the wall, not in it.
                    from
                }
                Struck::Critter { index, spot, at, .. } => {
                    self.hit(rules, w, index, spot, &shot.blow(), from, out);
                    at
                }
            };
            out.push(Event::Sound { name: "shot_hit", at });
            self.piles.drop(at, shot.what.take());
            false
        });
        self.shots.append(&mut shots);
    }

    /// The materials and small things stay where the player fell; tools and shield do not.
    fn faint(&mut self, rules: &Rules, feet: Vec3, out: &mut Vec<Event>) {
        out.push(Event::Fainted { at: feet });
        self.tally.fainted += 1;
        let share = rules.numbers.health.faint_drops;
        let mut lost = Vec::new();
        for place in &mut self.bag.slots {
            let Some(s) = place else { continue };
            if rules.tools.contains_key(&s.key) {
                continue;
            }
            let n = (s.count as f32 * share).round() as u32;
            lost.push(Slot { count: n, ..s.clone() });
            s.count -= n;
            if s.count == 0 {
                *place = None;
            }
        }
        self.piles.drop(feet, lost);
        self.vitals.wake(rules);
        self.torch = false;
        self.falling = 0.0;
        // Nobody waits beside the bed.
        self.critters.retain(|c| !matches!(c.mind, Mind::Night { .. }) || {
            let far = c.motion.pos.distance(self.wakes_at) > 30.0;
            if !far {
                out.push(Event::Left { id: c.id });
            }
            far
        });
        out.push(Event::Woke { at: self.wakes_at });
    }
}

fn nest_of(c: &Critter) -> Option<Vec3> {
    match c.mind {
        Mind::Nester { nest, .. } => nest,
        _ => None,
    }
}
