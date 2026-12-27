//! Import of MagicaVoxel models.

use glam::IVec3;
use std::collections::HashMap;
use tp_script::glam;
use tp_script::vox::{self, Colors, Paint, VoxModel};

fn int(v: i32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
fn dict(d: &[(&str, &str)]) -> Vec<u8> {
    let text = |s: &str| [int(s.len() as i32), s.as_bytes().to_vec()].concat();
    let mut out = int(d.len() as i32);
    d.iter().for_each(|(k, v)| out.extend([text(k), text(v)].concat()));
    out
}
fn chunk(kind: &str, own: Vec<u8>) -> Vec<u8> {
    [kind.as_bytes().to_vec(), int(own.len() as i32), int(0), own].concat()
}
fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
    let all = chunks.concat();
    [b"VOX ".to_vec(), int(200), b"MAIN".to_vec(), int(0), int(all.len() as i32), all].concat()
}
fn model(size: [i32; 3], voxels: &[[u8; 4]]) -> Vec<u8> {
    let own = [int(voxels.len() as i32), voxels.concat()].concat();
    [chunk("SIZE", size.map(int).concat()), chunk("XYZI", own)].concat()
}
fn moved(id: i32, child: i32, layer: i32, own: &[(&str, &str)], place: &[(&str, &str)]) -> Vec<u8> {
    chunk("nTRN", [int(id), dict(own), int(child), int(-1), int(layer), int(1), dict(place)].concat())
}
fn group(id: i32, ids: &[i32]) -> Vec<u8> {
    let ids: Vec<u8> = ids.iter().flat_map(|&i| int(i)).collect();
    chunk("nGRP", [int(id), dict(&[]), int((ids.len() / 4) as i32), ids].concat())
}
fn shape(id: i32, model: i32) -> Vec<u8> {
    chunk("nSHP", [int(id), dict(&[]), int(1), int(model), dict(&[])].concat())
}

fn at(m: &VoxModel, x: i32, y: i32, z: i32) -> Option<u8> {
    m.voxels.iter().find(|v| v.0 == IVec3::new(x, y, z)).map(|v| v.1)
}

#[test]
fn vox_simple_model_has_y_up() {
    // An L: 3 long in x, 2 deep in y, and one voxel on top at z = 1.
    let v = [[0, 0, 0, 1], [1, 0, 0, 1], [2, 0, 0, 2], [0, 1, 0, 3], [0, 0, 1, 4]];
    let m = vox::read(&file(&[model([3, 2, 2], &v)])).unwrap();
    assert_eq!(m.size, IVec3::new(3, 2, 2));
    assert_eq!(m.voxels.len(), 5);
    // Depth y becomes -z: what was in front (y = 0) has the larger z now.
    assert_eq!((at(&m, 0, 0, 1), at(&m, 2, 0, 1), at(&m, 0, 0, 0), at(&m, 0, 1, 1)), (Some(1), Some(2), Some(3), Some(4)));
}

#[test]
fn vox_default_colors_are_the_same_as_in_dot_vox() {
    let ours = vox::default_palette();
    assert_eq!(ours.len(), 256);
    for (i, c) in dot_vox::DEFAULT_PALETTE.iter().take(255).enumerate() {
        assert_eq!(ours[i + 1], [c.r, c.g, c.b], "colour {}", i + 1);
    }
}

#[test]
fn vox_reads_the_same_as_dot_vox() {
    // A file with everything, read by both.
    let palette: Vec<u8> = (0..256).flat_map(|i| [i as u8, (i * 7) as u8, (255 - i) as u8, 255]).collect();
    let v: Vec<[u8; 4]> = (0..200_u32).map(|i| [(i % 7) as u8, (i / 7 % 5) as u8, (i / 35) as u8, (i % 255 + 1) as u8]).collect();
    let material = |id: i32, d: &[(&str, &str)]| chunk("MATL", [int(id), dict(d)].concat());
    let bytes = file(&[
        model([7, 5, 6], &v),
        chunk("RGBA", palette),
        material(3, &[("_type", "_emit"), ("_emit", "0.75")]),
        material(4, &[("_type", "_glass")]),
        material(256, &[("_type", "_glass")]),
    ]);
    let ours = vox::read(&bytes).unwrap();
    let other = dot_vox::load_bytes(&bytes).unwrap();
    assert_eq!(ours.voxels.len(), other.models[0].voxels.len());
    let map: HashMap<IVec3, u8> = ours.voxels.iter().copied().collect();
    for v in &other.models[0].voxels {
        // dot_vox counts colours from 0. The model is 5 deep.
        let place = IVec3::new(v.x.into(), v.z.into(), 4 - i32::from(v.y));
        assert_eq!(map[&place], v.i + 1);
        let c = other.palette[v.i as usize];
        assert_eq!(ours.colors[v.i as usize + 1], [c.r, c.g, c.b]);
    }
    assert_eq!((ours.glow[3], ours.glow[4], ours.glass[4], ours.glass[3]), (0.75, 0.0, true, false));
}

