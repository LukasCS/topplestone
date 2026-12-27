//! Fire and creatures together with the break rules and the physics.

mod common;
use common::*;
use tp_beasts::Mood;
use tp_core::Mat;
use tp_core::glam::{IVec3, Vec3};
use tp_sim::scenes::Robot;
use tp_sim::{Command, Event, PackSet, SimConfig, Target, WorldSize};

/// The hut of the island burns, parts of it come down, and the fire ends.
#[test]
fn fire_house() {
    let mut r = island(1);
    let hut = r.sim.landmarks().hut;
    r.act(&[Command::Teleport { feet: hut + Vec3::Y * 6.0 }]);
    r.stop();
    let burnable = |r: &Robot| {
        let c = tp_core::voxel_at(hut);
        let near = |v: IVec3| (v - c).abs().cmple(IVec3::new(16, 24, 16)).all() && v.y > c.y;
        r.sim.world().filled().filter(|&(v, m)| near(v) && r.sim.mats().get(m).burn.is_some()).count()
    };
    let before = burnable(&r);
    let up = Vec3::new(0.0, 1.0, 0.0);
    let roof = r.sim.world().raycast_where(hut + up, up, 8.0, |m| r.sim.mats().get(m).burn.is_some());
    r.act(&[Command::Ignite { target: Target::World(roof.expect("a roof").voxel) }]);
    assert!(r.saw(|e| matches!(e, Event::FireStarted { .. })));
    assert!(r.wait_for(120.0, |r| r.sim.burning().is_empty() && r.sim.bodies().is_empty()), "{:?}", r.sim.stats());
    let after = burnable(&r);
    let parts = r.events.iter().filter(|e| matches!(e, Event::Loose { .. })).count();
    println!("{before} voxels that burn before, {after} after, {parts} parts fell, {:.0} s", r.sim.goal().seconds);
    assert!(parts >= 1, "at least one part of the hut falls");
    assert!(after * 2 < before, "{before} before, {after} after");
}

/// A burning part takes its fire along and goes on burning where it lands.
#[test]
fn fire_falls_with_the_piece() {
    let mut r = flat(|w, p| {
        let m = |n| tp_core::testkit::mat(&p.mats, n);
        w.fill_box(v(140, 32, 128), v(142, 60, 130), m("stone"));
        w.fill_box(v(138, 60, 126), v(146, 66, 134), m("oak_log"));
    });
    r.act(&[Command::Teleport { feet: Vec3::new(33.0, 14.0, 32.0) }]);
    r.stop();
    r.act(&[Command::Ignite { target: Target::World(v(138, 62, 130)) }]);
    r.wait(1.0);
    assert!(!r.sim.burning().is_empty());
    r.act(&[Command::SetVoxel { at: v(140, 58, 128), mat: Mat::AIR }, Command::SetVoxel { at: v(141, 58, 128), mat: Mat::AIR },
            Command::SetVoxel { at: v(140, 58, 129), mat: Mat::AIR }, Command::SetVoxel { at: v(141, 58, 129), mat: Mat::AIR }]);
    assert!(r.wait_for(1.0, |r| r.sim.bodies().len() == 1));
    let id = r.sim.bodies().ids().next().unwrap();
    assert!(!r.sim.bodies().piece(id).unwrap().burning.is_empty(), "the piece remembers its fire");
    assert!(r.sim.burning().is_empty(), "nothing burns in the empty air");
    assert!(r.wait_for(15.0, |r| r.sim.bodies().is_empty()));
    assert!(!r.sim.burning().is_empty(), "it burns on after the landing");
}

