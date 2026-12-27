//! The rules together: order, undo, limits, holding, saving, doors.

mod common;
use common::*;
use tp_core::glam::{IVec3, Quat, Vec3};
use tp_core::{BlockShape, Caps, Cause, Mat, MatKind, hash_u64, hash01, voxel_at, voxel_center};
use tp_sim::scenes::Robot;
use tp_sim::*;

const JAR: &str = "core:blast_jar";

fn block(leaf: IVec3, mat: Mat) -> Command {
    Command::PlaceBlock { leaf, shape: BlockShape::Cube, turn: 0, mat }
}

fn fill(min: IVec3, max: IVec3, mat: Mat) -> Command {
    Command::Fill { min, max, shape: BlockShape::Cube, turn: 0, mat }
}

/// Everything that two equal runs must have in common.
fn state(s: &Sim) -> (u64, Vec<(Vec3, Quat, u64)>, String) {
    let bodies = s.bodies().ids().map(|id| {
        let (p, q) = s.bodies().pose(id);
        (p, q, s.bodies().piece(id).map_or(0, |p| p.grid.hash()))
    });
    (s.world().hash(), bodies.collect(), format!("{:?} {:?} {:?} {:?}", s.player(), s.goal(), s.beasts(), s.items()))
}

/// A wild player: any command, at places near him, from a number.
fn wild(r: &Robot, n: u64) -> Command {
    let pick = |k: u32, of: u64| hash_u64(9, n, IVec3::ZERO, k) % of;
    let unit = |k: u32| hash01(9, n, IVec3::ONE, k) * 2.0 - 1.0;
    let sim = &r.sim;
    let near = voxel_at(sim.player().pos) + IVec3::new((unit(1) * 24.0) as i32, (unit(2) * 14.0) as i32, (unit(3) * 24.0) as i32);
    let mats = ["stone", "planks", "sand", "wool_red", "glass", "leaves", "iron", "oak_log"];
    let mat = r.mat(mats[pick(4, 8) as usize]);
    let target = match sim.aim(10.0) {
        Some(a) if pick(5, 3) > 0 => a.target,
        _ => Target::World(near),
    };
    let normal = sim.aim(10.0).map_or(IVec3::X, |a| a.hit.normal);
    let shape = BlockShape::ALL[pick(6, 7) as usize];
    let turn = pick(7, 24) as u8;
    match pick(8, 24) {
        0..3 => Command::Move { dir: Vec3::new(unit(9), unit(10) * 0.3, unit(11)), run: pick(12, 2) == 0, jump: pick(13, 3) == 0, fly: pick(14, 4) == 0 },
        3..6 => Command::Look { dir: Vec3::new(unit(9), unit(10) - 0.3, unit(11)) },
        6 | 7 => Command::Dig { target, normal, tool: DigTool::Pick },
        8 => Command::Dig { target, normal, tool: DigTool::Block },
        9 => Command::Dig { target, normal, tool: DigTool::Notch },
        10 => Command::Dig { target, normal, tool: DigTool::Hand },
        11 => Command::PlaceBlock { leaf: near / 4, shape, turn, mat },
        12 => Command::Fill { min: near / 4, max: near / 4 + IVec3::new(3, 2, 1), shape, turn, mat },
        13 => Command::Grab,
        14 => if pick(15, 2) == 0 { Command::Throw } else { Command::Drop },
        15 | 16 => Command::UseItem { item: JAR.into(), at: None },
        17 => Command::Ignite { target },
        18 => Command::Pour { at: near },
        19 => Command::Scoop { at: near },
        20 => Command::Undo,
        21 => Command::Redo,
        22 => Command::Show { mat: (pick(16, 2) == 0).then_some(r.mat("wool_red")) },
        _ => Command::SetVoxel { at: near, mat },
    }
}

fn check_lists(r: &Robot) {
    let (s, caps) = (r.sim.stats(), r.sim.config().caps);
    assert!(s.bodies <= caps.bodies, "{s:?}");
    assert!(s.waiting_pieces <= MAX_WAITING, "{s:?}");
    assert!(s.cells <= caps.cells && s.burning <= caps.burning, "{s:?}");
    assert!(s.items <= MAX_ITEMS && s.beasts <= caps.beasts && s.undo_steps <= MAX_UNDO, "{s:?}");
    let o = &r.out;
    assert!(o.bricks.is_sorted_by(|a, b| a < b), "each brick once, in order");
    for id in o.added.iter().chain(&o.changed) {
        assert!(r.sim.bodies().contains(*id), "{id:?} was announced but is not there");
    }
    assert!(o.removed.iter().all(|&id| !r.sim.bodies().contains(id)));
}

