//! The creatures, on flat ground and on a small round planet, and fights.

use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use tp_adventure::beasts::{Body, BodyPart, Critter, HillState, Mind, Motion, NesterState, NightState, ride};
use tp_adventure::defs::BeastDef;
use tp_adventure::fight::{Struck, blast_hurt, piece_hurt};
use tp_adventure::shell::Shell;
use tp_adventure::tame::{Cart, Fed, Order, Tame, pull_share};
use tp_adventure::vitals::Vitals;
use tp_adventure::yard::{Legs, Yard, gloamer_body, middle, toughness, voxel, walk};
use tp_adventure::*;

const DT: f32 = 1.0 / 60.0;
/// Deep in the first night of the island.
const NIGHT: f64 = 850.0;

/// A world with a player that stands still, and all creatures moving.
struct Play {
    r: Rules,
    w: Yard,
    a: Adventure,
    input: Input,
    events: Vec<Event>,
    /// Breaks what the events say. Counts the voxels.
    broken: BTreeMap<&'static str, u32>,
}

impl Play {
    fn new(w: Yard, feet: Vec3) -> Play {
        let r = Rules::builtin();
        let mut a = Adventure::new(&r, Mode::Adventure, 3, feet);
        a.bodies.insert("adventure:gloamer".into(), gloamer_body());
        let up = up_at(&w, feet);
        let input = Input { feet, eye: feet + up * 1.62, on_ground: true, ..Default::default() };
        Play { r, w, a, input, events: Vec::new(), broken: BTreeMap::new() }
    }

    fn add(&mut self, key: &str, at: Vec3) -> u32 {
        let key = format!("adventure:{key}");
        self.a.add_critter(&self.r, &self.w, &key, at, &mut self.events).unwrap()
    }

    fn get(&self, id: u32) -> &Critter {
        self.a.critters.iter().find(|c| c.id == id).expect("it is still there")
    }

    fn there(&self, id: u32) -> bool {
        self.a.critters.iter().any(|c| c.id == id)
    }

    fn step(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        self.a.step(&self.r, &self.w, &self.input, DT, &mut out);
        for e in &out {
            match e {
                Event::Crush { at, radius, power } => {
                    for (m, n) in self.w.bite(*at, *radius, |_, _| *power) {
                        *self.broken.entry(m).or_default() += n;
                    }
                }
                Event::Nest { at, up, .. } => self.w.set(voxel(*at + *up * 0.25), "core:thatch"),
                Event::Woke { at } => self.input.feet = *at,
                _ => {}
            }
        }
        for c in &mut self.a.critters {
            let legs = legs(&self.r.beasts[&c.key]);
            walk(&self.w, &legs, &mut c.motion, &c.wish, DT);
        }
        self.events.extend(out.iter().cloned());
        out
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            self.step();
        }
    }

    /// Runs until something is true; the seconds, or a failure after `limit`.
    fn until(&mut self, limit: f32, what: &str, f: impl Fn(&Play) -> bool) -> f32 {
        for i in 0..(limit * 60.0) as u32 {
            if f(self) {
                return i as f32 * DT;
            }
            self.step();
        }
        panic!("{what} did not happen in {limit} s");
    }

    fn sounds(&self, name: &str) -> usize {
        self.events.iter().filter(|e| matches!(e, Event::Sound { name: n, .. } if *n == name)).count()
    }
}

fn legs(def: &BeastDef) -> Legs {
    let step = if def.width > 3.0 { 1.6 } else { 0.55 };
    Legs { width: def.width, height: def.height, step }
}

fn state(c: &Critter) -> NightState {
    match c.mind {
        Mind::Night { state, .. } => state,
        _ => panic!("not a night creature"),
    }
}

// ---- Crownwing ----

fn build_tower(p: &mut Play, foot: Vec3, high: i32) -> Vec3 {
    let v = voxel(foot);
    p.w.fill(v, v + IVec3::new(8, high * 4, 8), "core:planks");
    for y in 0..high * 4 {
        p.a.has_built(&p.w, middle(v + IVec3::new(4, y, 4)));
    }
    middle(v + IVec3::new(4, high * 4 - 1, 4))
}

