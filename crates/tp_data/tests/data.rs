//! Tests of the pack reader.

use glam::{IVec3, Vec3};
use proptest::prelude::*;
use std::path::PathBuf;
use tp_core::{Mat, MatKind, NEVER_BREAKS, testkit};
use tp_data::{PackFile, PackSet, PartShape, Watcher};

fn packs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn file(path: &str, text: &str) -> PackFile {
    PackFile { path: path.into(), text: text.into() }
}

const PACK: &str = "id = \"bad\"\nname = \"Bad\"\nversion = \"1\"\ngame = \"0.1\"\n";

/// A tiny pack `base` with one material, plus the given files of pack `bad`.
fn with(files: &[(&str, &str)]) -> PackSet {
    let mut all = vec![
        file("base/pack.toml", "id = \"base\"\n"),
        file(
            "base/materials.toml",
            "[[material]]\nkey = \"mud\"\ncolor_a = \"#000000\"\ndensity = 10\ntoughness = 1\nreach = 1\n",
        ),
        file("bad/pack.toml", PACK),
    ];
    for &(path, text) in files {
        all.retain(|f| f.path != path);
        all.push(file(path, text));
    }
    PackSet::from_files(&all, None)
}

#[test]
fn data_core() {
    let set = PackSet::builtin();
    assert_eq!(set.problems, [], "the packs of the game have no mistakes");
    assert_eq!(set.packs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["core", "climates", "contraptions", "frostwood", "scripted_example"]);

    // Everything of design chapter 8, with the same values as the test materials.
    let test = testkit::materials();
    for (m, want) in test.iter() {
        let got = set.mats.get(m);
        assert_eq!(got.key, want.key, "material number {}", m.0);
        assert_eq!(
            (got.kind, got.density, got.toughness, got.reach, got.grip, got.see_through, got.glow > 0.0),
            // frostwood lets ice reach further.
            (want.kind, want.density, want.toughness, if want.key == "core:ice" { 8 } else { want.reach }, want.grip, want.see_through, want.glow > 0.0),
            "{}",
            want.key
        );
        assert_eq!(got.sound, want.sound, "{}", want.key);
        assert_eq!(got.burn.map(|b| (b.seconds, b.catch)), want.burn.map(|b| (b.seconds, b.catch)), "{}", want.key);
        assert_eq!(
            got.burn.map(|b| &set.mats.get(b.leaves).key),
            want.burn.map(|b| &test.get(b.leaves).key),
            "{}",
            want.key
        );
    }
    assert_eq!(set.mats.kind(set.mats.find("core:sand").unwrap()), MatKind::Grain);
    assert_eq!(set.mats.toughness(Mat::HEART), NEVER_BREAKS);

    let jar = set.item("core:blast_jar").unwrap();
    assert_eq!((jar.effect.radius, jar.effect.power, jar.fuse), (3.0, 100.0, 2.5));

    for key in ["core:oak", "core:oak_tall", "core:oak_small", "core:bush", "core:boulder"] {
        let (grid, anchor) = set.prefab(key).unwrap().build();
        assert!(grid.solid_count() > 20, "{key}");
        assert!(anchor.cmpge(IVec3::ZERO).all(), "{key}: {anchor}");
    }

    let beast = set.creature("core:tumbleback").unwrap();
    let names: Vec<&str> = beast.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["body", "head", "leg_fl", "leg_fr", "leg_bl", "leg_br"]);
    assert_eq!((beast.walk_speed, beast.charge_speed, beast.ram_radius_voxels, beast.ram_power), (1.0, 8.0, 3.0, 70.0));
    // Standing still, the parts reach the ground and no lower, and the whole is calf-sized.
    let mut lo = Vec3::MAX;
    let mut hi = Vec3::MIN;
    for part in &beast.parts {
        let (a, b) = part.grid.bounds().unwrap();
        let corner = part.joint - part.pivot;
        lo = lo.min(corner + a.as_vec3() * beast.voxel_m);
        hi = hi.max(corner + b.as_vec3() * beast.voxel_m);
    }
    assert!(lo.y.abs() < 1e-5, "feet at {}", lo.y);
    assert!((1.0..1.6).contains(&hi.y) && (1.5..2.3).contains(&(hi.z - lo.z)), "{lo} {hi}");
    assert!((lo.x + hi.x).abs() < 0.2, "about the same to both sides: {lo} {hi}");
}