#[test]
fn sim_same() {
    // `TP_SEEDS=200` plays 200 different wild players. Do that once after larger changes.
    let seeds = std::env::var("TP_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    (0..seeds).for_each(same_twice);
}

fn same_twice(player: u64) {
    let run = || {
        let mut r = island(5 + player % 4);
        // Beside the hut and the creatures, where something can happen.
        let hut = r.sim.landmarks().hut;
        r.act(&[Command::Teleport { feet: hut + Vec3::Y * 5.0 }]);
        for n in 0..1000 {
            let c = wild(&r, player * 100_000 + n);
            r.act(&[c]);
            check_lists(&r);
        }
        r
    };
    let (a, b) = (run(), run());
    assert_eq!(state(&a.sim), state(&b.sim), "player {player}");
    assert_eq!(a.events, b.events);
    assert!(!a.sim.stats().undo_steps.eq(&0) && !a.events.is_empty(), "something happened");
}

#[test]
fn sim_draw_list_is_complete() {
    // A copy of the world that follows only the lists of the steps is always the same.
    let mut r = island(6);
    let mut copy = r.sim.world().clone();
    let mut ids: Vec<_> = r.sim.bodies().ids().collect();
    for n in 5000..5600 {
        let c = wild(&r, n);
        r.act(&[c]);
        for &b in &r.out.bricks {
            copy.set_brick(b, r.sim.world().brick(b).clone());
        }
        ids.retain(|id| !r.out.removed.contains(id));
        ids.extend(&r.out.added);
        assert!(r.sim.bodies().ids().eq(ids.iter().copied()), "step {n}");
    }
    assert_eq!(copy.hash(), r.sim.world().hash());
}

#[test]
fn sim_place_is_instant() {
    let mut r = flat(|_, _| {});
    let leaf = v(35, 8, 32);
    let stone = r.mat("stone");
    r.act(&[block(leaf, stone)]);
    assert_eq!(r.sim.world().leaf_mask(leaf), u64::MAX);
    assert_eq!(r.out.bricks.len(), 1, "the block is in the drawing list of the same step");
    assert!(r.out.events.iter().any(|e| matches!(e, Event::Placed { voxels: 64, .. })));
    // Refused: too far, inside the player, bedrock and Hearts.
    for c in [block(v(60, 8, 32), stone), block(v(32, 8, 32), stone), block(v(35, 9, 32), Mat::HEART), block(v(35, 9, 32), Mat::BEDROCK)] {
        r.act(&[c]);
        assert!(r.out.bricks.is_empty());
    }
    // Every shape in every turn fits its preview.
    for (i, shape) in BlockShape::ALL.into_iter().enumerate() {
        let leaf = v(28 + i as i32, 8, 36);
        let turn = (i % 4) as u8;
        assert!(r.sim.preview_level(leaf, shape, turn, stone) < 255, "{shape:?}");
        r.act(&[Command::PlaceBlock { leaf, shape, turn, mat: stone }]);
        assert_eq!(r.sim.world().leaf_mask(leaf), shape.mask(turn));
    }
    r.wait(1.0);
    assert!(!r.saw(|e| matches!(e, Event::Loose { .. })));
    // In the air the preview says that it falls, and so it does.
    assert_eq!(r.sim.preview_level(v(30, 14, 28), BlockShape::Cube, 0, stone), 255);
    r.act(&[block(v(30, 14, 28), stone)]);
    assert!(r.wait_for(0.2, |r| r.saw(|e| matches!(e, Event::Loose { voxels: 64, .. }))));
    assert!(r.wait_for(8.0, |r| r.saw(|e| matches!(e, Event::Landed { .. }))));
    assert!(r.sim.world().leaf_mask(v(30, 8, 28)).count_ones() > 40);
}

#[test]
fn sim_undo() {
    let mut r = flat(|_, _| {});
    let (stone, planks) = (r.mat("stone"), r.mat("planks"));
    let before = r.sim.world().hash();
    let mut hashes = vec![before];
    for n in 0..50 {
        let leaf = v(27 + n % 10, 8, 26 + n / 10);
        let c = match n % 5 {
            0 => block(leaf, stone),
            1 => Command::PlaceBlock { leaf, shape: BlockShape::Wedge, turn: 1, mat: planks },
            2 => Command::Dig { target: Target::World(leaf * 4 - IVec3::Y), normal: IVec3::Y, tool: DigTool::Block },
            3 => Command::SetVoxel { at: leaf * 4, mat: stone },
            _ => fill(leaf, leaf + IVec3::Y * 2, planks),
        };
        r.act(&[c]);
        assert_ne!(r.sim.world().hash(), hashes[n as usize], "edit {n} changed something");
        hashes.push(r.sim.world().hash());
        r.wait(0.1);
    }
    let after = r.sim.world().hash();
    assert!(!r.saw(|e| matches!(e, Event::Loose { .. })), "nothing falls in this scene");
    assert_eq!(r.sim.stats().undo_steps, 50);
    for n in (0..50).rev() {
        r.act(&[Command::Undo]);
        assert_eq!(r.sim.world().hash(), hashes[n], "undo {n}");
    }
    r.act(&[Command::Undo]);
    assert_eq!(r.sim.world().hash(), before);
    for _ in 0..50 {
        r.act(&[Command::Redo]);
    }
    assert_eq!(r.sim.world().hash(), after);
    r.wait(1.0);
    assert_eq!(r.sim.world().hash(), after, "still quiet");
}

#[test]
fn sim_undo_after_a_fall() {
    let mut r = flat(|w, p| {
        let stone = tp_core::testkit::mat(&p.mats, "stone");
        w.fill_box(v(140, 32, 128), v(144, 48, 132), stone);
    });
    r.act(&[Command::Dig { target: Target::World(v(140, 33, 128)), normal: IVec3::NEG_X, tool: DigTool::Block }]);
    assert!(r.wait_for(1.0, |r| r.saw(|e| matches!(e, Event::Loose { .. }))));
    r.act(&[Command::Undo]);
    assert!(r.saw(|e| matches!(e, Event::Message(m) if m.contains("fell"))));
    assert_eq!(r.sim.world().leaf_mask(v(35, 8, 32)), u64::MAX, "the cut is closed again");
}

#[test]
fn sim_caps() {
    for caps in [Caps::DESKTOP, Caps::BROWSER] {
        let mut r = Robot::with(Sim::new(SimConfig { caps, ..cfg(1) }, PackSet::builtin()));
        let hearth = r.sim.landmarks().hearth;
        // Forty jars at once in and around something that breaks into many parts.
        r.act(&[Command::Teleport { feet: hearth + Vec3::new(-6.0, 6.0, 0.0) }]);
        r.stop();
        let lo = voxel_at(hearth) / 4 + IVec3::new(-2, 1, -3);
        let mats = ["stone", "planks", "brick", "glass", "sand"];
        for y in 0..5 {
            let m = r.mat(mats[y as usize]);
            r.act(&[fill(lo + IVec3::Y * y, lo + IVec3::new(6, y, 6), m)]);
        }
        for n in 0..40 {
            let at = hearth + Vec3::new((n % 5) as f32 * 1.2 - 2.0, 1.0 + (n / 20) as f32 * 2.0, (n / 5 % 4) as f32 * 1.4 - 2.0);
            r.act(&[Command::UseItem { item: JAR.into(), at: Some(at) }]);
        }
        assert_eq!(r.sim.stats().items, 40);
        let (mut most, mut hung) = (0, 0);
        for _ in 0..60 * 25 {
            r.act(&[]);
            check_lists(&r);
            most = most.max(r.sim.stats().bodies);
            hung = hung.max(r.sim.stats().waiting_pieces);
        }
        let blasts = r.events.iter().filter(|e| matches!(e, Event::Blast { .. })).count();
        assert_eq!(blasts, 40);
        assert_eq!(r.sim.stats().waiting_pieces, 0, "nothing hangs for ever");
        println!("{} bodies at most, {hung} parts waited, worst step {:.1} ms", most, r.worst_ms);
    }
}

#[test]
fn sim_more_parts_than_bodies() {
    // 100 separate blocks lose their hold in the same moment, and only 24 can be bodies.
    let caps = Caps::BROWSER;
    let packs = PackSet::builtin();
    let stone = tp_core::testkit::mat(&packs.mats, "stone");
    let mut w = tp_core::testkit::flat(&packs.mats, tp_core::glam::UVec3::splat(32), 32);
    // A plate of sand carries nothing, so the blocks hang on a frame of thin posts.
    for n in 0..100 {
        let at = v(100 + n % 10 * 6, 44, 100 + n / 10 * 6);
        w.fill_box(at, at + 4, stone);
        w.fill_box(at + v(1, -12, 1), at + v(2, 0, 2), stone);
    }
    let marks = Landmarks { player: Vec3::new(20.0, 8.0, 20.0), ..Landmarks::default() };
    let solid = |s: &Sim| s.world().filled().filter(|v| s.mats().is_solid(v.1)).count();
    let mut r = Robot::with(Sim::with_world(SimConfig { caps, ..cfg(1) }, packs, w, marks));
    let before = solid(&r.sim);
    r.act(&[Command::Teleport { feet: Vec3::new(32.0, 14.0, 32.0) }]);
    r.stop();
    // Cut all posts within one tick.
    for z in 0..10 {
        let cuts: Vec<Command> = (0..10)
            .map(|x| Command::SetVoxel { at: v(101 + x * 6, 38, 101 + z * 6), mat: Mat::AIR })
            .collect();
        r.act(&cuts);
    }
    let mut waited = 0;
    for _ in 0..60 * 20 {
        r.act(&[]);
        check_lists(&r);
        waited = waited.max(r.sim.stats().waiting_pieces);
    }
    assert!(waited > 30, "{waited}");
    assert!(r.sim.calm(), "{:?}", r.sim.stats());
    let rubble = count(r.sim.world(), Mat::RUBBLE);
    let after = solid(&r.sim);
    println!("{waited} parts waited, {rubble} voxels of rubble, {before} solids before and {after} after");
    // The stubs of the posts and some edges break. Most of the matter stays.
    assert!(after * 100 > before * 98 && after <= before + 200);
}

#[test]
fn sim_tower_falls_to_the_cut_side() {
    // The joined test that package 1 asked for: cut 60 % of one side, and the middle of the
    // body moves to that side.
    for side in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
        let mut r = flat(|w, p| {
            let old = tp_core::testkit::mat(&p.mats, "old_stone");
            tp_core::testkit::tower(w, v(118, 32, 118), 20, 80, 4, old);
        });
        let middle = Vec3::new(32.0, 8.0, 32.0);
        r.act(&[Command::Teleport { feet: middle + side.as_vec3() * 5.0 + Vec3::Y }]);
        r.stop();
        let mut cuts = Vec::new();
        // Four voxels high: over a lower cut it only leans and comes to rest.
        for n in 0..1600 {
            let at = v(118 + n % 20, 36 + n / 400, 118 + n / 20 % 20);
            let depth = (voxel_center(at) - middle).dot(side.as_vec3());
            if depth > 2.5 - 0.6 * 5.0 {
                cuts.push(Command::SetVoxel { at, mat: Mat::AIR });
            }
        }
        r.act(&cuts);
        assert!(r.wait_for(1.0, |r| r.saw(|e| matches!(e, Event::Loose { cause: Cause::Balance, .. }))), "{side}");
        let id = r.sim.bodies().ids().next().unwrap();
        let from = r.sim.bodies().center(id);
        r.act(&[Command::Teleport { feet: Vec3::new(4.0, 8.0, 4.0) }]);
        let mut last = from;
        for _ in 0..60 * 12 {
            r.act(&[]);
            let b = r.sim.bodies();
            let big = b.ids().max_by_key(|&id| b.piece(id).map_or(0, |p| p.grid.solid_count()));
            last = big.map_or(last, |id| b.center(id));
        }
        let moved = (last - from).dot(side.as_vec3());
        assert!(moved > 5.0 && last.y < from.y - 5.0, "{side}: from {from} to {last}");
    }
}

