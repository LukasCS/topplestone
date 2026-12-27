//! Packs, bag, crafting, tools, health, food, falling, day and night, light, seeds.

use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use tp_adventure::adventure::How;
use tp_adventure::bag::amount_text;
use tp_adventure::beasts::Critter;
use tp_adventure::craft::CannotMake;
use tp_adventure::defs::{Costs, HAND};
use tp_adventure::gear::{self, CannotFix};
use tp_adventure::grow::CannotPlant;
use tp_adventure::light::{Lamps, brightness};
use tp_adventure::vitals::{Cause, Vitals};
use tp_adventure::yard::{Yard, toughness};
use tp_adventure::*;

const DT: f32 = 1.0 / 60.0;

fn rules() -> Rules {
    Rules::builtin()
}

fn text(path: &str, text: &str) -> PackText {
    PackText { path: path.into(), text: text.into() }
}

/// The base pack and one mod with this file.
fn with_mod(file: &str) -> Rules {
    let mut files = pack::builtin_files();
    files.push(text("zmod/pack.adv", "id = \"zmod\"\nneeds = [\"adventure\"]\n"));
    files.push(text("zmod/things.adv", file));
    pack::load(&files)
}

fn bag_with(r: &Rules, things: &[(&str, u32)]) -> Bag {
    let mut b = Bag::new(r.numbers.bag.slots);
    for (k, n) in things {
        assert_eq!(b.add(r, Slot::new(k, *n)), None);
    }
    b
}

fn player(r: &Rules, mode: Mode) -> Adventure {
    Adventure::new(r, mode, 1, Vec3::new(8.0, 4.0, 8.0))
}

fn standing(feet: Vec3) -> Input {
    Input { feet, eye: feet + Vec3::Y * 1.62, on_ground: true, ..Default::default() }
}

// ---- packs ----

#[test]
fn pack_builtin_is_right() {
    let r = rules();
    assert_eq!(r.troubles, [], "the base pack has no mistakes");
    assert_eq!(r.packs, ["adventure"]);
    assert!(r.recipes.len() >= 35 && r.tools.len() >= 14 && r.stations.len() == 5);
    assert_eq!(r.beasts.len(), 4);
    // Every number of the file is the usual number, so a pack without rules.adv plays the same.
    let mut usual = defs::Numbers::default();
    usual.bag.start = vec![("adventure:berry".into(), 3.0)];
    assert_eq!(r.numbers, usual);
    // Every thing can be made or found.
    for key in r.items.keys().chain(r.tools.keys()).chain(r.stations.keys()).filter(|k| *k != HAND) {
        let made = r.recipes.iter().any(|c| c.makes == *key);
        let found = r.loot.iter().any(|l| l.gives == *key);
        let from_beast = r.beasts.values().any(|b| b.drops.contains_key(key) || b.gift.as_ref() == Some(key));
        assert!(made || found || from_beast, "{key} cannot be had");
    }
}

#[test]
fn pack_on_disk_is_the_builtin() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let (files, troubles) = pack::read_dir(&dir);
    assert_eq!(troubles, []);
    let mut disk: Vec<PackText> = files.into_iter().filter(|f| f.path.starts_with("adventure/")).collect();
    let mut built = pack::builtin_files();
    disk.sort_by(|a, b| a.path.cmp(&b.path));
    built.sort_by(|a, b| a.path.cmp(&b.path));
    // Git may change the line ends.
    let plain = |v: &[PackText]| -> Vec<(String, String)> {
        v.iter().map(|f| (f.path.clone(), f.text.replace('\r', ""))).collect()
    };
    assert_eq!(plain(&disk), plain(&built), "a new file must be added to pack::BUILTIN");
}

/// What the README tells people to write works.
#[test]
fn pack_readme_examples_work() {
    let readme = include_str!("../../../packs/adventure/README.md").replace('\r', "");
    let code: Vec<&str> = readme.split("```toml\n").skip(1).filter_map(|p| p.split("```").next()).collect();
    assert_eq!(code.len(), 3);
    let mut files = pack::builtin_files();
    files.push(text("my_pack/pack.adv", code[1]));
    files.push(text("my_pack/cake.adv", code[2]));
    files.push(text("my_pack/patch.adv", code[0]));
    let r = pack::load(&files);
    assert_eq!(r.troubles, []);
    assert!(r.recipe("my_pack:cake").is_some());
    assert_eq!(r.tools["adventure:stone_pick"].power, 30.0);
}

/// Exactly one message, at this line, that contains `word`.
fn one(r: &Rules, file: &str, line: u32, word: &str) {
    let shown: Vec<String> = r.troubles.iter().map(|t| t.to_string()).collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].starts_with(&format!("{file}:{line}:")), "{shown:?}");
    assert!(shown[0].contains(word), "{shown:?} should name {word}");
}