#[test]
fn data_frostwood() {
    let set = PackSet::load_dir(&packs_dir(), None);
    assert_eq!(set.problems, []);
    let id = |k: &str| set.mats.find(k).unwrap_or_else(|| panic!("no {k}"));

    assert_eq!(set.mats.get(id("core:ice")).reach, 8, "the patch changes ice");
    assert_eq!(testkit::materials().get(testkit::mat(&testkit::materials(), "ice")).reach, 4);
    let log = set.mats.get(id("frostwood:frost_log"));
    assert_eq!((log.reach, log.density, log.burn.unwrap().leaves), (16, 650.0, id("core:charcoal")));
    assert_eq!(set.mats.get(id("frostwood:frost_needles")).glow, 0.15);

    let jar = set.item("frostwood:frost_jar").unwrap();
    assert!(jar.effect.puts_out_fire && !jar.effect.sets_fire);
    let ice = id("core:ice");
    assert_eq!(jar.effect.convert, [(Mat::WATER, ice), (Mat::SEA, ice)]);

    let pine = set.prefab("frostwood:frost_pine").unwrap();
    assert_eq!(pine.parts.len(), 2);
    assert_eq!(pine.parts[0].shape, PartShape::Box { min: IVec3::ZERO, size: IVec3::new(4, 40, 4) });
    let (grid, anchor) = pine.build();
    assert_eq!(anchor, IVec3::new(11, 0, 11));
    let trunk = grid.filled().filter(|&(_, m)| m == id("frostwood:frost_log")).count();
    assert_eq!(trunk, 4 * 40 * 4, "the needles do not replace the trunk");
    // The crown is the same on all four sides and becomes thinner upwards.
    let width = |y: i32| (0..40).filter(|&x| !grid.get(IVec3::new(x, y, anchor.z)).is_air()).count();
    assert!(width(14) >= 20 && width(30) < width(20), "{} {} {}", width(14), width(20), width(30));

    let scatter = set.scatter.iter().find(|s| s.prefab == "frostwood:frost_pine").unwrap();
    assert_eq!((scatter.per_hectare, scatter.min_height, scatter.min_gap), (6.0, 28.0, 5.0));
}

#[test]
fn data_builtin() {
    // What is compiled in is what lies in the folder.
    let disk = PackSet::load_dir(&packs_dir(), None);
    let built = PackSet::builtin();
    assert_eq!(disk.problems, built.problems);
    assert_eq!(disk.packs, built.packs);
    assert_eq!(disk.items, built.items);
    assert_eq!(disk.prefabs, built.prefabs);
    assert_eq!(disk.scatter, built.scatter);
    assert_eq!(disk.creatures, built.creatures);
    assert_eq!(disk.mats.len(), built.mats.len());
    for (m, d) in disk.mats.iter() {
        assert_eq!(d, built.mats.get(m));
    }
}

/// Exactly one problem, at this file and line, whose text contains `word`.
fn one(set: &PackSet, path: &str, line: u32, word: &str) {
    let shown: Vec<String> = set.problems.iter().map(|p| p.to_string()).collect();
    assert_eq!(set.problems.len(), 1, "{shown:?}");
    let p = &set.problems[0];
    assert_eq!((p.file.as_str(), p.line), (path, line), "{shown:?}");
    assert!(p.reason.contains(word), "{shown:?} does not contain {word}");
    assert!(set.mats.find("base:mud").is_some(), "the good pack still loads");
}