#[test]
fn sim_landing_stays_quiet() {
    // `phys_land_merge` with the real break rules: what has landed does not break again.
    let mut r = flat(|w, p| {
        let brick = tp_core::testkit::mat(&p.mats, "brick");
        for n in 0..4 {
            w.fill_box(v(120 + n * 10, 60 + n, 110), v(126 + n * 10, 62 + n, 122), brick);
            w.fill_box(v(122 + n * 10, 32, 112), v(123 + n * 10, 60 + n, 113), brick);
        }
    });
    r.act(&[Command::Teleport { feet: Vec3::new(34.0, 12.0, 34.0) }]);
    r.stop();
    let cuts: Vec<_> = (0..4).map(|n| Command::SetVoxel { at: v(122 + n * 10, 50, 112), mat: Mat::AIR }).collect();
    r.act(&cuts);
    assert!(r.wait_for(2.0, |r| r.sim.bodies().len() >= 4));
    assert!(r.wait_for(25.0, |r| r.sim.calm()), "{:?}", r.sim.stats());
    let (hash, events) = (r.sim.world().hash(), r.events.len());
    r.wait(5.0);
    assert_eq!(r.sim.world().hash(), hash);
    assert_eq!(r.events.len(), events, "{:?}", &r.events[events..]);
}

