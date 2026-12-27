//! Tests of the island generator.

use glam::{IVec3, Vec3};
use std::collections::{HashSet, VecDeque};
use tp_core::{Brick, FixtureKind, Mat, MatKind, VOXEL_M, VoxelGrid, voxel_at, voxel_corner};
use tp_data::{PackFile, PackSet};
use tp_worldgen::{Landmarks, WorldSize, generate};

fn island(seed: u64, size: WorldSize) -> (PackSet, VoxelGrid, Landmarks) {
    let packs = PackSet::builtin();
    let (w, marks) = generate(seed, size, &packs);
    (packs, w, marks)
}

/// The packs that existed when the first saves were made.
fn first_packs() -> PackSet {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut files = Vec::new();
    let mut read = |dir: String| {
        for f in std::fs::read_dir(root.join(&dir)).unwrap().flatten() {
            let name = f.file_name().into_string().unwrap();
            if name.ends_with(".toml") {
                let text = std::fs::read_to_string(f.path()).unwrap();
                files.push(PackFile { path: format!("{dir}/{name}"), text });
            }
        }
    };
    for dir in ["core", "core/prefabs", "core/creatures", "frostwood", "frostwood/prefabs", "scripted_example"] {
        read(dir.into());
    }
    PackSet::from_files(&files, None)
}

#[test]
fn gen_same() {
    // Stored on desktop. When the generator changes on purpose, raise GENERATOR_VERSION
    // and put the new numbers here.
    assert_eq!(tp_worldgen::GENERATOR_VERSION, 1);
    let stored = [(WorldSize::Test, 3736989353730332293u64), (WorldSize::Small, 14908453718588193443), (WorldSize::Big, 13283039581867144918)];
    // The numbers of the materials are part of the hash, so it is taken with the packs of
    // that time. The packs that came later must not change the island.
    let old = first_packs();
    let mut got = Vec::new();
    for (size, _) in stored {
        let (first, marks_first) = generate(1, size, &old);
        got.push((size, first.hash()));
        let (packs, a, marks_a) = island(1, size);
        let names = |w: &VoxelGrid, p: &PackSet| -> Vec<(IVec3, String)> {
            w.filled().step_by(7).map(|(v, m)| (v, p.mats.get(m).key.clone())).collect()
        };
        assert_eq!(first.solid_count(), a.solid_count(), "{size:?}");
        if size != WorldSize::Big {
            assert!(names(&first, &old) == names(&a, &packs), "{size:?}");
        }
        assert_eq!(marks_first.stones, marks_a.stones);
        let (_, b, marks_b) = island(1, size);
        assert_eq!(a.hash(), b.hash(), "{size:?}");
        assert!(a == b && marks_a == marks_b, "{size:?}");
    }
    assert_eq!(got, stored);
    let (_, one, _) = island(1, WorldSize::Test);
    let (_, two, _) = island(2, WorldSize::Test);
    assert_ne!(one.hash(), two.hash(), "another seed, another island");
}

/// Why a new world could start to move by itself: the first voxel found for each rule.
fn restless(packs: &PackSet, w: &VoxelGrid) -> Vec<String> {
    let t = &packs.mats;
    let free = |v: IVec3| matches!(t.kind(w.get(v)), MatKind::Air | MatKind::Liquid | MatKind::Sea);
    let around = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
    let inside = |v: IVec3| w.contains(v);
    let mut out = Vec::new();
    let mut seen = [false; 3];
    for i in 0..w.brick_count() {
        let brick = w.brick(i);
        // A brick of one material that never moves needs no look at each voxel.
        let still = matches!(brick, Brick::Uniform(m) if !matches!(t.kind(*m), MatKind::Grain | MatKind::Liquid | MatKind::Sea));
        if still {
            continue;
        }
        let corner = w.brick_pos(i) * 8;
        let mats = brick.to_mats();
        for (n, &m) in mats.iter().enumerate() {
            let m = Mat(m);
            let v = corner + IVec3::new(n as i32 & 7, n as i32 >> 6, n as i32 >> 3 & 7);
            let (rule, moves) = match t.kind(m) {
                // Sand falls when the place below, or diagonally below, is free.
                MatKind::Grain => {
                    let below = v - IVec3::Y;
                    let slides = (-1..=1).any(|x| (-1..=1).any(|z| {
                        let d = below + IVec3::new(x, 0, z);
                        inside(d) && free(d)
                    }));
                    (0, slides)
                }
                // Water must be held on all sides.
                MatKind::Liquid => {
                    let open = |d: IVec3| inside(v + d) && w.get(v + d).is_air();
                    (1, open(IVec3::NEG_Y) || around.into_iter().any(open))
                }
                // The sea spreads into air at or below sea level.
                MatKind::Sea => {
                    let open = |d: IVec3| inside(v + d) && w.get(v + d).is_air();
                    (2, open(IVec3::NEG_Y) || around.into_iter().any(open))
                }
                _ => continue,
            };
            if moves && !seen[rule] {
                seen[rule] = true;
                out.push(format!("{} at {v} would move", t.get(m).key));
            }
        }
    }
    out
}

