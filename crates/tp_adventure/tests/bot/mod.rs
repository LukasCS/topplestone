//! An automatic player for the balance test. It knows the rules only through the same calls as
//! the game: it walks, breaks what is in front of it, collects, crafts, builds a hut, eats,
//! fights and sleeps. It looks for things about as long as a person does (`Skill::search`).
//! What it cannot tell: whether it is fun.

use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use tp_adventure::adventure::How;
use tp_adventure::beasts::{Mind, Motion, NightState, Wish};
use tp_adventure::craft::Station;
use tp_adventure::fight::Struck;
use tp_adventure::yard::{Legs, Yard, gloamer_body, has_room, middle, toughness, voxel, walk};
use tp_adventure::*;

const DT: f32 = 1.0 / 30.0;
const EYE: f32 = 1.62;
const WALK: f32 = 4.5;
const RUN: f32 = 7.0;
const PLAYER: Legs = Legs { width: 0.6, height: 1.8, step: 0.55 };
/// Half of the hut without the walls, and its height, in voxels.
const HALF: i32 = 12;
const HIGH: i32 = 10;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Night {
    /// Builds a stone hut and sleeps in it.
    Hut,
    /// Stays at the fire.
    Fire,
    /// Works on in the dark.
    Outside,
}

#[derive(Copy, Clone, Debug)]
pub struct Skill {
    pub name: &'static str,
    /// Share of the blows that go where they should.
    pub hits: f32,
    /// Seconds until it has found the next place to work at.
    pub search: f32,
    /// How often it steps back from a blow that it sees coming.
    pub dodges: f32,
    pub night: Night,
}

pub const CAREFUL: Skill = Skill { name: "careful", hits: 0.9, search: 3.0, dodges: 0.7, night: Night::Hut };
pub const USUAL: Skill = Skill { name: "usual", hits: 0.75, search: 6.0, dodges: 0.4, night: Night::Fire };
pub const CARELESS: Skill = Skill { name: "careless", hits: 0.6, search: 9.0, dodges: 0.15, night: Night::Outside };

/// What to do next to get something.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Break(Vec<String>),
    Make(String),
    SetUp(String),
    Go(Vec3),
}

pub struct Bot {
    pub r: Rules,
    pub w: Yard,
    pub a: Adventure,
    pub skill: Skill,
    /// Seconds until each thing was there for the first time.
    pub first: BTreeMap<String, f32>,
    pub time: f32,
    pub hurt_by: BTreeMap<String, f32>,
    pub least_food: f32,
    /// Health at the lowest moment of each night.
    pub nights: Vec<f32>,
    pub stones: u32,
    pub hut_done: bool,
    /// What it does at the moment, for the log.
    pub doing: String,
    motion: Motion,
    places: BTreeMap<&'static str, Vec<IVec3>>,
    target: Option<IVec3>,
    target_time: f32,
    wait: f32,
    base: Vec3,
    floor_done: bool,
    door_shut: bool,
    cracks: (IVec3, u32, f32),
    lit: BTreeMap<usize, Vec3>,
    rolls: u64,
    pile_time: f32,
    push: Vec3,
    dodge: (u32, bool),
}

const WANTED: [&str; 9] = [
    "core:leaves", "core:oak_log", "core:grass", "core:stone", "core:dark_stone", "core:clay", "core:sand",
    "core:copper", "core:iron",
];

impl Bot {
    pub fn new(r: &Rules, seed: u64, skill: Skill) -> Bot {
        let w = Yard::island(seed, 112);
        let start = (0..200)
            .map(|i| w.top(40.0 + 32.0 * roll(seed, i, 1), 40.0 + 32.0 * roll(seed, i, 2)))
            .find(|p| p.y > 7.0 && has_room(&w, &PLAYER, *p + Vec3::Y * 0.02))
            .expect("some dry place") + Vec3::Y * 0.02;
        let mut a = Adventure::new(r, Mode::Adventure, seed, start);
        a.bodies.insert("adventure:gloamer".into(), gloamer_body());
        let mut b = Bot {
            r: r.clone(),
            w,
            a,
            skill,
            first: BTreeMap::new(),
            time: 0.0,
            hurt_by: BTreeMap::new(),
            least_food: 100.0,
            nights: Vec::new(),
            stones: 0,
            hut_done: false,
            doing: String::new(),
            motion: Motion { pos: start, ..Default::default() },
            places: BTreeMap::new(),
            target: None,
            target_time: 0.0,
            wait: 0.0,
            base: start,
            floor_done: false,
            door_shut: false,
            cracks: (IVec3::MAX, 0, 0.0),
            lit: BTreeMap::new(),
            rolls: seed * 1000,
            pile_time: 0.0,
            push: Vec3::ZERO,
            dodge: (0, false),
        };
        b.look_around();
        b
    }

