//! Draws test scenes without a window and measures the graphics card.
//!
//! cargo run -p tp_render --example gallery -- <folder> [scene ...]       pictures, 1600 x 900
//! cargo run -p tp_render --example gallery -- --time [width height]      times only
//!
//! All worlds here are made from `tp_core` alone; the real island comes from `tp_worldgen`.

use bevy::diagnostic::DiagnosticsStore;
use bevy::math::{Quat, Vec3};
use std::path::PathBuf;
use tp_core::glam::{IVec3, UVec3};
use tp_core::testkit::{block, mat, materials, tower};
use tp_core::{Mat, MatTable, SupportView, VoxelGrid, hash01};
use tp_render::shot::{Shot, Studio};
use tp_render::{Burst, CrumbKind, Crumbs, Glow, GridStyle, Look, Wave};

const SEA: i32 = 48;

fn noise(x: f32, z: f32, cell: f32, salt: u32) -> f32 {
    let (px, pz) = (x / cell, z / cell);
    let (ix, iz) = (px.floor(), pz.floor());
    let (fx, fz) = (px - ix, pz - iz);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let at = |dx: f32, dz: f32| hash01(3, 0, IVec3::new((ix + dx) as i32, 0, (iz + dz) as i32), salt);
    let low = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * s(fx);
    let high = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * s(fx);
    low + (high - low) * s(fz)
}

struct Island {
    grid: VoxelGrid,
    top: Vec<i32>,
}

impl Island {
    fn top(&self, x: i32, z: i32) -> i32 {
        self.top[(x + z * self.grid.size_voxels().x) as usize]
    }
}