#[test]
fn vox_scene_moves_turns_and_hides() {
    // One rod of three voxels along x: once as it is, once turned to stand along z, moved, and
    // once in a hidden layer, once hidden itself.
    let rod = model([3, 1, 1], &[[0, 0, 0, 1], [1, 0, 0, 2], [2, 0, 0, 3]]);
    // Rows (0 0 -1), (0 1 0), (1 0 0): x goes to z. Bits: 2, 1 << 2, minus in the first row.
    let turn = (2 | 1 << 2 | 1 << 4).to_string();
    let bytes = file(&[
        rod,
        moved(0, 1, -1, &[], &[]),
        group(1, &[2, 4, 6, 8]),
        moved(2, 3, 0, &[], &[]),
        shape(3, 0),
        moved(4, 5, 0, &[], &[("_t", "10 0 5"), ("_r", &turn)]),
        shape(5, 0),
        moved(6, 7, 1, &[], &[("_t", "50 0 0")]),
        shape(7, 0),
        moved(8, 9, 0, &[("_hidden", "1")], &[("_t", "90 0 0")]),
        shape(9, 0),
        chunk("LAYR", [int(1), dict(&[("_hidden", "1")]), int(-1)].concat()),
    ]);
    let m = vox::read(&bytes).unwrap();
    assert_eq!(m.voxels.len(), 6);
    let find = |c: u8| -> Vec<IVec3> { m.voxels.iter().filter(|v| v.1 == c).map(|v| v.0).collect() };
    let mut steps = Vec::new();
    for (a, b) in [(1, 2), (2, 3)] {
        for (p, q) in find(a).into_iter().zip(find(b)) {
            steps.push(q - p);
        }
    }
    // One rod goes along x, the other one up. Never mirrored: 1, 2, 3 stay in order.
    assert_eq!(steps.iter().filter(|&&s| s == IVec3::X).count(), 2, "{steps:?}");
    assert_eq!(steps.iter().filter(|&&s| s == IVec3::Y).count(), 2, "{steps:?}");
}

/// Reads the boxes of a prefab again, as the pack reader does.
fn rebuild(prefabs: &[(String, String)]) -> HashMap<IVec3, String> {
    let mut out = HashMap::new();
    for (_, text) in prefabs {
        let t: toml::Table = toml::from_str(text).unwrap();
        let three = |v: &toml::Value| {
            let n: Vec<i32> = v.as_array().unwrap().iter().map(|n| n.as_integer().unwrap() as i32).collect();
            IVec3::new(n[0], n[1], n[2])
        };
        for b in t["box"].as_array().unwrap() {
            let (min, size) = (three(&b["min"]), three(&b["size"]));
            assert!(size.max_element() <= 128 && size.min_element() >= 1);
            for i in 0..size.element_product() {
                let v = min + IVec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y);
                let old = out.insert(v, b["mat"].as_str().unwrap().to_string());
                assert!(old.is_none(), "boxes do not overlap");
            }
        }
    }
    out
}

/// A ball with stripes, `n` voxels wide.
fn ball(n: i32) -> VoxModel {
    let mut voxels = Vec::new();
    for i in 0..n * n * n {
        let v = IVec3::new(i % n, i / n / n, i / n % n);
        let c = n as f32 / 2.0;
        if (v.as_vec3() + 0.5 - c).length() < c {
            voxels.push((v, 1 + (v.y / 3 % 5) as u8 * 6));
        }
    }
    let colors = vox::default_palette();
    VoxModel { size: IVec3::splat(n), voxels, colors, glow: vec![0.0; 256], glass: vec![false; 256] }
}

#[test]
fn vox_prefab_has_every_voxel_once() {
    // The corners of the large box are empty, so four of its eight parts are not written.
    for (n, files) in [(20, 1), (150, 4)] {
        let m = ball(n);
        let out = vox::to_pack(&m, "ball", &Colors::New { most: 16 }).unwrap();
        assert_eq!(out.prefabs.len(), files, "{n} wide");
        let built = rebuild(&out.prefabs);
        assert_eq!(built.len(), m.voxels.len());
        // The same colours have the same materials, and there are five of them.
        let mut seen: HashMap<u8, &str> = HashMap::new();
        for (v, c) in &m.voxels {
            assert_eq!(*seen.entry(*c).or_insert(&built[v]), built[v]);
        }
        assert_eq!((seen.len(), out.materials.matches("[[material]]").count()), (5, 5));
        println!("{n} wide: {} voxels in {} boxes", m.voxels.len(), out.boxes);
        assert!(out.boxes * 4 < m.voxels.len());
        let t: toml::Table = toml::from_str(&out.materials).unwrap();
        assert_eq!(t["material"][0]["key"].as_str(), Some("ball_1"));
    }
}

