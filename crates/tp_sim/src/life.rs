//! The adventure rules inside the simulation: bag, crafting, health, day and night, creatures.
//!
//! The rules themselves are in `tp_adventure`. They run in free building too, so that the
//! clock turns and birds fly, but there nothing costs anything and nothing hurts.

use crate::{Event, LifeCommand, STEP, Sim, SimConfig, StepOut, Target};
use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use std::sync::Arc;
use tp_adventure::adventure::{self as adv, Adventure, How, Input};
use tp_adventure::beasts::{Critter, Mind, ride};
use tp_adventure::defs::{BeastDef, Rules};
use tp_adventure::fight::{Struck, blast_hurt, piece_hurt};
use tp_adventure::joined::Voxels;
use tp_adventure::tame::{Cart, Fed, Order, Tame};
use tp_adventure::vitals::Cause;
use tp_adventure::{Clock, Mode, Phase, World, level, up_at};
use tp_beasts::{Beast, Mood};
use tp_core::{Change, Crush, Edits, Mat, MatTable, VOXEL_M, VoxelGrid, Walker, hash01};

/// Metres of light around a glowing voxel.
const LAMP_M: f32 = 11.0;
/// The thing that ties a creature to a cart.
const HARNESS: &str = "adventure:harness";
/// How far down seams of metal lie, in voxels.
const ORE_DEEP: f32 = 36.0;
/// Creatures further away than this wait. Nobody sees them.
const ASLEEP_M: f32 = 220.0;

pub(crate) struct Life {
    pub adv: Adventure,
    pub rules: Arc<Rules>,
    pub sleeping: bool,
    /// Weight of the cart that a creature pulls.
    pub load_kg: f32,
    /// Birds and hills came into this world already.
    pub peopled: bool,
    /// Copper and iron were put into the ground already.
    pub ores: bool,
    speed: f32,
    /// Things that happened outside of `live`.
    events: Vec<adv::Event>,
}

/// How many voxels of each material.
pub(crate) fn counts(mats: impl Iterator<Item = Mat>) -> Vec<(Mat, u32)> {
    let mut n: BTreeMap<u8, u32> = BTreeMap::new();
    mats.for_each(|m| *n.entry(m.0).or_default() += 1);
    n.into_iter().map(|(m, n)| (Mat(m), n)).collect()
}

/// What taming needs to know about a creature of `tp_beasts`: "core:tumbleback" has its entry
/// under the same last name.
fn hauler<'r>(rules: &'r Rules, key: &str) -> Option<&'r BeastDef> {
    let name = key.split(':').next_back()?;
    rules.beasts.values().find(|b| b.key.split(':').next_back() == Some(name))
}

impl Life {
    pub fn new(a: &crate::Addons, cfg: &SimConfig, start: Vec3) -> Life {
        let mut life = Life {
            adv: Adventure::new(&a.rules, cfg.mode, cfg.seed, start),
            rules: a.rules.clone(),
            sleeping: false,
            load_kg: 0.0,
            peopled: false,
            ores: false,
            speed: 1.0,
            events: Vec::new(),
        };
        life.adv.ready(&a.rules, (*a.bodies).clone());
        life
    }

    pub fn is_free(&self) -> bool {
        self.adv.mode == Mode::Free
    }

    pub fn has_fire(&self) -> bool {
        self.is_free() || self.adv.torch
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn tame_was_hit(&mut self, beast: u32) {
        if let Some(t) = self.adv.tames.iter_mut().find(|t| t.beast == beast) {
            t.hit_by_owner();
        }
    }

    /// Where a tame creature should walk. `None` = it does what it likes.
    pub fn order_for(&self, w: &VoxelGrid, t: &MatTable, b: &Beast, owner: Vec3) -> Option<Vec3> {
        let tame = self.adv.tames.iter().find(|t| t.beast == b.number)?;
        if !matches!(b.mood, Mood::Graze) {
            return None;
        }
        let def = hauler(&self.rules, &b.key)?;
        let walking = b.walker.vel.length_squared() > 0.3;
        // What it pulls makes it slower.
        let cart = match tame.order {
            Order::Pull { cart } => Some(Cart { load_kg: self.load_kg, ..Cart::new(cart, b.walker.pos, Vec3::X, 0) }),
            _ => None,
        };
        tame.wish(def, &Voxels { grid: w, mats: t }, b.walker.pos, walking, owner, cart.as_ref())
    }
}

impl Sim {
    // ---- reading ----

    /// Everything of the adventure rules: bag, health, clock, creatures.
    pub fn adventure(&self) -> &Adventure {
        &self.life.adv
    }

    pub fn rules(&self) -> &Rules {
        &self.life.rules
    }

    pub fn mode(&self) -> Mode {
        self.life.adv.mode
    }

    pub fn clock(&self) -> &Clock {
        &self.life.adv.clock
    }

    pub fn lies_in_bed(&self) -> bool {
        self.life.sleeping
    }

    /// Brightness of the sky where the player is, 0 to 1.
    pub fn daylight(&self) -> f32 {
        self.life.adv.clock.daylight(&self.life.rules, up_at(&self.eyes(), self.player.pos))
    }

    fn eyes(&self) -> Voxels<'_> {
        Voxels { grid: &self.world, mats: &self.packs.mats }
    }

    /// Names of the stations near the player that still work.
    pub fn near_stations(&self) -> Vec<&str> {
        self.life.adv.near_stations(&self.life.rules, &self.eyes(), self.player.pos)
    }

    /// The station that owns a world voxel: its place in `Adventure::stations`.
    pub fn station_at(&self, v: IVec3) -> Option<usize> {
        let info = self.world.info();
        let at = info.center(v);
        self.life.adv.stations.iter().position(|s| {
            s.at.distance(at) < 4.0
                && self.life.rules.stations.get(&s.key).is_some_and(|def| {
                    s.voxels(&self.eyes(), def).iter().any(|(p, _)| info.voxel_at(*p) == v)
                })
        })
    }