#[test]
fn sim_through_the_roof() {
    // A falling block goes through a thatched roof and does not stop on it.
    let mut r = flat(|w, p| {
        let m = |n| tp_core::testkit::mat(&p.mats, n);
        w.fill_box(v(100, 48, 100), v(124, 50, 124), m("thatch"));
        for (x, z) in [(100, 100), (123, 100), (100, 123), (123, 123)] {
            w.fill_box(v(x, 32, z), v(x + 1, 48, z + 1), m("oak_log"));
        }
        w.fill_box(v(108, 90, 108), v(116, 98, 116), m("stone"));
        w.fill_box(v(112, 98, 112), v(114, 128, 114), m("iron"));
        w.fill_box(v(112, 126, 112), v(150, 128, 114), m("iron"));
        w.fill_box(v(148, 32, 112), v(150, 128, 114), m("iron"));
    });
    r.act(&[Command::Teleport { feet: Vec3::new(31.0, 27.0, 28.0) }]);
    r.stop();
    r.act(&[Command::Dig { target: Target::World(v(112, 100, 112)), normal: IVec3::X, tool: DigTool::Block }]);
    assert!(r.wait_for(1.0, |r| r.sim.bodies().len() >= 1), "{:?}", r.events);
    // The iron frame falls too, so look only at the stone.
    let stone = r.mat("stone");
    let landed = |r: &Robot| {
        r.events.iter().find_map(|e| match e {
            Event::Landed { at, mat, voxels } if *mat == stone && *voxels > 200 => Some(at.y),
            _ => None,
        })
    };
    assert!(r.wait_for(20.0, |r| landed(r).is_some()));
    assert!(landed(&r).unwrap() < 10.0, "it lies on the floor, not on the roof");
}

#[test]
fn sim_hold_and_throw() {
    let mut r = flat(|_, _| {});
    let planks = r.mat("planks");
    r.act(&[Command::PlaceBlock { leaf: v(35, 12, 32), shape: BlockShape::Slab, turn: 0, mat: planks }]);
    assert!(r.wait_for(10.0, |r| r.saw(|e| matches!(e, Event::Landed { .. }))));
    // It is ground now, but it can still be picked up.
    r.look_at(Vec3::new(35.5, 8.2, 32.5));
    r.act(&[Command::Grab]);
    let id = r.sim.held().expect("a landed piece can be picked up");
    assert_eq!(r.sim.world().leaf_mask(v(35, 8, 32)), 0, "it left the ground");
    r.act(&[Command::Look { dir: Vec3::new(1.0, 0.3, 0.0) }]);
    r.wait(1.0);
    let place = r.sim.player().eye() + r.sim.look() * 3.0;
    assert!(r.sim.bodies().center(id).distance(place) < 0.3);
    r.act(&[Command::AdjustHeld { nearer: -1.0, turn: Quat::from_rotation_y(0.7) }]);
    r.wait(1.0);
    assert!(r.sim.bodies().center(id).distance(r.sim.player().eye()) < 2.3);
    r.act(&[Command::Throw]);
    assert_eq!(r.sim.held(), None);
    let from = r.sim.bodies().center(id);
    r.wait(0.8);
    let far = r.sim.bodies().center(id).distance(from);
    // It weighs 300 kg, so it does not go far. A light thing flies four times as fast.
    assert!(far > 2.0, "it flew {far} m");
    // Too heavy: a block of stone has 2,500 kg.
    let stone = r.mat("stone");
    r.act(&[block(v(29, 12, 32), stone)]);
    r.wait(0.5);
    r.look_at(Vec3::new(29.5, 8.5, 32.5));
    r.wait(0.4);
    r.act(&[Command::Grab]);
    assert_eq!(r.sim.held(), None);
}

