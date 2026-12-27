//! The player made of code on the round planet: the whole game without a window.

use tp_sim::explorer::Walked;
use tp_sim::scenes::Robot;
use tp_sim::{Caps, Command, Event, Mode, PackSet, PlanetSize, Power, Sim, SimConfig};

fn planet(seed: u64, size: PlanetSize) -> Robot {
    Robot::new(SimConfig::planet(seed, size), PackSet::builtin())
}

/// Around the smallest planet on foot: no flying and no jumping from place to place.
#[test]
fn planet_walk_around() {
    let mut r = planet(1, PlanetSize::Test);
    let w: Walked = r.walk_round(600.0);
    println!("{w:?}, worst step {:.1} ms", r.worst_ms);
    assert!(w.turns >= 1.0, "{w:?} at {:?}", r.sim.player().pos);
}

/// All six Hearts are brought down, carried home and raised. Each one gives its power, and the
/// world comes back from a save as it was.
#[test]
fn planet_six_hearts() {
    six_hearts(PlanetSize::Small);
}

/// The planet that the Windows version starts with.
#[test]
fn planet_six_hearts_on_the_large_one() {
    six_hearts(PlanetSize::Big);
}

fn six_hearts(size: PlanetSize) {
    let mut r = planet(1, size);
    assert_eq!(r.sim.hearts().len(), 6);
    assert!(r.sim.powers().is_empty());
    let brick = r.mat("brick");
    let top = r.build_round_tower(tp_core::glam::IVec3::ZERO, tp_sim::RAISE_HEIGHT + 0.4, brick);
    for i in 0..6 {
        let way = r.sim.landmarks().stones[i].way;
        let done = r.raise_heart(i, top);
        println!("{way:?}: {done:?}, {:.0} s, worst step {:.1} ms", r.sim.goal().seconds, r.worst_ms);
        assert_eq!(done, Ok(()), "{way:?}: {:?}", r.sim.hearts()[i]);
        assert_eq!(r.sim.powers().len(), i + 1);
    }
    assert!(r.sim.core_is_awake());
    assert!(r.saw(|e| matches!(e, Event::CoreAwake)));
    // Flowers came up behind the wave, far around the planet.
    r.wait(20.0);
    let colors: Vec<_> = ["yellow", "red", "white", "purple", "blue"].iter().filter_map(|c| r.sim.mats().find(&format!("core:wool_{c}"))).collect();
    let info = *r.sim.world().info();
    let hearth = info.up_at(r.sim.landmarks().hearth);
    let flowers: Vec<_> = r.sim.world().filled().filter(|c| colors.contains(&c.1)).map(|c| info.up_at(info.center(c.0)).dot(hearth)).collect();
    let behind = flowers.iter().filter(|d| **d < 0.0).count();
    println!("{} flowers, {behind} of them on the other side", flowers.len());
    assert!(behind > 100, "{behind} of {}", flowers.len());
    assert_eq!(r.sim.powers(), Power::ALL);

    r.wait_for(30.0, |r| r.sim.can_save());
    let bytes = tp_sim::tp_save::encode(&r.sim.to_save());
    let save = tp_sim::tp_save::decode(&bytes).unwrap();
    let back = Sim::from_save(save, PackSet::builtin(), Caps::here()).unwrap();
    assert_eq!(back.world().hash(), r.sim.world().hash());
    assert_eq!(back.powers(), Power::ALL);
    assert!(back.core_is_awake());
}

/// The mode can be changed at any time, and flying ends with free building.
#[test]
fn planet_modes() {
    let mut r = planet(2, PlanetSize::Test);
    assert_eq!(r.sim.mode(), Mode::Free);
    r.act(&[Command::SetMode { mode: Mode::Adventure }]);
    let up = r.up();
    r.act(&[Command::Move { dir: up, run: false, jump: false, fly: true }]);
    assert!(!r.sim.player().flying);
    r.act(&[Command::SetMode { mode: Mode::Free }]);
    r.act(&[Command::Move { dir: up, run: false, jump: false, fly: true }]);
    assert!(r.sim.player().flying);
}

fn bag(r: &Robot, key: &str) -> u32 {
    r.sim.adventure().bag.count(r.sim.rules(), key)
}

