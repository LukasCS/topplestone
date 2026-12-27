//! The goal of design chapter 11, played by script through the same commands as a player.

mod common;
use common::*;
use tp_core::BlockShape;
use tp_core::glam::{IVec3, Vec3};
use tp_sim::scenes::Robot;
use tp_sim::{Command, DigTool, Event, HeartState, RAISE_HEIGHT, Target, WAKE_DROP};

/// Fells the tower and picks the Heart up.
fn with_heart(seed: u64) -> Robot {
    let mut r = island(seed);
    assert!(r.fell_tower(), "the tower falls");
    assert!(r.wait_for(12.0, |r| matches!(r.sim.goal().heart, HeartState::Awake { .. })), "{:?}", r.sim.goal());
    r.wait_for(20.0, |r| r.sim.bodies().len() <= 1);
    assert!(r.take_heart(), "{:?}", r.sim.goal());
    r
}

fn copper(r: &Robot) -> usize {
    let b = tp_core::voxel_at(r.sim.landmarks().bell);
    let m = r.mat("copper");
    (0..4096)
        .map(|n| b + IVec3::new(n % 16, n / 256, n / 16 % 16) - 8)
        .filter(|&v| r.sim.world().get(v) == m)
        .count()
}

#[test]
fn goal_round() {
    let mut r = island(1);
    let first = r.sim.heart_place().unwrap();
    let bell = copper(&r);
    assert_eq!(r.play_round(), Ok(()), "{:?}", r.sim.goal());
    let g = *r.sim.goal();
    assert!(g.raised && g.best_height >= RAISE_HEIGHT && g.toppled > 20_000, "{g:?}");
    let awake = r.events.iter().find_map(|e| match e {
        Event::HeartAwake { at } => Some(*at),
        _ => None,
    });
    let drop = first.y - awake.unwrap().y;
    assert!((WAKE_DROP..WAKE_DROP + 2.0).contains(&drop), "it woke after {drop} m");
    assert!(r.saw(|e| matches!(e, Event::QuakeEnd { held: true })));
    assert!(r.saw(|e| matches!(e, Event::HeartRaised { height, .. } if *height >= RAISE_HEIGHT)));
    assert_eq!(copper(&r), bell, "the bell survives the quake");

    // The land wakes: a wave runs out and flowers come up.
    let red = count(r.sim.world(), r.mat("wool_yellow"));
    r.wait(4.0);
    assert!(r.sim.wave().unwrap().1 > 60.0);
    assert!(count(r.sim.world(), r.mat("wool_yellow")) > red + 3, "flowers");
    // And the game goes on: digging still works.
    let feet = r.sim.player().pos;
    let at = r.sim.world().raycast(r.sim.mats(), feet, Vec3::NEG_Y, 10.0).unwrap().voxel;
    r.act(&[Command::Dig { target: Target::World(at), normal: IVec3::Y, tool: DigTool::Chisel }]);
    assert!(r.sim.world().get(at).is_air());
}

#[test]
fn goal_fail() {
    let mut r = with_heart(2);
    let brick = r.mat("brick");
    let stone = r.mat("stone");
    // A post with an arm of 5 blocks to one side, and the Heart at its end. Stone reaches 6
    // blocks, but only 4 while the ground shakes.
    let top = r.build_tower(1, RAISE_HEIGHT + 0.4, brick);
    let first = IVec3::new(top.x.floor() as i32 + 1, top.y as i32 - 1, top.z.floor() as i32);
    let arm = Command::Fill { min: first, max: first + IVec3::X * 4, shape: BlockShape::Cube, turn: 0, mat: stone };
    r.act(&[arm]);
    let end = top + Vec3::X * 5.0;
    // From the free side of the arm.
    r.put_down(end, Vec3::Z);
    r.wait(1.0);
    assert!(r.sim.goal().heart_height >= RAISE_HEIGHT, "it lies on the arm: {:?}", r.sim.goal());
    assert!(r.ring_and_wait());
    assert!(r.saw(|e| matches!(e, Event::QuakeEnd { held: false })));
    assert!(!r.sim.goal().raised && r.sim.goal().heart_height < 3.0, "{:?}", r.sim.goal());

    // The round goes on: the same Heart on a better tower.
    r.wait_for(20.0, |r| r.sim.bodies().len() <= 1);
    assert!(r.take_heart(), "{:?}", r.sim.goal());
    let side = r.sim.landmarks().hearth;
    let lo = tp_core::voxel_at(side + Vec3::new(0.0, 0.1, -6.0)) / 4;
    let hi = IVec3::new(lo.x + 2, (side.y + RAISE_HEIGHT + 0.4).ceil() as i32 - 1, lo.z + 2);
    r.fly(side + Vec3::new(-5.0, 6.0, -5.0));
    r.act(&[Command::Fill { min: lo, max: hi, shape: BlockShape::Cube, turn: 0, mat: brick }]);
    r.put_down(Vec3::new(lo.x as f32 + 1.5, hi.y as f32 + 1.0, lo.z as f32 + 1.5), Vec3::NEG_X);
    assert!(r.ring_and_wait());
    assert!(r.sim.goal().raised, "{:?}", r.sim.goal());
}