    /// Corner and turn of each body part of a creature in the world.
    pub fn critter_poses(&self, c: &Critter) -> Vec<(Vec3, glam::Quat)> {
        let def = self.life.rules.beasts.get(&c.key);
        let (Some(def), Some(body)) = (def, self.life.adv.bodies.get(&c.key)) else {
            return Vec::new();
        };
        c.poses(def, body, &self.eyes())
    }

    // ---- for tests and pictures; the game itself never calls these ----

    #[doc(hidden)]
    pub fn put_into_bag(&mut self, key: &str, count: u32) {
        let rules = self.life.rules.clone();
        self.life.adv.workshop.see(&rules, key);
        self.life.adv.bag.add(&rules, tp_adventure::Slot::new(key, count));
    }

    #[doc(hidden)]
    pub fn set_clock(&mut self, seconds: f64) {
        self.life.adv.clock.seconds = seconds;
    }

    #[doc(hidden)]
    pub fn put_critter(&mut self, key: &str, at: Vec3) -> Option<u32> {
        let rules = self.life.rules.clone();
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        self.life.adv.add_critter(&rules, &w, key, at, &mut self.life.events)
    }

    #[doc(hidden)]
    pub fn mark_raised(&mut self, heart: usize) {
        if let Some(h) = self.hearts.get_mut(heart) {
            h.raised = true;
        }
    }