    fn roll(&mut self) -> f32 {
        self.rolls += 1;
        roll(77, self.rolls, 3)
    }

    /// Notes where things are: at the surface, or for ores not far below it.
    fn look_around(&mut self) {
        let s = self.w.size;
        for y in 2..s.y {
            for z in 0..s.z {
                for x in 0..s.x {
                    let v = IVec3::new(x, y, z);
                    let Some(name) = self.w.name_of(v) else { continue };
                    let ore = name == "core:copper" || name == "core:iron";
                    if !WANTED.contains(&name) || (!ore && (x + y * 3 + z * 5) % 7 != 0) {
                        continue;
                    }
                    let deep = if ore { 6 } else { 1 };
                    let open = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::Z, IVec3::NEG_Z]
                        .iter()
                        .any(|d| self.w.name_of(v + *d * deep).is_none() || self.w.name_of(v + *d).is_none());
                    if open {
                        self.places.entry(name).or_default().push(v);
                    }
                }
            }
        }
    }

    fn eye(&self) -> Vec3 {
        self.motion.pos + Vec3::Y * EYE
    }

    fn phase(&self) -> Phase {
        self.a.clock.phase(&self.r, Vec3::Y)
    }

    pub fn has(&self, key: &str) -> bool {
        self.a.bag.count(&self.r, key) > 0
    }

    fn station(&self, key: &str) -> Option<&Station> {
        let def = self.r.stations.get(key)?;
        self.a.stations.iter().find(|s| s.key == key && s.whole(&self.w, def) >= def.works_at)
    }

    // ---- what to do next ----

    /// The next step on the way to `count` pieces or voxels of something. `None` = it is there.
    fn plan(&self, key: &str, count: u32, depth: u32) -> Option<Do> {
        if self.a.bag.count(&self.r, key) >= count {
            return None;
        }
        if depth > 12 {
            return Some(Do::Go(self.base));
        }
        // Lies around in the world.
        let around: Vec<String> =
            self.places.iter().filter(|p| !p.1.is_empty() && self.r.fits(p.0, key)).map(|p| p.0.to_string()).collect();
        if !around.is_empty() {
            return Some(self.plan_break(around, depth));
        }
        // It is not in this world, or all of it is used up.
        let nowhere = Some(Do::Go(self.base));
        // Falls out of something. The best source first.
        // Only what grows here: other lands have other plants.
        let grows = |l: &str| self.places.iter().any(|p| !p.1.is_empty() && self.r.fits(p.0, l));
        let from = self.r.loot.iter().filter(|l| l.gives == key && grows(&l.from)).max_by(|a, b| a.per_block.total_cmp(&b.per_block));
        if let Some(l) = from {
            return Some(self.plan_break(vec![l.from.clone()], depth));
        }
        let recipe = self.r.recipes.iter().find(|c| self.r.fits(&c.makes, key));
        let Some(recipe) = recipe else { return nowhere };
        if let Some(s) = &recipe.station {
            match self.station(s) {
                Some(st) if st.at.distance(self.motion.pos) > 3.9 => {
                    // Only when everything is there: collecting comes first.
                    if self.a.bag.missing(&self.r, &recipe.needs).is_empty() {
                        return Some(Do::Go(st.at));
                    }
                }
                Some(_) => {}
                None if self.has(s) => return Some(Do::SetUp(s.clone())),
                None => return self.plan(s, 1, depth + 1),
            }
        }
        for (name, n) in self.a.bag.missing(&self.r, &recipe.needs) {
            let want = self.a.bag.count(&self.r, &name) + n;
            if let Some(d) = self.plan(&name, want, depth + 1) {
                return Some(d);
            }
        }
        Some(Do::Make(recipe.key.clone()))
    }

    fn plan_break(&self, what: Vec<String>, depth: u32) -> Do {
        let can = |m: &String| self.best_tool(m).is_some();
        if what.iter().any(can) {
            return Do::Break(what.into_iter().filter(can).collect());
        }
        // A better pick is needed first.
        let mut picks: Vec<_> = self.r.tools.values().filter(|t| t.key.ends_with("_pick")).collect();
        picks.sort_by_key(|t| t.tier);
        let pick = picks.iter().find(|t| {
            let slot = Slot::new(&t.key, 1);
            !self.has(&t.key) && gear::blows_needed(&self.r, Some(&slot), &what[0], toughness(&what[0])).is_some()
        });
        pick.and_then(|t| self.plan(&t.key, 1, depth + 1)).unwrap_or(Do::Go(self.base))
    }

    /// Place in the bag of the tool that is fastest on a material; `None` = nothing works.
    /// The last place stands for the bare hand if it is empty.
    fn best_tool(&self, material: &str) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for i in 0..self.a.bag.slots.len() {
            let slot = self.a.bag.get(i).filter(|s| self.r.tools.contains_key(&s.key));
            let Some(n) = gear::blows_needed(&self.r, slot, material, toughness(material)) else { continue };
            let b = gear::blow(&self.r, slot);
            let slow = n as f32 * b.pause / b.radius.powi(3);
            // The wrong tool loses half of it.
            let slow = if gear::good_on(&self.r, gear::tool_of(&self.r, slot), material) { slow } else { slow * 2.0 };
            if best.is_none_or(|b| slow < b.0) {
                best = Some((slow, i));
            }
        }
        best.map(|b| b.1)
    }

    fn decide(&mut self) -> Option<Do> {
        let r = &self.r;
        let k = |s: &str| format!("adventure:{s}");
        // Blunt tools first.
        for i in 0..self.a.bag.slots.len() {
            let Some(s) = self.a.bag.get(i) else { continue };
            if r.tools.contains_key(&s.key) && gear::is_blunt(r, s) {
                let costs = gear::repair_costs(r, s);
                match gear::repair(r, &mut self.a.bag, i) {
                    Ok(()) => continue,
                    Err(_) => {
                        for (name, n) in self.a.bag.missing(r, &costs) {
                            let want = self.a.bag.count(r, &name) + n;
                            if let Some(d) = self.plan(&name, want, 0) {
                                return Some(d);
                            }
                        }
                    }
                }
            }
        }
        if self.a.vitals.food < 40.0 && self.food_slot(false).is_none() {
            return self.plan(&k("root"), 3, 0);
        }
        let steps = [
            ("wood_pick", 1), ("workbench", 0), ("stone_pick", 1), ("stone_axe", 1), ("campfire", 0), ("torch", 2),
            ("bed", 0), ("hut", 0), ("wooden_shield", 1), ("kiln", 0), ("copper_pick", 1), ("copper_spear", 1),
            ("iron_pick", 1), ("chest", 0), ("iron_axe", 1),
        ];
        for (name, count) in steps {
            let key = k(name);
            if self.first.contains_key(&key) && count > 0 && !self.has(&key) && name == "torch" {
                continue;
            }
            if name == "hut" {
                if self.skill.night == Night::Hut && !self.hut_done {
                    let need = self.hut_voxels().len() as u32 + 40;
                    if let Some(d) = self.plan("#adventure:rock", need, 0) {
                        return Some(d);
                    }
                    if self.motion.pos.distance(self.base) > 6.0 {
                        return Some(Do::Go(self.base));
                    }
                    self.build_hut();
                }
                continue;
            }
            if name == "wooden_shield" {
                if self.a.shield.is_none() && !self.first.contains_key(&key) {
                    return self.plan(&key, 1, 0);
                }
                continue;
            }
            if count == 0 {
                if self.station(&key).is_none() {
                    return if self.has(&key) { Some(Do::SetUp(key)) } else { self.plan(&key, 1, 0) };
                }
            } else if !self.has(&key)
                && let Some(d) = self.plan(&key, count, 0)
            {
                return Some(d);
            }
        }
        None
    }

    // ---- hands ----

    /// Where each station stands around the middle of the base.
    fn spot(&self, key: &str) -> Vec3 {
        let (x, z) = match key {
            "adventure:workbench" => (-1.75, -2.0),
            "adventure:campfire" => (0.5, 0.0),
            "adventure:bed" => (-2.0, 1.5),
            "adventure:kiln" => (2.0, -2.0),
            _ => (2.25, 2.0),
        };
        self.base + Vec3::new(x, 0.0, z)
    }

    /// Makes the ground of the base even.
    fn make_floor(&mut self) {
        let p = self.motion.pos;
        self.base = middle(voxel(p + Vec3::Y * 0.1)).with_y((p.y * 4.0).round() / 4.0);
        let b = voxel(self.base + Vec3::Y * 0.05);
        let e = HALF + 1;
        self.w.fill(b - IVec3::new(e, 5, e), b + IVec3::new(e + 1, 0, e + 1), "core:grass");
        // A way around the hut as well.
        let e = e + 9;
        self.w.fill(b - IVec3::new(e, 0, e), b + IVec3::new(e + 1, 14, e + 1), "");
        self.floor_done = true;
        self.a.wakes_at = self.base + Vec3::new(0.0, 0.05, -1.0);
    }

    fn set_up(&mut self, key: &str) {
        if !self.floor_done {
            self.make_floor();
        }
        let at = self.spot(key);
        let Some(i) = self.a.set_up(&self.r, key, at, Vec3::Z) else { return };
        let def = &self.r.stations[key];
        let voxels = self.a.stations[i].voxels(&self.w, def);
        for (p, m) in voxels {
            self.w.set(voxel(p), m);
        }
        if let Some((p, light)) = self.a.stations[i].lamp(&self.w, def) {
            self.a.lamps.add(p, light);
            self.lit.insert(i, p);
        }
        if key == "adventure:bed" {
            self.a.wakes_at = self.base + Vec3::new(0.0, 0.05, -1.0);
        }
        self.first.entry(format!("{key} stands")).or_insert(self.time);
    }

    fn is_door(&self, v: IVec3, b: IVec3) -> bool {
        let d = v - b;
        d.z == HALF + 1 && (-2..2).contains(&d.x) && (0..8).contains(&d.y)
    }

    fn hut_voxels(&self) -> Vec<IVec3> {
        let b = voxel(self.base + Vec3::Y * 0.05);
        let e = HALF + 1;
        let mut out = Vec::new();
        for y in 0..=HIGH {
            for z in -e..=e {
                for x in -e..=e {
                    let v = b + IVec3::new(x, y, z);
                    if (y == HIGH || x.abs() == e || z.abs() == e) && !self.is_door(v, b) {
                        out.push(v);
                    }
                }
            }
        }
        out
    }

    fn rock_in_bag(&self) -> &'static str {
        let n = |m| self.a.bag.count(&self.r, m);
        if n("core:stone") >= n("core:dark_stone") { "core:stone" } else { "core:dark_stone" }
    }

    fn build_hut(&mut self) {
        for v in self.hut_voxels() {
            let m = self.rock_in_bag();
            if self.a.place(&self.r, m, 1) {
                self.w.set(v, m);
            }
        }
        self.hut_done = true;
        self.first.insert("hut".into(), self.time);
        // Putting it up takes a person a while.
        self.wait = 45.0;
    }

    fn door(&mut self, shut: bool) {
        if !self.hut_done || shut == self.door_shut {
            return;
        }
        let b = voxel(self.base + Vec3::Y * 0.05);
        let mut out = Vec::new();
        for y in 0..8 {
            for x in -2..2 {
                let v = b + IVec3::new(x, y, HALF + 1);
                if shut {
                    let m = self.rock_in_bag();
                    if self.a.place(&self.r, m, 1) {
                        self.w.set(v, m);
                    }
                } else if let Some(m) = self.w.name_of(v) {
                    self.w.set(v, "");
                    self.a.broke(&self.r, How::Exact, &[(m, 1)], middle(v), &mut out);
                }
            }
        }
        self.door_shut = shut;
        self.wait = 3.0;
    }

    /// Strikes at what is on the line to a point. False = nothing can be done there.
    fn strike(&mut self, to: Vec3, out: &mut Vec<Event>) -> bool {
        let eye = self.eye();
        let look = (to - eye).normalize_or(Vec3::NEG_Y);
        let Some((_, hit)) = ray(&self.w, eye, look, 4.0) else { return false };
        let Some(name) = self.w.name_of(voxel(hit + look * 0.02)).or_else(|| self.w.name_of(voxel(hit))) else {
            return true;
        };
        let Some(tool) = self.best_tool(name) else { return false };
        if !self.a.is_ready() {
            return true;
        }
        self.a.hand = tool;
        let struck = self.a.strike(&self.r, &self.w, eye, look, out);
        let Some(Struck::World { at, .. }) = struck else { return true };
        self.a.used_tool(&self.r, 1, out);
        if self.roll() > self.skill.hits {
            return true;
        }
        let blow = self.a.blow(&self.r);
        let c = gear::bite_center(at, look, blow.radius);
        // Weak blows add up in a block of one metre for some seconds.
        let block = voxel(c).div_euclid(IVec3::splat(4));
        let fresh = self.time - self.cracks.2 < self.r.numbers.tools.adds_up_seconds;
        let n = if self.cracks.0 == block && fresh { self.cracks.1 + 1 } else { 1 };
        let (a, r) = (&self.a, &self.r);
        let parts = self.w.bite(c, blow.radius, |m, t| a.power_on(r, m, t) * n as f32);
        self.cracks = (block, if parts.is_empty() { n } else { 0 }, self.time);
        self.a.broke(&self.r, How::Tool, &parts, at, out);
        n < 30
    }

    fn food_slot(&self, healing: bool) -> Option<usize> {
        let value = |s: &Slot| {
            let f = self.r.items.get(&s.key)?.food?;
            (!healing || f.heals > 0.0).then_some(if healing { f.heals } else { f.fills })
        };
        let all = self.a.bag.slots.iter().enumerate();
        let foods = all.filter_map(|(i, s)| Some((i, value(s.as_ref()?)?)));
        foods.max_by(|a, b| a.1.total_cmp(&b.1)).map(|f| f.0)
    }

    // ---- one step ----

    /// Walks to a place through the door of the hut and around the hut. True = near enough.
    fn travel(&mut self, to: Vec3, near: f32, run: bool, wish: &mut Wish, out: &mut Vec<Event>) -> bool {
        if !self.hut_done {
            return self.go_to(to, near, run, wish, out);
        }
        let base = self.base;
        let inside = |p: Vec3| {
            let d = p - base;
            let low = (-0.6..3.0).contains(&d.y);
            low && ((d.x.abs() < 3.3 && d.z.abs() < 3.3) || (d.x.abs() < 0.45 && (0.0..4.4).contains(&d.z)))
        };
        let (hall, front) = (base + Vec3::new(0.0, 0.0, 1.9), base + Vec3::new(0.0, 0.0, 5.2));
        let at = self.motion.pos - base;
        match (inside(self.motion.pos), inside(to)) {
            (true, true) => self.go_to(to, near, run, wish, out),
            (true, false) => {
                self.door(false);
                let next = if at.x.abs() < 0.3 && at.z > 1.0 { front } else { hall };
                self.go_to(next, 0.2, false, wish, out);
                false
            }
            (false, true) => {
                self.door(false);
                if at.x.abs() < 0.3 && at.z > 0.0 && at.z < 6.5 {
                    self.go_to(hall, 0.2, false, wish, out);
                } else {
                    self.around(front, 0.2, run, wish, out);
                }
                false
            }
            (false, false) => self.around(to, near, run, wish, out),
        }
    }

    /// Goes around the hut when it stands in the way.
    fn around(&mut self, to: Vec3, near: f32, run: bool, wish: &mut Wish, out: &mut Vec<Event>) -> bool {
        let base = self.base;
        let hits = |a: Vec3, b: Vec3| {
            (0..=60).any(|i| {
                let d = a.lerp(b, i as f32 / 60.0) - base;
                d.x.abs() < 4.0 && d.z.abs() < 4.0
            })
        };
        let pos = self.motion.pos;
        if !hits(pos, to) {
            return self.go_to(to, near, run, wish, out);
        }
        let corners = [(4.7, 4.7), (4.7, -4.7), (-4.7, 4.7), (-4.7, -4.7)].map(|(x, z)| base + Vec3::new(x, 0.0, z));
        let far = |c: &Vec3| pos.distance(*c) + c.distance(to) + if c.distance(pos) < 1.0 { 50.0 } else { 0.0 };
        let next = corners.into_iter().filter(|c| !hits(pos, *c)).min_by(|a, b| far(a).total_cmp(&far(b)));
        // Too near at the wall: away from it first.
        let next = next.unwrap_or(pos + level(pos - base, Vec3::Y).normalize_or(Vec3::Z) * 2.0);
        self.go_to(next, 0.3, run, wish, out);
        false
    }

    /// Walks toward a point and makes a way if there is none. True = near enough.
    fn go_to(&mut self, to: Vec3, near: f32, run: bool, wish: &mut Wish, out: &mut Vec<Event>) -> bool {
        let way = level(to - self.motion.pos, Vec3::Y);
        if way.length() < near {
            return true;
        }
        let dir = way.normalize();
        let speed = if run { RUN } else { WALK } * self.a.vitals.speed(&self.r);
        wish.go = dir * speed;
        if self.motion.bumped > speed * 0.4 {
            wish.jump = self.motion.on_ground;
            self.target_time += DT;
            // Something is in the way for some time: through it, first at the height of the eyes.
            if self.target_time % 6.0 > 2.0 && !self.at_home(self.motion.pos + dir) {
                let high = if ((self.target_time * 1.5) as u32).is_multiple_of(2) { 1.4 } else { 0.6 };
                self.strike(self.motion.pos + dir * 1.0 + Vec3::Y * high, out);
            }
        }
        false
    }

    fn next_target(&mut self, what: &[String]) {
        let pos = self.motion.pos + Vec3::Y;
        // First what is left at the place where it works already.
        let c = voxel(pos);
        let mut best: Option<(f32, IVec3)> = None;
        for y in -6..=11 {
            for z in -9..=9 {
                for x in -9..=9 {
                    let v = c + IVec3::new(x, y, z);
                    let Some(m) = self.w.name_of(v) else { continue };
                    let d = middle(v).distance(self.eye());
                    // Never the ground below the feet, and never the own house.
                    let below = middle(v).y < self.motion.pos.y && level(middle(v) - pos, Vec3::Y).length() < 0.6;
                    if d < 3.6 && !below && !self.at_home(middle(v)) && what.iter().any(|w| w == m)
                        && best.is_none_or(|b| d < b.0) && sees_voxel(&self.w, self.eye(), v)
                    {
                        best = Some((d, v));
                    }
                }
            }
        }
        if best.is_none() {
            let (w, base, floor) = (&self.w, self.base, self.floor_done);
            for (m, list) in self.places.iter_mut().filter(|p| what.iter().any(|w| w == p.0)) {
                list.retain(|v| w.name_of(*v) == Some(*m));
                for v in list.iter() {
                    let d = middle(*v) - pos;
                    let cost = level(d, Vec3::Y).length() + d.y.abs() * 3.0;
                    let home = floor && (middle(*v) - base).abs().max_element() < 6.0;
                    if !home && best.is_none_or(|b| cost < b.0) {
                        best = Some((cost, *v));
                    }
                }
            }
            // A person has to look for it.
            self.wait = self.skill.search * (0.5 + self.roll());
        }
        self.target = best.map(|b| b.1);
        self.target_time = 0.0;
    }

    fn at_home(&self, p: Vec3) -> bool {
        let d = (p - self.base).abs();
        self.floor_done && d.x < 3.9 && d.z < 3.9 && (-0.3..3.5).contains(&(p.y - self.base.y))
    }

    fn give_up(&mut self) {
        if let Some(t) = self.target.take() {
            for list in self.places.values_mut() {
                list.retain(|v| (*v - t).abs().max_element() > 5);
            }
        }
    }

    fn work(&mut self, wish: &mut Wish, out: &mut Vec<Event>) {
        if !self.a.workshop.jobs.is_empty() {
            self.doing = "makes something".into();
            // The work rests while nobody stands at the station.
            let recipe = self.a.workshop.jobs[0].recipe.clone();
            if let Some(s) = self.r.recipe(&recipe).and_then(|c| c.station.clone())
                && self.station(&s).is_some_and(|s| s.at.distance(self.motion.pos) > 3.8)
            {
                self.travel(self.base + Vec3::Z * 0.6, 0.3, false, wish, out);
            }
            return;
        }
        let Some(next) = self.decide() else {
            self.doing = "has everything".into();
            return;
        };
        self.doing = format!("{next:?}");
        match next {
            Do::Make(recipe) => {
                let station = self.r.recipe(&recipe).and_then(|c| c.station.clone());
                if let Some(at) = station.and_then(|s| self.station(&s)).map(|s| s.at)
                    && at.distance(self.motion.pos) > 3.9
                {
                    self.travel(self.base + Vec3::Z * 0.6, 0.3, false, wish, out);
                    return;
                }
                let made = self.a.make(&self.r, &self.w, self.motion.pos, &recipe);
                assert!(made.is_ok(), "{recipe}: {made:?}");
            }
            Do::SetUp(key) => {
                if !self.floor_done || self.travel(self.base + Vec3::Z * 1.9, 0.6, false, wish, out) {
                    self.set_up(&key);
                }
            }
            Do::Go(p) => {
                // Stations stand behind each other; from the hall all are in reach.
                let p = if self.at_home(p + Vec3::Y * 0.3) { self.base + Vec3::Z * 0.6 } else { p };
                self.travel(p, 0.8, false, wish, out);
            }
            Do::Break(what) => {
                if self.target.is_none_or(|t| !self.w.name_of(t).is_some_and(|m| what.iter().any(|w| w == m))) {
                    self.next_target(&what);
                    return;
                }
                let Some(t) = self.target else { return };
                self.target_time += DT;
                if self.target_time > 45.0 {
                    return self.give_up();
                }
                let p = middle(t);
                let reach = 3.7;
                if p.distance(self.eye()) < reach {
                    if !self.strike(p, out) {
                        self.give_up();
                    }
                } else if self.travel(p, 0.4, false, wish, out) {
                    // Straight above or below, and too far.
                    if p.y < self.motion.pos.y {
                        self.strike(self.motion.pos + Vec3::NEG_Y * 0.5, out);
                    } else {
                        self.give_up();
                    }
                }
            }
        }
    }

    /// Fights or steps back. True = it is busy with that.
    fn fight(&mut self, wish: &mut Wish, out: &mut Vec<Event>) -> bool {
        let pos = self.motion.pos;
        let near = self
            .a
            .critters
            .iter()
            .filter(|c| !c.is_stone() && matches!(c.mind, Mind::Night { .. }))
            .map(|c| (c.motion.pos.distance(pos), c))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((d, c)) = near else { return false };
        let chest = c.motion.pos + Vec3::Y * 1.05;
        if d > 6.0 || !sees(&self.w, self.eye(), chest) {
            return false;
        }
        self.doing = "fights".into();
        let id = c.id;
        let winds = matches!(c.mind, Mind::Night { state: NightState::Wind, .. });
        let comes = !matches!(c.mind, Mind::Night { state: NightState::Lurk | NightState::Flee, .. });
        // One thought for each blow that it sees coming.
        let blow = if winds { id } else { 0 };
        if self.dodge.0 != blow {
            self.dodge = (blow, winds && self.roll() < self.skill.dodges);
        }
        let away = level(pos - chest, Vec3::Y).normalize_or(Vec3::X);
        if self.dodge.1 {
            wish.go = away * RUN;
            return true;
        }
        let best = |s: &Bot| {
            let speed = |i: &usize| {
                let b = gear::blow(&s.r, s.a.bag.get(*i));
                b.hurt / b.pause.max(0.1)
            };
            let tools = (0..s.a.bag.slots.len()).filter(|i| s.a.bag.get(*i).is_some_and(|t| s.r.tools.contains_key(&t.key)));
            tools.max_by(|a, b| speed(a).total_cmp(&speed(b)))
        };
        if let Some(i) = best(self) {
            self.a.hand = i;
        }
        let reach = self.a.blow(&self.r).reach;
        if chest.distance(self.eye()) < reach - 0.3 {
            if self.a.is_ready() {
                let miss = self.roll() > self.skill.hits;
                let aim = if miss { chest + Vec3::Y * 2.0 } else { chest };
                let look = (aim - self.eye()).normalize();
                self.a.strike(&self.r, &self.w, self.eye(), look, out);
            }
            true
        } else {
            comes
        }
    }

    /// At night. True = no work now.
    fn night(&mut self, wish: &mut Wish, out: &mut Vec<Event>, sleeping: &mut bool) -> bool {
        let phase = self.phase();
        if phase == Phase::Day || phase == Phase::Dawn {
            self.door(false);
            return false;
        }
        let bed = self.station("adventure:bed").is_some();
        match self.skill.night {
            Night::Outside => {
                if !self.a.torch && self.has("adventure:torch") {
                    self.a.use_torch(&self.r);
                }
                false
            }
            Night::Hut if self.hut_done => {
                self.doing = "goes home".into();
                let inside = self.base + Vec3::new(0.0, 0.0, 1.9);
                if !self.door_shut {
                    if self.travel(inside, 0.3, true, wish, out) {
                        self.door(true);
                    }
                    return true;
                }
                // It crafts what it can and sleeps.
                if !self.a.workshop.jobs.is_empty() || !matches!(self.decide(), None | Some(Do::Break(_) | Do::Go(_))) {
                    return false;
                }
                *sleeping = bed;
                self.doing = "sleeps".into();
                true
            }
            _ => {
                if self.station("adventure:campfire").is_none() {
                    return false;
                }
                let at = self.base + Vec3::new(0.5, 0.0, 1.0);
                if self.travel(at, 0.5, self.motion.pos.distance(at) > 12.0, wish, out) {
                    // Work that needs no walk goes on.
                    if !self.a.workshop.jobs.is_empty() || !matches!(self.decide(), None | Some(Do::Break(_) | Do::Go(_))) {
                        return false;
                    }
                    *sleeping = bed;
                }
                self.doing = if *sleeping { "sleeps at the fire" } else { "stays at the fire" }.into();
                true
            }
        }
    }

    pub fn step(&mut self) {
        self.time += DT;
        let mut out = Vec::new();
        let mut wish = Wish::default();
        let mut sleeping = false;
        self.a.shield = self.a.shield.take().or_else(|| {
            let i = self.a.bag.find("adventure:wooden_shield")?;
            self.a.bag.split(i, 1)
        });
        let hungry = self.a.vitals.food < 40.0;
        let weak = self.a.vitals.health < 55.0 && self.a.vitals.food < 92.0;
        if (hungry || weak)
            && let Some(i) = self.food_slot(weak)
        {
            self.a.eat(&self.r, i);
        }
        if !self.fight(&mut wish, &mut out) {
            if self.wait > 0.0 {
                self.wait -= DT;
            } else if !self.night(&mut wish, &mut out, &mut sleeping) && !self.fetch(&mut wish, &mut out) {
                self.work(&mut wish, &mut out);
            }
        }
        wish.go += self.push;
        self.push *= 0.9;
        let falling = self.motion.vel;
        walk(&self.w, &PLAYER, &mut self.motion, &wish, DT);
        let feet = self.motion.pos;
        let input = Input {
            feet,
            eye: self.eye(),
            vel: if self.motion.on_ground { self.motion.vel } else { falling.min(self.motion.vel) },
            on_ground: self.motion.on_ground,
            wet: self.w.wet(feet + Vec3::Y * 0.2),
            head_under_water: self.w.wet(self.eye()),
            effort: wish.go.length() > 1.0,
            burning: false,
            sleeping,
            noise: None,
        };
        self.a.step(&self.r, &self.w, &input, DT, &mut out);
        for c in &mut self.a.critters {
            let def = &self.r.beasts[&c.key];
            let legs = Legs { width: def.width, height: def.height, step: 0.55 };
            walk(&self.w, &legs, &mut c.motion, &c.wish, DT);
        }
        self.least_food = self.least_food.min(self.a.vitals.food);
        if self.phase() == Phase::Night {
            let n = self.a.spawner.nights as usize;
            if self.nights.len() < n {
                self.nights.push(100.0);
            }
            if let Some(l) = self.nights.last_mut() {
                *l = l.min(self.a.vitals.health);
            }
        }
        for e in out {
            match e {
                Event::Crush { at, radius, power } => {
                    self.w.bite(at, radius, |_, _| power);
                }
                Event::Woke { at } => {
                    self.motion = Motion { pos: at, ..Default::default() };
                    self.target = None;
                    self.wait = 5.0;
                    self.pile_time = 0.0;
                }
                Event::Pushed { push } => self.push = level(push, Vec3::Y),
                Event::Made { key, .. } => {
                    self.first.entry(key).or_insert(self.time);
                }
                Event::Hurt { cause, amount } => *self.hurt_by.entry(format!("{cause:?}")).or_default() += amount,
                Event::TurnedToStone { .. } => self.stones += 1,
                _ => {}
            }
        }
    }

    /// Fetches what lies where it fainted, by day.
    fn fetch(&mut self, wish: &mut Wish, out: &mut Vec<Event>) -> bool {
        if self.phase() != Phase::Day || self.pile_time > 90.0 {
            return false;
        }
        let big = self.a.piles.all.iter().filter(|p| p.things.iter().map(|t| t.count).sum::<u32>() > 100);
        let Some(at) = big.map(|p| p.at).min_by(|a, b| {
            a.distance(self.motion.pos).total_cmp(&b.distance(self.motion.pos))
        }) else {
            return false;
        };
        self.doing = "fetches its things".into();
        self.pile_time += DT;
        !self.travel(at, 0.6, true, wish, out)
    }

    pub fn play(&mut self, seconds: f32) {
        while self.time < seconds {
            self.step();
        }
    }

    /// One line about now.
    pub fn log(&self) -> String {
        let short = |s: &str| s.replace("adventure:", "").replace("core:", "").replace('"', "");
        format!(
            "{:>5.0} {:<8} at {:>4.0} {:>3.0} {:>4.0} to {:<18} {:<44} food {:>3.0} health {:>3.0} foes {} {}",
            self.time,
            format!("{:?}", self.phase()),
            self.motion.pos.x,
            self.motion.pos.y,
            self.motion.pos.z,
            self.target.map_or(String::new(), |t| {
                let p = middle(t);
                format!("{:.0} {:.0} {:.0} {:.1}m", p.x, p.y, p.z, p.distance(self.eye()))
            }),
            short(&self.doing),
            self.a.vitals.food,
            self.a.vitals.health,
            self.a.critters.len(),
            short(&format!("{:?}", self.a.bag.list())),
        )
    }

    pub fn line(&self) -> String {
        let t = |k: &str| match self.first.get(k).or_else(|| self.first.get(&format!("adventure:{k}"))) {
            Some(s) => format!("{:.1}", s / 60.0),
            None => "-".into(),
        };
        format!(
            "{:<9} pick {:>4}  table {:>4}  stone pick {:>4}  fire {:>4}  bed {:>4}  hut {:>4}  kiln {:>4}  copper {:>5}  iron {:>5} | \
             fainted {}  beaten {}  stone {}  nights {:?}  least food {:.0}  hurt {:?}",
            self.skill.name,
            t("wood_pick"),
            t("workbench"),
            t("stone_pick"),
            t("campfire"),
            t("bed"),
            t("hut"),
            t("kiln"),
            t("copper_pick"),
            t("iron_pick"),
            self.a.tally.fainted,
            self.a.tally.beaten,
            self.stones,
            self.nights.iter().map(|n| *n as i32).collect::<Vec<_>>(),
            self.least_food,
            self.hurt_by.iter().map(|(k, v)| (k.as_str(), *v as i32)).collect::<Vec<_>>(),
        )
    }
}

fn sees_voxel(w: &Yard, eye: Vec3, v: IVec3) -> bool {
    let to = middle(v) - eye;
    let Some((d, _)) = ray(w, eye, to.normalize_or(Vec3::Y), to.length()) else { return true };
    d > to.length() - 0.3
}
