//! Everything that `docs/MODDING.md` says must be true: its scripts are built and played, its
//! numbers are compared with the code. The tool `tp_mod` is used as the guide describes it.

mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use tp_script::practice::Ground;
use tp_script::*;

/// `docs/` is not part of the public source code. Without it these tests check nothing.
fn guide() -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let near = [path.join("../../docs/MODDING.md"), path.join("../../../../docs/MODDING.md")];
    let text = near.iter().find_map(|p| std::fs::read_to_string(p).ok());
    if text.is_none() {
        println!("not checked: docs/MODDING.md is not here");
    }
    text.map(|t| t.replace('\r', ""))
}

fn blocks(guide: &str, language: &str) -> Vec<String> {
    let start = format!("```{language}\n");
    guide.split(&start).skip(1).filter_map(|p| p.split("\n```").next()).map(String::from).collect()
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tp_script_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tool(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_tp_mod")).args(args).current_dir(dir).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text.into_owned())
}

/// Builds `script/script.rs` of a pack with the command in its `build.ps1`. `None`: this computer
/// has no WASM target.
fn build(pack: &Path) -> Option<Vec<u8>> {
    let ps1 = std::fs::read_to_string(pack.join("script/build.ps1")).unwrap();
    let line = ps1.lines().find(|l| l.starts_with("rustc ")).unwrap();
    let out = Command::new("rustc")
        .args(line.split_whitespace().skip(1))
        .current_dir(pack.join("script"))
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    if text.contains("may not be installed") {
        println!("not checked: {text}");
        return None;
    }
    assert!(out.status.success() && text.is_empty(), "{text}");
    Some(std::fs::read(pack.join("script.wasm")).unwrap())
}

/// The way of a stranger: new pack, build, try, then the script of the guide.
#[test]
fn guide_first_script() {
    let Some(guide) = guide() else { return };
    let dir = folder("first");
    let packs = dir.join("packs");
    std::fs::create_dir_all(packs.join("core")).unwrap();
    std::fs::copy(common::packs().join("core/pack.toml"), packs.join("core/pack.toml")).unwrap();
    std::fs::copy(common::packs().join("core/materials.toml"), packs.join("core/materials.toml")).unwrap();

    let (ok, text) = tool(&dir, &["new", "packs/my_mod"]);
    assert!(ok, "{text}");
    let (ok, text) = tool(&dir, &["new", "packs/my_mod"]);
    assert!(!ok && text.contains("exists already"), "{text}");
    let (ok, text) = tool(&dir, &["new", "packs/My Mod"]);
    assert!(!ok && text.contains("small letters"), "{text}");
    let (ok, text) = tool(&dir, &["try", "packs/my_mod"]);
    assert!(!ok && text.contains("build the script first"), "{text}");
    let pack = packs.join("my_mod");
    if build(&pack).is_none() {
        return;
    }
    let (ok, text) = tool(&dir, &["try", "packs/my_mod", "--seconds", "3", "--picture", "picture.png"]);
    assert!(ok && text.contains("my_mod shows: My mod is running."), "{text}");
    assert!(!text.contains(" 0 voxels changed"), "{text}");
    let png = std::fs::read(dir.join("picture.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    // The script of chapter 1.
    let scripts = blocks(&guide, "rust");
    assert_eq!(scripts.len(), 1);
    std::fs::write(pack.join("script/script.rs"), &scripts[0]).unwrap();
    let wasm = build(&pack).unwrap();
    for ground in [Ground::Flat, Ground::Round] {
        let mut w = world(ground);
        let mut h = host("my_mod", &wasm);
        let at = surface(&w, glam::Vec3::Y);
        let used = |at| Event::ItemUsed { item: "core:blast_jar".into(), at, dir: glam::Vec3::NEG_Y };
        let (all, said) = play(&mut h, &mut w, vec![used(at + glam::Vec3::Y * 3.0)], 3);
        assert_eq!((all.len(), said.len()), (3, 0), "{all:?} {said:?}");
        assert_eq!(w.count("core:lamp"), 8);
        assert!(w.log[0].contains("Tower number 1"));
    }

    // A mistake in the script: the player reads the line.
    let bad = scripts[0].replace("self.towers += 1;", "let list = [1, 2]; self.towers += list[self.towers as usize + 2];");
    std::fs::write(pack.join("script/script.rs"), bad).unwrap();
    let wasm = build(&pack).unwrap();
    let mut w = world(Ground::Flat);
    let mut h = host("my_mod", &wasm);
    let at = surface(&w, glam::Vec3::Y);
    let used = Event::ItemUsed { item: "core:blast_jar".into(), at, dir: glam::Vec3::NEG_Y };
    let (all, said) = play(&mut h, &mut w, vec![used], 3);
    assert!(all.is_empty());
    println!("{}", said[0].text);
    assert!(said[0].text.contains("script.rs line ") && said[0].text.contains("index out of bounds"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn guide_smallest_script() {
    let Some(guide) = guide() else { return };
    let scripts = blocks(&guide, "wat");
    assert_eq!(scripts.len(), 1);
    let mut h = host("hello", &wat::parse_str(&scripts[0]).unwrap());
    let w = world(Ground::Flat);
    let all = h.tick(&w, 0.05, &[]);
    let hello = Action::ShowText { text: "Hello".into(), seconds: 4.0, at: None };
    assert_eq!(all, [ModAction { pack: "hello".into(), action: hello }]);
    assert!(h.tick(&w, 0.05, &[]).is_empty());
}

#[test]
fn guide_numbers_are_the_real_ones() {
    let Some(guide) = guide() else { return };
    let (l, browser) = (Limits::desktop(), Limits::browser());
    fn thousands(n: u64) -> String {
        if n < 1000 { n.to_string() } else { format!("{},{:03}", thousands(n / 1000), n % 1000) }
    }
    for (row, value) in [
        ("| Work |", format!("{} work units, in the browser {}", thousands(l.fuel), thousands(browser.fuel))),
        ("| Memory |", format!("{} MB", l.memory_bytes >> 20)),
        ("| Voxels to read |", thousands(l.read_voxels.into())),
        ("| Voxels to write |", thousands(l.write_voxels.into())),
        ("| Actions of all kinds |", l.actions.to_string()),
        ("| Explosions and fires |", format!("{}, at most {} m", l.explosions, l.max_radius)),
        ("| New creatures |", l.creatures.to_string()),
        ("| New pieces and prefabs |", l.pieces.to_string()),
        ("| Sounds |", l.sounds.to_string()),
        ("| Texts |", format!("{}, with {} letters", l.texts, l.text_len)),
        ("| Saved values |", l.values.to_string()),
        ("| Size of `script.wasm` |", format!("{} MB", l.file_bytes >> 20)),
    ] {
        let line = guide.lines().find(|g| g.starts_with(row)).unwrap_or_else(|| panic!("no row {row}"));
        assert!(line[row.len()..].trim().starts_with(&value), "{line} should say {value}");
    }
    assert_eq!((l.start_fuel, l.full_speed_scripts, l.strikes, l.strike_window), (l.fuel * 10, 4, 3, 1200));
    assert_eq!(browser.start_fuel, browser.fuel * 10);
    // A script can really read as much as the guide says.
    for l in [&l, &browser] {
        assert!(u64::from(l.read_voxels) * l.voxel_cost + l.ask_cost < l.fuel);
    }
    // Every function of the kit is in the guide.
    let kit = std::fs::read_to_string(packs().join("scripted_example/script/topplestone.rs")).unwrap();
    let kit = kit.split("how it works inside").next().unwrap();
    for line in kit.lines().map(str::trim) {
        let name = line.strip_prefix("fn on_").map(|n| format!("on_{n}")).or_else(|| {
            kit.lines().any(|l| l == line).then(|| line.strip_prefix("pub fn ").map(String::from)).flatten()
        });
        let Some(name) = name else { continue };
        let name = name.split('(').next().unwrap().to_string();
        let small = ["dot", "cross", "length", "distance", "unit", "is_air", "point", "new", "get"];
        assert!(small.contains(&name.as_str()) || guide.contains(&name), "{name} is not in the guide");
    }
}

#[test]
fn guide_vox_import() {
    let dir = folder("vox");
    let pack = dir.join("my_mod");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("pack.toml"), "id = \"my_mod\"\n").unwrap();
    std::fs::create_dir_all(dir.join("core")).unwrap();
    std::fs::copy(common::packs().join("core/pack.toml"), dir.join("core/pack.toml")).unwrap();
    std::fs::copy(common::packs().join("core/materials.toml"), dir.join("core/materials.toml")).unwrap();
    // A small wall in two colours.
    let voxels: Vec<u8> = (0..60_u8).flat_map(|i| [i % 10, 0, i / 10, if i % 10 < 5 { 1 } else { 30 }]).collect();
    let int = |v: i32| v.to_le_bytes().to_vec();
    let part = |k: &str, own: Vec<u8>| [k.as_bytes().to_vec(), int(own.len() as i32), int(0), own].concat();
    let all = [
        part("SIZE", [10, 1, 6].map(int).concat()),
        part("XYZI", [int(60), voxels].concat()),
    ]
    .concat();
    let file = [b"VOX ".to_vec(), int(150), b"MAIN".to_vec(), int(0), int(all.len() as i32), all].concat();
    std::fs::write(dir.join("Garden Wall.vox"), file).unwrap();

    let (ok, text) = tool(&dir, &["vox", "Garden Wall.vox", "my_mod", "--colors", "12", "--picture", "wall.png"]);
    assert!(ok, "{text}");
    let read = |p: &str| std::fs::read_to_string(pack.join(p)).unwrap();
    assert_eq!(read("prefabs/garden_wall.toml").matches("[[box]]").count(), 2);
    assert_eq!(read("materials.toml").matches("[[material]]").count(), 2);
    assert!(dir.join("wall.png").is_file());
    // The second time nothing is written over.
    let (ok, text) = tool(&dir, &["vox", "Garden Wall.vox", "my_mod"]);
    assert!(!ok && text.contains("exists already"), "{text}");
    let (ok, text) = tool(&dir, &["vox", "Garden Wall.vox", "my_mod", "--core", "--name", "plain"]);
    assert!(ok, "{text}");
    assert!(read("prefabs/plain.toml").contains("mat = \"core:"), "{}", read("prefabs/plain.toml"));
    assert_eq!(read("materials.toml").matches("[[material]]").count(), 2);
    let (ok, text) = tool(&dir, &["vox", "nothing.vox", "my_mod"]);
    assert!(!ok && text.contains("nothing.vox"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