#[test]
fn vox_colors_join_or_find_a_material() {
    let m = ball(24);
    let out = vox::to_pack(&m, "ball", &Colors::New { most: 2 }).unwrap();
    assert_eq!(out.materials.matches("[[material]]").count(), 2);
    let paints = vec![
        Paint { key: "core:snow".into(), color: [255, 255, 255] },
        Paint { key: "core:coal".into(), color: [10, 10, 10] },
    ];
    let out = vox::to_pack(&m, "ball", &Colors::Nearest(paints)).unwrap();
    assert!(out.materials.is_empty());
    assert!(rebuild(&out.prefabs).values().all(|m| m == "core:snow"));
    // Glowing and glass voxels keep a material of their own.
    let mut lamp = ball(24);
    lamp.glow[1] = 0.5;
    lamp.glass[7] = true;
    let out = vox::to_pack(&lamp, "lamp", &Colors::New { most: 1 }).unwrap();
    assert_eq!(out.materials.matches("[[material]]").count(), 3);
    assert!(out.materials.contains("glow = 0.50") && out.materials.contains("see_through = true"));
    assert!(vox::to_pack(&m, "Bad Name", &Colors::New { most: 1 }).is_err());
    assert!(vox::to_pack(&m, "x", &Colors::Nearest(vec![])).is_err());
}

#[test]
fn vox_wrong_files_give_a_reason() {
    let one = || model([1, 1, 1], &[[0, 0, 0, 1]]);
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (vec![], "no .vox file"),
        (b"RIFFxxxxxxxxxxxx".to_vec(), "no .vox file"),
        (file(&[]), "no visible voxel"),
        (file(&[model([0, 1, 1], &[])]), "the size"),
        (file(&[model([1, 1, 999], &[])]), "the size"),
        (file(&[chunk("XYZI", int(0))]), "has no size"),
        (file(&[chunk("SIZE", [1, 1, 1].map(int).concat()), chunk("XYZI", int(i32::MAX))]), "too early"),
        (file(&[chunk("SIZE", [1, 1, 1].map(int).concat()), chunk("XYZI", int(-1))]), "negative"),
        // A circle, a missing object, a group that uses itself many times.
        (file(&[one(), moved(0, 0, 0, &[], &[])]), "circle"),
        (file(&[one(), moved(0, 5, 0, &[], &[])]), "missing"),
        (file(&[one(), moved(0, 1, 0, &[], &[]), group(1, &[1; 50])]), "too large"),
        (file(&[one(), moved(0, 1, 0, &[], &[]), shape(1, 7)]), "has no voxels"),
        (file(&[one(), moved(0, 1, 0, &[], &[("_r", "0")])]), "rotation"),
        (file(&[one(), moved(0, 1, 0, &[], &[("_t", "1 2")])]), "three numbers"),
    ];
    for (bytes, word) in cases {
        let e = vox::read(&bytes).unwrap_err();
        assert!(e.contains(word), "\"{e}\" does not contain \"{word}\"");
    }
}

#[test]
fn vox_damaged_files_never_crash() {
    let v: Vec<[u8; 4]> = (0..60).map(|i| [i % 5, i / 5 % 4, i / 20, i + 1]).collect();
    let good = file(&[
        model([5, 4, 3], &v),
        moved(0, 1, 0, &[], &[("_t", "3 4 5"), ("_r", "24")]),
        group(1, &[2, 2]),
        moved(2, 3, 0, &[], &[("_t", "-9 0 1")]),
        shape(3, 0),
        chunk("RGBA", vec![7; 1024]),
    ]);
    let model = vox::read(&good).unwrap();
    assert!(!model.voxels.is_empty());
    let mut seed = 99_u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    let mut read = 0;
    for _ in 0..30_000 {
        let mut b = good.clone();
        for _ in 0..1 + next() % 4 {
            let i = next() % b.len();
            b[i] = [next() as u8, 0, 255, 127, 128][next() % 5];
        }
        if next() % 4 == 0 {
            b.truncate(next() % b.len());
        }
        if let Ok(m) = vox::read(&b) {
            read += 1;
            if m.size.max_element() < 100 {
                let _ = vox::to_pack(&m, "x", &Colors::New { most: 4 });
            }
        }
    }
    println!("{read} of 30000 damaged files could still be read");
}