#[test]
fn crownwing_nests_on_the_highest_tower() {
    let mut p = Play::new(Yard::flat(96, 48, 8), Vec3::new(10.0, 8.0, 10.0));
    let bird = p.add("crownwing", Vec3::new(48.0, 12.0, 48.0));
    // A hut is not enough.
    build_tower(&mut p, Vec3::new(60.0, 8.0, 60.0), 3);
    p.run(40.0);
    assert_eq!(p.a.tally.nests, 0, "3 m are too low");
    let low = build_tower(&mut p, Vec3::new(30.0, 8.0, 30.0), 9);
    p.until(90.0, "the first nest", |p| p.a.tally.nests == 1);
    let nest = |p: &Play| match p.get(bird).mind {
        Mind::Nester { nest, .. } => nest,
        _ => None,
    };
    assert!(nest(&p).unwrap().distance(low) < 1.0);
    // A higher tower: it moves.
    let high = build_tower(&mut p, Vec3::new(70.0, 8.0, 30.0), 16);
    p.until(200.0, "moving to the higher tower", |p| p.a.tally.nests == 2);
    assert!(nest(&p).unwrap().distance(high) < 1.0);
    p.until(60.0, "sitting", |p| matches!(p.get(bird).mind, Mind::Nester { state: NesterState::Sit, .. }));
    assert!(p.get(bird).motion.pos.distance(high) < 1.2);
    // An egg after the night, and not before.
    assert!(!p.events.iter().any(|e| matches!(e, Event::Gift { .. })));
    p.a.clock.seconds = 1440.0;
    p.until(200.0, "the egg", |p| p.events.iter().any(|e| matches!(e, Event::Gift { .. })));
    let pile = &p.a.piles.all[0];
    assert_eq!(pile.things[0].key, "adventure:egg");
    assert!(pile.at.distance(high) < 1.5, "it lies on the tower");
    // The tower falls: the bird flies up and goes back to the lower one.
    let v = voxel(high);
    p.w.fill(IVec3::new(v.x - 8, 32, v.z - 8), IVec3::new(v.x + 8, 190, v.z + 8), "");
    p.until(120.0, "going back to the old tower", |p| p.a.tally.nests == 3);
    assert!(nest(&p).unwrap().distance(low) < 1.0);
    assert!(p.sounds("crownwing_alarm") >= 1);
}

#[test]
fn crownwing_flies_away_from_noise() {
    let mut p = Play::new(Yard::flat(64, 40, 8), Vec3::new(10.0, 8.0, 10.0));
    let bird = p.add("crownwing", Vec3::new(40.0, 14.0, 40.0));
    let top = build_tower(&mut p, Vec3::new(30.0, 8.0, 30.0), 10);
    p.until(90.0, "the nest", |p| p.a.tally.nests == 1);
    p.run(2.0);
    p.input.noise = Some(top - Vec3::Y * 4.0);
    p.step();
    p.input.noise = None;
    p.run(5.0);
    assert!(p.get(bird).motion.pos.distance(top) > 5.0, "it is away");
    p.until(60.0, "coming back", |p| p.get(bird).motion.pos.distance(top) < 1.2);
    assert_eq!(p.a.tally.nests, 1, "to the same nest");
}

// ---- Ambleknoll ----

#[test]
fn ambleknoll_walks_around_houses_and_water() {
    let mut w = Yard::flat(128, 24, 6);
    // A lake.
    w.fill(IVec3::new(330, 20, 0), IVec3::new(400, 24, 512), "core:sea");
    let mut p = Play::new(w, Vec3::new(5.0, 6.0, 5.0));
    let hill = p.add("ambleknoll", Vec3::new(64.0, 6.0, 64.0));
    let houses = [Vec3::new(50.0, 6.0, 50.0), Vec3::new(45.0, 6.0, 75.0), Vec3::new(75.0, 6.0, 45.0)];
    for h in houses {
        build_tower(&mut p, h, 3);
    }
    let mut far = 0.0f32;
    for _ in 0..8 {
        // Always the middle of the day.
        p.a.clock.seconds = 250.0;
        p.run(60.0);
        let c = p.get(hill);
        far = far.max(c.motion.pos.distance(Vec3::new(64.0, 6.0, 64.0)));
        for h in houses {
            let gap = level(c.motion.pos - (h + Vec3::new(1.0, 0.0, 1.0)), Vec3::Y).length();
            assert!(gap > 3.5, "it walked into a house: {gap}");
        }
        assert!(c.motion.wet == 0.0 && c.motion.pos.x < 82.5, "it stays out of the lake: {}", c.motion.pos);
    }
    assert!(far > 10.0, "it goes for a walk: {far} m");
    // At night it lies down.
    p.a.clock.seconds = NIGHT;
    p.run(30.0);
    assert!(matches!(p.get(hill).mind, Mind::Hill { state: HillState::Rest }));
    let at = p.get(hill).motion.pos;
    p.run(30.0);
    assert!(p.get(hill).motion.pos.distance(at) < 0.1);
}