/// The Tumbleback charges at the red wool and breaks an old stone wall behind the player.
#[test]
fn beast_ram() {
    let mut r = flat(|w, p| {
        w.fill_box(v(150, 32, 112), v(154, 52, 144), tp_core::testkit::mat(&p.mats, "old_stone"));
    });
    let old = r.mat("old_stone");
    let before = count(r.sim.world(), old);
    // The beast, the player 6 m further, the wall right behind him.
    r.act(&[Command::Teleport { feet: Vec3::new(36.5, 8.0, 32.0) }]);
    r.act(&[Command::Spawn { creature: "core:tumbleback".into(), at: Vec3::new(29.0, 8.0, 32.0) }]);
    r.wait(0.5);
    let red = r.mat("wool_red");
    r.act(&[Command::Show { mat: Some(red) }]);
    assert!(r.wait_for(1.0, |r| matches!(r.sim.beasts()[0].mood, Mood::Charge { .. })));
    // Step aside like a bullfighter, after the line of the charge is fixed.
    r.wait(0.75);
    r.act(&[Command::Move { dir: Vec3::Z, run: true, jump: true, fly: false }]);
    assert!(r.wait_for(3.0, |r| matches!(r.sim.beasts()[0].mood, Mood::Dizzy)), "{:?}", r.sim.beasts()[0]);
    r.wait(0.5);
    let broken = before - count(r.sim.world(), old);
    assert!(broken >= 20, "only {broken} voxels, bonk: {}", r.saw(|e| matches!(e, Event::Bonk { .. })));

    // Dizzy, so it can be picked up and thrown.
    let at = r.sim.beasts()[0].walker.center();
    r.act(&[Command::Show { mat: None }, Command::Move { dir: Vec3::ZERO, run: false, jump: false, fly: false }]);
    r.act(&[Command::Teleport { feet: at + Vec3::new(-2.5, -0.6, 0.0) }]);
    r.look_at(at);
    r.act(&[Command::Grab]);
    assert_eq!(r.sim.held_beast(), Some(0));
    r.act(&[Command::Look { dir: Vec3::new(-1.0, 0.4, 0.0) }]);
    r.wait(0.8);
    let from = r.sim.beasts()[0].walker.pos;
    r.act(&[Command::Throw]);
    r.wait(1.5);
    let far = r.sim.beasts()[0].walker.pos.distance(from);
    assert!(far > 3.0, "it flew {far} m");
}

/// Table, fire and chest stand where they were put, on every size of planet.
#[test]
fn stations_stand_everywhere() {
    use tp_sim::{LifeCommand, PlanetSize};
    for size in [PlanetSize::Test, PlanetSize::Small, PlanetSize::Big] {
        let mut r = Robot::new(SimConfig::planet(1, size), PackSet::builtin());
        let m = r.sim.landmarks().clone();
        let info = *r.sim.world().info();
        let up = info.up_at(m.player);
        let ahead = tp_sim::tp_adventure::level(m.player_look, up).normalize();
        for (i, name) in ["workbench", "campfire", "chest"].into_iter().enumerate() {
            let p = m.player + ahead * 5.0 + ahead.cross(up) * (i as f32 * 3.0 - 3.0);
            let up = info.up_at(p);
            let from = p + up * 20.0;
            let far = r.sim.world().raycast(r.sim.mats(), from, -up, 60.0).unwrap().distance;
            let at = from - up * far;
            let solid = |r: &Robot| {
                let near = (0..4000).map(|k| IVec3::new(k % 20 - 10, k / 400 - 2, k / 20 % 20 - 10));
                let v = info.voxel_at(at + up * 0.1);
                near.filter(|d| r.sim.mats().is_solid(r.sim.world().get(v + *d))).count()
            };
            let before = solid(&r);
            r.events.clear();
            r.act(&[Command::Life(LifeCommand::SetUp { station: format!("adventure:{name}"), at })]);
            r.wait(1.0);
            println!("{size:?} {name}: {} voxels, {:?}", solid(&r) - before, r.events);
            assert!(solid(&r) >= before + 10, "{size:?} {name} at {at}: {:?}", r.sim.adventure().stations);
        }
    }
}