/// Solid voxels that are not joined to bedrock through faces (rule Cut).
fn floating(packs: &PackSet, w: &VoxelGrid) -> (usize, Option<IVec3>) {
    let t = &packs.mats;
    let s = w.size_voxels();
    let index = |v: IVec3| (v.x + s.x * (v.z + s.z * v.y)) as usize;
    let mut left: Vec<bool> = vec![false; (s.x * s.y * s.z) as usize];
    let mut todo = Vec::new();
    let mut solids = 0usize;
    for (v, m) in w.filled() {
        if t.is_solid(m) {
            left[index(v)] = true;
            solids += 1;
            if m == Mat::BEDROCK {
                todo.push(v);
            }
        }
    }
    for &v in &todo {
        left[index(v)] = false;
    }
    let mut reached = todo.len();
    while let Some(v) = todo.pop() {
        for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
            let n = v + d;
            if w.contains(n) && left[index(n)] {
                left[index(n)] = false;
                reached += 1;
                todo.push(n);
            }
        }
    }
    let first = left.iter().position(|&l| l).map(|i| {
        let i = i as i32;
        IVec3::new(i % s.x, i / (s.x * s.z), i / s.x % s.z)
    });
    (solids - reached, first)
}

/// Is this solid voxel joined to bedrock? Looks downward first, so it is quick.
fn held(packs: &PackSet, w: &VoxelGrid, from: IVec3) -> bool {
    let mut seen = HashSet::from([from]);
    let mut todo = vec![from];
    while let Some(v) = todo.pop() {
        if w.get(v) == Mat::BEDROCK {
            return true;
        }
        for d in [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::NEG_Y] {
            let n = v + d;
            if packs.mats.is_solid(w.get(n)) && seen.insert(n) {
                todo.push(n);
            }
        }
        assert!(seen.len() < 2_000_000, "the search from {from} does not reach bedrock");
    }
    false
}

#[test]
fn gen_quiet() {
    let cases = [(1, WorldSize::Test), (2, WorldSize::Test), (3, WorldSize::Test), (4, WorldSize::Test), (5, WorldSize::Test), (6, WorldSize::Test), (7, WorldSize::Test), (8, WorldSize::Test), (1, WorldSize::Small), (1, WorldSize::Big), (5, WorldSize::Big)];
    for (seed, size) in cases {
        let (packs, w, marks) = island(seed, size);
        assert_eq!(restless(&packs, &w), Vec::<String>::new(), "{size:?} seed {seed}");
        // Connectivity of the large world is checked for one seed only: it takes long.
        if size != WorldSize::Big || seed == 1 {
            let (n, first) = floating(&packs, &w);
            assert_eq!(n, 0, "{size:?} seed {seed}: floating voxels, first at {first:?} ({:?})", first.map(|v| w.get(v)));
        }
        assert_eq!(marks.stones.len(), 1);
    }
}