/// 256 x 64 x 256 m with hills, beach, sea, pond, cave, trees, hut and two towers.
fn island(t: &MatTable) -> Island {
    let m = |n: &str| mat(t, n);
    let mut g = VoxelGrid::new(UVec3::new(128, 32, 128));
    let size = g.size_voxels();
    let (stone, dirt, grass, sand) = (m("stone"), m("dirt"), m("grass"), m("sand"));
    let mut top = Vec::with_capacity((size.x * size.z) as usize);
    for z in 0..size.z {
        for x in 0..size.x {
            let (fx, fz) = (x as f32, z as f32);
            let away = ((fx - 512.0).powi(2) + (fz - 512.0).powi(2)).sqrt() / 512.0;
            let coast = 1.0 - (away * 1.18 + noise(fx, fz, 90.0, 9) * 0.22).powi(4);
            let hills = noise(fx, fz, 170.0, 1) * 52.0 + noise(fx, fz, 60.0, 2) * 18.0 + noise(fx, fz, 18.0, 4) * 3.0;
            let mountain = (1.0 - ((fx - 330.0).powi(2) + (fz - 660.0).powi(2)).sqrt() / 230.0).max(0.0).powf(1.5) * 120.0;
            let mut h = (16.0 + (coast.max(0.0) * (26.0 + hills + mountain)).max(0.0)) as i32;
            // A pond in a hollow.
            let pond = ((fx - 600.0).powi(2) + (fz - 400.0).powi(2)).sqrt();
            if pond < 60.0 {
                h = h.min(64 + (pond / 60.0 * 12.0) as i32).max(56 + (pond / 9.0) as i32);
            }
            top.push(h);
            g.fill_box(IVec3::new(x, 0, z), IVec3::new(x + 1, 4, z + 1), Mat::BEDROCK);
            g.fill_box(IVec3::new(x, 4, z), IVec3::new(x + 1, h, z + 1), stone);
            let steep = mountain > 46.0 + noise(fx, fz, 14.0, 5) * 20.0;
            let (skin, depth) = if h < SEA + 5 { (sand, 5) } else if steep { (stone, 1) } else { (grass, 1) };
            if skin == grass {
                g.fill_box(IVec3::new(x, h - 5, z), IVec3::new(x + 1, h, z + 1), dirt);
            }
            g.fill_box(IVec3::new(x, h - depth, z), IVec3::new(x + 1, h, z + 1), skin);
            if h < SEA {
                g.fill_box(IVec3::new(x, h, z), IVec3::new(x + 1, SEA, z + 1), Mat::SEA);
            }
            if pond < 60.0 && h < 72 {
                g.fill_box(IVec3::new(x, h, z), IVec3::new(x + 1, 72, z + 1), Mat::WATER);
            }
        }
    }
    g.set_sea_level(SEA);
    let mut i = Island { grid: g, top };

    // Trees: a trunk of 4 x 4 voxels and a round crown.
    let (log, leaves) = (m("oak_log"), m("leaves"));
    for n in 0..420 {
        let r = |s| hash01(8, 0, IVec3::new(n, 0, 0), s);
        let (x, z) = ((40.0 + r(0) * 940.0) as i32, (40.0 + r(1) * 940.0) as i32);
        let h = i.top(x, z);
        let near = |cx: i32, cz: i32, d: i32| (x - cx).abs() < d && (z - cz).abs() < d;
        if !(SEA + 8..150).contains(&h) || near(600, 400, 70) || near(520, 520, 70) || near(660, 560, 44) {
            continue;
        }
        let tall = 18 + (r(2) * 14.0) as i32;
        i.grid.fill_box(IVec3::new(x, h - 3, z), IVec3::new(x + 4, h + tall, z + 4), log);
        let (c, rad) = (IVec3::new(x + 2, h + tall, z + 2), 9.0 + r(3) * 5.0);
        let e = rad as i32 + 1;
        for v in (-e..=e).flat_map(|a| (-e..=e).flat_map(move |b| (-e..=e).map(move |c| IVec3::new(a, b, c)))) {
            let d = (v.as_vec3() * Vec3::new(1.0, 1.25, 1.0)).length();
            if d < rad - 1.6 * hash01(4, n as u64, v, 0) && i.grid.get(c + v).is_air() {
                i.grid.set(c + v, leaves);
            }
        }
    }

    // A tower of old stone with a Heart on top, and stairs of blocks at its foot.
    let foot = IVec3::new(500, i.top(512, 512) - 4, 500);
    tower(&mut i.grid, foot, 28, 124, 5, m("old_stone"));
    for band in 0..4 {
        let y = foot.y + 24 + band * 28;
        i.grid.fill_box(IVec3::new(foot.x - 1, y, foot.z - 1), IVec3::new(foot.x + 29, y + 2, foot.z + 29), m("dark_stone"));
        i.grid.fill_box(IVec3::new(foot.x + 11, y + 6, foot.z), IVec3::new(foot.x + 17, y + 16, foot.z + 28), Mat::AIR);
    }
    let roof = foot.y + 124;
    i.grid.fill_box(IVec3::new(foot.x, roof - 2, foot.z), IVec3::new(foot.x + 28, roof, foot.z + 28), m("dark_stone"));
    for (dx, dz) in [(0, 0), (22, 0), (0, 22), (22, 22)] {
        let c = IVec3::new(foot.x + dx, roof, foot.z + dz);
        i.grid.fill_box(c, c + IVec3::new(6, 12, 6), m("old_stone"));
    }
    i.grid.fill_box(IVec3::new(foot.x + 10, roof, foot.z + 10), IVec3::new(foot.x + 18, roof + 8, foot.z + 18), Mat::HEART);

    // A hut of planks with windows, a lamp and a roof of thatch.
    let h = IVec3::new(644, i.top(660, 560), 544);
    i.grid.fill_box(h - IVec3::new(2, 10, 2), h + IVec3::new(34, 0, 30), m("stone"));
    i.grid.fill_box(h + IVec3::new(-2, 0, -2), h + IVec3::new(34, 60, 30), Mat::AIR);
    tower(&mut i.grid, h, 28, 14, 2, m("planks"));
    for (x, z) in [(0, 0), (26, 0), (0, 26), (26, 26)] {
        i.grid.fill_box(h + IVec3::new(x, 0, z), h + IVec3::new(x + 2, 14, z + 2), log);
    }
    i.grid.fill_box(h + IVec3::new(0, 0, 11), h + IVec3::new(2, 9, 16), Mat::AIR);
    i.grid.fill_box(h + IVec3::new(8, 4, 0), h + IVec3::new(20, 10, 2), m("glass"));
    i.grid.fill_box(h + IVec3::new(8, 4, 26), h + IVec3::new(20, 10, 28), m("glass"));
    for k in 0..15 {
        i.grid.fill_box(h + IVec3::new(-2 + k, 14 + k, -2), h + IVec3::new(30 - k, 15 + k, 30), m("thatch"));
        if k > 1 && k < 14 {
            i.grid.fill_box(h + IVec3::new(k, 14 + k - 2, 2), h + IVec3::new(28 - k, 14 + k - 1, 26), Mat::AIR);
        }
    }
    i.grid.fill_box(h + IVec3::new(13, 10, 13), h + IVec3::new(15, 12, 15), m("lamp"));

    // Colours: wool, metals, ice and glass in a row near the hut.
    let mut x = 700;
    for n in ["wool_red", "wool_orange", "wool_yellow", "wool_green", "wool_blue", "wool_purple", "iron", "copper", "ice", "glass", "lamp", "brick"] {
        let b = IVec3::new(x, i.top(x + 2, 520), 520);
        i.grid.fill_box(b, b + IVec3::new(4, 8, 4), m(n));
        x += 7;
    }

    // A cave into the mountain.
    for k in 0..70 {
        let c = IVec3::new(420 - k * 2, 70 + k / 10, 640 + (k as f32 * 0.12).sin() as i32 * 6);
        let r = 9 + k / 9;
        for v in (-r..=r).flat_map(|a| (-r..=r).flat_map(move |b| (-r..=r).map(move |c| IVec3::new(a, b, c)))) {
            if v.length_squared() < r * r && v.y > -5 {
                i.grid.set(c + v, Mat::AIR);
            }
        }
    }
    i
}