/// The cart of the bag is built, a creature is made tame and pulls it, and a save keeps that.
#[test]
fn a_tame_one_pulls_the_cart() {
    use tp_sim::tp_adventure::tame::Order;
    use tp_sim::{LifeCommand, Mode};
    let mut r = flat(|_, _| {});
    r.act(&[Command::SetMode { mode: Mode::Adventure }]);
    r.act(&[Command::Teleport { feet: Vec3::new(24.0, 8.0, 32.0) }]);
    for (key, n) in [("adventure:cart", 1), ("adventure:harness", 1), ("adventure:berry", 30), ("adventure:baked_root", 30)] {
        r.sim.put_into_bag(key, n);
    }
    let slot = |r: &Robot, key: &str| {
        r.sim.adventure().bag.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == key)).unwrap()
    };
    r.act(&[Command::Look { dir: Vec3::X }]);
    let life = |c| [Command::Life(c)];
    r.act(&life(LifeCommand::SetUp { station: "adventure:cart".into(), at: Vec3::new(30.0, 8.0, 32.0) }));
    let rules = r.sim.rules().clone();
    assert_eq!(r.sim.adventure().bag.count(&rules, "adventure:cart"), 0, "{:?}", r.events);
    assert!(r.sim.machines().parts().count() >= 4);

    r.act(&[Command::Spawn { creature: "core:tumbleback".into(), at: Vec3::new(27.5, 8.0, 35.5) }]);
    let number = r.sim.beasts()[0].number;
    let tame = |r: &Robot| r.sim.adventure().tames.iter().any(|t| t.beast == number && t.is_tame());
    for _ in 0..40 {
        let at = r.sim.beasts()[0].walker.pos;
        let feet = r.sim.player().pos;
        if feet.distance(at) > 4.0 {
            r.act(&[Command::Teleport { feet: at + Vec3::new(0.0, 0.0, 3.0) }]);
        }
        for key in ["adventure:berry", "adventure:baked_root"] {
            let slot = slot(&r, key);
            r.act(&life(LifeCommand::Feed { beast: number, slot }));
        }
        r.wait(5.0);
        if tame(&r) {
            break;
        }
    }
    assert!(tame(&r), "{:?}", r.sim.adventure().tames);
    // Lead it to the cart if it went away.
    r.act(&[Command::Teleport { feet: Vec3::new(30.0, 8.0, 35.0) }]);
    r.wait(12.0);
    let harness = slot(&r, "adventure:harness");
    r.act(&life(LifeCommand::Feed { beast: number, slot: harness }));
    let order = r.sim.adventure().tames[0].order;
    let Order::Pull { cart } = order else { panic!("{order:?} {:?}", r.events) };
    let place = |r: &Robot, id| r.sim.bodies().center(tp_core::BodyId(id));
    let from = place(&r, cart);
    r.act(&[Command::Teleport { feet: Vec3::new(50.0, 8.0, 32.0) }]);
    r.wait(8.0);
    let far = place(&r, cart).distance(from);
    assert!(far > 5.0, "the cart rolled {far} m, {:?}", r.sim.beasts()[0].walker.pos);
    assert!(matches!(r.sim.adventure().tames[0].order, Order::Pull { .. }));

    let bytes = tp_sim::tp_save::encode(&r.sim.to_save());
    let save = tp_sim::tp_save::decode(&bytes).unwrap();
    let again = tp_sim::Sim::from_save(save, PackSet::builtin(), tp_core::Caps::here()).unwrap();
    let Order::Pull { cart: now } = again.adventure().tames[0].order else { panic!("untied by the save") };
    assert!(again.bodies().contains(tp_core::BodyId(now)));
}