#[test]
fn sim_pick_adds_up() {
    let mut r = flat(|w, p| {
        w.fill_box(v(140, 32, 120), v(148, 44, 136), tp_core::testkit::mat(&p.mats, "stone"));
    });
    let at = v(140, 38, 128);
    let bite = Command::Dig { target: Target::World(at), normal: IVec3::NEG_X, tool: DigTool::Pick };
    // Stone has a toughness of 60, one bite a power of 30.
    for n in 0..3 {
        assert!(!r.sim.world().get(at).is_air(), "bite {n}");
        r.act(&[bite.clone()]);
        r.wait(0.25);
    }
    assert!(r.sim.world().get(at).is_air());
    // Weak bites fade after 5 seconds.
    let at = v(140, 34, 124);
    let bite = Command::Dig { target: Target::World(at), normal: IVec3::NEG_X, tool: DigTool::Pick };
    r.act(&[bite.clone(), bite.clone()]);
    r.wait(6.0);
    r.act(&[bite.clone(), bite]);
    assert!(!r.sim.world().get(at).is_air());
    // The bare hand breaks leaves, not stone.
    let hand = Command::Dig { target: Target::World(at), normal: IVec3::NEG_X, tool: DigTool::Hand };
    r.act(&vec![hand; 20]);
    assert!(!r.sim.world().get(at).is_air());
}

#[test]
fn sim_doors_levers_chests() {
    let mut r = island(1);
    let f = r.sim.fixtures().to_vec();
    let touch = |r: &mut Robot, i: usize| {
        let at = r.sim.fixtures()[i].cells()[0].0;
        r.act(&[Command::Teleport { feet: voxel_center(at) + Vec3::new(1.0, 2.0, 1.0) }]);
        r.stop();
        r.act(&[Command::Use { at }]);
    };
    touch(&mut r, 0);
    assert!(r.sim.fixtures()[0].open);
    touch(&mut r, 0);
    assert!(!r.sim.fixtures()[0].open);
    assert_eq!(r.sim.fixtures()[0].cells(), f[0].cells());

    touch(&mut r, 1);
    assert!(r.out.events.iter().any(|e| matches!(e, Event::Got { items } if items == &f[1].gives)));
    touch(&mut r, 1);
    touch(&mut r, 1);
    assert_eq!(r.events.iter().filter(|e| matches!(e, Event::Got { .. })).count(), 1, "only once");
    assert_eq!(r.sim.got(), &f[1].gives[..]);

    // The lever lifts the gate, and the pond runs out.
    let pond = count(r.sim.world(), Mat::WATER);
    touch(&mut r, 3);
    assert!(r.sim.fixtures()[3].open && r.sim.fixtures()[2].open);
    r.wait(15.0);
    let left = count(r.sim.world(), Mat::WATER);
    assert!(left < pond * 3 / 4, "{pond} voxels before, {left} after");
    // A door is made of voxels: it breaks.
    let at = r.sim.fixtures()[0].cells()[0].0;
    r.act(&[Command::Teleport { feet: voxel_center(at) + Vec3::Y * 3.0 }]);
    for (v, _) in f[0].cells().iter().take(20) {
        r.act(&[Command::SetVoxel { at: *v, mat: Mat::AIR }]);
    }
    let rest = f[0].cells()[31].0;
    if !r.sim.world().get(rest).is_air() {
        r.act(&[Command::Use { at: rest }]);
        assert!(!r.sim.fixtures()[0].open);
    }
}