/// Can a walker (3 voxels wide, 8 high) stand with its middle column here?
fn stands(packs: &PackSet, w: &VoxelGrid, v: IVec3) -> bool {
    let t = &packs.mats;
    let mut held = false;
    for dz in -1..=1 {
        for dx in -1..=1 {
            held |= t.is_solid(w.get(v + IVec3::new(dx, -1, dz)));
            if (0..8).any(|y| t.is_solid(w.get(v + IVec3::new(dx, y, dz)))) {
                return false;
            }
        }
    }
    held
}

/// Every place that can be walked to, with steps of 0.5 m up and at most 1 m down.
fn walk(packs: &PackSet, w: &VoxelGrid, from: IVec3) -> HashSet<IVec3> {
    let start = (-2..6).map(|y| from + IVec3::Y * y).find(|&v| stands(packs, w, v));
    let start = start.unwrap_or_else(|| panic!("nobody can stand at {from}"));
    let mut seen = HashSet::from([start]);
    let mut todo = VecDeque::from([start]);
    while let Some(v) = todo.pop_front() {
        for d in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            // Highest first: a step up wins over walking into the riser.
            for dy in [2, 1, 0, -1, -2, -3, -4] {
                let n = v + d + IVec3::Y * dy;
                if !w.contains(n) || !stands(packs, w, n) {
                    continue;
                }
                if seen.insert(n) {
                    todo.push_back(n);
                }
                break;
            }
        }
    }
    seen
}

fn near(places: &HashSet<IVec3>, goal: IVec3, within: i32) -> bool {
    places.iter().any(|&p| (p - goal).abs().max_element() <= within)
}

#[test]
fn gen_walk() {
    for (seed, size) in [(1, WorldSize::Big), (2, WorldSize::Small), (3, WorldSize::Small), (1, WorldSize::Test), (6, WorldSize::Test)] {
        let (packs, w, marks) = island(seed, size);
        let places = walk(&packs, &w, voxel_at(marks.player + Vec3::Y * 0.1));
        let stone = marks.stones[0];
        let tell = |what: &str| format!("{size:?} seed {seed}: cannot walk {what}");
        // Up the stairs onto the roof of the Topplestone.
        let roof = IVec3::new((stone.min.x + stone.max.x) / 2, stone.heart.y - 4, (stone.min.z + stone.max.z) / 2);
        assert!(places.iter().any(|p| (p.y - roof.y).abs() <= 1 && (*p - roof).abs().max_element() <= 8), "{}", tell("onto the roof"));
        assert!(near(&places, voxel_at(marks.cave), 4), "{}", tell("into the cave"));
        assert!(near(&places, voxel_at(marks.bell - Vec3::Y * 1.7), 8), "{}", tell("to the bell"));
        assert!(near(&places, voxel_at(marks.beach), 4), "{}", tell("to the beach"));
        let lever = marks.fixtures[3].shut_cells[0].0;
        assert!(near(&places, lever, 8), "{}", tell("to the lever"));
        let door = marks.fixtures[0].shut_cells[0].0;
        assert!(near(&places, door, 6), "{}", tell("to the hut door"));
    }
}

