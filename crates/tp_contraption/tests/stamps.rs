//! Stamps: copy, turn, mirror, build again, save as files of a pack and read them back.
mod common;
use common::{G, Lab, rigs};
use glam::{IVec3, Vec3};
use tp_contraption::*;
use tp_core::*;
use tp_data::{PackFile, PackSet};

fn m(x: i32) -> f32 {
    x as f32 * VOXEL_M
}

fn copy(l: &Lab) -> Stamp {
    let s = l.w.size_voxels();
    copy_box(l, IVec3::new(0, G, 0), s)
}

fn copy_box(l: &Lab, lo: IVec3, hi: IVec3) -> Stamp {
    l.m.copy(&l.w, &l.t, &l.bodies, lo, hi).expect("copied")
}

fn gate() -> (Lab, Stamp) {
    let mut l = Lab::new(IVec3::new(96, 64, 64));
    rigs::gate(&mut l, 30, 30);
    l.settled();
    let s = copy(&l);
    (l, s)
}

#[test]
fn four_turns_and_two_mirrors_change_nothing() {
    let (l, s) = gate();
    assert_eq!((s.parts.len(), s.wires.len()), (5, 2));
    let mut a = s.clone();
    a.turn();
    assert_ne!(a, s);
    assert_eq!(a.size, IVec3::new(s.size.z, s.size.y, s.size.x));
    a.turn();
    a.turn();
    a.turn();
    assert_eq!(a, s);
    a.mirror(l.m.defs());
    assert_ne!(a, s);
    a.mirror(l.m.defs());
    assert_eq!(a, s);
    let needs = s.needs();
    let all: u32 = needs.values().sum();
    assert_eq!(all as usize, s.cells.len());
    println!("{} voxels: {:?}", all, needs.iter().map(|(m, n)| (l.t.get(*m).key.clone(), n)).collect::<Vec<_>>());
}

#[test]
fn a_pasted_gate_works_in_all_eight_directions() {
    let (from, mut s) = gate();
    for way in 0..8 {
        let mut l = Lab::new(IVec3::new(96, 64, 96));
        let at = IVec3::new(48, G, 48);
        assert!(s.blocked(&l.w, &l.t, at).is_empty());
        let p = l.act(|m, site, _| m.paste(site, &s, at, false)).expect("fits");
        assert_eq!((p.parts.len(), p.voxels as usize), (5, s.cells.len()));
        l.settled();
        let before = l.w.hash();
        assert_eq!(copy(&l), s, "a copy of the copy is the same");
        let k = l.m.parts().find(|p| p.1.key.ends_with("switch")).unwrap().0;
        // The player stands where the switch is.
        let front = l.m.part(k).unwrap().out * 5.0;
        let eye = l.m.part(k).unwrap().at + front;
        l.use_it(k, eye, -front).expect("opens");
        l.run(3.0);
        assert_eq!(l.bodies.len(), 2);
        for b in l.bodies.ids().collect::<Vec<_>>() {
            let c = l.bodies.center(b);
            let side = (c - Vec3::new(m(48), c.y, m(48))).dot(front.normalize());
            assert!(side < -0.2, "way {way}: the wings go away from the player, {side}");
        }
        l.use_it(k, eye, -front).unwrap();
        l.run(4.0);
        assert_eq!((l.bodies.len(), l.w.hash()), (0, before), "way {way}");
        s.turn();
        if way == 3 {
            s.mirror(from.m.defs());
        }
    }
}

#[test]
fn a_moving_machine_is_copied_as_it_was_built() {
    let mut l = Lab::new(IVec3::new(128, 48, 128));
    let r = rigs::mine_cart(&mut l, 16, 16, 14, 8);
    l.settled();
    let still = copy(&l);
    l.use_it(r.bogies[0], Vec3::ZERO, Vec3::X).unwrap();
    l.run(3.0);
    let moving = copy(&l);
    assert_eq!(moving.cells, still.cells);
    assert_eq!(moving.parts, still.parts);

    let mut l = Lab::new(IVec3::new(192, 96, 192));
    let c = rigs::crane(&mut l, 90, 90);
    l.settled();
    let copy = |l: &Lab| copy_box(l, IVec3::new(70, G, 70), IVec3::new(190, 90, 190));
    let still = copy(&l);
    l.use_it(c.motor, Vec3::ZERO, Vec3::X).unwrap();
    l.use_it(c.winch, Vec3::ZERO, Vec3::X).unwrap();
    l.run(1.0);
    let moving = copy(&l);
    assert_eq!(moving.cells, still.cells);
    assert_eq!(moving.parts.len(), still.parts.len());
    for (a, b) in moving.parts.iter().zip(&still.parts) {
        assert_eq!((&a.key, &a.cells, a.out, a.axis), (&b.key, &b.cells, b.out, b.axis));
        assert!((a.at - b.at).length() < 0.01);
    }
    assert_eq!(moving.ropes.len(), 1);
}