#[test]
fn ambleknoll_grows_back() {
    let r = Rules::builtin();
    let def = &r.beasts["adventure:ambleknoll"];
    let size = IVec3::new(20, 12, 20);
    let shell = Shell::new(size, 0.25, |v| if v.y > 9 { 10 } else { 60 });
    let body = Body {
        parts: vec![BodyPart { name: "body".into(), joint: Vec3::Y * 2.0, pivot: Vec3::new(2.5, 0.0, 2.5), shell }],
    };
    let mut p = Play::new(Yard::flat(64, 24, 6), Vec3::new(5.0, 6.0, 5.0));
    p.a.bodies.insert(def.key.clone(), body.clone());
    let id = p.add("ambleknoll", Vec3::new(32.0, 6.0, 32.0));
    let all = body.parts[0].shell.count();
    assert_eq!(p.get(id).shells[0].count(), all);
    // Dig from above until it has enough of it.
    p.a.bag.slots[0] = Some(Slot::new("adventure:iron_pick", 1));
    let mut taken = 0;
    for i in 0..4000 {
        let eye = p.get(id).motion.pos + Vec3::new((i % 9) as f32 * 0.5 - 2.0, 7.0, (i / 9 % 9) as f32 * 0.5 - 2.0);
        let mut out = Vec::new();
        p.a.strike(&p.r.clone(), &p.w, eye, Vec3::NEG_Y, &mut out);
        taken += out
            .iter()
            .map(|e| if let Event::Chipped { voxels, .. } = e { voxels.len() } else { 0 })
            .sum::<usize>();
        p.run(0.27);
        if matches!(p.get(id).mind, Mind::Hill { state: HillState::Sulk }) {
            break;
        }
    }
    assert!(matches!(p.get(id).mind, Mind::Hill { state: HillState::Sulk }), "{taken} of {all} taken");
    assert!(taken as f32 > all as f32 * 0.2);
    p.until(90.0, "standing up again", |p| !matches!(p.get(id).mind, Mind::Hill { state: HillState::Sulk }));
    p.a.clock.seconds = NIGHT;
    p.run(60.0);
    assert_eq!(p.get(id).shells[0].count(), all, "whole again after a rest");
    let back: usize = p
        .events
        .iter()
        .map(|e| if let Event::Regrown { voxels, .. } = e { voxels.len() } else { 0 })
        .sum();
    assert_eq!(back, taken, "exactly what was taken");
}

#[test]
fn riding_turns_with_the_hill() {
    let point = Vec3::new(3.0, 5.0, 0.0);
    let p = ride(Vec3::Y, (Vec3::ZERO, Vec3::Z), (Vec3::X, Vec3::X), point);
    // Turned from +z to +x and moved by one metre.
    assert!(p.distance(Vec3::new(1.0, 5.0, -3.0)) < 1e-4, "{p}");
}

// ---- Gloamer ----

#[test]
fn gloamers_come_only_at_night_and_leave_in_the_morning() {
    let mut p = Play::new(Yard::flat(96, 24, 8), Vec3::new(48.0, 8.0, 48.0));
    p.run(120.0);
    assert!(p.a.critters.is_empty(), "nobody by day");
    p.a.clock.seconds = 700.0;
    let mut most = 0;
    let mut nearest = f32::MAX;
    while p.a.clock.seconds < 1330.0 {
        for e in p.step() {
            if let Event::Came { at, .. } = e {
                nearest = nearest.min(at.distance(p.input.feet));
            }
        }
        p.a.vitals = Vitals::new(&p.r);
        most = most.max(p.a.critters.len());
    }
    assert!((1..=2).contains(&most), "two at most in the first night: {most}");
    assert!(nearest > 15.0, "none appears close by: {nearest}");
    p.a.clock.seconds = 1440.0;
    p.run(5.0);
    assert!(p.a.critters.is_empty(), "the sun drives them into the ground");
}