#[test]
fn goal_heart_asleep() {
    // Nobody can carry a sleeping Heart, and it rings when it is hit.
    let mut r = island(3);
    let HeartState::Asleep { at } = r.sim.goal().heart else { panic!() };
    r.act(&[Command::Teleport { feet: tp_core::voxel_center(at) + Vec3::new(-1.6, -0.6, 0.0) }]);
    r.stop();
    let heart = r.sim.heart_place().unwrap();
    r.look_at(heart);
    r.act(&[Command::Grab]);
    assert_eq!(r.sim.held(), None);
    assert!(r.saw(|e| matches!(e, Event::Message(m) if m.contains("sleeps"))));
    for tool in [DigTool::Hand, DigTool::Pick, DigTool::Block, DigTool::Chisel] {
        r.act(&[Command::Dig { target: Target::World(at), normal: IVec3::NEG_X, tool }]);
        assert!(r.out.events.iter().any(|e| matches!(e, Event::HeartHit { .. })), "{tool:?}");
    }
    assert_eq!(count(r.sim.world(), tp_core::Mat::HEART), 8, "it does not break");

    // Digging away what it stands on lets it drop a little. It stays asleep, and whole.
    let cuts: Vec<Command> = (0..36)
        .map(|n| at + IVec3::new(n % 6 - 2, -2, n / 6 - 2))
        .map(|at| Command::SetVoxel { at, mat: tp_core::Mat::AIR })
        .collect();
    r.act(&cuts);
    assert!(r.wait_for(5.0, |r| matches!(r.sim.goal().heart, HeartState::Falling { .. })), "{:?}", r.sim.goal());
    assert!(r.wait_for(10.0, |r| matches!(r.sim.goal().heart, HeartState::Asleep { .. })), "{:?}", r.sim.goal());
    let HeartState::Asleep { at: now } = r.sim.goal().heart else { panic!() };
    assert!(now.y < at.y);
    assert_eq!(count(r.sim.world(), tp_core::Mat::HEART), 8);
    assert!(!r.saw(|e| matches!(e, Event::HeartAwake { .. })));
}

#[test]
fn goal_heart_comes_back_from_the_sea() {
    let mut r = with_heart(2);
    let m = r.sim.landmarks().clone();
    let out = (m.beach - m.hearth).with_y(0.0).normalize();
    // Out over the sea, then let go. It may have been there before, when the tower fell.
    r.events.clear();
    let mut p = m.beach + out * 6.0;
    p.y = 20.0;
    r.fly(p);
    r.act(&[Command::Drop]);
    assert!(r.wait_for(25.0, |r| r.saw(|e| matches!(e, Event::Message(t) if t.contains("washed up")))));
    let heart = r.sim.heart_place().unwrap();
    assert!(heart.distance(m.beach) < 3.5, "{heart} {}", m.beach);
    r.wait(12.0);
    let heart = r.sim.heart_place().unwrap();
    assert!(heart.distance(m.beach) < 4.0, "it stays there: {heart} {}", m.beach);
    assert!(r.take_heart());
}