    pub(crate) fn critter_on_ray(&self, from: Vec3, look: Vec3, max: f32) -> Option<(f32, u32)> {
        let a = &self.life.adv;
        let near = |c: &&Critter| c.motion.pos.distance(from) < max + 14.0;
        let hits = a.critters.iter().filter(near).filter_map(|c| {
            let def = self.life.rules.beasts.get(&c.key)?;
            let (d, _) = c.hit_by_ray(def, a.bodies.get(&c.key), &self.eyes(), from, look, max)?;
            Some((d, c.id))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    // ---- start ----

    /// After the world was made or loaded.
    pub(crate) fn start_life(&mut self) {
        if self.life.is_free() && !self.world.info().is_planet() {
            return;
        }
        if !self.life.is_free() {
            self.find_lamps();
            self.lay_ores();
        }
        self.people();
    }

    /// The rules of the packs have changed.
    pub(crate) fn ready_life(&mut self) {
        self.life.rules = self.addons.rules.clone();
        self.life.adv.ready(&self.addons.rules, (*self.addons.bodies).clone());
    }

    pub(crate) fn set_mode(&mut self, mode: Mode, out: &mut StepOut) {
        if self.life.adv.mode == mode {
            return;
        }
        self.life.adv.mode = mode;
        self.life.sleeping = false;
        self.start_life();
        out.say(match mode {
            Mode::Free => "Free building: everything is without end and nothing hurts.",
            Mode::Adventure => "Adventure: gather, make tools, and be ready for the night.",
        });
    }

    fn glows(&self, m: Mat) -> bool {
        !m.is_air() && self.packs.mats.get(m).glow > 0.0 && self.packs.mats.is_solid(m)
    }

    /// Glowing blocks hold back the creatures of the night.
    fn find_lamps(&mut self) {
        let glows: Vec<bool> = (0..=255u8).map(|m| self.glows(Mat(m))).collect();
        let info = *self.world.info();
        for i in 0..self.world.brick_count() {
            let b = self.world.brick(i);
            if b.is_empty() {
                continue;
            }
            let local = |n: i32| IVec3::new(n & 7, n >> 6, n >> 3 & 7);
            if let Some(n) = (0..512).find(|&n| glows[b.get(local(n)).0 as usize]) {
                let v = self.world.brick_pos(i) * 8 + local(n);
                self.life.adv.lamps.add(info.center((v >> 2) * 4 + 2), LAMP_M);
            }
        }
        let a = &mut self.life.adv;
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        for s in &a.stations {
            if let Some((at, r)) = self.life.rules.stations.get(&s.key).and_then(|d| s.lamp(&w, d)) {
                a.lamps.add(at, r);
            }
        }
    }

    /// Small seams of copper and iron in the stone. The generator does not make them, so that
    /// old worlds stay as they are; they come with the first adventure in a world.
    fn lay_ores(&mut self) {
        if std::mem::replace(&mut self.life.ores, true) {
            return;
        }
        let t = &self.packs.mats;
        let (Some(copper), Some(iron)) = (t.find("core:copper"), t.find("core:iron")) else { return };
        let rock: Vec<Mat> =
            ["core:stone", "core:dark_stone", "climates:red_rock", "climates:pale_rock", "climates:basalt"]
                .iter()
                .filter_map(|k| t.find(k))
                .collect();
        let size = self.world.size_voxels();
        let seed = self.cfg.seed;
        let many = (size.x as i64 * size.z as i64 / 1800).clamp(200, 2500) as i32;
        let mut e = Edits::new();
        for n in 0..many {
            let r = |salt| hash01(seed, 0, IVec3::new(n, 0, 0), salt);
            let (x, z) = ((r(70) * size.x as f32) as i32, (r(71) * size.z as f32) as i32);
            // The highest rock of this column, then some way down. Seams show in cliffs.
            let is_rock = |v: IVec3| rock.contains(&self.world.get(v));
            let Some(top) = (1..size.y - 1).rev().find(|&y| is_rock(IVec3::new(x, y, z))) else { continue };
            let deep = r(72) * r(72) * ORE_DEEP;
            let ore = if deep > ORE_DEEP * 0.3 && r(73) < 0.55 { iron } else { copper };
            let c = IVec3::new(x, (top - deep as i32).max(3), z);
            let long = 2.0 + r(74) * 2.5;
            let turn = r(75) * std::f32::consts::PI;
            let way = Vec3::new(turn.cos(), 0.3, turn.sin()).normalize();
            for i in 0..7 * 11 * 11 {
                let d = IVec3::new(i % 11 - 5, i / 121 - 3, i / 11 % 11 - 5);
                let along = d.as_vec3().dot(way);
                let off = (d.as_vec3() - way * along).length();
                let v = c + d;
                let rough = hash01(seed, 1, v, 76) * 0.9;
                if along.abs() < long && off + rough < 1.9 && rock.contains(&self.world.get(v)) {
                    e.set(&mut self.world, v, ore);
                }
            }
        }
        // Rock stays rock: nothing can fall or flow because of it, so only the picture and the
        // save hear of it. With the rules this was one step of 130 ms on the large planet.
        self.log.bricks.extend(&e.bricks);
    }

    /// Birds near the start and a hill that walks.
    fn people(&mut self) {
        if std::mem::replace(&mut self.life.peopled, true) {
            return;
        }
        use tp_adventure::defs::Behaviour;
        let rules = self.life.rules.clone();
        let mut some = Vec::new();
        for (key, def) in &rules.beasts {
            match def.behaviour {
                Behaviour::Nester => some.extend([(key, 26.0), (key, 34.0), (key, 45.0)]),
                Behaviour::Hill => some.push((key, 52.0)),
                _ => {}
            }
        }
        let info = *self.world.info();
        let middle = self.player.pos;
        let [a, b] = tp_core::sides_of(info.up_at(middle));
        let mut events = Vec::new();
        for (n, (key, far)) in some.into_iter().enumerate() {
            let wide = rules.beasts[key].width;
            let first = hash01(self.cfg.seed, 3, IVec3::new(n as i32, 0, 0), 80) * std::f32::consts::TAU;
            for k in 0..24 {
                let angle = first + k as f32 * 0.9;
                let p = middle + (a * angle.cos() + b * angle.sin()) * (far + k as f32);
                let up = info.up_at(p);
                let mats = &self.packs.mats;
                let Some(hit) = self.world.raycast(mats, p + up * 40.0, -up, 90.0) else { continue };
                let feet = p + up * (40.2 - hit.distance);
                let ground = mats.get(hit.mat).key.as_str();
                let soft = matches!(ground, "core:grass" | "climates:lush_grass" | "core:sand" | "climates:snow");
                let wet = mats.is_liquid(self.world.get(info.voxel_at(feet)));
                // A hill needs level ground as wide as itself.
                let room = [a, -a, b, -b].iter().all(|d| {
                    let hit = self.world.raycast(mats, feet + *d * (wide * 0.5) + up * 3.0, -up, 8.0);
                    hit.is_some_and(|h| (1.0..5.0).contains(&h.distance))
                });
                if soft && !wet && room {
                    let w = Voxels { grid: &self.world, mats };
                    self.life.adv.add_critter(&rules, &w, key, feet, &mut events);
                    break;
                }
            }
        }
        self.life.events.append(&mut events);
    }

    // ---- every step ----

    pub(crate) fn live(&mut self, out: &mut StepOut) {
        self.rest_powers();
        let info = *self.world.info();
        let (feet, eye) = (self.player.pos, self.player.eye());
        let free = self.life.is_free();
        let in_water = self.packs.mats.is_liquid(self.world.get(info.voxel_at(eye)));
        let body = info.voxel_at(self.player.center());
        let hot = |v: &IVec3| (*v - body).abs().cmple(IVec3::new(2, 5, 2)).all();
        let input = Input {
            feet,
            eye,
            vel: self.player.vel,
            on_ground: self.player.on_ground,
            wet: self.player.wet > 0.2 || self.player.flying,
            head_under_water: in_water && !self.has_power(crate::Power::SeaLung),
            effort: self.works_hard(),
            burning: !free && self.cells.burning().iter().any(hot),
            sleeping: self.life.sleeping,
            noise: self.noises.first().copied(),
        };
        let rules = self.life.rules.clone();
        let mut events = std::mem::take(&mut self.life.events);
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        self.life.adv.step(&rules, &w, &input, STEP, &mut events);
        self.life.speed = if free { 1.0 } else { self.life.adv.vitals.speed(&rules) };
        self.move_critters(&rules);
        if self.steps.is_multiple_of(60) {
            self.check_stations(&mut events);
        }
        self.happen(events, out);
    }

    /// Carries out what the rules want, and passes everything on to the window.
    fn happen(&mut self, events: Vec<adv::Event>, out: &mut StepOut) {
        for e in events {
            match &e {
                adv::Event::Crush { at, radius, power } => {
                    let c = Crush { at: *at, radius_voxels: radius / VOXEL_M, power: *power };
                    let up = self.world.info().up_at(*at);
                    self.crush_world(&c, up, out);
                }
                adv::Event::Nest { at, up, material } => self.make_nest(*at, *up, material),
                adv::Event::Grow { prefab, at, up } => {
                    let foot = self.world.info().voxel_at(*at + *up * 0.1);
                    if let Some(e) = self.put_prefab(prefab, foot, false) {
                        self.log.all(&e);
                    }
                }
                adv::Event::Woke { at } => {
                    self.life.sleeping = false;
                    self.teleport(*at + self.world.info().up_at(*at) * 0.6, out);
                    out.say("You fainted. What you carried lies where you fell.");
                }
                adv::Event::Pushed { push } => {
                    self.player.vel += *push;
                    self.player.on_ground = false;
                }
                adv::Event::Phase { now: Phase::Day } if self.life.sleeping => {
                    self.life.sleeping = false;
                    out.say("Good morning.");
                }
                _ => {}
            }
            out.small(Event::Life(e));
        }
    }

    fn make_nest(&mut self, at: Vec3, up: Vec3, material: &str) {
        let Some(m) = self.packs.mats.find(material) else { return };
        let foot = self.world.info().voxel_at(at + up * 0.1);
        let mut e = Edits::new();
        for z in -2..2 {
            for x in -2..2 {
                let rim = !(-1..1).contains(&x) || !(-1..1).contains(&z);
                for y in 0..=i32::from(rim) {
                    let v = foot + IVec3::new(x, y, z);
                    if self.world.get(v).is_air() {
                        e.set(&mut self.world, v, m);
                    }
                }
            }
        }
        self.log.all(&e);
    }

    /// The physics of the creatures, and the player on the back of one.
    fn move_critters(&mut self, rules: &Rules) {
        let mut critters = std::mem::take(&mut self.life.adv.critters);
        for c in &mut critters {
            let Some(def) = rules.beasts.get(&c.key) else { continue };
            let far = c.motion.pos.distance_squared(self.player.pos) > ASLEEP_M * ASLEEP_M;
            if far || matches!(c.mind, Mind::Hauler) {
                continue;
            }
            let mut b = Walker {
                vel: c.motion.vel,
                width: def.width,
                height: def.height,
                step: if def.width > 3.0 { 1.6 } else { 0.8 },
                flying: c.wish.flying,
                jump: c.wish.jump,
                on_ground: c.motion.on_ground,
                up: self.world.info().up_at(c.motion.pos),
                ..Walker::player(c.motion.pos)
            };
            let before = (c.motion.pos, c.facing);
            tp_physics::move_box(&self.world, &self.packs.mats, &mut b, c.wish.go, STEP);
            c.motion.pos = b.pos;
            c.motion.vel = b.vel;
            c.motion.on_ground = b.on_ground;
            c.motion.bumped = b.bumped;
            c.motion.wet = b.wet;
            if matches!(c.mind, Mind::Hill { .. }) && self.player.pos.distance(b.pos) < def.width + 6.0 {
                self.stand_on(c, def, before);
            }
        }
        critters.append(&mut self.life.adv.critters);
        self.life.adv.critters = critters;
    }

    /// A walking hill carries who stands on it, and nobody walks through it.
    fn stand_on(&mut self, c: &Critter, def: &BeastDef, before: (Vec3, Vec3)) {
        let Some(body) = self.life.adv.bodies.get(&c.key) else { return };
        let poses = c.poses(def, body, &self.eyes());
        let up = self.player.up;
        let voxel_m = self.addons.models.creature(&c.key).map_or(VOXEL_M, |d| d.voxel_m);
        let solid = |p: Vec3| {
            poses.iter().zip(&c.shells).any(|((corner, turn), shell)| {
                shell.get((turn.inverse() * (p - *corner) / voxel_m).floor().as_ivec3()) > 0
            })
        };
        let mut feet = self.player.pos;
        if self.player.vel.dot(up) <= 0.5 && solid(feet - up * 0.12) {
            // Along with its back.
            feet = ride(up, before, (c.motion.pos, c.facing), feet);
            self.player.pos = feet;
        }
        if !solid(feet + up * 0.02) && !solid(feet + up * 0.9) {
            return;
        }
        match (1..14).map(|k| k as f32 * 0.1).find(|h| !solid(feet + up * (*h + 0.02))) {
            Some(h) => {
                // Up onto it, not at once, so that the view does not jump.
                self.player.pos += up * h.min(0.12);
                self.player.vel -= up * self.player.vel.dot(up).min(0.0);
                self.player.on_ground = true;
            }
            None => {
                let away = level(feet - c.motion.pos, up).normalize_or(c.facing);
                self.player.pos += away * 0.15;
                self.player.vel -= away * self.player.vel.dot(away).min(0.0);
            }
        }
    }

    /// Stations that were blown up or crushed. What was inside lies on the ground.
    fn check_stations(&mut self, events: &mut Vec<adv::Event>) {
        for i in (0..self.life.adv.stations.len()).rev() {
            let s = &self.life.adv.stations[i];
            if s.at.distance(self.player.pos) > 90.0 {
                continue;
            }
            let Some(def) = self.life.rules.stations.get(&s.key) else { continue };
            if s.whole(&self.eyes(), def) < 0.35 {
                self.forget_lamp(i);
                let s = self.life.adv.stations.remove(i);
                self.life.adv.piles.drop(s.at, s.inside.slots.into_iter().flatten());
                events.push(adv::Event::Sound { name: "station_broke", at: s.at });
            }
        }
    }

    fn forget_lamp(&mut self, station: usize) {
        let s = &self.life.adv.stations[station];
        let lamp = self.life.rules.stations.get(&s.key).and_then(|d| s.lamp(&self.eyes(), d));
        if let Some((at, _)) = lamp {
            self.life.adv.lamps.remove(at);
        }
    }

    /// The wind horn reaches creatures too. Hills do not care.
    pub(crate) fn life_push(&mut self, reach: impl Fn(Vec3) -> Option<f32>, speed: Vec3) {
        for c in self.life.adv.critters.iter_mut().filter(|c| !matches!(c.mind, Mind::Hill { .. })) {
            if let Some(share) = reach(c.motion.pos) {
                c.motion.vel += speed * share;
            }
        }
    }

    // ---- breaking and building ----

    /// The player broke something. What can be used again goes into his bag.
    pub(crate) fn collect(&mut self, how: How, changes: &[Change], at: Vec3) {
        if self.life.is_free() {
            return;
        }
        self.lamps_changed(changes);
        let t = &self.packs.mats;
        let gone = changes.iter().filter(|c| t.is_solid(c.old) && !t.is_solid(c.new)).map(|c| c.old);
        let n = counts(gone.filter(|&m| m != Mat::HEART && m != Mat::BEDROCK));
        let parts: Vec<(&str, u32)> = n.iter().map(|&(m, n)| (t.get(m).key.as_str(), n)).collect();
        self.life.adv.broke(&self.life.rules, how, &parts, at, &mut self.life.events);
    }

    /// Things that broke by themselves while a tower came down. A part of them can be used
    /// again and lies where they fell, if the player is not far away.
    pub(crate) fn fell_apart(&mut self, changes: &[Change]) {
        let near = |p: Vec3| p.distance(self.player.pos) < 60.0;
        if self.life.is_free() || changes.is_empty() || !near(self.world.info().center(changes[0].at)) {
            return;
        }
        let t = &self.packs.mats;
        let keeps = self.life.rules.numbers.bag.fall_keeps;
        let olds = changes.iter().filter(|c| t.is_solid(c.old) && !t.is_solid(c.new) && c.old != Mat::HEART);
        let things = counts(olds.map(|c| c.old)).into_iter().filter_map(|(m, n)| {
            let n = (n as f32 * keeps) as u32;
            (n > 0).then(|| tp_adventure::Slot::new(&t.get(m).key, n))
        });
        let at = self.world.info().center(changes[0].at);
        self.life.adv.piles.drop(at, things.collect::<Vec<_>>());
    }

    fn lamps_changed(&mut self, changes: &[Change]) {
        for c in changes {
            // One lamp for each block of 1 m is enough.
            let middle = self.world.info().center((c.at >> 2) * 4 + 2);
            match (self.glows(c.old), self.glows(c.new)) {
                (false, true) => self.life.adv.lamps.add(middle, LAMP_M),
                (true, false) => self.life.adv.lamps.remove(middle),
                _ => {}
            }
        }
    }

    /// Takes voxels of materials out of the bag. False = not enough, and nothing was taken.
    pub(crate) fn pay(&mut self, costs: &[(Mat, u32)]) -> bool {
        let (a, rules) = (&mut self.life.adv, &self.life.rules);
        let key = |m: Mat| self.packs.mats.get(m).key.as_str();
        if costs.iter().any(|&(m, n)| a.can_place(rules, key(m)).is_some_and(|have| have < n)) {
            return false;
        }
        costs.iter().all(|&(m, n)| a.place(rules, key(m), n))
    }

    pub(crate) fn pay_back(&mut self, costs: &[(Mat, u32)]) {
        if self.life.is_free() {
            return;
        }
        let key = |m: Mat| self.packs.mats.get(m).key.as_str();
        let parts: Vec<(&str, u32)> = costs.iter().map(|&(m, n)| (key(m), n)).collect();
        let at = self.player.pos;
        self.life.adv.broke(&self.life.rules, How::Exact, &parts, at, &mut self.life.events);
    }

    pub(crate) fn names_of(&self, costs: &[(Mat, u32)]) -> String {
        let one = |&(m, n): &(Mat, u32)| {
            let key = &self.packs.mats.get(m).key;
            let much = tp_adventure::bag::amount_text(&self.life.rules, key, n);
            format!("{much} {}", self.life.rules.name(key))
        };
        costs.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    pub(crate) fn pay_for(&mut self, changes: &[Change], mat: Mat) -> bool {
        changes.is_empty() || self.pay(&[(mat, changes.len() as u32)])
    }

    /// Undo and redo in the adventure: what goes back into the world is taken out of the bag,
    /// and the other way round.
    pub(crate) fn trade(&mut self, changes: &[Change]) -> bool {
        let t = &self.packs.mats;
        let put = counts(changes.iter().filter(|c| t.is_solid(c.new)).map(|c| c.new));
        if !self.pay(&put) {
            return false;
        }
        self.collect(How::Exact, changes, self.player.pos);
        true
    }

    /// Birds look for the highest thing that was built.
    pub(crate) fn has_built(&mut self, changes: &[Change]) {
        self.lamps_changed(changes);
        let info = *self.world.info();
        let places = changes.iter().map(|c| info.center(c.at));
        if let Some(p) = places.max_by(|a, b| info.height(*a).total_cmp(&info.height(*b))) {
            let w = Voxels { grid: &self.world, mats: &self.packs.mats };
            self.life.adv.has_built(&w, p + info.up_at(p) * (VOXEL_M * 0.5));
        }
    }

    /// A jar out of the bag. In free building there are always enough.
    pub(crate) fn takes_item(&mut self, key: &str) -> bool {
        if self.life.is_free() {
            return true;
        }
        // The bag calls it "adventure:blast_jar", the world "core:blast_jar".
        let (rules, bag) = (&self.life.rules, &mut self.life.adv.bag);
        let is_it = |s: &tp_adventure::Slot| {
            s.key == key || rules.items.get(&s.key).and_then(|i| i.places.as_deref()) == Some(key)
        };
        match bag.slots.iter().position(|s| s.as_ref().is_some_and(is_it)) {
            Some(at) => bag.split(at, 1).is_some(),
            None => false,
        }
    }

    /// What a chest of the world holds goes into the bag. Free building only remembers the kinds.
    pub(crate) fn found(&mut self, items: &[String]) {
        if self.life.is_free() {
            return;
        }
        let rules = self.life.rules.clone();
        for key in items {
            let name = rules.items.values().find(|i| i.places.as_ref() == Some(key)).map_or(key, |i| &i.key);
            let thing = tp_adventure::Slot::new(name, 1);
            self.life.adv.give(&rules, thing, self.player.pos, &mut self.life.events);
        }
    }

    /// A blow in the adventure: with the tool in the hand, on what is in front of it.
    pub(crate) fn strike(&mut self, target: Target, out: &mut StepOut) {
        if !self.life.adv.is_ready() || self.strike_critter(out) {
            return;
        }
        let rules = self.life.rules.clone();
        let blow = self.life.adv.blow(&rules);
        let (eye, look) = (self.player.eye(), self.look);
        let (place, body, voxel) = match target {
            Target::Beast(n) => {
                self.life.adv.used_tool(&rules, 1, &mut self.life.events);
                return self.hit_beast(n, out);
            }
            Target::Critter(_) => return,
            Target::World(v) => (self.world.info().center(v), None, v),
            Target::Body(id, v) => (self.body_point(id, v), Some(id), v),
        };
        if place.distance(eye) > blow.reach + 0.6 {
            return;
        }
        let mat = match body {
            None => self.world.get(voxel),
            Some(id) => self.bodies.piece(id).map_or(Mat::AIR, |p| p.grid.get(voxel)),
        };
        if mat == Mat::HEART {
            out.events.push(Event::HeartHit { at: place });
        }
        if !self.packs.mats.is_solid(mat) || body.is_none() && self.take_down_station(voxel, out) {
            return;
        }
        let power = |sim: &Sim, m: Mat| {
            let d = sim.packs.mats.get(m);
            sim.life.adv.power_on(&rules, &d.key, d.toughness)
        };
        let own = power(self, mat).max(0.01);
        // So many blows like this one hit the place by now.
        let times = (self.tools.bite(body, voxel >> 2, self.steps, own) / own).max(1.0);
        let breaks = |sim: &Sim, m: Mat| {
            let ok = sim.packs.mats.is_solid(m) && m != Mat::HEART;
            ok && sim.packs.mats.breaks(m, power(sim, m) * times)
        };
        let center = tp_adventure::gear::bite_center(place, look, blow.radius);
        match body {
            None => {
                let mut near = self.world.ball(center, blow.radius);
                near.push((voxel, 0.0));
                let mut e = Edits::new();
                for (v, _) in near {
                    if breaks(self, self.world.get(v)) {
                        e.set(&mut self.world, v, Mat::AIR);
                    }
                }
                self.dug(e, voxel, mat, out);
            }
            Some(id) => {
                let (pos, rot) = self.bodies.pose(id);
                let Some(piece) = self.bodies.piece(id) else { return };
                let mut near = piece.grid.ball(rot.inverse() * (center - pos), blow.radius);
                near.push((voxel, 0.0));
                let changes: Vec<Change> = near
                    .into_iter()
                    .map(|(at, _)| Change { at, old: piece.grid.get(at), new: Mat::AIR })
                    .filter(|c| breaks(self, c.old))
                    .collect();
                self.dug_body(id, voxel, &changes, mat, out);
            }
        }
        self.life.adv.used_tool(&rules, 1, &mut self.life.events);
    }

    /// Strikes a creature of the adventure if one is in front. True when the blow was used up.
    pub(crate) fn strike_critter(&mut self, out: &mut StepOut) -> bool {
        let rules = self.life.rules.clone();
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        let (eye, look) = (self.player.eye(), self.look);
        let mut events = Vec::new();
        let struck = self.life.adv.strike(&rules, &w, eye, look, &mut events);
        self.happen(events, out);
        matches!(struck, Some(Struck::Critter { .. }))
    }

    /// Digging at a crafting table, bed or chest takes the whole thing away.
    pub(crate) fn take_down_station(&mut self, v: IVec3, out: &mut StepOut) -> bool {
        let Some(i) = self.station_at(v) else { return false };
        self.forget_lamp(i);
        let s = self.life.adv.stations[i].clone();
        let info = *self.world.info();
        let rules = self.life.rules.clone();
        let mut e = Edits::new();
        if let Some(def) = rules.stations.get(&s.key) {
            for (p, key) in s.voxels(&self.eyes(), def) {
                let at = info.voxel_at(p);
                if self.packs.mats.find(key) == Some(self.world.get(at)) {
                    e.set(&mut self.world, at, Mat::AIR);
                }
            }
        }
        if let Some((at, mat, voxels)) = self.describe(crate::edits::olds(&e.changes)) {
            out.small(Event::Broke { at, mat, voxels });
        }
        self.log.all(&e);
        self.life.adv.take_down(&rules, i, &mut self.life.events);
        true
    }

    // ---- damage ----

    fn harm(&mut self, cause: Cause, amount: f32, from: Vec3) {
        let front = (from - self.player.center()).dot(self.look) > 0.0;
        self.life.adv.hurt(&self.life.rules, cause, amount, front, &mut self.life.events);
    }

    pub(crate) fn hurt_by_piece(&mut self, mass: f32, speed: f32, normal: Vec3) {
        self.harm(Cause::Piece, piece_hurt(mass, speed), self.player.center() + normal);
    }

    pub(crate) fn hurt_by_beast(&mut self, facing: Vec3) {
        let ram = self.life.rules.harms.values().find(|h| h.key.ends_with("tumbleback_ram"));
        self.harm(Cause::Beast, ram.map_or(20.0, |h| h.hurt), self.player.center() - facing);
    }

    /// A blast hurts the player and the creatures.
    pub(crate) fn blast_reaches(&mut self, at: Vec3, radius: f32, power: f32) {
        let me = self.player.center();
        if me.distance(at) < radius * 1.5 {
            let hidden = !tp_adventure::sees(&self.eyes(), at, me);
            self.harm(Cause::Blast, blast_hurt(power, radius, me.distance(at), hidden), at);
        }
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        self.life.adv.blast(&self.life.rules, &w, at, radius, power, &mut self.life.events);
    }

    // ---- commands ----

    pub(crate) fn life_command(&mut self, c: &LifeCommand, out: &mut StepOut) {
        let rules = self.life.rules.clone();
        let feet = self.player.pos;
        let mut events = Vec::new();
        match c {
            LifeCommand::Hand { slot } => {
                self.life.adv.hand = (*slot).min(rules.numbers.bag.slots.saturating_sub(1));
            }
            LifeCommand::Swap { from, to } => self.life.adv.bag.swap(&rules, *from, *to),
            LifeCommand::PutAway { slot, all } => {
                let have = self.life.adv.bag.get(*slot).map_or(0, |s| s.count);
                let n = if *all { have } else { have.div_ceil(2) };
                if let Some(s) = self.life.adv.bag.split(*slot, n) {
                    // Far enough that it is not picked up again at once.
                    let up = self.player.up;
                    let to = feet + level(self.look, up).normalize_or(tp_core::sides_of(up)[0]) * 2.6 + up;
                    let at = tp_adventure::ground(&self.eyes(), to, 1.0, 6.0).unwrap_or(to);
                    self.life.adv.piles.drop(at, [s]);
                }
            }
            LifeCommand::Shield { slot } => self.take_shield(*slot, &mut events, out),
            LifeCommand::Eat { slot } => {
                if self.life.adv.eat(&rules, *slot) {
                    events.push(adv::Event::Sound { name: "eat", at: self.player.eye() });
                }
            }
            LifeCommand::Torch => {
                let had = self.life.adv.torch;
                if !self.life.adv.use_torch(&rules) && !had {
                    out.say("You have no torch. Make one from wood and fibre.");
                }
            }
            LifeCommand::Make { recipe } => self.make(recipe, out),
            LifeCommand::Cancel { job } => self.life.adv.cancel(&rules, *job, feet, &mut events),
            LifeCommand::Mend { slot, better } => self.mend(*slot, *better, &mut events, out),
            LifeCommand::SetUp { station, at } => self.set_up(station, *at, out),
            LifeCommand::Chest { station, slot, out: take } => {
                let near = self.life.adv.stations.get(*station).is_some_and(|s| s.at.distance(feet) < 6.0);
                if near {
                    let a = &mut self.life.adv;
                    if *take {
                        let x = a.stations[*station].inside.slots.get_mut(*slot).and_then(Option::take);
                        if let Some(x) = x {
                            a.give(&rules, x, feet, &mut events);
                        }
                    } else if let Some(x) = a.bag.slots.get_mut(*slot).and_then(Option::take) {
                        a.bag.slots[*slot] = a.stations[*station].inside.add(&rules, x);
                    }
                }
            }
            LifeCommand::Plant { seed, at } => self.plant(seed, *at, &mut events, out),
            LifeCommand::Shoot => {
                let (eye, look) = (self.player.eye(), self.look);
                self.life.adv.shoot(&rules, eye, look, &mut events);
            }
            LifeCommand::Sleep { on } => {
                if *on && !self.life.adv.can_sleep(&rules, &self.eyes(), feet) {
                    let day = self.life.adv.clock.phase(&rules, self.player.up) == Phase::Day;
                    return out.say(if day {
                        "It is too bright to sleep."
                    } else {
                        "You need a bed under a roof, and nothing may hunt you."
                    });
                }
                self.life.sleeping = *on;
            }
            LifeCommand::Feed { beast, slot } => self.feed(*beast, *slot, out),
            LifeCommand::Order { beast } => self.order(*beast, out),
        }
        self.happen(events, out);
    }

    fn take_shield(&mut self, slot: Option<usize>, events: &mut Vec<adv::Event>, out: &mut StepOut) {
        let rules = self.life.rules.clone();
        let feet = self.player.pos;
        let a = &mut self.life.adv;
        match slot.and_then(|s| a.bag.get(s).cloned().map(|x| (s, x))) {
            Some((s, x)) if rules.items.get(&x.key).is_some_and(|i| i.guard.is_some()) => {
                a.bag.slots[s] = a.shield.replace(x);
            }
            Some(_) => out.say("That is not a shield."),
            None => {
                if let Some(old) = a.shield.take() {
                    a.give(&rules, old, feet, events);
                }
            }
        }
    }

    fn make(&mut self, recipe: &str, out: &mut StepOut) {
        use tp_adventure::craft::CannotMake as No;
        let rules = &self.life.rules;
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        match self.life.adv.make(rules, &w, self.player.pos, recipe) {
            Ok(()) => {}
            Err(No::NoSuchRecipe) => out.say("Nobody knows how to make that."),
            Err(No::Station(s)) => out.say(&format!("For this you must stand at: {}.", rules.name(&s))),
            Err(No::Missing(m)) => {
                let one = |(k, n): &(String, u32)| {
                    format!("{} {}", tp_adventure::bag::amount_text(rules, k, *n), rules.name(k))
                };
                let list: Vec<String> = m.iter().map(one).collect();
                out.say(&format!("Still missing: {}.", list.join(", ")));
            }
            Err(No::Busy) => out.say("You are making enough things already."),
        }
    }

    fn mend(&mut self, slot: usize, better: bool, events: &mut Vec<adv::Event>, out: &mut StepOut) {
        use tp_adventure::gear::{CannotFix as No, improve, repair};
        if !self.life.is_free() && !self.near_stations().iter().any(|s| s.ends_with(":workbench")) {
            return out.say("Stand at a crafting table for that.");
        }
        let (rules, bag) = (&self.life.rules, &mut self.life.adv.bag);
        let r = if better { improve(rules, bag, slot).map(|_| ()) } else { repair(rules, bag, slot) };
        match r {
            Ok(()) => events.push(adv::Event::Sound { name: "made", at: self.player.pos }),
            Err(No::NotATool) => out.say("That is not a tool."),
            Err(No::NothingToDo) => out.say("It is as good as it can be."),
            Err(No::Costs) => out.say("You do not have what is needed for that."),
        }
    }

    fn plant(&mut self, seed: &str, at: Vec3, events: &mut Vec<adv::Event>, out: &mut StepOut) {
        use tp_adventure::grow::CannotPlant as No;
        if !self.in_reach(at, out) {
            return;
        }
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        match self.life.adv.plant(&self.life.rules, &w, seed, at) {
            Ok(()) => events.push(adv::Event::Sound { name: "plant", at }),
            Err(No::NotASeed) => out.say("You have no seed for that."),
            Err(No::Ground) => out.say("It does not grow on this ground."),
            Err(No::Room) => out.say("There is no room for it to grow."),
        }
    }

    fn order(&mut self, beast: u32, out: &mut StepOut) {
        let friend = self.life.adv.tames.iter_mut().find(|t| t.beast == beast && t.is_tame());
        let Some(t) = friend else { return };
        (t.order, _) = match t.order {
            Order::Free => (Order::Follow, out.say("It follows you.")),
            Order::Follow | Order::Pull { .. } => (Order::Stay, out.say("It waits here.")),
            Order::Stay => (Order::Free, out.say("It does what it likes.")),
        };
    }

    fn feed(&mut self, number: u32, slot: usize, out: &mut StepOut) {
        let Some(b) = self.beasts.iter().find(|b| b.number == number) else { return };
        let (at, calm, key) = (b.walker.center(), matches!(b.mood, Mood::Graze), b.key.clone());
        if !self.in_reach(at, out) {
            return;
        }
        let rules = self.life.rules.clone();
        let Some(def) = hauler(&rules, &key) else { return };
        let a = &mut self.life.adv;
        let Some(food) = a.bag.get(slot).map(|s| s.key.clone()) else { return };
        if food == HARNESS {
            return self.harness(number, out);
        }
        let i = a.tames.iter().position(|t| t.beast == number).unwrap_or_else(|| {
            a.tames.push(Tame::new(number));
            a.tames.len() - 1
        });
        let fed = a.tames[i].feed(&rules, def, &food, calm);
        if matches!(fed, Fed::Trusts(_) | Fed::Tame) {
            a.bag.split(slot, 1);
            self.life.events.push(adv::Event::Sound { name: "eat", at });
        }
        match fed {
            Fed::DoesNotLike => out.say("It turns its head away."),
            Fed::NotNow => out.say("Not now. Wait until it is calm."),
            Fed::Trusts(t) => out.say(&format!("It trusts you a little: {} of 100.", (t * 100.0) as i32)),
            Fed::Tame => out.say("It is your friend now and follows you."),
        }
    }

    fn set_up(&mut self, key: &str, at: Vec3, out: &mut StepOut) {
        if !self.in_reach(at, out) {
            return;
        }
        let rules = self.life.rules.clone();
        if !self.life.is_free() && self.life.adv.bag.count(&rules, key) == 0 {
            return out.say(&format!("You have no {}. Make one first.", rules.name(key)));
        }
        let Some(def) = rules.stations.get(key) else {
            // Something with wheels: a stamp of the packs.
            if let Some(stamp) = rules.items.get(key).and_then(|i| i.places.as_deref()) {
                self.set_up_stamp(key, stamp, at, out);
            }
            return;
        };
        let info = *self.world.info();
        let up = info.up_at(at);
        // On a corner between voxels, with the front along the grid and toward the player.
        let above = at + up * 0.05;
        let a = info.address(above);
        let foot = info.point(glam::DVec3::new(a.x.round(), a.y.floor(), a.z.round()));
        let f = info.frame(info.voxel_at(above));
        let back = -level(self.look, up);
        let ways = [f.x, -f.x, f.z, -f.z];
        let front = ways.into_iter().max_by(|a, b| a.dot(back).total_cmp(&b.dot(back))).unwrap_or(f.x);
        let front = level(front, up).normalize_or(back);
        let s = tp_adventure::craft::Station { key: key.into(), at: foot, front, inside: Default::default() };
        let cells: Vec<(IVec3, Mat)> = s
            .voxels(&self.eyes(), def)
            .into_iter()
            .filter_map(|(p, m)| Some((info.canon(info.voxel_at(p))?, self.packs.mats.find(m)?)))
            .collect();
        if cells.iter().any(|c| self.packs.mats.is_solid(self.world.get(c.0)) || self.is_in_player(c.0)) {
            return out.say("There is no room for it here.");
        }
        let Some(i) = self.life.adv.set_up(&rules, key, foot, front) else { return };
        let mut e = Edits::new();
        for (v, m) in cells {
            e.set(&mut self.world, v, m);
        }
        if let Some((at, mat, voxels)) = self.describe(e.changes.iter().map(|c| (c.at, c.new))) {
            out.events.push(Event::Placed { at, mat, voxels });
        }
        self.log.all(&e);
        let w = Voxels { grid: &self.world, mats: &self.packs.mats };
        if let Some((at, r)) = self.life.adv.stations[i].lamp(&w, def) {
            self.life.adv.lamps.add(at, r);
        }
        if def.bed {
            out.say("You will wake up here.");
        }
    }

    /// Builds a stamp whose materials are already in the thing, for example a cart.
    fn set_up_stamp(&mut self, key: &str, stamp: &str, at: Vec3, out: &mut StepOut) {
        let info = *self.world.info();
        let up = info.up_at(at);
        let voxel = info.voxel_at(at + up * 0.12);
        // Lengthways in the direction of the view.
        let f = info.frame(voxel);
        let ways = [f.x, f.z, -f.x, -f.z];
        let look = level(self.look, up);
        let turns = (0..4).max_by(|a, b| ways[*a].dot(look).total_cmp(&ways[*b].dot(look))).unwrap_or(0);
        let Some(stamp) = self.stamp(stamp, turns as u8, false) else { return };
        if stamp.places(voxel).any(|c| self.is_in_player(c.0)) {
            return out.say("You are standing there.");
        }
        match self.paste(&stamp, voxel, out) {
            Ok(()) => {
                let bag = &mut self.life.adv.bag;
                if let Some(i) = bag.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == key)) {
                    bag.split(i, 1);
                }
            }
            Err(e) => out.say(e),
        }
    }

    /// Is there something solid at this point of the world?
    pub fn is_solid_at(&self, p: Vec3) -> bool {
        self.eyes().solid(p)
    }
}