#[test]
fn gloamer_strikes_and_can_be_beaten() {
    let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
    p.a.clock.seconds = NIGHT;
    p.a.spawner.nights = 1;
    let id = p.add("gloamer", Vec3::new(32.0, 8.0, 42.0));
    let t = p.until(40.0, "the first blow", |p| p.a.vitals.health < 100.0);
    assert!(t > 1.5, "there is time to see it coming: {t}");
    assert_eq!(p.sounds("gloamer_wind"), 1, "it announces each blow");
    // Fight back with a stone axe.
    p.a.bag.slots[0] = Some(Slot::new("adventure:stone_axe", 1));
    let mut blows = 0;
    for _ in 0..60 * 30 {
        if !p.there(id) {
            break;
        }
        let look = (p.get(id).motion.pos + Vec3::Y * 1.0 - p.input.eye).normalize();
        let r = p.r.clone();
        let mut out = Vec::new();
        if let Some(Struck::Critter { .. }) = p.a.strike(&r, &p.w, p.input.eye, look, &mut out) {
            blows += 1;
        }
        p.events.extend(out);
        p.step();
    }
    assert!(!p.there(id) && p.a.tally.beaten == 1, "it is beaten");
    assert!((3..=14).contains(&blows), "{blows} blows");
    assert!(p.a.vitals.health > 0.0);
    let all: Vec<&str> = p.a.piles.all.iter().flat_map(|x| &x.things).map(|s| s.key.as_str()).collect();
    let bag = p.a.bag.count(&p.r, "adventure:gloamstone");
    assert!(all.contains(&"adventure:gloamstone") || bag > 0);
}

#[test]
fn shells_must_be_broken_first() {
    let r = Rules::builtin();
    let w = Yard::flat(32, 16, 4);
    let def = &r.beasts["adventure:gloamer"];
    let body = gloamer_body();
    let mut c = Critter::new(&def.key, def, 1, Vec3::new(16.0, 4.0, 16.0), &w);
    c.shells = body.shells();
    c.facing = Vec3::Z;
    let (front, back) = (Vec3::new(16.0, 5.3, 20.0), Vec3::new(16.0, 5.3, 12.0));
    let blow = gear::blow(&r, Some(&Slot::new("adventure:stone_axe", 1)));
    let mut out = Vec::new();
    let mut strike = |c: &mut Critter, from: Vec3, dir: Vec3| {
        let (_, spot) = c.hit_by_ray(def, Some(&body), &w, from, dir, 8.0).expect("hits");
        c.hurt(&r, def, &w, spot, &blow, from, &mut out)
    };
    let soft = strike(&mut c, front, Vec3::NEG_Z);
    let hard = strike(&mut c, back, Vec3::Z);
    assert_eq!(soft, blow.hurt);
    assert!(hard < 2.0, "the shell holds: {hard}");
    // Some blows on one place open the shell. Behind it is the soft body.
    let mut n = 1;
    c.health = 1000.0;
    while strike(&mut c, back, Vec3::Z) < blow.hurt {
        n += 1;
        assert!(n < 12, "the shell never breaks");
    }
    assert!((3..=9).contains(&n), "{n} blows");
    assert!(c.shells[0].left() < 1.0);
    // The heavy hammer needs fewer.
    let heavy = gear::blow(&r, Some(&Slot::new("adventure:iron_hammer", 1)));
    let mut c2 = Critter::new(&def.key, def, 2, Vec3::new(16.0, 4.0, 16.0), &w);
    c2.shells = body.shells();
    c2.facing = Vec3::Z;
    let (_, spot) = c2.hit_by_ray(def, Some(&body), &w, back, Vec3::Z, 8.0).unwrap();
    c2.hurt(&r, def, &w, spot, &heavy, back, &mut out);
    assert!(c2.shells[0].left() < 1.0, "one blow");
}

