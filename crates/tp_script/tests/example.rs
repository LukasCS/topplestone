//! The example mod `packs/scripted_example`, played in the practice world.

mod common;

use common::*;
use glam::{IVec3, Vec3};
use std::collections::{HashSet, VecDeque};
use tp_script::practice::{Ground, Practice};
use tp_script::*;

const PACK: &str = "scripted_example";

fn bean(at: Vec3, down: Vec3) -> Event {
    Event::ItemUsed { item: format!("{PACK}:bean"), at, dir: down }
}

/// Lets one beanstalk grow at this direction from the middle of the world.
fn grown(ground: Ground, dir: Vec3) -> (ScriptHost, Practice, Vec3) {
    let mut w = world(ground);
    let mut h = browser_host(PACK, EXAMPLE);
    let at = surface(&w, dir);
    let down = w.down_at(at);
    let (_, said) = play(&mut h, &mut w, vec![bean(at, down)], 140);
    assert_eq!(said, []);
    assert_eq!(state(&h, PACK), ScriptState::On);
    (h, w, at)
}

fn plants(w: &Practice) -> [usize; 3] {
    ["stalk", "leaf", "pod"].map(|m| w.count(&format!("{PACK}:{m}")))
}

/// Can the player walk from the ground to the top? He is 3 voxels wide, 8 high and climbs 2.
fn walks_up(w: &Practice, foot: IVec3, height: i32) -> bool {
    let solid = |v: IVec3| w.is_solid(w.get(v));
    let floor = |x: i32, z: i32, y: i32| {
        (-1..=1).any(|i| (-1..=1).any(|j| solid(IVec3::new(x + i, y - 1, z + j))))
    };
    let free = |x: i32, z: i32, y: i32| {
        (0..8).all(|k| (-1..=1).all(|i| (-1..=1).all(|j| !solid(IVec3::new(x + i, y + k, z + j)))))
    };
    let start = foot + IVec3::new(12, 0, 0);
    let mut seen = HashSet::from([start]);
    let mut open = VecDeque::from([start]);
    while let Some(p) = open.pop_front() {
        if p.y >= foot.y + height {
            return true;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (x, z) = (p.x + dx, p.z + dz);
            if (x - foot.x).abs() > 14 || (z - foot.z).abs() > 14 {
                continue;
            }
            // One step up needs room above the head at the old place too.
            for y in (p.y - 2..=p.y + 2).rev() {
                let room = y <= p.y || free(p.x, p.z, y);
                if room && floor(x, z, y) && free(x, z, y) {
                    let n = IVec3::new(x, y, z);
                    if seen.insert(n) {
                        open.push_back(n);
                    }
                    break;
                }
            }
        }
    }
    false
}

#[test]
fn example_grows_and_can_be_climbed() {
    let (h, w, at) = grown(Ground::Flat, Vec3::Y);
    let [stalk, leaf, pod] = plants(&w);
    println!("stalk {stalk}, leaf {leaf}, pod {pod}");
    assert!(stalk > 700 && leaf > 500 && pod > 60, "{stalk} {leaf} {pod}");
    let foot = (at / VOXEL_M).floor().as_ivec3() + IVec3::Y;
    let top = w.get(foot + IVec3::Y * 59);
    assert_eq!(w.mat_key(top), Some("scripted_example:stalk"), "60 layers high");
    assert!(w.get(foot + IVec3::Y * 60) == AIR);
    assert!(walks_up(&w, foot, 60), "the leaves are stairs up to the crown");
    assert_eq!(h.save().values["scripted_example:planted"], 1.0);
}

#[test]
fn example_can_be_climbed_wherever_the_leaves_begin() {
    // Another seed gives another start of the leaves.
    for seed in 0..12 {
        let mut w = world(Ground::Flat);
        let mut h = browser_host(PACK, EXAMPLE);
        h.start_world(seed, None);
        let at = surface(&w, Vec3::Y);
        play(&mut h, &mut w, vec![bean(at, Vec3::NEG_Y)], 140);
        let foot = (at / VOXEL_M).floor().as_ivec3() + IVec3::Y;
        assert!(walks_up(&w, foot, 60), "seed {seed}");
    }
}