#[test]
fn gen_landmarks() {
    for (seed, size) in [(1, WorldSize::Big), (9, WorldSize::Big), (1, WorldSize::Small), (4, WorldSize::Small), (1, WorldSize::Test), (2, WorldSize::Test), (5, WorldSize::Test)] {
        let (packs, w, marks) = island(seed, size);
        let what = format!("{size:?} seed {seed}");
        let stone = marks.stones[0];
        let t = &packs.mats;
        let top_m = w.size_voxels().as_vec3() * VOXEL_M;
        for p in [marks.player, marks.hearth, marks.bell, marks.beach, marks.hut, marks.pond, marks.cave] {
            assert!(p.cmpge(Vec3::ZERO).all() && p.cmple(top_m).all(), "{what}: {p}");
        }

        // The Topplestone.
        let old = t.find("core:old_stone").unwrap();
        let mut voxels = 0;
        let mut heart = 0;
        for y in stone.min.y..stone.max.y {
            for z in stone.min.z..stone.max.z {
                for x in stone.min.x..stone.max.x {
                    let m = w.get(IVec3::new(x, y, z));
                    voxels += !m.is_air() as u32;
                    heart += (m == Mat::HEART) as u32;
                }
            }
        }
        assert!(voxels > 24_000 && voxels < 32_768, "{what}: {voxels} voxels in the tower");
        assert_eq!(stone.max - stone.min, IVec3::new(20, 102, 20), "{what}");
        assert_eq!(heart, 8, "{what}");
        assert_eq!(w.get(stone.heart), Mat::HEART, "{what}");
        assert_eq!(w.get(stone.min), old, "{what}");
        assert!(stone.min.y <= 128, "{what}: the foot is at 32 m or lower");
        assert!(stone.max.y < w.size_voxels().y - 24, "{what}: room above the tower");

        // Distances of the design.
        let foot = (voxel_corner(stone.min) + voxel_corner(stone.max)) * 0.5;
        let apart = (foot - marks.hearth).with_y(0.0).length();
        let least = match size {
            WorldSize::Big => 60.0,
            WorldSize::Small => 45.0,
            WorldSize::Test => 24.0,
        };
        assert!(apart >= least, "{what}: Hearth and Topplestone only {apart} m apart");
        assert!((marks.bell - marks.hearth).with_y(0.0).length() < marks.hearth_radius, "{what}");

        // The player starts on the ground, free, looking at the tower.
        let feet = voxel_at(marks.player + Vec3::Y * 0.1);
        assert!(stands(&packs, &w, feet) && !stands(&packs, &w, feet - IVec3::Y), "{what}: start {feet}");
        let eye = marks.player + Vec3::Y * 1.62;
        let hit = w.raycast(t, eye, marks.player_look - eye, 200.0).expect("something to look at");
        assert!((hit.voxel.cmpge(stone.min - 1) & hit.voxel.cmple(stone.max)).all(), "{what}: the view to the tower is blocked by {} at {}", t.get(hit.mat).key, hit.voxel);

        // The bell is copper (its middle is hollow), the beach is sand above the sea.
        let copper = t.find("core:copper").unwrap();
        let b = voxel_at(marks.bell);
        assert!((-3..=3).any(|d| w.get(b + IVec3::X * d) == copper), "{what}: no bell at {b}");
        let beach = voxel_at(marks.beach);
        assert_eq!(w.get(beach - IVec3::Y), t.find("core:sand").unwrap(), "{what}");
        assert!(beach.y >= 64 && w.get(beach).is_air(), "{what}");
        assert_eq!(w.get(voxel_at(marks.pond - Vec3::Y * 0.1)), Mat::WATER, "{what}");
        assert!(w.get(voxel_at(marks.cave + Vec3::Y * 0.5)).is_air(), "{what}");

        // Creatures stand on grass or ground, one of them near the tower.
        let want = match size {
            WorldSize::Big => 6,
            WorldSize::Small => 3,
            WorldSize::Test => 2,
        };
        assert_eq!(marks.creatures.len(), want, "{what}");
        for (name, p) in &marks.creatures {
            assert!(packs.creature(name).is_some(), "{what}: {name}");
            let v = voxel_at(*p + Vec3::Y * 0.1);
            assert!(t.is_solid(w.get(v - IVec3::Y)), "{what}: a creature hovers at {v}");
            assert!((0..5).all(|y| w.get(v + IVec3::Y * y).is_air()), "{what}: a creature is stuck at {v}");
        }
        let nearest = marks.creatures.iter().map(|(_, p)| (*p - foot).with_y(0.0).length()).fold(f32::MAX, f32::min);
        assert!(nearest < 16.0, "{what}: the nearest creature is {nearest} m from the tower");
    }
}