#[test]
fn light_holds_gloamers_back_and_turns_them_to_stone() {
    // The player stands in the light of a fire.
    let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
    p.a.clock.seconds = 700.0;
    p.a.lamps.add(Vec3::new(32.0, 9.0, 33.0), 11.0);
    p.a.spawner.nights = 1;
    let mut stones = 0;
    while p.a.clock.seconds < 1300.0 {
        stones += p.step().iter().filter(|e| matches!(e, Event::TurnedToStone { .. })).count();
    }
    let lit = 100.0 - p.a.vitals.health + p.a.tally.fainted as f32 * 100.0;
    let blows_lit = p.sounds("gloamer_blow");
    // The same night in the dark.
    let mut d = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
    d.a.clock.seconds = 700.0;
    d.a.spawner.nights = 1;
    while d.a.clock.seconds < 1300.0 {
        d.step();
    }
    let blows_dark = d.sounds("gloamer_blow");
    println!("blows with a fire: {blows_lit} (health lost {lit}, {stones} turned to stone), in the dark: {blows_dark}");
    assert!(blows_dark > 10, "a night in the dark is bad: {blows_dark}");
    assert!(blows_lit * 3 < blows_dark, "light helps: {blows_lit} against {blows_dark}");

    // One that is caught in strong light turns to stone, and wakes up in the dark.
    let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
    p.a.clock.seconds = NIGHT;
    let id = p.add("gloamer", Vec3::new(32.0, 8.0, 40.0));
    // Walls around it, so that it cannot run away.
    for (a, b) in [((30, 38), (34, 39)), ((30, 41), (34, 42)), ((30, 38), (31, 42)), ((33, 38), (34, 42))] {
        p.w.fill(IVec3::new(a.0, 8, a.1) * 4, IVec3::new(b.0, 13, b.1) * 4, "core:stone");
    }
    p.a.lamps.add(Vec3::new(32.0, 11.5, 40.0), 10.0);
    p.until(20.0, "turning to stone", |p| state(p.get(id)) == NightState::Stone);
    let at = p.get(id).motion.pos;
    p.run(10.0);
    assert!(p.get(id).is_stone() && p.get(id).motion.pos.distance(at) < 0.05);
    p.a.lamps.remove(Vec3::new(32.0, 11.5, 40.0));
    p.until(30.0, "waking up", |p| !p.get(id).is_stone());
}

#[test]
fn gloamers_break_wood_but_not_stone() {
    for (wall, falls) in [("core:planks", true), ("core:stone", false)] {
        let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
        p.a.clock.seconds = NIGHT;
        p.a.spawner.nights = 1;
        // A closed box of 3 m around the player, half a metre thick.
        let (lo, hi) = (IVec3::new(30, 8, 30) * 4, IVec3::new(34, 11, 34) * 4);
        p.w.fill(lo, hi, wall);
        p.w.fill(lo + 2, hi - 2, "");
        p.w.fill(lo.with_y(32) + IVec3::new(2, 0, 2), hi.with_y(34) - IVec3::new(2, 0, 2), "");
        p.add("gloamer", Vec3::new(32.0, 8.0, 42.0));
        p.a.wakes_at = p.input.feet;
        p.run(110.0);
        let broken = p.broken.get(wall).copied().unwrap_or(0);
        println!("{wall}: {broken} voxels broken, health {}", p.a.vitals.health);
        assert_eq!(broken > 0, falls, "{wall}: {broken}");
        if !falls {
            assert_eq!(p.a.vitals.health, 100.0, "stone walls are safe");
        }
    }
}

#[test]
fn gloamers_leave_empty_houses_alone() {
    let mut p = Play::new(Yard::flat(96, 24, 8), Vec3::new(20.0, 8.0, 20.0));
    p.a.clock.seconds = NIGHT;
    let v = IVec3::new(60, 8, 60) * 4;
    p.w.fill(v, v + 16, "core:planks");
    for i in 0..3 {
        p.add("gloamer", Vec3::new(56.0, 8.0, 56.0 + i as f32 * 3.0));
    }
    // The player is far away and sleeps nowhere near.
    p.input.feet = Vec3::new(5.0, 8.0, 5.0);
    p.run(60.0);
    assert_eq!(p.broken.get("core:planks"), None);
}