/// Whole machines stand and work on the flat island and on the round planet.
#[test]
fn machines_stand_everywhere() {
    use tp_sim::{MachineCommand, PlanetSize};
    let mut stood = 0;
    let kinds = ["gate", "windmill", "crane", "wrecking_ball", "cart", "mine_cart"];
    for (name, i) in kinds.iter().flat_map(|k| (0..4).map(move |i| (*k, i))) {
        let mut r = match i {
            0 | 1 => flat(|_, _| {}),
            _ => Robot::new(SimConfig::planet(1, PlanetSize::Test), PackSet::builtin()),
        };
        let info = *r.sim.world().info();
        let (home, look) = if info.is_planet() {
            let m = r.sim.landmarks();
            (m.player, m.player_look)
        } else {
            (Vec3::new(20.0 + i as f32 * 0.5, 8.0, 32.0), Vec3::X)
        };
        let up = info.up_at(home);
        let ahead = tp_sim::tp_adventure::level(look, up).normalize();
        let p = home + ahead * (10.0 + i as f32 * 0.5);
        let p = p + info.up_at(p) * 20.0;
        let down = -info.up_at(p);
        let far = r.sim.world().raycast(r.sim.mats(), p, down, 60.0).unwrap().distance;
        let at = info.voxel_at(p + down * (far - 0.12));
        r.act(&[Command::Teleport { feet: home + up }]);
        r.events.clear();
        let key = format!("contraptions:{name}");
        r.act(&[Command::Machine(MachineCommand::Stamp { key, at, turns: 0, mirror: false })]);
        if i > 1 && r.saw(|e| matches!(e, Event::Message(m) if m.contains("no room"))) {
            // Something of the planet stands there.
            continue;
        }
        stood += (i > 1) as u32;
        assert!(r.saw(|e| matches!(e, Event::Placed { .. })), "{name} {i}: {:?}", r.events);
        r.wait(6.0);
        let loose = r.events.iter().filter(|e| matches!(e, Event::Loose { .. })).count();
        let parts = r.sim.machines().parts().count();
        println!("{name} {i}: {parts} parts, {loose} fell");
        assert_eq!(loose, 0, "{name} {i}: {:?}", r.events);
        assert!(parts > 0);
    }
    assert!(stood >= 6, "only {stood} stood on the planet");
}

#[test]
fn beast_notices_noise_and_knocks_over() {
    let mut r = flat(|_, _| {});
    r.act(&[Command::Spawn { creature: "core:tumbleback".into(), at: Vec3::new(40.0, 8.0, 32.0) }]);
    r.act(&[Command::UseItem { item: "core:blast_jar".into(), at: Some(Vec3::new(30.0, 8.0, 40.0)) }]);
    assert!(r.wait_for(3.0, |r| matches!(r.sim.beasts()[0].mood, Mood::Alert)));
    r.wait(3.0);
    // Hit it and stay where you are.
    let at = r.sim.beasts()[0].walker.pos;
    r.act(&[Command::Teleport { feet: at + Vec3::X * 4.0 }]);
    r.act(&[Command::Dig { target: Target::Beast(0), normal: IVec3::ZERO, tool: tp_sim::DigTool::Hand }]);
    assert!(r.wait_for(3.0, |r| r.saw(|e| matches!(e, Event::Bonk { .. }))));
    assert!(matches!(r.sim.beasts()[0].mood, Mood::Dizzy));
}

/// Only the pack `core`, as if the player had deleted the example mod: the round still works.
#[test]
fn round_without_frostwood() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let dir = std::env::temp_dir().join(format!("topplestone_core_{}", std::process::id()));
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for f in std::fs::read_dir(from).unwrap().map(|f| f.unwrap()) {
            let to = to.join(f.file_name());
            if f.path().is_dir() {
                copy(&f.path(), &to);
            } else {
                std::fs::copy(f.path(), to).unwrap();
            }
        }
    }
    copy(&root.join("core"), &dir.join("core"));
    let packs = PackSet::load_dir(&dir, None);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(packs.problems.is_empty(), "{:?}", packs.problems);
    assert_eq!(packs.packs.len(), 1);
    assert!(packs.mats.find("frostwood:frost_log").is_none());
    let mut r = Robot::new(SimConfig::island(1, WorldSize::Test), packs);
    assert_eq!(r.play_round(), Ok(()));
}