#[test]
fn sim_jars_chain_and_push() {
    let mut r = flat(|_, _| {});
    r.act(&[Command::Teleport { feet: Vec3::new(20.0, 8.0, 32.0) }]);
    r.act(&[Command::Teleport { feet: Vec3::new(30.0, 8.0, 32.0) }, Command::UseItem { item: JAR.into(), at: Some(Vec3::new(38.0, 8.0, 32.0)) }]);
    r.wait(1.0);
    r.act(&[Command::UseItem { item: JAR.into(), at: Some(Vec3::new(40.0, 8.0, 32.0)) }]);
    assert!(r.wait_for(2.0, |r| r.saw(|e| matches!(e, Event::Blast { .. }))));
    let first = r.sim.steps();
    assert!(r.wait_for(1.0, |r| r.events.iter().filter(|e| matches!(e, Event::Blast { .. })).count() == 2));
    let between = r.sim.steps() - first;
    assert!((8..=13).contains(&between), "0.15 seconds later, not {between} steps");
    // A thrown jar flies, bounces and comes to rest on the ground.
    r.act(&[Command::Look { dir: Vec3::new(-1.0, 0.2, 0.0) }, Command::UseItem { item: JAR.into(), at: None }]);
    r.wait(2.3);
    let jar = r.sim.items()[0].clone();
    assert!(jar.pos.x < 24.0 && (jar.pos.y - 8.0).abs() < 0.4, "{jar:?}");
    // The player next to a blast is knocked over, and nobody dies.
    let near = r.sim.player().pos + Vec3::X * 1.5;
    r.act(&[Command::UseItem { item: JAR.into(), at: Some(near) }]);
    assert!(r.wait_for(3.0, |r| r.saw(|e| matches!(e, Event::Bonk { .. }))));
    assert!(r.sim.knocked_down());
    r.wait(1.1);
    assert!(!r.sim.knocked_down());
}

#[test]
fn sim_frost_jar_and_reload() {
    // The example mod inside the running game: its jar turns water to ice.
    let mut r = island(1);
    let pond = r.sim.landmarks().pond;
    r.act(&[Command::Teleport { feet: pond + Vec3::Y * 4.0 }]);
    r.stop();
    let ice = r.mat("ice");
    let before = count(r.sim.world(), ice);
    r.act(&[Command::UseItem { item: "frostwood:frost_jar".into(), at: Some(pond + Vec3::Y * 0.2) }]);
    r.wait(2.0);
    assert!(count(r.sim.world(), ice) > before + 200);
    // The mod is taken away while the game runs: nothing falls over, its jar is unknown.
    let hash = r.sim.world().hash();
    let core: Vec<_> = r.sim.packs().packs.iter().map(|p| p.id.clone()).collect();
    assert_eq!(core, ["core", "climates", "contraptions", "frostwood", "scripted_example"]);
    let mut packs = r.sim.packs().clone();
    packs.items.retain(|i| !i.key.starts_with("frostwood"));
    r.act(&[Command::UseItem { item: "frostwood:frost_jar".into(), at: Some(pond) }]);
    r.sim.reload_packs(packs);
    r.wait(2.0);
    assert!(r.sim.items().is_empty());
    assert_eq!(r.sim.world().hash(), hash);
}

#[test]
fn sim_save_round() {
    let mut r = island(1);
    assert!(r.fell_tower());
    r.wait_for(12.0, |r| matches!(r.sim.goal().heart, HeartState::Awake { .. }));
    // In the middle of the fall, with a fire, a jar and an open chest.
    let chest = r.sim.fixtures()[1].cells()[0].0;
    r.act(&[Command::Teleport { feet: voxel_center(chest) + Vec3::Y * 2.0 }, Command::Use { at: chest }]);
    let hut = r.sim.landmarks().hut;
    r.act(&[Command::UseItem { item: JAR.into(), at: Some(hut + Vec3::Y * 0.2) }]);
    let wood = r.sim.world().raycast_where(hut + Vec3::Y * 1.0, Vec3::Y, 8.0, |m| r.sim.mats().get(m).burn.is_some());
    r.act(&[Command::Ignite { target: Target::World(wood.unwrap().voxel) }]);
    assert!(r.wait_for(2.0, |r| r.sim.can_save()));
    let save = r.sim.to_save();
    assert!(!save.bodies.is_empty() && !save.burning.is_empty());
    let bytes = tp_save::encode(&save);
    assert!(bytes.len() < 1_000_000, "{} bytes", bytes.len());

    let back = Sim::from_save(tp_save::decode(&bytes).unwrap(), PackSet::builtin(), Caps::here()).unwrap();
    assert_eq!(back.world().hash(), r.sim.world().hash());
    assert_eq!(back.burning().len(), r.sim.burning().len());
    assert_eq!(back.bodies().len(), r.sim.bodies().len());
    assert_eq!(back.items(), r.sim.items());
    assert_eq!(back.beasts(), r.sim.beasts());
    assert_eq!(back.got(), r.sim.got());
    assert_eq!(back.fixtures(), r.sim.fixtures());
    assert_eq!(back.goal().toppled, r.sim.goal().toppled);
    assert!(matches!(back.goal().heart, HeartState::Awake { .. }));
    assert!(back.heart_place().unwrap().distance(r.sim.heart_place().unwrap()) < 0.01);
    // Save, load, save: the same again. Only the turn of a body is rounded in its last digit.
    let mut again = back.to_save();
    for (a, b) in again.bodies.iter_mut().zip(&save.bodies) {
        assert!(a.rot.angle_between(b.rot) < 0.002, "{} {}", a.rot, b.rot);
        a.rot = b.rot;
    }
    assert_eq!(again.bodies, save.bodies);
    assert_eq!(again.burning, save.burning);
    assert_eq!(again.sim_state, save.sim_state);
    assert_eq!(again.player, save.player);
    assert_eq!(again.look, save.look);
    assert_eq!((again.tick, again.fixtures_open.clone()), (save.tick, save.fixtures_open.clone()));
    let numbers = |s: &SaveData| s.bricks.iter().map(|b| b.0).collect::<Vec<_>>();
    assert_eq!(numbers(&again), numbers(&save));
    assert_eq!(again, save);

    // And the round can be finished in the loaded world.
    let mut r = Robot::with(back);
    r.wait_for(20.0, |r| r.sim.bodies().len() <= 1);
    assert!(r.take_heart());
    let brick = r.mat("brick");
    let top = r.build_tower(3, RAISE_HEIGHT + 0.4, brick);
    r.put_down(top, Vec3::NEG_X);
    assert!(r.ring_and_wait());
    assert!(r.sim.goal().raised, "{:?}", r.sim.goal());

    // Broken files give an error, not a crash.
    let mut wrong = save.clone();
    wrong.sim_state.truncate(5);
    assert!(Sim::from_save(wrong, PackSet::builtin(), Caps::here()).is_err());
    let mut wrong = save.clone();
    wrong.generator_version += 1;
    assert!(Sim::from_save(wrong, PackSet::builtin(), Caps::here()).is_err());
    let mut wrong = save;
    wrong.size = [7, 7, 7];
    assert!(Sim::from_save(wrong, PackSet::builtin(), Caps::here()).is_err());
}

