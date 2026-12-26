//! Draws small pictures of moving sand, water and fire, without a window and without a
//! graphics card, to check by eye that the rules look right. Writes one PPM file per scene:
//! `cargo run --locked --release -p tp_cells --example look <existing folder>`

use glam::{IVec3, Vec3};
use tp_cells::{CellState, ignite, step, wake, wake_bricks};
use tp_core::{Caps, Edits, Mat, MatTable, VOXEL_M, VoxelGrid, testkit};

const W: usize = 480;
const H: usize = 340;

/// One picture: parallel rays from above at an angle, simple light per side of a voxel.
fn draw(w: &VoxelGrid, t: &MatTable, s: &CellState, center: Vec3, width_m: f32) -> Vec<[u8; 3]> {
    let dir = Vec3::new(-0.55, -0.62, -0.56).normalize();
    let right = dir.cross(Vec3::Y).normalize();
    let up = right.cross(dir);
    let mut out = Vec::with_capacity(W * H);
    for py in 0..H {
        for px in 0..W {
            let (x, y) = (px as f32 - W as f32 / 2.0, H as f32 / 2.0 - py as f32);
            let mut p = (center + (right * x + up * y) * width_m / W as f32 - dir * 40.0) / VOXEL_M;
            let (mut color, mut through) = (Vec3::new(150.0, 190.0, 225.0), Vec3::ONE);
            let mut normal = Vec3::Y;
            let mut wet = false;
            for _ in 0..900 {
                let v = p.floor().as_ivec3();
                let m = w.get(v);
                if !m.is_air() && !(t.is_liquid(m) && wet) {
                    let def = t.get(m);
                    let [r, g, b] = if (v.x + v.y + v.z) & 1 == 0 { def.color_a } else { def.color_b };
                    let light = normal.dot(Vec3::new(0.35, 0.8, 0.5)).max(0.0) * 0.75 + 0.3;
                    let mut c = Vec3::new(r as f32, g as f32, b as f32) * light;
                    if s.is_burning(v) {
                        c = c * 0.2 + Vec3::new(255.0, 130.0, 20.0) * if (v.x * 7 + v.y * 3 + v.z) % 3 == 0 { 1.0 } else { 0.7 };
                    }
                    if t.is_liquid(m) {
                        wet = true;
                        color = c;
                        through = Vec3::splat(0.35);
                    } else {
                        color = if wet { color * (1.0 - through) + c * through } else { c };
                        break;
                    }
                }
                // To the next voxel border.
                let next = Vec3::select(dir.cmpgt(Vec3::ZERO), p.floor() + 1.0, p.ceil() - 1.0);
                let far = (next - p) / dir;
                let step = far.min_element();
                let axis = far.min_position();
                p += dir * step;
                p[axis] = next[axis] + 0.0001 * dir[axis].signum();
                normal = Vec3::ZERO;
                normal[axis] = -dir[axis].signum();
            }
            out.push(color.to_array().map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    out
}

fn main() {
    let Some(folder) = std::env::args().nth(1) else {
        println!("give an existing folder for the pictures");
        return;
    };
    let t = testkit::materials();
    let m = |n: &str| testkit::mat(&t, n);
    let boxes = |w: &mut VoxelGrid, list: &[([i32; 3], [i32; 3], Mat)]| {
        let mut e = Edits::new();
        for (lo, hi, m) in list {
            for y in lo[1]..hi[1] {
                for z in lo[2]..hi[2] {
                    for x in lo[0]..hi[0] {
                        e.set(w, IVec3::new(x, y, z), *m);
                    }
                }
            }
        }
        e
    };
    // Name, first boxes, boxes that start it, place of the first flame, ticks between pictures.
    let clay = m("clay");
    let (planks, thatch, sand, stone) = (m("planks"), m("thatch"), m("sand"), m("stone"));
    let mut hut = vec![
        ([120, 32, 120], [136, 43, 136], planks),
        ([121, 32, 121], [135, 43, 135], Mat::AIR),
        ([126, 32, 135], [130, 40, 136], Mat::AIR),
        ([135, 36, 126], [136, 39, 130], Mat::AIR),
    ];
    for i in 0..8 {
        hut.push(([120, 43 + i, 120 + i], [136, 44 + i, 136 - i], thatch));
        hut.push(([121, 43 + i, 121 + i], [135, 44 + i, 135 - i], Mat::AIR));
    }
    let trees: Vec<_> = (0..3)
        .flat_map(|i| {
            let x = 108 + i * 13;
            [
                ([x, 32, 104], [x + 4, 56, 108], m("oak_log")),
                ([x - 5, 50, 99], [x + 9, 62, 113], m("leaves")),
                ([x, 32, 104], [x + 4, 54, 108], m("oak_log")),
            ]
        })
        .collect();
    let scenes = [
        ("sand", vec![], vec![([118, 60, 118], [138, 80, 138], sand)], None, 25, 14.0, 0),
        (
            "pond",
            vec![
                ([110, 32, 110], [140, 46, 140], clay),
                ([112, 38, 112], [138, 45, 138], Mat::WATER),
                ([112, 45, 112], [138, 46, 138], Mat::AIR),
            ],
            vec![([124, 39, 138], [128, 46, 140], Mat::AIR)],
            None,
            80,
            22.0,
            0,
        ),
        (
            "sea",
            vec![([80, 22, 60], [180, 32, 116], Mat::SEA), ([118, 24, 126], [142, 32, 146], Mat::AIR)],
            vec![([126, 28, 116], [130, 32, 126], Mat::AIR)],
            None,
            14,
            20.0,
            32,
        ),
        ("fire", hut, vec![], Some(IVec3::new(135, 33, 124)), 100, 11.0, 0),
        ("forest", trees, vec![], Some(IVec3::new(111, 40, 107)), 120, 18.0, 0),
        (
            "well",
            vec![
                ([112, 32, 112], [140, 44, 140], stone),
                ([114, 32, 114], [138, 44, 138], Mat::AIR),
                ([120, 32, 114], [124, 38, 138], stone),
            ],
            vec![([126, 50, 118], [138, 62, 130], Mat::WATER)],
            None,
            20,
            13.0,
            0,
        ),
    ];
    for (name, first, then, flame, every, width, sea) in scenes {
        let middle = if name == "forest" { Vec3::new(31.0, 11.0, 28.0) } else { Vec3::new(32.0, 9.0, 32.0) };
        let mut w = testkit::flat_64(&t);
        if sea > 0 {
            w.set_sea_level(sea);
        }
        boxes(&mut w, &first);
        let mut s = CellState::new(Caps::DESKTOP);
        wake_bricks(&mut s, &w, &t, 0..w.brick_count());
        let e = boxes(&mut w, &then);
        wake(&mut s, &w, &e);
        if let Some(at) = flame {
            println!("{name}: lit {}", ignite(&mut s, &w, &t, at));
        }
        let mut image = vec![[0u8; 3]; W * H * 6];
        for shot in 0..6 {
            let part = draw(&w, &t, &s, middle, width);
            let (cx, cy) = (shot % 3, shot / 3);
            for (y, line) in part.chunks(W).enumerate() {
                let at = (cy * H + y) * W * 3 + cx * W;
                image[at..at + W].copy_from_slice(line);
            }
            for i in 0..every {
                let mut e = Edits::new();
                step(&mut w, &t, &mut s, (shot * every + i) as u64, 1, &mut e);
                wake(&mut s, &w, &e);
            }
        }
        let mut file = format!("P6 {} {} 255\n", W * 3, H * 2).into_bytes();
        file.extend(image.as_flattened());
        let path = std::path::Path::new(&folder).join(format!("cells_{name}.ppm"));
        match std::fs::write(&path, file) {
            Ok(()) => println!("{}", path.display()),
            Err(e) => println!("{}: {e}", path.display()),
        }
    }
}