#[test]
fn a_stamp_becomes_a_pack_that_the_game_reads() {
    let (l, s) = gate();
    // The folder for this test only. It is emptied by hand first, one known file after the other.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("stamp_packs");
    for f in ["prefabs/my_gate.toml", "machines/my_gate.machine", "pack.toml"] {
        let _ = std::fs::remove_file(dir.join("my_stamps").join(f));
    }
    let defs = l.m.defs();
    let files = s.save(&dir, "my_stamps", "my_gate", &l.t, defs, false).expect("saved");
    println!("{files:?}");
    assert_eq!(files.len(), 3);
    let again = s.save(&dir, "my_stamps", "my_gate", &l.t, defs, false);
    assert!(again.unwrap_err().0.contains("exists already"));
    s.save(&dir, "my_stamps", "my_gate", &l.t, defs, true).expect("replaced on request");
    assert!(s.save(&dir, "../evil", "x", &l.t, defs, true).is_err());
    assert!(s.save(&dir, "my_stamps", "../x", &l.t, defs, true).is_err());

    // The real pack reader of the game, together with the core pack.
    let mut packs: Vec<PackFile> = Vec::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/core");
    for (name, path) in [("core", root), ("my_stamps", dir.join("my_stamps")), ("contraptions", std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pack/contraptions"))] {
        for sub in ["", "prefabs", "creatures"] {
            let Ok(all) = std::fs::read_dir(path.join(sub)) else { continue };
            for f in all.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "toml")) {
                let file = f.file_name().to_string_lossy().to_string();
                let sub = if sub.is_empty() { file } else { format!("{sub}/{file}") };
                packs.push(PackFile { path: format!("{name}/{sub}"), text: std::fs::read_to_string(f.path()).unwrap() });
            }
        }
    }
    packs.sort_by(|a, b| a.path.cmp(&b.path));
    let set = PackSet::from_files(&packs, Some(&l.t));
    assert_eq!(set.problems, [], "the game reads all of it");
    let def = set.prefab("my_stamps:my_gate").expect("the stamp is a prefab");
    let text = std::fs::read_to_string(dir.join("my_stamps/machines/my_gate.machine")).unwrap();
    let (back, bad) = Stamp::read(def, Some(("my_gate.machine", &text)), defs);
    assert_eq!(bad, []);
    assert_eq!(back, s, "nothing got lost on the way");
}

#[test]
fn mistakes_in_a_machine_file_are_named_and_left_out() {
    let (l, s) = gate();
    let files = s.files("g", &l.t, l.m.defs()).unwrap();
    let set = PackSet::from_files(
        &[
            PackFile { path: "p/pack.toml".into(), text: "id = \"p\"\nname = \"p\"\nversion = \"1.0.0\"\ngame = \"0.1\"\nneeds = []\n".into() },
            PackFile { path: "p/prefabs/g.toml".into(), text: files[0].1.clone() },
        ],
        Some(&l.t),
    );
    let def = set.prefab("p:g").unwrap_or_else(|| panic!("{:?}", set.problems));
    let bad = |text: &str| {
        let (s, bad) = Stamp::read(def, Some(("g.machine", text)), l.m.defs());
        for b in &bad {
            println!("{b}");
        }
        (s, bad)
    };
    let good = &files[1].1;
    assert_eq!(bad(good).1, []);
    let (s2, b) = bad(&good.replacen("contraptions:strong_hinge", "contraptions:strong_hing", 1));
    assert_eq!((s2.parts.len(), b.len()), (4, 1), "one part less, the rest is there");
    assert!(b[0].line > 1 && b[0].reason.contains("strong_hing"));
    assert_eq!(bad(&good.replacen("out = [", "out = [7, ", 1)).1.len(), 1);
    assert_eq!(bad("this is no toml").1.len(), 1);
    assert_eq!(bad("[[rope]]\nfrom = [0, 0, 0]\nto = [900, 0, 0]\nfrom_at = [0, 0, 0]\nto_at = [0, 0, 0]\nlength = 4.0\n").1.len(), 1);
    assert_eq!(bad("[[rope]]\nfrom = [0, 0, 0]\nto = [3, 0, 0]\nfrom_at = [nan, 0, 0]\nto_at = [3, 0, 0]\nlength = nan\n").1.len(), 1);
    assert_eq!(bad("[[wire]]\nfrom = 0\nto = 99999\n").1.len(), 1);
    assert_eq!(bad("[[part]]\nkey = \"contraptions:hinge\"\nmin = [2147483647, 0, 0]\nsize = [8, 8, 8]\nout = [1, 0, 0]\naxis = [-2147483648, 1, 0]\n").1.len(), 1);
    // Cut off in the middle at every place: never a crash.
    for i in 0..good.len() {
        let _ = Stamp::read(def, Some(("g.machine", &good[..i])), l.m.defs());
    }
}