#[test]
fn goal_bell_never_locks_the_game() {
    let mut r = island(4);
    let bell = r.sim.landmarks().bell;
    let whole = copper(&r);
    r.act(&[Command::RingBell]);
    assert!(r.sim.goal().quake_left.is_none(), "too far away");
    r.act(&[Command::Teleport { feet: bell + Vec3::new(2.0, 0.0, 2.0) }]);
    r.stop();
    // Without a Heart the bell still shakes the ground, to test a tower.
    r.act(&[Command::RingBell]);
    assert!(r.sim.goal().quake_left.is_some());
    assert!(r.wait_for(22.0, |r| r.saw(|e| matches!(e, Event::QuakeEnd { held: false }))));
    // Blown to pieces.
    r.act(&[Command::UseItem { item: "core:blast_jar".into(), at: Some(bell) }]);
    r.act(&[Command::UseItem { item: "core:blast_jar".into(), at: Some(bell) }]);
    r.wait(6.0);
    for v in 0..4096 {
        let v = tp_core::voxel_at(bell) + IVec3::new(v % 16, v / 256, v / 16 % 16) - 8;
        if r.sim.world().get(v) == r.mat("copper") {
            r.act(&[Command::Teleport { feet: bell + Vec3::new(2.0, 0.0, 2.0) }, Command::SetVoxel { at: v, mat: tp_core::Mat::AIR }]);
        }
    }
    assert_eq!(copper(&r), 0);
    r.act(&[Command::RingBell]);
    assert!(r.sim.goal().quake_left.is_none());
    assert_eq!(copper(&r), whole, "it grew back");
    r.wait(2.0);
    assert_eq!(copper(&r), whole, "and hangs");
    r.act(&[Command::Teleport { feet: bell + Vec3::new(2.0, 0.0, 2.0) }, Command::RingBell]);
    assert!(r.sim.goal().quake_left.is_some());
}

#[test]
fn goal_every_tower_falls() {
    // A notch of 60 % on the side of the Hearth must bring down the tower of every island. A
    // tower that lost its balance only by a hair once stood still and became ground again.
    let size = tp_sim::WorldSize::Small;
    for seed in 1..=8 {
        let mut r = Robot::new(tp_sim::SimConfig::island(seed, size), tp_sim::PackSet::builtin());
        assert!(r.fell_tower(), "seed {seed}");
        let awake = r.wait_for(12.0, |r| r.saw(|e| matches!(e, Event::HeartAwake { .. })));
        assert!(awake, "seed {seed}: {:?}", r.sim.goal());
    }
}

/// The Heart stays on the beach. It must not roll back into the sea and wash up for ever.
/// `TP_SEEDS=30` looks at more islands.
#[test]
fn goal_washed_up_heart_stays_on_the_beach() {
    let seeds: u64 = std::env::var("TP_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    use tp_sim::WorldSize;
    let mut islands: Vec<_> = (20..20 + seeds).map(|s| (s, WorldSize::Test)).collect();
    islands.extend([(1, WorldSize::Small), (2, WorldSize::Small), (1, WorldSize::Big)]);
    let all = islands.len();
    let (mut again, mut tried) = (Vec::new(), 0);
    for (seed, size) in islands {
        let mut r = Robot::new(tp_sim::SimConfig::island(seed, size), tp_sim::PackSet::builtin());
        assert!(r.fell_tower(), "{seed} {size:?}");
        r.wait_for(30.0, |r| matches!(r.sim.goal().heart, HeartState::Awake { .. }) && r.sim.bodies().len() <= 1);
        let m = r.sim.landmarks().clone();
        let out = (m.beach - m.hearth).with_y(0.0).normalize();
        let washed = |e: &Event| matches!(e, Event::Message(t) if t.contains("washed up"));
        assert!(r.take_heart(), "{seed} {size:?}: {:?}", r.sim.goal());
        r.fly((m.beach + out * 6.0).with_y(m.beach.y + 4.0));
        let over_the_sea = r.sim.player().pos.with_y(0.0).distance((m.beach + out * 6.0).with_y(0.0)) < 3.0;
        if r.sim.held().is_none() || !over_the_sea {
            continue; // Something on the way knocked it out of his hands or stopped him.
        }
        r.events.clear();
        r.act(&[Command::Drop]);
        assert!(
            r.wait_for(25.0, |r| r.saw(washed)),
            "{seed} {size:?}: {:?} {:?} beach {}, dropped at {} {:?}",
            r.sim.goal(),
            r.sim.heart_place(),
            m.beach,
            r.sim.player().pos,
            r.events
        );
        r.events.clear();
        r.wait(20.0);
        tried += 1;
        if r.saw(washed) {
            again.push((seed, size));
        }
        let heart = r.sim.heart_place().unwrap();
        assert!(heart.distance(m.beach) < 6.0, "{seed} {size:?}: {heart} {}", m.beach);
    }
    println!("the Heart was dropped into the sea on {tried} of {all} islands");
    assert!(tried * 10 >= all * 9, "only {tried} of {all}");
    assert!(again.is_empty(), "of {tried} islands the Heart went back into the sea on {again:?}");
}