// ---- a round planet ----

#[test]
fn everything_works_on_a_round_planet() {
    for (n, dir) in [Vec3::X, Vec3::NEG_Y, Vec3::new(1.0, 1.0, 1.0).normalize(), Vec3::new(-1.0, 0.4, 0.7).normalize()]
        .into_iter()
        .enumerate()
    {
        let w = Yard::ball(22.0);
        let c = w.center.unwrap();
        let on_ground = |w: &Yard, d: Vec3| ground(w, c + d.normalize() * 26.0, 2.0, 12.0).unwrap();
        let feet = on_ground(&w, dir);
        let mut p = Play::new(w, feet);
        // Night for this place: the sun stands on the other side.
        let night = (0..1440).find(|s| {
            let clock = Clock { seconds: *s as f64 };
            clock.sun_height(&p.r, dir) < -0.6
        });
        let Some(night) = night else { continue };
        p.a.clock.seconds = night as f64;
        p.a.spawner.nights = 1;
        let side = sides(dir).0;
        let from = on_ground(&p.w, dir + side * 0.4);
        let id = p.add("gloamer", from);
        p.until(45.0, "a blow on the ball", |p| p.a.vitals.health < 100.0);
        let g = p.get(id);
        let up = up_at(&p.w, g.motion.pos);
        assert!(g.facing.dot(up).abs() < 0.01 && g.motion.pos.distance(p.input.feet) < 3.0);
        assert!((p.w.height(g.motion.pos) - 22.0).abs() < 1.0, "it stays on the ground");

        // A tower that points away from the centre, and a bird on it.
        let (x, z) = sides(dir);
        let foot = on_ground(&p.w, dir - side * 0.5);
        let tower_up = up_at(&p.w, foot);
        let mut top = foot;
        for i in 0..60 {
            for a in -3..=3 {
                for b in -3..=3 {
                    let q = foot + tower_up * (i as f32 * 0.2) + x * (a as f32 * 0.24) + z * (b as f32 * 0.24);
                    p.w.set(voxel(q), "core:planks");
                }
            }
            top = middle(voxel(foot + tower_up * (i as f32 * 0.2)));
            p.a.has_built(&p.w, top);
        }
        p.a.vitals = Vitals::new(&p.r);
        p.a.mode = Mode::Free;
        let bird = p.add("crownwing", on_ground(&p.w, dir - side * 0.2) + dir * 6.0);
        p.until(150.0, "a nest on the ball", |p| p.a.tally.nests == 1);
        assert!(p.get(bird).motion.pos.distance(top) < 2.0, "case {n}: {}", p.get(bird).motion.pos.distance(top));
        // The hill walks here as well.
        let hill = p.add("ambleknoll", on_ground(&p.w, -dir));
        let start = p.get(hill).motion.pos;
        let day = (0..1440).find(|s| Clock { seconds: *s as f64 }.sun_height(&p.r, -dir) > 0.5);
        if let Some(day) = day {
            p.a.clock.seconds = day as f64;
            p.run(60.0);
            let now = p.get(hill).motion.pos;
            assert!((p.w.height(now) - p.w.height(start)).abs() < 1.5);
        }
    }
}

// ---- taming and carts ----

