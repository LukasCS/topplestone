//! With the voxel grid and the pack reader of the game: `--features joined`.

use glam::{IVec3, Vec3};
use std::collections::BTreeSet;
use tp_adventure::beasts::Critter;
use tp_adventure::joined::{Voxels, body_files, load_bodies};
use tp_adventure::*;
use tp_core::testkit;
use tp_data::{PackFile, PackSet};

fn core_files() -> Vec<PackFile> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/core");
    ["pack.toml", "materials.toml"]
        .iter()
        .map(|n| PackFile {
            path: format!("core/{n}"),
            text: std::fs::read_to_string(dir.join(n)).unwrap(),
        })
        .collect()
}

/// The older pack reader does not trip over the files of this pack.
#[test]
fn joined_old_reader_is_not_disturbed() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let set = PackSet::load_dir(&dir, None);
    let ours: Vec<_> = set.problems.iter().filter(|p| p.file.starts_with("adventure")).collect();
    assert!(ours.is_empty(), "{ours:?}");
    assert!(set.packs.iter().all(|p| p.id != "adventure"));
}

#[test]
fn joined_same_units() {
    assert_eq!(VOXEL_M, tp_core::VOXEL_M);
}

#[test]
fn joined_bodies_are_right() {
    let files = pack::builtin_files();
    let (set, bodies, problems) = load_bodies(&core_files(), &files);
    assert_eq!(problems, []);
    let rules = pack::load(&files);
    for key in ["adventure:crownwing", "adventure:ambleknoll", "adventure:gloamer", "adventure:cart"] {
        let def = set.creature(key).unwrap_or_else(|| panic!("{key}"));
        let body = &bodies[key];
        assert_eq!(body.parts.len(), def.parts.len());
        for (a, b) in body.parts.iter().zip(&def.parts) {
            assert_eq!(a.shell.count() as u32, b.grid.solid_count(), "{key} {}", a.name);
            // Loose voxels would look like a mistake: every part hangs together.
            assert_eq!(pieces(&b.grid), 1, "{key}: the part {} is in pieces", b.name);
        }
        let voxels: usize = body.parts.iter().map(|p| p.shell.count()).sum();
        println!("{key}: {voxels} voxels");
        assert!(voxels < 32_768);
    }
    // All names in the rules are things, or materials of the game or of frostwood.
    let mats = PackSet::builtin().mats;
    assert_eq!(rules.check_materials(|m| mats.find(m).is_some()), []);

    // The Gloamer really is hard behind and soft in front.
    let w = yard::Yard::flat(16, 8, 2);
    let def = &rules.beasts["adventure:gloamer"];
    let body = &bodies["adventure:gloamer"];
    let feet = Vec3::new(8.0, 2.0, 8.0);
    let mut c = Critter::new(&def.key, def, 1, feet, &w);
    c.shells = body.shells();
    c.facing = Vec3::Z;
    let blow = gear::blow(&rules, None);
    let mut out = Vec::new();
    let mut hit = |from: Vec3, dir: Vec3| {
        let (_, spot) = c.hit_by_ray(def, Some(body), &w, from, dir, 8.0).expect("a hit");
        c.hurt(&rules, def, &w, spot, &blow, from, &mut out)
    };
    let soft = hit(feet + Vec3::new(0.2, 1.05, 4.0), Vec3::NEG_Z);
    let hard = hit(feet + Vec3::new(0.0, 1.05, -4.0), Vec3::Z);
    assert!(soft > hard * 4.0, "{soft} {hard}");
}

/// Number of pieces that touch with their faces.
fn pieces(g: &tp_core::VoxelGrid) -> usize {
    let mut left: BTreeSet<[i32; 3]> = g.filled().map(|(v, _)| v.to_array()).collect();
    let mut n = 0;
    while let Some(first) = left.pop_first() {
        n += 1;
        let mut open = vec![first];
        while let Some(v) = open.pop() {
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                let next = (IVec3::from_array(v) + d).to_array();
                if left.remove(&next) {
                    open.push(next);
                }
            }
        }
    }
    n
}

#[test]
fn joined_world_view() {
    let t = testkit::materials();
    let mut g = testkit::flat_64(&t);
    g.fill_box(IVec3::new(20, 32, 20), IVec3::new(24, 40, 24), testkit::mat(&t, "stone"));
    let w = Voxels { grid: &g, mats: &t };
    assert_eq!(w.down(Vec3::splat(9.0)), Vec3::NEG_Y);
    assert_eq!(w.height(Vec3::new(1.0, 7.5, 2.0)), 7.5);
    assert_eq!(w.material(Vec3::new(5.5, 9.0, 5.5)), Some("core:stone"));
    assert_eq!(w.material(Vec3::new(5.5, 12.0, 5.5)), None);
    let top = ground(&w, Vec3::new(40.0, 8.0, 40.0), 3.0, 3.0).unwrap();
    assert!((top.y - 8.0).abs() < 0.07, "{top}");
    assert!(ray(&w, Vec3::new(3.0, 9.0, 5.5), Vec3::X, 5.0).is_some());
}

#[test]
fn joined_body_files_have_the_usual_names() {
    let f = body_files(&pack::builtin_files());
    let names: Vec<&str> = f.iter().map(|f| f.path.as_str()).collect();
    assert!(names.contains(&"adventure/pack.toml") && names.contains(&"adventure/creatures/gloamer.toml"));
}