#[test]
fn example_grows_everywhere_on_a_round_world() {
    let whole: usize = plants(&grown(Ground::Flat, Vec3::Y).1).iter().sum();
    let places = [
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::X,
        Vec3::NEG_Z,
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 1.0),
        Vec3::new(0.3, -0.8, 0.5),
    ];
    for dir in places {
        let (_, w, at) = grown(Ground::Round, dir);
        let all: usize = plants(&w).iter().sum();
        println!("{dir}: {all} voxels, flat {whole}");
        assert!(all as f32 > whole as f32 * 0.9 && (all as f32) < whole as f32 * 1.1, "{dir}: {all}");
        // It stands along the local up: 14 m above the ground is still stalk.
        let up = -w.down_at(at);
        let high = w.mat_key(w.mat_at(at + up * 14.0));
        assert_eq!(high, Some("scripted_example:stalk"), "{dir}");
    }
}

#[test]
fn example_needs_ground_and_stops_when_cut() {
    let mut w = world(Ground::Flat);
    let mut h = browser_host(PACK, EXAMPLE);
    let at = surface(&w, Vec3::Y);
    // On stone nothing grows.
    let stone = w.mat_id("core:stone").unwrap();
    w.set((at / VOXEL_M).floor().as_ivec3(), stone);
    let (all, _) = play(&mut h, &mut w, vec![bean(at, Vec3::NEG_Y)], 10);
    assert!(matches!(&all[..], [ModAction { action: Action::ShowText { .. }, .. }]), "{all:?}");
    // Another item means nothing.
    let other = Event::ItemUsed { item: "core:blast_jar".into(), at, dir: Vec3::NEG_Y };
    assert!(play(&mut h, &mut w, vec![other], 10).0.is_empty());

    // Cut a growing stalk 1 m above the ground.
    let at = at + Vec3::X * 3.0;
    play(&mut h, &mut w, vec![bean(at, Vec3::NEG_Y)], 40);
    let foot = (at / VOXEL_M).floor().as_ivec3();
    let top = (1..80).find(|&y| w.get(foot + IVec3::Y * y) == AIR).unwrap();
    assert!((15..30).contains(&top), "{top} layers in two seconds");
    for v in 0..11 * 11 * 3 {
        let (x, z, y) = (v % 11 - 5, v / 11 % 11 - 5, v / 121);
        w.set(foot + IVec3::new(x, top - 3 + y, z), AIR);
    }
    let before = plants(&w);
    play(&mut h, &mut w, vec![], 60);
    assert_eq!(plants(&w), before, "it does not grow on");
    assert_eq!(state(&h, PACK), ScriptState::On);
}

#[test]
fn example_does_not_eat_buildings() {
    let mut w = world(Ground::Flat);
    let mut h = browser_host(PACK, EXAMPLE);
    let at = surface(&w, Vec3::Y);
    let foot = (at / VOXEL_M).floor().as_ivec3();
    let brick = w.mat_id("core:brick").unwrap();
    // A wall beside the stalk, and a roof 5 m above.
    for a in -10..=10 {
        for b in 1..=21 {
            w.set(foot + IVec3::new(4, b, a), brick);
            w.set(foot + IVec3::new(a, 20, b - 11), brick);
        }
    }
    let bricks = w.count("core:brick");
    play(&mut h, &mut w, vec![bean(at, Vec3::NEG_Y)], 140);
    assert_eq!(w.count("core:brick"), bricks);
    assert!(plants(&w)[0] > 200);
    assert!((21..60).all(|y| w.get(foot + IVec3::Y * y) == AIR), "it stops under the roof");
}

#[test]
fn example_pods_glow_when_used() {
    let (mut h, mut w, at) = grown(Ground::Flat, Vec3::Y);
    let pod = w.mat_id("scripted_example:pod").unwrap();
    // Any pod of the stalk below the crown.
    let foot = (at / VOXEL_M).floor().as_ivec3();
    let place = (0..17 * 17 * 50)
        .map(|i| foot + IVec3::new(i % 17 - 8, 1 + i / 289, i / 17 % 17 - 8))
        .find(|&v| w.get(v) == pod)
        .unwrap();
    let at = (place.as_vec3() + 0.5) * VOXEL_M;
    let all = plants(&w)[2];
    let mut press = |w: &mut Practice| {
        let mat = w.mat_at(at);
        play(&mut h, w, vec![Event::VoxelUsed { at, normal: Vec3::Y, mat }], 1);
        w.count("scripted_example:glow_pod")
    };
    let glowing = press(&mut w);
    assert!(glowing > 5 && glowing < all, "{glowing} of {all}");
    assert_eq!(press(&mut w), 0);
    assert_eq!(plants(&w)[2], all);
}