#[test]
fn tumbleback_is_tamed_and_pulls() {
    let r = Rules::builtin();
    let w = Yard::flat(64, 16, 4);
    let def = &r.beasts["adventure:tumbleback"];
    let mut t = Tame::new(7);
    let owner = Vec3::new(40.0, 4.0, 32.0);
    let mut m = Motion { pos: Vec3::new(20.0, 4.0, 32.0), ..Default::default() };
    assert_eq!(t.wish(def, &w, m.pos, false, owner, None), None, "a wild one does what it likes");
    assert_eq!(t.feed(&r, def, "core:stone", true), Fed::DoesNotLike);
    assert_eq!(t.feed(&r, def, "adventure:berry", false), Fed::NotNow);
    assert_eq!(t.feed(&r, def, "adventure:berry", true), Fed::Trusts(0.25));
    assert_eq!(t.feed(&r, def, "adventure:berry", true), Fed::NotNow, "it chews first");
    for i in 0..3 {
        t.step(10.0);
        let fed = t.feed(&r, def, "adventure:berry", true);
        assert_eq!(fed == Fed::Tame, i == 2);
    }
    // It follows and stops near the owner.
    let follow = |t: &Tame, m: &mut Motion, cart: &mut Option<Cart>, seconds: f32| {
        for _ in 0..(seconds * 60.0) as u32 {
            let walking = level(m.vel, Vec3::Y).length() > 0.2;
            let go = t.wish(def, &w, m.pos, walking, owner, cart.as_ref()).unwrap();
            walk(&w, &legs(def), m, &beasts::Wish { go, ..Default::default() }, DT);
            if let Some(c) = cart {
                c.step(&w, m.pos);
            }
        }
    };
    follow(&t, &mut m, &mut None, 12.0);
    let gap = m.pos.distance(owner);
    assert!((1.5..4.6).contains(&gap), "{gap}");
    // With a cart of stone it is slower, and the cart comes along.
    let mut loaded = Cart::new(1, Vec3::new(17.0, 4.0, 32.0), Vec3::X, 40);
    loaded.inside.add(&r, Slot::new("core:stone", 64 * 2));
    loaded.weigh(|s| Adventure::slot_kg(&r, s, |_| 2500.0));
    assert!((loaded.load_kg - 5060.0).abs() < 1.0);
    assert!(pull_share(def, loaded.load_kg) < 0.4 && pull_share(def, 60.0) > 0.9);
    t.order = Order::Pull { cart: 1 };
    m.pos = Vec3::new(20.0, 4.0, 32.0);
    m.vel = Vec3::ZERO;
    let mut cart = Some(loaded);
    follow(&t, &mut m, &mut cart, 6.0);
    let c = cart.as_ref().unwrap();
    assert!(m.pos.x > 23.0 && m.pos.x < 34.0, "slower with a load: {}", m.pos.x);
    assert!((m.pos.distance(c.at) - tame::SHAFT_M).abs() < 0.3);
    assert!(c.front.dot(Vec3::X) > 0.99 && c.rolled > 3.0 && !c.stuck);
    // A wall of one metre stops the cart, and the animal does not run away without it.
    let mut w2 = Yard::flat(64, 16, 4);
    w2.fill(IVec3::new(90, 16, 0), IVec3::new(94, 20, 256), "core:stone");
    let mut c = Cart::new(1, Vec3::new(20.0, 4.0, 32.0), Vec3::X, 1);
    for i in 0..600 {
        c.step(&w2, Vec3::new(22.0 + i as f32 * 0.01, 4.0, 32.0));
    }
    assert!(c.stuck && c.at.x < 22.6, "{}", c.at);
    assert_eq!(t.wish(def, &w2, Vec3::new(25.0, 4.0, 32.0), true, owner, Some(&c)), Some(Vec3::ZERO));
    // Two blows from the owner and it is wild again.
    t.hit_by_owner();
    assert!(!t.is_tame());
    t.hit_by_owner();
    assert_eq!(t.order, Order::Free);
}

// ---- shots, blasts, pieces ----

#[test]
fn shots_fly_and_hit() {
    let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(10.0, 8.0, 32.0));
    let r = p.r.clone();
    p.a.clock.seconds = 250.0;
    p.a.bag.slots[0] = Some(Slot::new("adventure:sling", 1));
    let mut out = Vec::new();
    assert!(!p.a.shoot(&r, p.input.eye, Vec3::X, &mut out), "no stones");
    p.a.bag.add(&r, Slot::new("core:stone", 10));
    // At a glass wall 15 m away.
    p.w.fill(IVec3::new(100, 32, 100), IVec3::new(101, 60, 160), "core:glass");
    assert!(p.a.shoot(&r, p.input.eye, Vec3::X, &mut out));
    assert_eq!(p.a.bag.count(&r, "core:stone"), 8);
    p.run(1.0);
    assert!(p.broken["core:glass"] >= 1 && p.a.shots.is_empty());
    // A thrown spear hits a creature and can be fetched, with its wear.
    p.a.clock.seconds = NIGHT;
    p.a.spawner.nights = 1;
    let id = p.add("gloamer", Vec3::new(16.0, 8.0, 32.0));
    p.a.critters[0].facing = Vec3::NEG_X;
    p.a.bag.slots[0] = Some(Slot { wear: 11, ..Slot::new("adventure:copper_spear", 1) });
    p.run(0.1);
    let aim = (p.get(id).motion.pos + Vec3::Y * 1.2 - p.input.eye).normalize();
    assert!(p.a.shoot(&r, p.input.eye, aim, &mut out));
    assert_eq!(p.a.bag.count(&r, "adventure:copper_spear"), 0);
    p.run(0.5);
    assert!(p.get(id).health < r.beasts["adventure:gloamer"].health, "it is hit");
    let lies = p.a.piles.all.iter().flat_map(|x| &x.things).find(|s| s.key == "adventure:copper_spear");
    assert_eq!(lies.map(|s| s.wear), Some(12));
}