#[test]
fn data_errors() {
    let mats = "bad/materials.toml";
    let good = "[[material]]\nkey = \"ok\"\ncolor_a = \"#102030\"\ndensity = 100\ntoughness = 5\nreach = 2\n";

    // 1: not TOML at all
    let set = with(&[(mats, "[[material]]\nkey = \"x\ncolor_a = 1\n")]);
    one(&set, mats, 2, "TOML");

    // 2: a typing mistake in a key; the entry is skipped, the one after it is kept
    let text = format!("[[material]]\nkey = \"x\"\ntougness = 5\ncolor_a = \"#102030\"\ndensity = 1\ntoughness = 1\nreach = 1\n{good}");
    let set = with(&[(mats, &text)]);
    one(&set, mats, 3, "tougness");
    assert!(set.mats.find("bad:x").is_none() && set.mats.find("bad:ok").is_some());

    // 3: a text where a number belongs
    let set = with(&[(mats, "\n[[material]]\nkey = \"x\"\ncolor_a = \"#102030\"\ndensity = \"heavy\"\ntoughness = 1\nreach = 1\n")]);
    one(&set, mats, 5, "density");

    // 4: a number out of range
    let set = with(&[(mats, "[[material]]\nkey = \"x\"\ncolor_a = \"#102030\"\ndensity = 1\ntoughness = 99999999999\nreach = 1\n")]);
    one(&set, mats, 5, "toughness");

    // 5: something needed is not there
    let set = with(&[(mats, "# comment\n[[material]]\nkey = \"x\"\ncolor_a = \"#102030\"\ndensity = 1\ntoughness = 1\n")]);
    one(&set, mats, 2, "reach is missing");

    // 6: a colour that is none
    let set = with(&[(mats, "[[material]]\nkey = \"x\"\ncolor_a = \"#10203é\"\ndensity = 1\ntoughness = 1\nreach = 1\n")]);
    one(&set, mats, 3, "colour");

    // 7: a prefab with an unknown material
    let set = with(&[("bad/prefabs/p.toml", "[[box]]\nmin = [0, 0, 0]\nsize = [1, 1, 1]\nmat = \"stone\"\n")]);
    one(&set, "bad/prefabs/p.toml", 4, "bad:stone");
    assert!(set.prefabs.is_empty());

    // 8: a patch without a target that exists
    let set = with(&[(mats, "\n\n[[patch]]\ntarget = \"core:nothing\"\nreach = 2\n")]);
    one(&set, mats, 4, "core:nothing");

    // 9: a pack that needs one that is not there
    let set = with(&[("bad/pack.toml", "id = \"bad\"\nneeds = [\"gone\"]\n"), (mats, good)]);
    one(&set, "bad/pack.toml", 0, "gone");
    assert!(set.mats.find("bad:ok").is_none());

    // 10: a huge shape
    let set = with(&[("bad/prefabs/p.toml", "[[box]]\nmin = [0, 0, 0]\nsize = [1, 1000000, 1]\nmat = \"base:mud\"\n")]);
    one(&set, "bad/prefabs/p.toml", 3, "size");

    // more of the same kind
    let set = with(&[(mats, &format!("{good}{good}"))]);
    one(&set, mats, 8, "twice");
    let set = with(&[(mats, "[[materials]]\nkey = \"x\"\n")]);
    one(&set, mats, 1, "materials");
    let set = with(&[(mats, "[[patch]]\ntarget = \"core:bedrock\"\ntoughness = 1\n")]);
    one(&set, mats, 2, "colours");
    assert_eq!(set.mats.toughness(Mat::BEDROCK), NEVER_BREAKS);
    let set = with(&[("bad/items.toml", "[[item]]\nkey = \"j\"\nkind = \"thrown\"\nfuse = 1\n[item.effect]\nradius = 500\n")]);
    one(&set, "bad/items.toml", 6, "radius");
    let set = with(&[("bad/world.toml", "[[scatter]]\nprefab = \"gone\"\nper_hectare = 1\n")]);
    one(&set, "bad/world.toml", 2, "bad:gone");
    let set = with(&[("bad/creatures/c.toml", "key = \"c\"\nvoxel_m = 0.1\n")]);
    one(&set, "bad/creatures/c.toml", 1, "width");
    let set = with(&[("bad/material.toml", good)]);
    one(&set, "bad/material.toml", 0, "file name");
    let set = with(&[("bad/pack.toml", "id = \"Bad Pack\"\n")]);
    one(&set, "bad/pack.toml", 1, "Bad Pack");
    let empty = PackSet::load_dir(&packs_dir().join("no_such_folder"), None);
    assert_eq!(empty.problems.len(), 1);
}

#[test]
fn data_keep_numbers() {
    // A reload must not move materials, even when a new file defines them in another order.
    let first = PackSet::builtin();
    let mut reversed = testkit::materials();
    let extra = tp_core::MatDef::plain("other:thing");
    let thing = reversed.add(extra).unwrap();
    let again = PackSet::load_dir(&packs_dir(), Some(&reversed));
    assert_eq!(again.mats.find("other:thing"), Some(thing));
    for (m, d) in first.mats.iter().take(reversed.len() - 1) {
        assert_eq!(again.mats.find(&d.key), Some(m));
    }
    assert_eq!(again.mats.len(), first.mats.len() + 1);
}

#[test]
fn data_watch() {
    let dir = std::env::temp_dir().join(format!("tp_watch_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("p/prefabs")).unwrap();
    std::fs::write(dir.join("p/pack.toml"), "id = \"p\"\n").unwrap();
    let mut w = Watcher::new(&dir);
    assert!(!w.changed());
    std::fs::write(dir.join("p/prefabs/a.toml"), "x").unwrap();
    assert!(w.changed());
    assert!(!w.changed());
    std::fs::write(dir.join("p/pack.toml"), "id = \"p\"\nname = \"longer\"\n").unwrap();
    assert!(w.changed());
    std::fs::remove_dir_all(&dir).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    /// Damaged files never crash the reader.
    #[test]
    fn data_no_panic(which in 0usize..64, cut in 0usize..4000, put in "[\\[\\]=\"{},.#a-z0-9 \\n\\-é]{0,30}", drop in 0usize..200) {
        let mut files = disk_files();
        let i = which % files.len();
        let text = &mut files[i].text;
        let mut at = cut.min(text.len());
        while !text.is_char_boundary(at) { at -= 1; }
        let mut end = (at + drop).min(text.len());
        while !text.is_char_boundary(end) { end += 1; }
        text.replace_range(at..end, &put);
        let set = PackSet::from_files(&files, None);
        for p in &set.problems {
            prop_assert!(!p.reason.is_empty() && !p.file.is_empty());
        }
        for p in &set.prefabs {
            p.build();
        }
    }
}

/// The real packs as text.
fn disk_files() -> Vec<PackFile> {
    let mut out = Vec::new();
    let mut todo = vec![packs_dir()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "toml") {
                let rel = p.strip_prefix(packs_dir()).unwrap().to_string_lossy().replace('\\', "/");
                out.push(PackFile { path: rel, text: std::fs::read_to_string(&p).unwrap() });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