#[test]
fn a_stamp_is_refused_where_there_is_no_room() {
    let (_, s) = gate();
    let mut l = Lab::new(IVec3::new(96, 64, 96));
    l.fill([40, 0, 47], [3, 3, 3], "stone");
    let at = IVec3::new(48, G, 48);
    let before = l.w.hash();
    let r = l.act(|m, site, _| m.paste(site, &s, at, false));
    assert!(matches!(&r, Err(Refused::NoRoom(v)) if !v.is_empty()));
    assert_eq!((l.w.hash(), l.m.parts().count()), (before, 0), "nothing was changed");
    l.act(|m, site, _| m.paste(site, &s, at, true)).expect("replaces what is there");
    let r = l.act(|m, site, _| m.paste(site, &s, IVec3::new(2, G, 48), true));
    assert!(matches!(r, Err(Refused::NoRoom(_))), "never out of the world");
    let r = l.m.copy(&l.w, &l.t, &l.bodies, IVec3::ZERO, IVec3::new(200, 4, 4));
    assert!(r.is_err(), "too long");
    let r = l.m.copy(&l.w, &l.t, &l.bodies, IVec3::new(0, 40, 0), IVec3::new(4, 44, 4));
    assert!(r.unwrap_err().0.contains("nothing"));
}

/// The files that come with the package: each one is read, pasted and used.
#[test]
fn the_example_pack_is_complete_and_works() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pack/contraptions");
    let l = Lab::new(IVec3::splat(64));
    let mut files = vec![PackFile {
        path: "contraptions/pack.toml".into(),
        text: std::fs::read_to_string(root.join("pack.toml")).unwrap().replace("needs = [\"core\"]", "needs = []"),
    }];
    let names = ["gate", "windmill", "crane", "wrecking_ball", "cart", "mine_cart"];
    for n in names {
        let text = std::fs::read_to_string(root.join(format!("prefabs/{n}.toml"))).unwrap();
        files.push(PackFile { path: format!("contraptions/prefabs/{n}.toml"), text });
    }
    let set = PackSet::from_files(&files, Some(&l.t));
    assert_eq!(set.problems, []);
    for (n, bodies) in names.into_iter().zip([2, 1, 2, 1, 5, 1]) {
        let def = set.prefab(&format!("contraptions:{n}")).unwrap();
        let text = std::fs::read_to_string(root.join(format!("machines/{n}.machine"))).unwrap();
        let (s, bad) = Stamp::read(def, Some((n, &text)), l.m.defs());
        assert_eq!(bad, []);
        let mut l = Lab::new(IVec3::new(128, 128, 128));
        let p = l.act(|m, site, _| m.paste(site, &s, IVec3::new(64, G, 64), false)).unwrap();
        // It must stand by the break rules, not only because nobody asks.
        l.run(1.0);
        for b in l.bodies.ids() {
            let p = l.bodies.piece(b).unwrap();
            println!("{n}: {} voxels at {} came loose", p.grid.solid_count(), p.origin - IVec3::new(64, G, 64) + s.anchor);
        }
        // The hook of the crane hangs on its rope from the start.
        assert_eq!(l.bodies.len(), (n == "crane") as usize, "{n} stands by itself");
        // The first thing that a player would use.
        let main = ["switch", "motor", "wheel_axle", "bogie", "clamp", "axle"]
            .iter()
            .find_map(|k| p.parts.iter().find(|&&i| l.m.part(i).unwrap().key.ends_with(&format!(":{k}"))))
            .unwrap();
        l.use_it(*main, Vec3::ZERO, Vec3::X).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        l.wind = Vec3::new(0.0, 0.0, 9.0);
        l.run(2.0);
        println!("{n}: {} voxels, {} parts, {} ropes, {} bodies", s.cells.len(), s.parts.len(), s.ropes.len(), l.bodies.len());
        assert_eq!(l.bodies.len(), bodies, "{n}");
        assert!(l.bodies.ids().any(|b| {
            let (v, w) = l.bodies.velocity(b);
            v.length() + w.length() > 0.2
        }) || n == "gate", "{n} moves");
    }
}