#[test]
fn pack_mod_adds_and_changes() {
    let r = with_mod(
        "[[item]]\nkey = \"cake\"\nname = \"Cake\"\nfood = { fills = 80 }\n\
         [[recipe]]\nkey = \"cake\"\nmakes = \"cake\"\nneeds = { \"adventure:egg\" = 2 }\nseconds = 1\n\
         [[patch]]\ntarget = \"adventure:wood_pick\"\npower = 99\n\
         [[patch]]\ntarget = \"adventure:torch\"\nlight = { radius = 12 }\n\
         [night]\nat_most = 0\n",
    );
    assert_eq!(r.troubles, []);
    assert_eq!(r.packs, ["adventure", "zmod"]);
    assert_eq!(r.items["zmod:cake"].food.unwrap().fills, 80.0);
    assert_eq!(r.recipe("zmod:cake").unwrap().makes, "zmod:cake");
    assert_eq!(r.tools["adventure:wood_pick"].power, 99.0);
    // A field inside of a table changes alone.
    let light = r.items["adventure:torch"].light.unwrap();
    assert_eq!((light.radius, light.seconds), (12.0, 240.0));
    assert_eq!((r.numbers.night.at_most, r.numbers.night.first_night), (0, 2));
}

#[test]
fn pack_mistakes_name_the_line() {
    let f = "zmod/things.adv";
    one(&with_mod("[[item]\n"), f, 1, "TOML");
    one(&with_mod("\n[[item]]\nkey = \"x\"\nname = \"X\"\nstak = 3\n"), f, 5, "stak");
    one(&with_mod("[[item]]\nname = \"X\"\n"), f, 1, "key");
    one(&with_mod("[[item]]\nkey = \"Big Name\"\nname = \"X\"\n"), f, 1, "Big Name");
    one(&with_mod("[[thing]]\nkey = \"x\"\n"), f, 1, "thing");
    one(&with_mod("[weather]\nrain = 1\n"), f, 1, "weather");
    one(&with_mod("[health]\nmax = \"much\"\n"), f, 1, "health");
    one(&with_mod("[[patch]]\ntarget = \"adventure:nothing\"\npower = 1\n"), f, 1, "nothing");
    one(&with_mod("[[patch]]\ntarget = \"adventure:wood_pick\"\n\npower = -4\n"), f, 4, "power");
    let r = with_mod("[[patch]]\ntarget = \"adventure:wood_pick\"\npower = -4\n");
    assert_eq!(r.tools["adventure:wood_pick"], rules().tools["adventure:wood_pick"], "it stays as it was");
    one(
        &with_mod("[[recipe]]\nkey = \"a\"\nmakes = \"adventure:torch\"\nneeds = { \"#none\" = 1 }\nseconds = 1\n"),
        f,
        1,
        "none",
    );
    one(
        &with_mod("[[recipe]]\nkey = \"a\"\nmakes = \"adventure:torch\"\nneeds = { \"adventure:gold\" = 1 }\nseconds = 1\n"),
        f,
        1,
        "adventure:gold",
    );
    one(&with_mod("[[item]]\nkey = \"a\"\nname = \"A\"\n[[item]]\nkey = \"a\"\nname = \"A\"\n"), f, 4, "twice");
    one(&with_mod("[[station]]\nkey = \"a\"\nname = \"A\"\nboxes = []\n"), f, 4, "boxes");
    // Dangerous numbers go back to the usual ones.
    let r = with_mod("[clock]\nday_seconds = 0\n[tools]\nadds_up_seconds = nan\n");
    assert_eq!(r.troubles.len(), 2, "{:?}", r.troubles);
    assert_eq!(r.numbers.clock.day_seconds, 1440.0);
    // A pack that needs a missing one is left out, the rest works.
    let mut files = pack::builtin_files();
    files.push(text("late/pack.adv", "id = \"late\"\nneeds = [\"moon\"]\n"));
    let r = pack::load(&files);
    assert_eq!((r.packs.len(), r.troubles.len()), (1, 1));
}

