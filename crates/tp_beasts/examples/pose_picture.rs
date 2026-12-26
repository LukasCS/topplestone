//! Draws the Tumbleback in its moods, without a window, into a PPM picture:
//! `cargo run -p tp_beasts --example pose_picture -- poses.ppm`
//! It takes the model from `packs/`; without one it draws the box model of the tests.
//! Each row is one mood at five moments, seen from the side and a little from above:
//! walking, grazing, curled, charging, dizzy, held, thrown.

#[path = "../tests/common/mod.rs"]
mod common;

use glam::{Quat, Vec3};
use tp_beasts::{Beast, Mood};

const CELL_W: usize = 320;
const CELL_H: usize = 220;
/// Pixels per metre.
const ZOOM: f32 = 130.0;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "poses.ppm".into());
    let packs = tp_data::PackSet::load_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs"),
        None,
    );
    let (def, mats) = match packs.creature("core:tumbleback") {
        Some(def) => (def.clone(), packs.mats.clone()),
        None => (common::tumbleback(), tp_core::testkit::materials()),
    };
    let rows: [(Mood, f32, [f32; 5]); 7] = [
        (Mood::Graze, 0.0, [0.0, 0.11, 0.22, 0.45, 0.67]),
        (Mood::Graze, 3.0, [0.0, 0.2, 0.5, 1.0, 1.5]),
        (Mood::Alert, 0.0, [0.0, 0.08, 0.2, 1.0, 1.9]),
        (Mood::Charge { toward: Vec3::ZERO }, 0.0, [0.0, 0.2, 0.4, 0.8, 1.0]),
        (Mood::Dizzy, 3.0, [0.0, 0.4, 0.8, 1.2, 1.6]),
        (Mood::Held, 0.0, [0.0, 0.12, 0.24, 0.36, 0.48]),
        (Mood::Thrown, 0.0, [0.0, 0.1, 0.2, 0.35, 0.5]),
    ];
    let (w, h) = (CELL_W * 5, CELL_H * rows.len());
    let mut rgb = vec![[34u8, 38, 48]; w * h];
    let mut depth = vec![f32::MIN; w * h];
    let view = Quat::from_rotation_x(0.35) * Quat::from_rotation_y(-1.25);
    let light = Vec3::new(0.4, 0.8, 0.45).normalize();

    for (r, (mood, wait, times)) in rows.iter().enumerate() {
        for (c, &time) in times.iter().enumerate() {
            let mut b = Beast::new(&def, 1, Vec3::ZERO);
            b.facing = Vec3::Z;
            b.mood = *mood;
            b.wait = *wait;
            b.time = time;
            b.walked = time;
            b.walker.vel = if *mood == Mood::Graze && *wait == 0.0 { Vec3::Z } else { Vec3::ZERO };
            let origin = ((c * CELL_W + CELL_W / 2) as f32, (r * CELL_H + CELL_H - 45) as f32);
            // The ground line.
            for x in c * CELL_W + 20..c * CELL_W + CELL_W - 20 {
                rgb[origin.1 as usize * w + x] = [90, 150, 80];
            }
            for (part, (pos, rot)) in def.parts.iter().zip(b.poses(&def)) {
                for (v, m) in part.grid.filled() {
                    // The surface points where the neighbours are empty.
                    let normal: Vec3 = tp_core::Down::ALL
                        .iter()
                        .filter(|d| part.grid.get(v + d.step()).is_air())
                        .map(|d| d.dir())
                        .sum();
                    if normal == Vec3::ZERO {
                        continue;
                    }
                    let shade = 0.55 + 0.45 * (rot * normal.normalize()).dot(light).max(0.0);
                    let color = mats.get(m).color_a.map(|c| (c as f32 * shade) as u8);
                    let p = view * (pos + rot * ((v.as_vec3() + 0.5) * def.voxel_m));
                    let (px, py) = (origin.0 + p.x * ZOOM, origin.1 - p.y * ZOOM);
                    for dy in -5..=5 {
                        for dx in -5..=5 {
                            let (x, y) = (px as i32 + dx, py as i32 + dy);
                            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                                continue;
                            }
                            let at = y as usize * w + x as usize;
                            if p.z > depth[at] {
                                depth[at] = p.z;
                                rgb[at] = color;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut file = format!("P6\n{w} {h}\n255\n").into_bytes();
    file.extend(rgb.iter().flatten());
    match std::fs::write(&out, file) {
        Ok(()) => println!("{out}: {w} x {h}"),
        Err(e) => eprintln!("{out}: {e}"),
    }
}