fn look() -> Look {
    Look { sea_height: Some(SEA as f32 * 0.25), time: 12.0, ..Look::default() }
}

const SCENES: [(&str, [f32; 3], [f32; 3]); 17] = [
    ("start", [150.0, 27.0, 95.0], [128.0, 30.0, 128.0]),
    ("wide", [20.0, 75.0, 30.0], [128.0, 14.0, 128.0]),
    ("tower", [140.0, 24.0, 108.0], [131.0, 34.0, 131.0]),
    ("falling", [150.0, 24.0, 96.0], [138.0, 24.0, 128.0]),
    ("near", [176.0, 22.0, 125.0], [183.0, 18.0, 131.5]),
    ("hut", [150.0, 23.0, 128.0], [166.0, 19.0, 141.0]),
    ("inside", [162.0, 19.4, 137.8], [166.0, 19.0, 141.5]),
    ("shore", [36.0, 13.8, 128.0], [80.0, 13.0, 110.0]),
    ("water", [150.0, 23.0, 78.0], [150.0, 14.0, 104.0]),
    ("under", [30.0, 9.5, 128.0], [60.0, 10.0, 128.0]),
    ("cave", [100.0, 20.0, 160.0], [70.0, 20.0, 160.0]),
    ("fire", [152.0, 24.0, 126.0], [166.0, 19.0, 141.0]),
    ("support", [140.0, 24.0, 100.0], [131.0, 34.0, 131.0]),
    ("wave", [40.0, 60.0, 50.0], [128.0, 14.0, 128.0]),
    ("ghost", [152.0, 23.5, 122.0], [154.5, 18.5, 131.0]),
    ("heavy", [150.0, 24.0, 96.0], [138.0, 24.0, 128.0]),
    ("half", [150.0, 27.0, 95.0], [128.0, 30.0, 128.0]),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let time_only = args.first().is_some_and(|a| a == "--time");
    let folder = PathBuf::from(args.first().cloned().unwrap_or_else(|| "target/pictures".into()));
    let wanted: Vec<&String> = args.iter().skip(1).collect();
    let mut size = (1600, 900);
    if time_only {
        let number = |k: usize, or| args.get(k).and_then(|a| a.parse().ok()).unwrap_or(or);
        size = (number(1, 2560), number(2, 1440));
    }

    let t = materials();
    let begin = std::time::Instant::now();
    let i = island(&t);
    println!("world made in {:.2} s: {:?}", begin.elapsed().as_secs_f32(), i.grid);
    let mut studio = Studio::new(|_| {});
    let begin = std::time::Instant::now();
    studio.scene().set_materials(&t);
    studio.scene().upload_world(&i.grid);
    println!("scene copy in {:.0} ms, {} mixed bricks", begin.elapsed().as_secs_f32() * 1e3, studio.scene().pool_used());

    for (name, eye, at) in SCENES {
        if !time_only && !wanted.is_empty() && !wanted.iter().any(|w| *w == name) {
            continue;
        }
        let mut look = look();
        let mut handles = Vec::new();
        let mut bursts: Vec<Burst> = Vec::new();
        let hut = Vec3::new(165.0, i.top(660, 560) as f32 * 0.25, 139.5);
        look.glows = vec![Glow { at: hut + Vec3::Y * 2.7, color: [1.0, 0.72, 0.36], radius: 9.0 }];
        let heart = Vec3::new(128.5, (i.top(512, 512) + 124) as f32 * 0.25, 128.5);
        look.glows.push(Glow { at: heart + Vec3::Y * 1.2, color: [1.0, 0.5, 0.25], radius: 14.0 });
        match name {
            "falling" => {
                // 30 pieces in the air, one half in the ground, one of glass, one under water.
                let kinds = ["old_stone", "planks", "oak_log", "dark_stone", "iron", "glass", "ice"];
                for k in 0..32 {
                    let r = |s| hash01(21, 0, IVec3::new(k, 0, 0), s);
                    let e = |s| 4 + (r(s) * 16.0) as i32;
                    let g = block(IVec3::new(e(0), e(1), e(2)), mat(&t, kinds[k as usize % kinds.len()]));
                    let h = studio.scene().add_grid(&g, 0.25);
                    let pos = Vec3::new(124.0 + r(3) * 30.0, 17.0 + r(4) * 18.0, 112.0 + r(5) * 26.0);
                    studio.scene().set_pose(h, pos, Quat::from_euler(bevy::math::EulerRot::XYZ, r(6) * 6.0, r(7) * 6.0, r(8) * 6.0));
                    handles.push(h);
                }
                for (kind, color) in [(CrumbKind::Chips, [170, 160, 140]), (CrumbKind::Dust, [190, 180, 160])] {
                    let at = Vec3::new(141.0, i.top(564, 456) as f32 * 0.25 + 1.5, 114.0);
                    bursts.push(Burst { kind, at, radius: 2.5, color, count: 120, speed: 6.0 });
                }
            }
            "heavy" => {
                // The most that the game allows at once: a whole tower and 199 pieces in the air.
                let mut g = VoxelGrid::for_voxels(IVec3::new(28, 124, 28));
                tower(&mut g, IVec3::ZERO, 28, 124, 5, mat(&t, "brick"));
                let h = studio.scene().add_grid(&g, 0.25);
                studio.scene().set_pose(h, Vec3::new(150.0, 19.0, 112.0), Quat::from_rotation_z(0.9));
                handles.push(h);
                for k in 0..199 {
                    let r = |s| hash01(22, 0, IVec3::new(k, 0, 0), s);
                    let e = |s| 4 + (r(s) * 20.0) as i32;
                    let g = block(IVec3::new(e(0), e(1), e(2)), mat(&t, ["stone", "planks", "glass"][k as usize % 3]));
                    let h = studio.scene().add_grid(&g, 0.25);
                    let pos = Vec3::new(120.0 + r(3) * 40.0, 17.0 + r(4) * 24.0, 104.0 + r(5) * 40.0);
                    studio.scene().set_pose(h, pos, Quat::from_euler(bevy::math::EulerRot::XYZ, r(6) * 6.0, r(7) * 6.0, r(8) * 6.0));
                    handles.push(h);
                }
            }
            "water" => {
                for (k, y) in [(0.0, 16.6), (6.0, 17.4)] {
                    let g = block(IVec3::new(10, 10, 10), mat(&t, "planks"));
                    let h = studio.scene().add_grid(&g, 0.25);
                    studio.scene().set_pose(h, Vec3::new(146.0 + k, y, 99.0), Quat::from_rotation_z(0.4));
                    handles.push(h);
                }
            }
            "fire" => {
                for k in 0..10 {
                    let at = hut + Vec3::new((k % 5) as f32 * 1.4 - 3.4, 0.0, (k / 5) as f32 * 4.0 - 3.0);
                    let at = at + Vec3::Y * (7.6 - (at.x - hut.x).abs());
                    look.glows.push(Glow { at, color: [1.0, 0.45, 0.12], radius: 8.0 });
                    bursts.push(Burst { kind: CrumbKind::Flame, at, radius: 0.7, color: [255, 160, 60], count: 3, speed: 2.0 });
                    if k % 3 == 0 {
                        bursts.push(Burst { kind: CrumbKind::Smoke, at: at + Vec3::Y, radius: 0.5, color: [128, 124, 122], count: 1, speed: 1.6 });
                        bursts.push(Burst { kind: CrumbKind::Spark, at, radius: 0.4, color: [255, 190, 90], count: 1, speed: 5.0 });
                    }
                }
            }
            "support" => {
                let min = IVec3::new(500, i.top(512, 512) - 4, 500) >> 2;
                let size = UVec3::new(8, 32, 8);
                let levels = (0..8 * 32 * 8).map(|k| (k / 64 * 8).min(254) as u8).collect();
                look.support = Some(SupportView { min_leaf: min, size, levels });
            }
            "wave" => look.wave = Some(Wave { center: heart, radius: 62.0 }),
            "ghost" => {
                for (k, color) in [[0.35, 1.0, 0.45], [1.0, 0.85, 0.2], [1.0, 0.25, 0.2]].into_iter().enumerate() {
                    let h = studio.scene().add_grid(&block(IVec3::splat(4), mat(&t, "stone")), 0.25);
                    let x = 151 + k as i32 * 3;
                    let y = i.top(x * 4 + 2, 522) as f32 * 0.25;
                    studio.scene().set_pose(h, Vec3::new(x as f32, y, 130.0), Quat::IDENTITY);
                    studio.scene().set_style(h, GridStyle::Ghost { color, alpha: 0.35 });
                    handles.push(h);
                }
                let h = studio.scene().add_grid(&block(IVec3::splat(4), mat(&t, "wool_blue")), 0.25);
                studio.scene().set_pose(h, Vec3::new(154.0, 20.5, 128.0), Quat::IDENTITY);
                studio.scene().set_stretch(h, Vec3::new(1.2, 0.7, 1.2));
                handles.push(h);
            }
            "half" => look.resolution = 0.5,
            _ => {}
        }
        // Never inside the ground or a tree.
        let mut eye = Vec3::from_array(eye);
        while name != "under" && !i.grid.get((eye * 4.0).as_ivec3()).is_air() {
            eye.y += 1.0;
        }
        studio.scene().set_look(look);
        let shot = Shot {
            width: size.0,
            height: size.1,
            eye,
            look_at: Vec3::from_array(at),
            view_degrees: 70.0,
            warm_up: if time_only { 60 } else { 40 },
            ..Shot::default()
        };
        let mut n = 0;
        let mut last = std::time::Instant::now();
        let mut whole = Vec::new();
        let picture = studio.draw(&shot, |w| {
            n += 1;
            whole.push(last.elapsed().as_secs_f32() * 1e3);
            last = std::time::Instant::now();
            // Fire goes on; a blast comes again and again, because the wait for shaders has no fixed length.
            if name == "fire" || n % 40 == 24 {
                let mut c = w.resource_mut::<Crumbs>();
                bursts.iter().for_each(|b| c.burst(*b));
            }
        });
        match picture {
            Err(e) => {
                eprintln!("{name}: {e}");
                std::process::exit(1);
            }
            Ok(p) => {
                // The middle one: the first pictures wait for shaders and uploads.
                whole.sort_by(f32::total_cmp);
                println!(
                    "{name:8} {} x {}  gpu {:.2} ms  whole picture {:.2} ms  flat: {}",
                    p.width,
                    p.height,
                    p.report.gpu_ms.unwrap_or(-1.0),
                    whole[whole.len() / 2],
                    p.report.flat
                );
                if !time_only && let Err(e) = p.save(&folder.join(format!("{name}.png"))) {
                    eprintln!("{e}");
                }
            }
        }
        for h in handles {
            studio.scene().remove_grid(h);
        }
    }

    if time_only {
        let mut store: Vec<String> = Vec::new();
        for d in studio.world().resource::<DiagnosticsStore>().iter() {
            if d.path().as_str().ends_with("elapsed_gpu") {
                store.push(format!("{} {:.2}", d.path(), d.value().unwrap_or(0.0)));
            }
        }
        println!("last picture, ms: {}", store.join(", "));

        // What a blast costs: a ball of 6 m, at the hill beside the tower.
        let mut g = i.grid;
        let (c, r) = (IVec3::new(560, 80, 500), 24);
        let mut bricks = std::collections::BTreeSet::new();
        for v in (-r..=r).flat_map(|a| (-r..=r).flat_map(move |b| (-r..=r).map(move |c| IVec3::new(a, b, c)))) {
            if v.length_squared() < r * r {
                g.set(c + v, Mat::AIR);
                bricks.extend(g.brick_index_of_voxel(c + v));
            }
        }
        let bricks: Vec<u32> = bricks.into_iter().collect();
        let begin = std::time::Instant::now();
        studio.scene().update_bricks(&g, &bricks);
        println!("blast of {} bricks copied in {:.2} ms", bricks.len(), begin.elapsed().as_secs_f32() * 1e3);
        for n in 0..6 {
            let begin = std::time::Instant::now();
            let _ = studio.draw(&Shot { width: 64, height: 64, warm_up: 2, ..Shot::default() }, |_| {});
            println!("  after {} pictures {} bricks wait, {:.1} ms", (n + 1) * 3, studio.scene().waiting(), begin.elapsed().as_secs_f32() * 1e3);
        }
    }
}