/// Digs the nearest voxels of these materials by hand or tool until he has enough of `key`.
fn gather(r: &mut Robot, mats: &[&str], key: &str, enough: u32) -> bool {
    use tp_core::glam::IVec3;
    use tp_sim::{DigTool, Target};
    let want: Vec<_> = mats.iter().filter_map(|m| r.sim.mats().find(m)).collect();
    // Places where he had no luck.
    let mut bad: Vec<IVec3> = Vec::new();
    for _ in 0..400 {
        if bag(r, key) >= enough {
            return true;
        }
        let here = r.sim.player().pos;
        let w = r.sim.world();
        let info = *w.info();
        let far = |v: IVec3| info.center(v).distance_squared(here);
        // What lies open, but not the ground under his feet.
        let fits = |v: &IVec3| {
            want.contains(&w.get(*v))
                && far(*v) > 1.0
                && w.get(*v + IVec3::Y).is_air()
                && !bad.iter().any(|b| (*b - *v).abs().max_element() < 4)
        };
        let nearer = |a: &IVec3, b: &IVec3| far(*a).total_cmp(&far(*b));
        let near = w.ball(here, 7.0).into_iter().map(|c| c.0).filter(fits).min_by(nearer);
        let Some(v) = near.or_else(|| w.filled().map(|c| c.0).filter(fits).min_by(nearer)) else { return false };
        let at = info.center(v);
        let up = info.up_at(at);
        let away = tp_sim::tp_adventure::level(here - at, up).normalize_or(tp_core::sides_of(up)[0]);
        r.act(&[Command::Teleport { feet: at + away * 1.4 - up * 0.6 }]);
        for _ in 0..150 {
            r.look_at(at);
            r.act(&[Command::Dig { target: Target::World(v), normal: IVec3::ZERO, tool: DigTool::Pick }]);
            if r.sim.world().get(v).is_air() {
                break;
            }
        }
        if !r.sim.world().get(v).is_air() {
            bad.push(v);
        }
        r.wait(0.1);
    }
    bag(r, key) >= enough
}

/// A new adventurer on the planet: he gathers with bare hands, makes his first tool, digs
/// himself into rock, and is still alive on the third morning. The second night has Gloamers.
#[test]
fn planet_adventure() {
    use tp_core::BlockShape;
    use tp_sim::{DigTool, LifeCommand, Target};
    let mut cfg = SimConfig::planet(1, PlanetSize::Test);
    cfg.mode = Mode::Adventure;
    let mut r = Robot::new(cfg, PackSet::builtin());
    assert_eq!(bag(&r, "adventure:wood_pick"), 0);
    let grass = ["climates:lush_grass", "core:grass", "core:leaves", "climates:giant_leaves"];
    assert!(gather(&mut r, &grass, "adventure:fibre", 6), "fibre {}", bag(&r, "adventure:fibre"));
    let logs = ["core:oak_log", "climates:palm_log", "climates:giant_log", "climates:dead_wood"];
    let wood = |r: &Robot| logs.iter().map(|l| bag(r, l)).sum::<u32>();
    for l in logs {
        if wood(&r) < 64 {
            gather(&mut r, &[l], l, 64);
        }
    }
    assert!(wood(&r) >= 48, "wood {}", wood(&r));
    r.act(&[Command::Life(LifeCommand::Make { recipe: "adventure:wood_pick".into() })]);
    assert!(r.wait_for(10.0, |r| bag(r, "adventure:wood_pick") == 1), "{:?}", r.events.iter().rev().take(5).collect::<Vec<_>>());
    println!("the first tool after {:.0} s", r.sim.goal().seconds);
    let slot = r.sim.adventure().bag.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == "adventure:wood_pick"));
    r.act(&[Command::Life(LifeCommand::Hand { slot: slot.unwrap() })]);

    // Before dark he digs himself into rock, 3 m deep, and closes the hole over his head.
    use tp_core::glam::IVec3;
    let info = *r.sim.world().info();
    let stone = r.sim.mats().find("core:stone").unwrap();
    assert!(gather(&mut r, &["core:stone"], "core:stone", 9), "no stone to be found");
    let here = r.sim.player().pos;
    let solid = |r: &Robot, v: IVec3| r.sim.mats().is_solid(r.sim.world().get(v));
    // A block with 3 m of whole rock below it.
    let far = |v: &IVec3| info.center(*v).distance_squared(here);
    let w = r.sim.world();
    let rock = w.filled().filter(|c| c.1 == stone && w.get(c.0 + IVec3::Y).is_air()).map(|c| c.0);
    let whole = |v: &IVec3| {
        let leaf = *v >> 2;
        (1..4).all(|y| (-4..8).step_by(3).all(|x| (-4..8).step_by(3).all(|z| {
            info.canon(leaf * 4 + IVec3::new(x, -4 * y, z)).is_some_and(|v| solid(&r, v))
        })))
    };
    let spot: IVec3 = rock.filter(whole).min_by(|a, b| far(a).total_cmp(&far(b))).expect("rock to hide in") >> 2i32;
    let floor: IVec3 = spot - IVec3::Y * 3;
    r.act(&[Command::Teleport { feet: info.center(spot * 4 + 2) + info.up_at(here) * 0.6 }]);
    for _ in 0..40_000 {
        // The highest voxel of the shaft that is left.
        let cell = |n: i32| floor * 4 + IVec3::new(n & 3, 15 - (n >> 4), n >> 2 & 3);
        let Some(v) = (0..256).map(cell).filter(|v: &IVec3| v.y >= floor.y * 4 + 4).find(|&v| solid(&r, v)) else { break };
        r.look_at(info.center(v));
        r.act(&[Command::Dig { target: Target::World(v), normal: IVec3::ZERO, tool: DigTool::Pick }]);
    }
    r.wait(1.0);
    let depth = info.height(info.center(spot * 4 + 3)) - info.height(r.sim.player().pos);
    let lid = ["core:stone", "core:dark_stone"].into_iter().max_by_key(|l| bag(&r, l)).unwrap();
    println!("the hole is {depth:.1} m deep after {:.0} s, {} voxels of {lid}", r.sim.goal().seconds, bag(&r, lid));
    assert!(depth > 2.2);
    let mat = r.sim.mats().find(lid).unwrap();
    r.act(&[Command::PlaceBlock { leaf: spot, shape: BlockShape::Cube, turn: 0, mat }]);
    assert!(solid(&r, spot * 4 + 1), "the lid is on: {:?}", r.events.last());
    let nights = |r: &Robot| r.sim.clock().day(r.sim.rules());
    let start = nights(&r);
    let mut most = 0;
    let (mut faints, mut dark) = (0, 0);
    while nights(&r) < start + 2 {
        r.wait(1.0);
        most = most.max(r.sim.adventure().critters.iter().filter(|c| c.key.ends_with("gloamer")).count());
        dark += u32::from(r.sim.daylight() < 0.15);
        let faint = |e: &Event| matches!(e, Event::Life(tp_sim::tp_adventure::Event::Fainted { .. }));
        faints += r.events.iter().filter(|e| faint(e)).count();
        r.events.clear();
    }
    println!("two nights: {dark} s of darkness, at most {most} Gloamers, fainted {faints} times, health {:?}", r.sim.adventure().vitals);
    assert!(dark > 300, "it was night");
    assert_eq!(faints, 0);
    // Saved and loaded: the bag, the clock and the mode are the same.
    r.wait_for(30.0, |r| r.sim.can_save());
    let bytes = tp_sim::tp_save::encode(&r.sim.to_save());
    let back = Sim::from_save(tp_sim::tp_save::decode(&bytes).unwrap(), PackSet::builtin(), Caps::here()).unwrap();
    assert_eq!(back.mode(), Mode::Adventure);
    assert_eq!(back.adventure().bag, r.sim.adventure().bag);
    assert_eq!(back.clock(), r.sim.clock());
}