#[test]
fn gen_fixtures() {
    for (seed, size) in [(1, WorldSize::Big), (2, WorldSize::Small), (3, WorldSize::Test), (7, WorldSize::Test)] {
        let (packs, mut w, marks) = island(seed, size);
        let kinds: Vec<FixtureKind> = marks.fixtures.iter().map(|f| f.kind).collect();
        use FixtureKind::{Chest, Door, Lever};
        assert_eq!(kinds, [Door, Chest, Door, Lever, Chest]);
        assert_eq!(marks.fixtures[3].links, [2], "the lever lifts the gate");
        // One of everything that can be thrown, from all packs.
        assert_eq!(marks.fixtures[1].gives, ["core:blast_jar", "frostwood:frost_jar", "scripted_example:bean"]);
        assert_eq!(marks.fixtures[4].gives, ["core:blast_jar"]);
        let before = w.hash();
        for (i, f) in marks.fixtures.iter().enumerate() {
            assert!(f.works(&w) && !f.open, "fixture {i}");
            assert!(f.shut_cells.iter().all(|&(v, m)| w.get(v) == m), "fixture {i} is complete");
            let mut f = f.clone();
            let plan = f.plan_use(&w).unwrap_or_else(|| panic!("{size:?}: fixture {i} is stuck"));
            assert!(!plan.is_empty());
            for c in &plan {
                w.set(c.at, c.new);
            }
            f.open = true;
            assert!(f.open_cells.iter().all(|&(v, m)| w.get(v) == m), "fixture {i} is open");
            // Opening leaves nothing in the air: not the moved part, not what was beside it.
            for &(v, _) in f.open_cells.iter().chain(&f.shut_cells) {
                for d in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                    if packs.mats.is_solid(w.get(v + d)) {
                        assert!(held(&packs, &w, v + d), "fixture {i}: {} is in the air", v + d);
                    }
                }
            }
            if i == 2 {
                // Water now has a way out, toward the stream.
                assert!(restless(&packs, &w).iter().any(|r| r.contains("water")));
            }
            for c in f.plan_use(&w).expect("shut again") {
                w.set(c.at, c.new);
            }
            assert_eq!(w.hash(), before, "fixture {i} shuts exactly");
        }
    }
}

#[test]
fn gen_traps_and_plants() {
    let (packs, mut w, marks) = island(1, WorldSize::Big);
    let t = &packs.mats;
    let id = |k: &str| t.find(k).unwrap();

    // The sand pocket above the cave: break the clay skin and the sand is free to fall.
    let room = voxel_at(marks.cave + Vec3::Y * 0.1);
    let up = (0..40).find(|&y| w.get(room + IVec3::Y * y) == id("core:clay")).expect("a clay ceiling");
    assert_eq!(w.get(room + IVec3::Y * (up + 2)), id("core:sand"));
    assert!(restless(&packs, &w).is_empty());
    w.fill_box(room + IVec3::new(-2, up, -2), room + IVec3::new(2, up + 2, 2), Mat::AIR);
    assert!(restless(&packs, &w).iter().any(|r| r.contains("sand")));

    // Plants: oaks everywhere, frost pines only high up.
    let mut logs = 0u32;
    let mut pines = 0u32;
    let mut lowest_pine = i32::MAX;
    for (v, m) in w.filled() {
        logs += (m == id("core:oak_log")) as u32;
        if m == id("frostwood:frost_log") {
            pines += 1;
            lowest_pine = lowest_pine.min(v.y);
        }
    }
    assert!(logs > 20_000, "{logs} voxels of oak");
    assert!(pines >= 640 * 8, "{pines} voxels of frost pine");
    assert!(lowest_pine >= 100, "a frost pine stands at layer {lowest_pine}");
    // Iron, in two seams.
    assert!(w.filled().filter(|&(_, m)| m == id("core:iron")).count() > 2_000);
}

#[test]
fn gen_without_packs() {
    // Only the base game: no frost, everything else as usual.
    let core: Vec<PackFile> = [
        ("core/pack.toml", include_str!("../../../packs/core/pack.toml")),
        ("core/materials.toml", include_str!("../../../packs/core/materials.toml")),
    ]
    .into_iter()
    .map(|(path, text)| PackFile { path: path.into(), text: text.into() })
    .collect();
    let packs = PackSet::from_files(&core, None);
    assert!(packs.problems.is_empty());
    let (_, marks) = generate(1, WorldSize::Test, &packs);
    assert_eq!(marks.fixtures.len(), 5);
    assert!(marks.fixtures[1].gives.is_empty());
    // No packs at all must not crash either.
    let (w, marks) = generate(1, WorldSize::Test, &PackSet::default());
    assert!(w.solid_count() > 0);
    assert_eq!(marks.stones.len(), 1);
}