#[test]
fn walls_protect() {
    // A creature behind a wall cannot be hit.
    let mut p = Play::new(Yard::flat(32, 16, 4), Vec3::new(8.0, 4.0, 16.0));
    p.a.clock.seconds = NIGHT;
    let id = p.add("gloamer", Vec3::new(11.0, 4.0, 16.0));
    let r = p.r.clone();
    p.w.fill(IVec3::new(38, 16, 40), IVec3::new(39, 40, 90), "core:stone");
    let mut out = Vec::new();
    let struck = p.a.strike(&r, &p.w, p.input.eye, Vec3::X, &mut out);
    assert!(matches!(struck, Some(Struck::World { .. })), "{struck:?}");
    assert_eq!(p.get(id).health, r.beasts["adventure:gloamer"].health);
    assert!(p.a.strike(&r, &p.w, p.input.eye, Vec3::X, &mut out).is_none(), "one blow after the other");
    // Blasts and falling things.
    assert!(blast_hurt(100.0, 3.0, 0.5, false) > 70.0);
    assert!(blast_hurt(100.0, 3.0, 0.5, true) < 25.0);
    assert_eq!(blast_hurt(100.0, 3.0, 5.0, false), 0.0);
    assert_eq!(piece_hurt(5000.0, 1.0), 0.0);
    let (board, roof, tower) = (piece_hurt(10.0, 8.0), piece_hurt(600.0, 8.0), piece_hurt(50_000.0, 14.0));
    assert!(board < 4.0 && (12.0..30.0).contains(&roof) && tower > 100.0, "{board} {roof} {tower}");
    assert_eq!(toughness("core:planks"), 25);
}

#[test]
fn sleeping_makes_the_night_short() {
    let mut p = Play::new(Yard::flat(64, 24, 8), Vec3::new(32.0, 8.0, 32.0));
    let r = p.r.clone();
    p.a.clock.seconds = NIGHT;
    p.a.spawner.nights = 1;
    p.a.bag.add(&r, Slot::new("adventure:bed", 1));
    p.a.set_up(&r, "adventure:bed", p.input.feet + Vec3::X, Vec3::Z).unwrap();
    // Stone around the bed.
    let (lo, hi) = (IVec3::new(29, 8, 29) * 4, IVec3::new(36, 12, 36) * 4);
    p.w.fill(lo, hi, "core:stone");
    p.w.fill(lo + IVec3::new(2, 0, 2), hi - 2, "");
    p.input.sleeping = true;
    // Not under the open sky.
    let roof = (IVec3::new(29, 11, 29) * 4 + IVec3::new(0, 2, 0), IVec3::new(36, 12, 36) * 4);
    p.w.fill(roof.0, roof.1, "");
    assert!(!p.a.can_sleep(&r, &p.w, p.input.feet));
    p.w.fill(roof.0, roof.1, "core:stone");
    let t = p.until(60.0, "the morning", |p| p.a.clock.phase(&p.r, Vec3::Y) == Phase::Day);
    assert!(t < 25.0, "{t} s");
    assert_eq!((p.a.tally.nights, p.a.vitals.health), (1, 100.0));
    assert_eq!(p.a.wakes_at, p.input.feet + Vec3::X);
    // By day nobody can sleep.
    assert!(!p.a.can_sleep(&r, &p.w, p.input.feet));
}