/// The example mod: its script hears that a bean was thrown and grows a beanstalk. Switched off,
/// it does nothing.
#[test]
fn planet_mod() {
    let mut r = planet(1, PlanetSize::Test);
    assert!(r.sim.scripts().iter().any(|s| s.pack == "scripted_example"), "{:?}", r.sim.scripts());
    let stalk = r.sim.mats().find("scripted_example:stalk").unwrap();
    let count = |r: &Robot| r.sim.world().filled().filter(|c| c.1 == stalk).count();
    let info = *r.sim.world().info();
    // Level grass outside of the paved Hearth, with nothing above it.
    let hearth = r.sim.landmarks().hearth;
    let up = info.up_at(hearth);
    let [a, b] = tp_core::sides_of(up);
    let grass = r.sim.mats().find("climates:lush_grass").unwrap();
    let spot = (0..2000).find_map(|n| {
        let turn = n as f32 * 0.7;
        let p = hearth + (a * turn.cos() + b * turn.sin()) * (11.0 + n as f32 * 0.03);
        let ground = |p| r.sim.world().raycast(r.sim.mats(), p + up * 30.0, -up, 60.0);
        // A bean can roll a little before it opens.
        let around = [a, -a, b, -b].iter().all(|d| ground(p + *d * 2.5).is_some_and(|h| h.mat == grass));
        let hit = ground(p)?;
        (around && hit.mat == grass).then(|| p + up * (30.05 - hit.distance))
    });
    let spot = spot.expect("grass near the Hearth");
    let throw = |r: &mut Robot| {
        r.act(&[Command::Teleport { feet: spot + a * 6.0 + up * 3.0 }]);
        r.act(&[Command::UseItem { item: "scripted_example:bean".into(), at: Some(spot) }]);
        r.wait(12.0);
    };
    r.act(&[Command::Script { pack: "scripted_example".into(), on: false }]);
    throw(&mut r);
    assert_eq!(count(&r), 0, "it is switched off");
    r.act(&[Command::Script { pack: "scripted_example".into(), on: true }]);
    throw(&mut r);
    println!("{:?}", r.events.iter().filter(|e| matches!(e, Event::Sign { .. } | Event::Blast { .. } | Event::Message(_))).collect::<Vec<_>>());

    println!("{} voxels of beanstalk, messages {:?}", count(&r), r.sim.take_script_messages());
    assert!(count(&r) > 50);
}