#[test]
fn sim_water_keeps_its_amount() {
    // A stone that falls into a pool lifts the water; none of it is lost.
    let mut r = flat(|w, p| {
        let m = |n| tp_core::testkit::mat(&p.mats, n);
        w.fill_box(v(120, 20, 120), v(152, 40, 152), m("clay"));
        w.fill_box(v(124, 24, 124), v(148, 40, 148), Mat::AIR);
        w.fill_box(v(124, 24, 124), v(148, 30, 148), Mat::WATER);
    });
    r.act(&[Command::Teleport { feet: Vec3::new(34.0, 13.0, 34.0) }]);
    r.stop();
    let before = count(r.sim.world(), Mat::WATER);
    let stone = r.mat("stone");
    r.act(&[fill(v(33, 14, 33), v(34, 15, 34), stone)]);
    assert!(r.wait_for(15.0, |r| r.sim.calm() && r.saw(|e| matches!(e, Event::Landed { .. }))));
    assert!(r.saw(|e| matches!(e, Event::Splash { .. })));
    assert_eq!(count(r.sim.world(), Mat::WATER), before);
    // A bucket of water more, a bucket less.
    let top = v(136, 34, 130);
    r.act(&[Command::Pour { at: top }]);
    assert_eq!(count(r.sim.world(), Mat::WATER), before + 64);
    r.wait(3.0);
    let water = (24..40).rev().map(|y| v(126, y, 126)).find(|&v| r.sim.world().get(v) == Mat::WATER).unwrap();
    r.act(&[Command::Scoop { at: water }]);
    assert_eq!(count(r.sim.world(), Mat::WATER), before);
    assert_eq!(r.sim.mats().kind(Mat::WATER), MatKind::Liquid);
}

#[test]
fn sim_nobody_gets_lost() {
    let mut r = island(1);
    r.act(&[Command::Teleport { feet: Vec3::new(-5.0, -30.0, 5.0) }]);
    r.act(&[Command::Move { dir: Vec3::ZERO, run: false, jump: false, fly: false }]);
    r.wait(0.2);
    assert!(r.sim.player().pos.distance(r.sim.landmarks().player) < 1.0);
    r.act(&[Command::Move { dir: Vec3::new(-1.0, 0.0, 0.0), run: true, jump: false, fly: true }]);
    r.wait(10.0);
    assert!(r.sim.player().pos.x >= -12.01);
}

/// A float that came to rest on a pond is part of the world. It must not stay in the air when
/// somebody drains the pond.
#[test]
fn sim_floats_fall_when_the_water_goes() {
    let mut r = flat(|w, p| {
        let m = |n| tp_core::testkit::mat(&p.mats, n);
        w.fill_box(v(112, 32, 112), v(144, 52, 144), m("clay"));
        w.fill_box(v(116, 32, 116), v(140, 52, 140), Mat::AIR);
        w.fill_box(v(116, 32, 116), v(140, 44, 140), Mat::WATER);
    });
    r.act(&[Command::Teleport { feet: Vec3::new(32.0, 14.5, 24.0) }]);
    r.stop();
    let planks = r.mat("planks");
    r.act(&[fill(v(31, 13, 31), v(33, 13, 32), planks)]);
    assert!(r.wait_for(30.0, |r| r.sim.calm() && r.saw(|e| matches!(e, Event::Landed { .. }))));
    let lowest = |r: &Robot| r.sim.world().filled().filter(|x| x.1 == planks).map(|x| x.0.y).min();
    assert!(lowest(&r).unwrap() > 36, "it swims");
    r.wait(5.0);
    assert!(r.sim.calm(), "and stays quiet");
    // Holes in the bank at the bottom.
    r.act(&[Command::Teleport { feet: Vec3::new(32.0, 9.0, 25.0) }]);
    r.stop();
    for x in [30, 31, 32, 33] {
        r.act(&[Command::Dig { target: Target::World(v(x * 4, 33, 113)), normal: IVec3::NEG_Z, tool: DigTool::Block }]);
    }
    // It follows the water down and lies on the ground, or on what is left of the water.
    let carried = |r: &Robot| {
        let w = r.sim.world();
        w.filled().filter(|x| x.1 == planks).any(|x| ![Mat::AIR, planks].contains(&w.get(x.0 - IVec3::Y)))
    };
    r.wait(30.0);
    let down = r.sim.bodies().is_empty() && carried(&r) && lowest(&r).is_some_and(|y| y <= 36);
    assert!(down, "the float hangs at layer {:?}", lowest(&r));
}