#[test]
fn example_sprouts_fireworks_and_noses() {
    for ground in [Ground::Flat, Ground::Round] {
        let (mut h, mut w, at) = grown(ground, Vec3::Y);
        let up = -w.down_at(at);
        let stalk = w.mat_id("scripted_example:stalk").unwrap();
        let before = plants(&w)[0];
        let piece = |n| PieceInfo { id: 9, at: at + up * 1.5, speed: -up * 9.0, voxels: n, mats: vec![(stalk, n)] };
        // A small piece does nothing.
        play(&mut h, &mut w, vec![Event::PieceLanded { piece: piece(20), energy: 1e3 }], 2);
        assert_eq!(plants(&w)[0], before);
        play(&mut h, &mut w, vec![Event::PieceLanded { piece: piece(900), energy: 1e6 }], 2);
        let sprouts = plants(&w)[0] - before;
        assert!((9..=36).contains(&sprouts), "{ground:?}: {sprouts} new stalk voxels");

        // Six glowing pods fly and land again.
        let raised = Event::HeartRaised { at: at + up * 16.0, height: 5.0 };
        let (all, _) = play(&mut h, &mut w, vec![raised], 120);
        let flying = all.iter().filter(|a| matches!(a.action, Action::SpawnPiece { .. })).count();
        assert_eq!(flying, 6);
        assert!(w.count("scripted_example:glow_pod") >= 24, "they lie on the ground");

        let creature = CreatureInfo { id: 3, kind: "core:tumbleback".into(), at: at + up };
        let near = || vec![Event::CreatureNear { creature: creature.clone(), distance: 4.0 }];
        let signs = |all: Vec<ModAction>| {
            all.iter().filter(|a| matches!(a.action, Action::ShowText { at: Some(_), .. })).count()
        };
        assert_eq!(signs(play(&mut h, &mut w, near(), 5).0), 1);
        assert_eq!(signs(play(&mut h, &mut w, near(), 5).0), 0, "not again at once");
        assert_eq!(state(&h, PACK), ScriptState::On);
    }
}

#[test]
fn example_survives_a_wild_day() {
    let mut w = world(Ground::Round);
    let mut h = browser_host(PACK, EXAMPLE);
    let mut events = Vec::new();
    let mut said: std::collections::BTreeMap<String, u32> = Default::default();
    for i in 0..6000_u32 {
        let a = i as f32;
        let dir = Vec3::new(a.sin(), (a * 0.7).cos(), (a * 1.3).sin() + 0.01);
        if i % 40 == 0 {
            let at = surface(&w, dir);
            events.push(bean(at, w.down_at(at)));
        }
        if i % 97 == 0 {
            events.push(Event::HeartRaised { at: w.middle() + dir * 10.0, height: 1.0 });
        }
        let wanted = h.tick(&w, 0.05, &events);
        for a in &wanted {
            if let Action::ShowText { text, .. } = &a.action {
                *said.entry(text.clone()).or_default() += 1;
            }
        }
        events = w.step(&wanted, 0.05);
    }
    assert_eq!(state(&h, PACK), ScriptState::On);
    let planted = h.save().values["scripted_example:planted"];
    // Every bean gets an answer: it grows, or it fell on something else than ground.
    let refused: u32 = said.values().sum();
    println!("{planted} planted of 150, {said:?}");
    assert_eq!(planted + f64::from(refused), 150.0, "{said:?}");
    assert!(planted > 50.0, "{planted}");
}

/// `script.wasm` must be made from the source that lies next to it.
#[test]
fn example_file_is_built_from_its_source() {
    let folder = packs().join(PACK).join("script");
    let build = std::fs::read_to_string(folder.join("build.ps1")).unwrap();
    let line = build.lines().find(|l| l.starts_with("rustc ")).unwrap();
    let out = std::env::temp_dir().join(format!("tp_script_{}.wasm", std::process::id()));
    let args = line.split_whitespace().skip(1);
    let args = args.map(|a| if a == "../script.wasm" { out.to_str().unwrap() } else { a });
    let done = std::process::Command::new("rustc").args(args).current_dir(&folder).output();
    match done {
        Ok(o) if o.status.success() => {
            assert!(o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
            let new = std::fs::read(&out).unwrap();
            std::fs::remove_file(&out).unwrap();
            assert!(new == EXAMPLE, "script.wasm is old: start build.ps1 again");
        }
        other => println!("not checked, because this computer cannot build it: {other:?}"),
    }
}

/// Nothing about the computer where it was built is inside of the file.
#[test]
fn example_file_is_clean() {
    let text = String::from_utf8_lossy(EXAMPLE).to_lowercase();
    for word in ["users", "gamedev", ":\\", "appdata"] {
        assert!(!text.contains(word), "{word}");
    }
    assert!(EXAMPLE.len() < 150_000);
}
