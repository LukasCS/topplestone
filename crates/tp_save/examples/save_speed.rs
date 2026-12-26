//! Measures saving and loading of the big world (design chapter 13: under 200 ms and
//! under 5 MB after an hour of play):
//! `cargo run --release -p tp_save --example save_speed`

use glam::{IVec3, UVec3};
use std::time::Instant;
use tp_core::{Mat, VoxelGrid, hash_u64, testkit};
use tp_save::*;

fn main() {
    let t = testkit::materials();
    let generated = testkit::flat(&t, UVec3::new(128, 32, 128), 72);
    let size = generated.size_voxels();
    let mats = ["stone", "planks", "brick", "glass", "wool_red"].map(|n| testkit::mat(&t, n));

    // Far more than an hour of building and digging: 4,000 places of 4 x 4 x 4 m, each with
    // blocks of mixed materials and single voxels taken out.
    let mut world = generated.clone();
    for i in 0..4_000u64 {
        let r = hash_u64(1, i, IVec3::ZERO, 0);
        let at = IVec3::new(
            (r % (size.x as u64 - 16)) as i32,
            40 + ((r >> 16) % 80) as i32,
            ((r >> 32) % (size.z as u64 - 16)) as i32,
        );
        for b in 0..24 {
            let q = hash_u64(2, i, IVec3::splat(b), 0);
            let block = at + IVec3::new((q & 3) as i32, (q >> 2 & 3) as i32, (q >> 4 & 3) as i32) * 4;
            world.fill_box(block, block + 4, mats[(q >> 8) as usize % mats.len()]);
            world.set(block + IVec3::splat((q >> 16 & 3) as i32), Mat::AIR);
        }
    }

    // Where the time goes.
    let start = Instant::now();
    let bricks = changed_bricks(&generated, &world);
    let compare = start.elapsed();
    let data = SaveData { size: [128, 32, 128], materials: material_names(&t), bricks, ..SaveData::default() };
    let start = Instant::now();
    let bytes = encode(&data);
    let pack = start.elapsed();
    let start = Instant::now();
    let ok = decode(&bytes).is_ok();
    println!(
        "compare {:.1} ms, encode {:.1} ms, decode {:.1} ms ({ok})",
        compare.as_secs_f64() * 1e3,
        pack.as_secs_f64() * 1e3,
        start.elapsed().as_secs_f64() * 1e3
    );

    let dir = std::env::temp_dir().join(format!("tp_save_speed_{}", std::process::id()));
    let start = Instant::now();
    let data = SaveData {
        size: [128, 32, 128],
        materials: material_names(&t),
        bricks: changed_bricks(&generated, &world),
        ..SaveData::default()
    };
    let path = write_file(&dir, &data);
    let saved = start.elapsed();
    let Ok(path) = path else { return println!("saving failed") };
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());

    let start = Instant::now();
    let loaded = read_latest(&dir);
    let Ok(Some(mut loaded)) = loaded else { return println!("loading failed") };
    let mut table = t.clone();
    let mut again: VoxelGrid = generated.clone();
    if match_materials(&mut loaded, &mut table).and_then(|()| apply_bricks(&loaded, &mut again)).is_err() {
        return println!("loading failed");
    }
    let read = start.elapsed();
    println!(
        "{} changed bricks, file {:.2} MB, save {:.1} ms (compare, pack, write, rename), \
         load without world generation {:.1} ms, same world: {}",
        data.bricks.len(),
        bytes as f64 / 1e6,
        saved.as_secs_f64() * 1e3,
        read.as_secs_f64() * 1e3,
        again.hash() == world.hash(),
    );
    // Both were made by this program.
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&dir);
}