/// The same with the pond of the island and its lever, after saving and loading.
#[test]
fn sim_floats_are_saved() {
    let mut r = island(1);
    let marks = r.sim.landmarks().clone();
    let water: Vec<IVec3> = r.sim.world().filled().filter(|x| x.1 == Mat::WATER).map(|x| x.0).collect();
    let top = water.iter().map(|v| v.y).max().unwrap();
    let surface: Vec<Vec3> = water.iter().filter(|v| v.y == top).map(|v| voxel_center(*v)).collect();
    let middle = surface.iter().copied().sum::<Vec3>() / surface.len() as f32;
    r.act(&[Command::Teleport { feet: middle + Vec3::new(3.5, 4.0, 0.0) }]);
    r.stop();
    let red = r.mat("wool_red");
    r.act(&[block(voxel_at(middle + Vec3::Y * 2.0) / 4, red)]);
    assert!(r.wait_for(40.0, |r| r.sim.calm() && r.saw(|e| matches!(e, Event::Landed { mat, .. } if *mat == red))));
    let save = tp_save::decode(&tp_save::encode(&r.sim.to_save())).unwrap();
    let mut r = Robot::with(Sim::from_save(save, PackSet::builtin(), Caps::DESKTOP).unwrap());
    r.wait(2.0);
    let red = r.mat("wool_red");
    let high = |r: &Robot| r.sim.world().filled().filter(|x| x.1 == red).map(|x| x.0.y).max();
    let before = high(&r).unwrap();
    let lever = marks.fixtures.iter().position(|f| f.kind == tp_core::FixtureKind::Lever).unwrap();
    let handle = r.sim.world().filled().map(|x| x.0).find(|&v| r.sim.fixtures()[lever].owns(r.sim.world(), v)).unwrap();
    r.act(&[Command::Teleport { feet: voxel_center(handle) + Vec3::Y * 2.0 }]);
    r.stop();
    r.events.clear();
    r.act(&[Command::Use { at: handle }]);
    let fell = |r: &Robot| r.saw(|e| matches!(e, Event::Loose { mat, .. } if *mat == red));
    assert!(r.wait_for(90.0, fell), "it hangs");
    assert!(r.wait_for(90.0, |r| r.sim.calm()));
    assert!(high(&r).unwrap() < before);
}

/// Voxels that hang in the air: no way through solid voxels to the ground of the world, and
/// no water or sea next to their part.
fn hanging(s: &Sim) -> usize {
    let (w, t) = (s.world(), s.mats());
    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let size = w.size_voxels();
    let index = |v: IVec3| (v.x + size.x * (v.z + size.z * v.y)) as usize;
    let mut seen = vec![false; size.element_product() as usize];
    let mut part = |from: IVec3| {
        let (mut open, mut wet, mut n) = (vec![from], false, 0);
        if std::mem::replace(&mut seen[index(from)], true) {
            return 0;
        }
        while let Some(v) = open.pop() {
            n += 1;
            for v in sides.map(|s| v + s).into_iter().filter(|&v| w.contains(v)) {
                let m = w.get(v);
                wet |= t.is_liquid(m);
                if t.is_solid(m) && !std::mem::replace(&mut seen[index(v)], true) {
                    open.push(v);
                }
            }
        }
        if wet { 0 } else { n }
    };
    // The first part is the ground: bedrock covers the whole bottom.
    part(IVec3::ZERO);
    w.filled().filter(|x| t.is_solid(x.1)).map(|x| part(x.0)).sum()
}

/// After wild play everything lies on something, and no piece keeps its place in the list of
/// bodies for ever. `TP_SEEDS=40` plays more.
#[test]
fn sim_nothing_hangs_after_wild_play() {
    let seeds: u64 = std::env::var("TP_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    for n in 0..seeds {
        let mut r = island(20 + n);
        assert_eq!(hanging(&r.sim), 0, "new island {n}");
        for k in 0..900 {
            if k % 150 == 0 {
                let at = |i: u32| 12.0 + 40.0 * hash01(3, n * 100 + k, IVec3::ZERO, i);
                r.act(&[Command::Teleport { feet: Vec3::new(at(1), 24.0, at(2)) }]);
            }
            let c = wild(&r, 700_000 + n * 10_000 + k);
            r.act(&[c]);
        }
        r.act(&[Command::Drop]);
        // Fire goes on for minutes and drops new pieces all the time, so only quiet moments count.
        // An awake Heart stays a body on purpose.
        let quiet = |r: &Robot| {
            let hearts = matches!(r.sim.goal().heart, HeartState::Awake { .. }) as usize;
            r.sim.stats().bodies == hearts && r.sim.can_save()
        };
        assert!(r.wait_for(300.0, quiet), "player {n}: {:?}", r.sim.stats());
        assert_eq!(hanging(&r.sim), 0, "player {n}");
    }
}