/// 3,000 damaged versions of the files never stop the reader.
#[test]
fn pack_survives_garbage() {
    let files = pack::builtin_files();
    for i in 0..3000u64 {
        let f = &files[(roll(5, i, 0) * files.len() as f32) as usize];
        let mut bytes = f.text.clone().into_bytes();
        for k in 0..3 {
            let at = (roll(5, i, 1 + k) * bytes.len() as f32) as usize;
            bytes[at] = b"[]{}=\"\n9-.#x"[(roll(5, i, 9 + k) * 12.0) as usize];
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let r = pack::load(&[PackText { path: f.path.clone(), text }]);
        assert!(r.tools.contains_key(HAND));
    }
}

// ---- bag ----

#[test]
fn bag_keeps_everything() {
    let r = rules();
    let mut b = Bag::new(3);
    let block = r.numbers.bag.blocks * BLOCK;
    assert_eq!(b.add(&r, Slot::new("core:stone", block + 10)), None);
    assert_eq!(b.slots.iter().flatten().count(), 2);
    // Tools never share a place.
    assert_eq!(b.add(&r, Slot::new("adventure:wood_pick", 1)), None);
    let rest = b.add(&r, Slot::new("adventure:wood_pick", 1)).unwrap();
    assert_eq!(rest.count, 1);
    let rest = b.add(&r, Slot::new("core:stone", block)).unwrap();
    assert_eq!(rest.count, 10);
    assert_eq!(b.count(&r, "core:stone"), 2 * block);
    assert!(!b.take(&r, "core:stone", 2 * block + 1), "all or nothing");
    assert!(b.take(&r, "core:stone", block + 5));
    assert_eq!(b.count(&r, "core:stone"), block - 5);
    // Random moves never win or lose anything.
    let mut b = bag_with(&r, &[("core:dirt", 9000), ("adventure:berry", 90), ("adventure:torch", 3)]);
    let before: BTreeMap<String, u32> = b.list().into_iter().map(|(k, n)| (k.into(), n)).collect();
    for i in 0..2000u64 {
        let n = b.slots.len() as f32;
        let (x, y) = ((roll(1, i, 0) * n) as usize, (roll(1, i, 1) * n) as usize);
        b.swap(&r, x, y);
        if let Some(part) = b.split(y, 1 + (roll(1, i, 2) * 50.0) as u32) {
            assert_eq!(b.add(&r, part), None);
        }
    }
    let after: BTreeMap<String, u32> = b.list().into_iter().map(|(k, n)| (k.into(), n)).collect();
    assert_eq!(before, after);
}

#[test]
fn bag_pays_with_groups() {
    let r = rules();
    let mut b = bag_with(&r, &[("core:planks", 64), ("core:oak_log", 64)]);
    // One block of planks alone, and one block of any wood: the planks are not counted twice.
    let costs: Costs = [("core:planks".to_string(), 1.0), ("#adventure:wood".to_string(), 1.5)].into();
    assert_eq!(b.missing(&r, &costs), [("#adventure:wood".to_string(), 32)]);
    assert!(b.pay(&r, &costs).is_none());
    assert_eq!(b.count(&r, "#adventure:wood"), 128, "nothing was taken");
    b.add(&r, Slot::new("core:oak_log", 40));
    let paid = b.pay(&r, &costs).unwrap();
    assert_eq!(paid.iter().map(|s| s.count).sum::<u32>(), 160);
    assert_eq!(b.count(&r, "#adventure:wood"), 8);
    assert_eq!(amount_text(&r, "core:stone", 160), "2.5 blocks");
    assert_eq!(amount_text(&r, "core:stone", 64), "1 block");
    assert_eq!(amount_text(&r, "adventure:berry", 7), "7");
}

/// What is broken and built again is the same: no voxel is won or lost.
#[test]
fn breaking_and_building_is_fair() {
    let r = rules();
    let mut a = player(&r, Mode::Adventure);
    let mut out = Vec::new();
    a.bag.add(&r, Slot::new("adventure:stone_pick", 1));
    a.hand = a.bag.find("adventure:stone_pick").unwrap();
    a.broke(&r, How::Tool, &[("core:stone", 33)], Vec3::ZERO, &mut out);
    assert_eq!(a.can_place(&r, "core:stone"), Some(33));
    assert!(!a.place(&r, "core:stone", 34));
    assert!(a.place(&r, "core:stone", 33));
    assert!(!a.place(&r, "core:stone", 1));
    a.broke(&r, How::Exact, &[("core:stone", 33)], Vec3::ZERO, &mut out);
    assert_eq!(a.can_place(&r, "core:stone"), Some(33));
    // The wrong tool keeps half, exactly half over many blows.
    for _ in 0..200 {
        a.broke(&r, How::Tool, &[("core:planks", 7)], Vec3::ZERO, &mut out);
    }
    assert_eq!(a.can_place(&r, "core:planks"), Some(700));
    // A full bag drops the rest on the ground, and it can be picked up.
    let mut a = player(&r, Mode::Adventure);
    a.bag = Bag::new(1);
    a.broke(&r, How::Exact, &[("core:dirt", 64)], Vec3::ZERO, &mut out);
    out.clear();
    a.broke(&r, How::Exact, &[("core:clay", 5)], Vec3::ZERO, &mut out);
    assert!(out.contains(&Event::NoRoom { key: "core:clay".into(), count: 5 }));
    assert_eq!(a.piles.all.len(), 1);
    a.bag = Bag::new(1);
    let got = a.piles.pick_up(&r, &mut a.bag, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!((got[0].count, a.piles.all.len()), (5, 0));
}

#[test]
fn loot_is_exact_on_average() {
    let r = rules();
    let mut a = player(&r, Mode::Adventure);
    let mut out = Vec::new();
    let berries = a.bag.count(&r, "adventure:berry");
    // 100 blocks of leaves in small bites of 9 voxels.
    for _ in 0..(6400 / 9 + 1) {
        a.broke(&r, How::Tool, &[("core:leaves", 9)], Vec3::ZERO, &mut out);
    }
    let per_block = r.loot.iter().find(|l| l.gives == "adventure:berry").unwrap().per_block;
    let got = a.bag.count(&r, "adventure:berry") - berries;
    assert!((got as f32 - 100.0 * per_block).abs() <= 1.0, "{got}");
    assert!(a.bag.count(&r, "adventure:acorn") >= 4);
}

// ---- free building ----

#[test]
fn free_mode_is_never_limited() {
    let r = rules();
    let w = Yard::flat(48, 24, 8);
    let mut a = player(&r, Mode::Free);
    let mut out = Vec::new();
    let feet = Vec3::new(24.0, 8.0, 24.0);
    assert_eq!(a.can_place(&r, "core:iron"), None);
    assert!(a.place(&r, "core:iron", 1_000_000));
    assert!(a.set_up(&r, "adventure:kiln", feet, Vec3::Z).is_some());
    // Half a day and a whole night, falling, burning, drowning and hunting.
    a.clock.seconds = 700.0;
    for i in 0..60 * 60 * 5 {
        let input = Input {
            feet,
            on_ground: i % 100 < 50,
            vel: Vec3::NEG_Y * 50.0,
            burning: true,
            head_under_water: true,
            ..standing(feet)
        };
        a.step(&r, &w, &input, DT, &mut out);
        a.hurt(&r, Cause::Beast, 50.0, false, &mut out);
    }
    assert_eq!(a.vitals, Vitals::new(&r), "nothing happens to a builder");
    assert!(a.critters.is_empty(), "nobody comes at night");
    let harmless = |e: &Event| matches!(e, Event::Phase { .. });
    assert!(out.iter().all(harmless), "{:?}", out.iter().find(|e| !harmless(e)));
    // Changing the mode in the middle works in both directions and keeps the bag.
    a.mode = Mode::Adventure;
    assert_eq!(a.can_place(&r, "core:iron"), Some(0));
    a.bag.add(&r, Slot::new("core:iron", 64));
    a.mode = Mode::Free;
    assert!(a.place(&r, "core:iron", 5000));
    assert_eq!(a.bag.count(&r, "core:iron"), 64);
}

// ---- crafting ----

fn finish(a: &mut Adventure, r: &Rules, w: &Yard, feet: Vec3, seconds: f32) -> Vec<Event> {
    let mut out = Vec::new();
    for _ in 0..(seconds * 60.0) as u32 {
        a.step(r, w, &standing(feet), DT, &mut out);
    }
    out
}

#[test]
fn craft_from_nothing_to_a_table() {
    let r = rules();
    let mut w = Yard::flat(32, 16, 4);
    let feet = Vec3::new(16.0, 4.0, 16.0);
    let mut a = player(&r, Mode::Adventure);
    let mut out = Vec::new();
    // Nobody sees recipes for things he has never found.
    let table = r.recipe("adventure:workbench").unwrap();
    assert!(!a.workshop.knows(&r, table));
    a.broke(&r, How::Exact, &[("core:oak_log", 200)], feet, &mut out);
    assert!(out.contains(&Event::Learnt { recipe: "adventure:workbench".into() }));
    assert!(a.workshop.knows(&r, table));

    a.make(&r, &w, feet, "adventure:workbench").unwrap();
    let wood = a.bag.count(&r, "#adventure:wood");
    assert_eq!(wood, 200 - 96);
    // Stopping gives everything back.
    a.cancel(&r, 0, feet, &mut out);
    assert_eq!(a.bag.count(&r, "#adventure:wood"), 200);
    a.make(&r, &w, feet, "adventure:workbench").unwrap();
    let events = finish(&mut a, &r, &w, feet, 5.0);
    assert!(events.contains(&Event::Made { key: "adventure:workbench".into(), count: 1 }));

    // It works only when it stands in the world, near, and whole.
    a.bag.add(&r, Slot::new("core:stone", 640));
    a.bag.add(&r, Slot::new("adventure:fibre", 20));
    let pick = "adventure:stone_pick";
    assert_eq!(a.make(&r, &w, feet, pick), Err(CannotMake::Station("adventure:workbench".into())));
    let at = feet + Vec3::X * 2.0;
    let i = a.set_up(&r, "adventure:workbench", at, Vec3::Z).unwrap();
    assert_eq!(a.bag.count(&r, "adventure:workbench"), 0);
    let def = &r.stations["adventure:workbench"];
    let voxels = a.stations[i].voxels(&w, def);
    assert_eq!(voxels.len(), 6 * 4 + 4 * 3);
    for (p, m) in &voxels {
        w.set(yard::voxel(*p), m);
    }
    assert_eq!(a.stations[i].whole(&w, def), 1.0);
    assert!(matches!(a.make(&r, &w, feet + Vec3::X * 9.0, pick), Err(CannotMake::Station(_))));
    a.make(&r, &w, feet, pick).unwrap();
    // Far away the work rests.
    finish(&mut a, &r, &w, feet + Vec3::X * 9.0, 10.0);
    assert_eq!(a.bag.count(&r, pick), 0);
    finish(&mut a, &r, &w, feet, 6.0);
    assert_eq!(a.bag.count(&r, pick), 1);
    // Half of the table is broken: it stops working.
    for (p, _) in voxels.iter().step_by(2) {
        w.set(yard::voxel(*p), "");
    }
    assert!(matches!(a.make(&r, &w, feet, pick), Err(CannotMake::Station(_))));
    let missing = a.make(&r, &w, feet, "adventure:torch");
    assert_eq!(missing, Ok(()), "work in the hands still goes");
}

#[test]
fn craft_says_what_is_missing() {
    let r = rules();
    let w = Yard::flat(16, 8, 2);
    let mut a = player(&r, Mode::Adventure);
    let e = a.make(&r, &w, Vec3::splat(8.0), "adventure:wood_pick").unwrap_err();
    assert_eq!(
        e,
        CannotMake::Missing(vec![("adventure:fibre".into(), 2), ("#adventure:wood".into(), 48)])
    );
    assert_eq!(a.make(&r, &w, Vec3::ZERO, "x:y"), Err(CannotMake::NoSuchRecipe));
}

// ---- tools ----

fn blows(r: &Rules, tool: &str, on: &str) -> Option<u32> {
    let slot = Slot::new(tool, 1);
    gear::blows_needed(r, (tool != HAND).then_some(&slot), on, toughness(on))
}

#[test]
fn tools_get_better() {
    let r = rules();
    let order = ["adventure:wood_pick", "adventure:stone_pick", "adventure:copper_pick", "adventure:iron_pick"];
    for on in ["core:stone", "core:dark_stone", "core:copper"] {
        let n: Vec<u32> = order.iter().map(|t| blows(&r, t, on).unwrap_or(999)).collect();
        assert!(n.windows(2).all(|w| w[1] <= w[0]) && n[3] < n[0], "{on}: {n:?}");
    }
    // The hand can take what one needs for the first tool, but not stone.
    assert!(blows(&r, HAND, "core:leaves").is_some_and(|n| n == 1));
    assert!(blows(&r, HAND, "core:grass").is_some_and(|n| n <= 3));
    assert!(blows(&r, HAND, "core:oak_log").is_some_and(|n| n <= 8));
    assert_eq!(blows(&r, HAND, "core:stone"), None);
    // Each tool is best at its own work.
    assert!(blows(&r, "adventure:stone_axe", "core:oak_log") < blows(&r, "adventure:stone_pick", "core:oak_log"));
    assert!(blows(&r, "adventure:stone_pick", "core:stone") < blows(&r, "adventure:stone_axe", "core:stone"));
    // The copper pick is the pick of free building.
    let b = gear::blow(&r, Some(&Slot::new("adventure:copper_pick", 1)));
    assert_eq!((b.power, b.radius, b.pause), (30.0, 0.5, 0.25));
    // Bedrock never breaks.
    assert_eq!(gear::power_on(&r, Some(&Slot::new("adventure:iron_hammer", 1)), "core:bedrock", u16::MAX), 0.0);
}

#[test]
fn tools_wear_and_are_repaired() {
    let r = rules();
    let mut a = player(&r, Mode::Adventure);
    a.bag = bag_with(&r, &[("adventure:stone_pick", 1), ("core:stone", 640), ("adventure:fibre", 60)]);
    let mut out = Vec::new();
    let new = a.blow(&r);
    let uses = r.tools["adventure:stone_pick"].uses;
    a.used_tool(&r, uses - 1, &mut out);
    assert!(out.is_empty() && a.blow(&r) == new);
    a.used_tool(&r, 1, &mut out);
    assert_eq!(out, [Event::Blunt { key: "adventure:stone_pick".into() }]);
    a.used_tool(&r, 5, &mut out);
    assert_eq!(out.len(), 1, "told once");
    // Blunt is weak, but the tool is not lost.
    assert!(a.blow(&r).power < new.power * 0.5 && a.blow(&r).power > 0.0);
    assert_eq!(gear::repair(&r, &mut a.bag, 0), Ok(()));
    assert_eq!(a.blow(&r), new);
    assert_eq!(a.bag.count(&r, "core:stone"), 640 - 32);
    assert_eq!(gear::repair(&r, &mut a.bag, 0), Err(CannotFix::NothingToDo));
    // A little wear costs little.
    a.used_tool(&r, uses / 8, &mut out);
    gear::repair(&r, &mut a.bag, 0).unwrap();
    assert_eq!(a.bag.count(&r, "core:stone"), 640 - 32 - 4);
    // Three steps better, not more.
    for level in 1..=3 {
        assert_eq!(gear::improve(&r, &mut a.bag, 0), Ok(level));
    }
    assert_eq!(gear::improve(&r, &mut a.bag, 0), Err(CannotFix::NothingToDo));
    assert!((a.blow(&r).power / new.power - 1.36).abs() < 0.01);
    assert!(gear::uses(&r, &r.tools["adventure:stone_pick"], 3).unwrap() > uses * 2 - 1);
    assert_eq!(gear::improve(&r, &mut a.bag, 1), Err(CannotFix::NotATool));
}

// ---- health ----

/// Falls from a height with the gravity of the player and returns the health afterwards.
fn fall(r: &Rules, w: &Yard, top: f32, metres: f32, wet: bool) -> (f32, Vec<Event>) {
    let mut a = player(r, Mode::Adventure);
    let mut out = Vec::new();
    let (mut y, mut v) = (top + metres, 0.0);
    while y > top {
        v -= 20.0 * DT;
        y = (y + v * DT).max(top);
        let feet = Vec3::new(8.0, y, 8.0);
        let input = Input { on_ground: false, vel: Vec3::Y * v, ..standing(feet) };
        a.step(r, w, &input, DT, &mut out);
    }
    let input = Input { wet, ..standing(Vec3::new(8.0, top, 8.0)) };
    a.step(r, w, &input, DT, &mut out);
    (a.vitals.health, out)
}

#[test]
fn falling_hurts_and_breaks_the_ground() {
    let r = rules();
    let mut w = Yard::flat(16, 60, 4);
    assert_eq!(fall(&r, &w, 4.0, 3.9, false).0, 100.0, "4 m are free");
    let six = fall(&r, &w, 4.0, 6.0, false).0;
    let twelve = fall(&r, &w, 4.0, 12.0, false).0;
    assert!((75.0..95.0).contains(&six), "6 m: {six}");
    assert!((35.0..65.0).contains(&twelve), "12 m: {twelve}");
    let (_, events) = fall(&r, &w, 4.0, 30.0, false);
    assert!(events.iter().any(|e| matches!(e, Event::Fainted { .. })));
    assert!(events.iter().any(|e| matches!(e, Event::Crush { power, .. } if *power > 40.0)), "a hole in the ground");
    let (_, events) = fall(&r, &w, 4.0, 6.0, false);
    assert!(!events.iter().any(|e| matches!(e, Event::Crush { .. })));
    assert_eq!(fall(&r, &w, 4.0, 40.0, true).0, 100.0, "water is soft");
    w.fill(IVec3::new(0, 16, 0), IVec3::new(64, 20, 64), "core:wool_white");
    assert!(fall(&r, &w, 5.0, 12.0, false).0 > twelve + 25.0, "wool is soft");
}

#[test]
fn food_heals_and_hunger_does_not_kill() {
    let r = rules();
    let mut v = Vitals::new(&r);
    v.burn(60.0);
    let stew = r.items["adventure:stew"].food.unwrap();
    assert!(v.eat(&r, &stew));
    for _ in 0..60 * 5 {
        v.step(&r, false, 1.0, DT);
    }
    assert!((v.health - 48.75).abs() < 1.0, "a quarter of 35 after a quarter of the time: {}", v.health);
    for _ in 0..60 * 120 {
        v.step(&r, false, 1.0, DT);
    }
    assert_eq!(v.health, 100.0);
    // Two hours without food.
    for _ in 0..60 * 7200 {
        v.step(&r, false, 1.0, DT);
    }
    assert_eq!((v.food, v.health), (0.0, 100.0));
    assert!(v.speed(&r) < 1.0);
    v.burn(50.0);
    for _ in 0..60 * 60 {
        v.step(&r, false, 1.0, DT);
    }
    assert_eq!(v.health, 50.0, "a hungry player does not heal");
    // A full and healthy player keeps his food.
    let mut v = Vitals::new(&r);
    v.food = 100.0;
    assert!(!v.eat(&r, &stew));
}

#[test]
fn water_takes_the_breath() {
    let r = rules();
    let mut v = Vitals::new(&r);
    let mut seconds = 0.0;
    while v.health == 100.0 {
        v.step(&r, true, 1.0, DT);
        seconds += DT;
    }
    assert!((seconds - 20.0).abs() < 0.2, "{seconds}");
    v.step(&r, false, 1.0, 6.0);
    assert_eq!(v.breath, 20.0);
}

#[test]
fn blows_have_a_pause_and_shields_help() {
    let r = rules();
    let mut a = player(&r, Mode::Adventure);
    let mut out = Vec::new();
    a.hurt(&r, Cause::Beast, 10.0, true, &mut out);
    a.hurt(&r, Cause::Beast, 10.0, true, &mut out);
    assert_eq!(a.vitals.health, 90.0, "two at once count once");
    let mut a = player(&r, Mode::Adventure);
    a.shield = Some(Slot::new("adventure:wooden_shield", 1));
    a.hurt(&r, Cause::Beast, 20.0, true, &mut out);
    assert_eq!(a.vitals.health, 90.0);
    let mut a2 = player(&r, Mode::Adventure);
    a2.shield = Some(Slot::new("adventure:wooden_shield", 1));
    a2.hurt(&r, Cause::Beast, 20.0, false, &mut out);
    assert_eq!(a2.vitals.health, 80.0, "not from behind");
    out.clear();
    for _ in 0..20 {
        a.vitals = Vitals::new(&r);
        a.hurt(&r, Cause::Beast, 20.0, true, &mut out);
    }
    assert!(a.shield.is_none() && out.contains(&Event::ShieldBroke));
}

#[test]
fn fainting_keeps_the_tools() {
    let r = rules();
    let w = Yard::flat(64, 16, 4);
    let mut a = Adventure::new(&r, Mode::Adventure, 1, Vec3::new(2.0, 4.0, 2.0));
    a.bag = bag_with(&r, &[("adventure:stone_pick", 1), ("core:stone", 300), ("adventure:berry", 5)]);
    let mut out = Vec::new();
    let feet = Vec3::new(50.0, 4.0, 50.0);
    a.hurt(&r, Cause::Beast, 500.0, false, &mut out);
    a.step(&r, &w, &standing(feet), DT, &mut out);
    assert!(out.contains(&Event::Woke { at: Vec3::new(2.0, 4.0, 2.0) }));
    assert_eq!(a.bag.count(&r, "adventure:stone_pick"), 1);
    assert_eq!(a.bag.count(&r, "core:stone"), 0);
    assert!(a.vitals.health > 0.0);
    // Everything lies where he fell and can be fetched.
    out.clear();
    for _ in 0..20 {
        a.step(&r, &w, &standing(feet), DT, &mut out);
    }
    assert_eq!((a.bag.count(&r, "core:stone"), a.bag.count(&r, "adventure:berry")), (300, 5));
}

// ---- day and night, light ----

#[test]
fn day_and_night_on_the_island() {
    let r = rules();
    let mut c = Clock::default();
    assert_eq!(c.phase(&r, Vec3::Y), Phase::Day, "a game starts in the light");
    let mut order = vec![Phase::Day];
    let mut time: BTreeMap<String, f32> = BTreeMap::new();
    let mut first_dusk = None;
    for _ in 0..1440 {
        c.step(1.0);
        let p = c.phase(&r, Vec3::Y);
        *time.entry(format!("{p:?}")).or_default() += 1.0;
        if *order.last().unwrap() != p {
            order.push(p);
            if p == Phase::Dusk {
                first_dusk = Some(c.seconds);
            }
        }
        assert_eq!(p == Phase::Night, c.daylight(&r, Vec3::Y) == 0.0);
    }
    assert_eq!(order, [Phase::Day, Phase::Dusk, Phase::Night, Phase::Dawn, Phase::Day]);
    println!("{time:?}, first dusk after {first_dusk:?} s");
    assert!((480.0..620.0).contains(&time["Night"]), "{time:?}");
    assert!(time["Day"] > 600.0);
    assert!(first_dusk.unwrap() > 480.0, "eight minutes to prepare at least");
    assert_eq!(c.day(&r), 2);
}

#[test]
fn a_round_world_has_both_at_once() {
    let r = rules();
    let mut most = (0.0f32, 1.0f32);
    for i in 0..48 {
        let c = Clock { seconds: i as f64 * 30.0 };
        let sun = c.sun(&r);
        assert!((sun.length() - 1.0).abs() < 1e-4);
        assert_eq!(c.phase(&r, sun), Phase::Day);
        assert_eq!(c.phase(&r, -sun), Phase::Night);
        let mut night = 0;
        for k in 0..500 {
            let z = roll(3, k, 0) * 2.0 - 1.0;
            let a = roll(3, k, 1) * std::f32::consts::TAU;
            let up = Vec3::new((1.0 - z * z).sqrt() * a.cos(), (1.0 - z * z).sqrt() * a.sin(), z);
            night += u32::from(c.is_night(&r, up));
        }
        let share = night as f32 / 500.0;
        most = (most.0.max(share), most.1.min(share));
    }
    assert!(most.0 < 0.5 && most.1 > 0.25, "between a quarter and half of the ball is dark: {most:?}");
}

#[test]
fn walls_stop_light() {
    let r = rules();
    let mut w = Yard::flat(32, 16, 4);
    let night = Clock { seconds: 1000.0 };
    assert!(night.is_night(&r, Vec3::Y));
    let mut lamps = Lamps::default();
    let lamp = Vec3::new(16.1, 5.1, 16.1);
    w.set(yard::voxel(lamp), "core:lamp");
    lamps.add(lamp, 10.0);
    let p = Vec3::new(20.1, 5.1, 16.1);
    let at = |w: &Yard, lamps: &Lamps, c: &Clock| brightness(&r, w, c, lamps, p);
    assert!((at(&w, &lamps, &night) - 0.6).abs() < 0.02);
    w.fill(IVec3::new(72, 16, 40), IVec3::new(74, 32, 90), "core:stone");
    assert_eq!(at(&w, &lamps, &night), 0.0);
    let day = Clock::default();
    assert!(at(&w, &lamps, &day) > 0.9);
    // A roof makes it dark by day.
    w.fill(IVec3::new(60, 40, 40), IVec3::new(100, 41, 90), "core:stone");
    assert!(at(&w, &lamps, &day) < 0.2);
    lamps.remove(lamp);
    assert!(lamps.is_empty());
}

#[test]
fn torches_burn_down() {
    let r = rules();
    let w = Yard::flat(16, 8, 2);
    let feet = Vec3::new(8.0, 2.0, 8.0);
    let mut a = player(&r, Mode::Adventure);
    assert!(!a.use_torch(&r), "he has none");
    a.bag.add(&r, Slot::new("adventure:torch", 2));
    assert!(a.use_torch(&r));
    let mut out = Vec::new();
    let mut seconds = 0.0;
    while a.torch && seconds < 1000.0 {
        a.step(&r, &w, &standing(feet), DT, &mut out);
        seconds += DT;
    }
    assert!((seconds - 480.0).abs() < 3.0, "{seconds}");
    assert_eq!(out.iter().filter(|e| **e == Event::TorchOut).count(), 2);
    assert_eq!(a.bag.count(&r, "adventure:torch"), 0);
}

#[test]
fn seeds_grow() {
    let r = rules();
    let mut w = Yard::flat(32, 24, 4);
    let mut a = player(&r, Mode::Adventure);
    let at = Vec3::new(16.0, 4.0, 16.0);
    let seed = "adventure:acorn";
    assert_eq!(a.plant(&r, &w, seed, at), Err(CannotPlant::NotASeed));
    a.bag.add(&r, Slot::new(seed, 5));
    w.fill(IVec3::new(0, 15, 0), IVec3::new(20, 16, 20), "core:stone");
    assert_eq!(a.plant(&r, &w, seed, Vec3::new(2.0, 4.0, 2.0)), Err(CannotPlant::Ground));
    a.plant(&r, &w, seed, at).unwrap();
    assert_eq!(a.plant(&r, &w, seed, at + Vec3::X), Err(CannotPlant::Room));
    assert_eq!(a.bag.count(&r, seed), 4);
    let mut out = Vec::new();
    for _ in 0..1400 {
        a.step(&r, &w, &standing(at + Vec3::X * 5.0), 1.0, &mut out);
    }
    let grown = out.iter().any(|e| matches!(e, Event::Grow { prefab, .. } if prefab == "core:oak"));
    assert!(grown && a.plants.all.is_empty());
}

// ---- saving ----

#[test]
fn everything_can_be_saved() {
    let r = rules();
    let w = Yard::flat(64, 24, 4);
    let mut a = player(&r, Mode::Adventure);
    let mut out = Vec::new();
    let feet = Vec3::new(30.0, 4.0, 30.0);
    a.bag.add(&r, Slot { wear: 7, level: 2, ..Slot::new("adventure:iron_pick", 1) });
    a.set_up(&r, "adventure:chest", feet, Vec3::Z);
    a.bag.add(&r, Slot::new("adventure:bed", 1));
    a.set_up(&r, "adventure:bed", feet, Vec3::X);
    a.piles.drop(feet, [Slot::new("core:stone", 9)]);
    for key in ["crownwing", "ambleknoll", "gloamer"] {
        a.add_critter(&r, &w, &format!("adventure:{key}"), feet + Vec3::X * 9.0, &mut out);
    }
    a.has_built(&w, Vec3::new(30.1, 3.9, 30.1));
    a.clock.seconds = 1000.0;
    for _ in 0..600 {
        a.step(&r, &w, &standing(feet), DT, &mut out);
    }
    let bytes = postcard::to_stdvec(&a).unwrap();
    let mut b: Adventure = postcard::from_bytes(&bytes).unwrap();
    b.ready(&r, BTreeMap::new());
    assert_eq!(postcard::to_stdvec(&b).unwrap(), bytes);
    assert!(bytes.len() < 4000, "{} bytes", bytes.len());
    // And the loaded one plays on in the same way.
    let (mut x, mut y) = (Vec::new(), Vec::new());
    for _ in 0..600 {
        a.step(&r, &w, &standing(feet), DT, &mut x);
        b.step(&r, &w, &standing(feet), DT, &mut y);
    }
    assert_eq!(x, y);
    // A mod with a creature is taken away: the game goes on without it.
    let def = &r.beasts["adventure:crownwing"];
    b.critters.push(Critter::new("gone:beast", def, 99, feet, &w));
    b.ready(&r, BTreeMap::new());
    assert!(b.critters.iter().all(|c| c.id != 99));
}
