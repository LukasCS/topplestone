//! Pictures of the creatures, the cart and the stations, without a window and without the
//! graphics card: every pixel is worked out by the processor.
//!
//! `cargo run --release -p tp_adventure --features joined --example bodies -- <folder>`
//! writes one picture (PPM) for each row of poses.

use glam::{IVec3, Quat, Vec3};
use std::path::{Path, PathBuf};
use tp_adventure::beasts::{Critter, HillState, Mind, NesterState, NightState};
use tp_adventure::craft::Station;
use tp_adventure::joined::load_bodies;
use tp_adventure::tame::Cart;
use tp_adventure::yard::Yard;
use tp_adventure::{Bag, Rules, pack};
use tp_core::{MatTable, VoxelGrid};
use tp_data::PackFile;

/// One box of voxels in the scene.
struct Thing<'a> {
    grid: &'a VoxelGrid,
    voxel_m: f32,
    pos: Vec3,
    back: Quat,
    turn: Quat,
    stone: bool,
}

struct Scene<'a> {
    things: Vec<Thing<'a>>,
    mats: &'a MatTable,
}

struct Hit {
    distance: f32,
    normal: Vec3,
    color: Vec3,
    glow: f32,
}

impl Scene<'_> {
    fn ray(&self, from: Vec3, dir: Vec3, max: f32) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for t in &self.things {
            let limit = best.as_ref().map_or(max, |b| b.distance);
            let (o, d) = (t.back * (from - t.pos) / t.voxel_m, t.back * dir);
            let size = t.grid.size_voxels();
            let inv = Vec3::ONE / d;
            let (a, b) = (-o * inv, (size.as_vec3() - o) * inv);
            let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
            if near > far || near * t.voxel_m > limit {
                continue;
            }
            let mut v = (o + d * (near + 1e-3)).floor().as_ivec3().clamp(IVec3::ZERO, size - 1);
            let step = d.signum().as_ivec3();
            let mut next = ((v + step.max(IVec3::ZERO)).as_vec3() - o) * inv;
            let enter = a.min(b);
            let mut axis = if enter.x >= enter.y && enter.x >= enter.z {
                0
            } else if enter.y >= enter.z {
                1
            } else {
                2
            };
            let mut at = near;
            while at * t.voxel_m < limit {
                let m = t.grid.get(v);
                if !m.is_air() {
                    let mut n = Vec3::ZERO;
                    n[axis] = -step[axis] as f32;
                    let def = self.mats.get(m);
                    let k = ((v.x * 73 + v.y * 37 + v.z * 151) & 7) as f32 / 7.0;
                    let c = |c: [u8; 3]| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0;
                    let mut color = c(def.color_a).lerp(c(def.color_b), k);
                    let mut glow = def.glow;
                    if t.stone {
                        let grey = color.dot(Vec3::new(0.3, 0.5, 0.2));
                        color = Vec3::new(0.40, 0.41, 0.45) * (0.55 + 0.7 * grey);
                        glow = 0.0;
                    }
                    best = Some(Hit { distance: at * t.voxel_m, normal: t.turn * n, color: color * color, glow });
                    break;
                }
                axis = if next.x <= next.y && next.x <= next.z {
                    0
                } else if next.y <= next.z {
                    1
                } else {
                    2
                };
                at = next[axis];
                v[axis] += step[axis];
                next[axis] += inv[axis].abs();
                if v[axis] < 0 || v[axis] >= size[axis] {
                    break;
                }
            }
        }
        // The ground.
        if dir.y < 0.0 {
            let d = -from.y / dir.y;
            if d > 0.0 && d < best.as_ref().map_or(max, |b| b.distance) {
                let p = from + dir * d;
                let light = ((p.x.floor() + p.z.floor()) as i32 & 1) as f32 * 0.02;
                let color = Vec3::new(0.24, 0.36, 0.15) + light;
                best = Some(Hit { distance: d, normal: Vec3::Y, color, glow: 0.0 });
            }
        }
        best
    }

    fn color(&self, from: Vec3, dir: Vec3, night: bool) -> Vec3 {
        let sun = Vec3::new(0.55, 0.75, 0.6).normalize();
        let (sun_c, sky_c) = if night {
            (Vec3::new(0.10, 0.13, 0.22), Vec3::new(0.05, 0.06, 0.11))
        } else {
            (Vec3::new(1.15, 1.02, 0.85), Vec3::new(0.32, 0.40, 0.52))
        };
        let Some(h) = self.ray(from, dir, 80.0) else {
            let k = dir.y.clamp(0.0, 1.0);
            return if night {
                Vec3::new(0.03, 0.04, 0.08).lerp(Vec3::new(0.01, 0.01, 0.03), k)
            } else {
                Vec3::new(0.62, 0.75, 0.88).lerp(Vec3::new(0.25, 0.45, 0.78), k)
            };
        };
        let p = from + dir * h.distance + h.normal * 0.004;
        let mut light = Vec3::ZERO;
        let facing = h.normal.dot(sun).max(0.0);
        if facing > 0.0 && self.ray(p, sun, 60.0).is_none() {
            light += sun_c * facing;
        }
        // Light of the sky, less where something is near.
        let x = h.normal.any_orthonormal_vector();
        let z = h.normal.cross(x);
        let mut open = 0.0;
        for i in 0..12 {
            let a = i as f32 * 2.4;
            let r = ((i as f32 + 0.5) / 12.0).sqrt() * 0.95;
            let d = x * a.cos() * r + z * a.sin() * r + h.normal * (1.0 - r * r).sqrt();
            open += self.ray(p, d, 1.2).map_or(1.0, |h| h.distance / 1.2 * 0.6);
        }
        light += sky_c * (open / 12.0) * (0.6 + 0.4 * h.normal.y);
        h.color * light + h.color * h.glow * 1.6
    }
}

struct Shot {
    name: &'static str,
    night: bool,
    /// Height of the picture in metres.
    high: f32,
    cells: usize,
}

const CELL: usize = 420;

fn draw(folder: &Path, shot: &Shot, scenes: &[Scene]) {
    let (w, h) = (CELL * shot.cells, CELL);
    let mut rgb = vec![0u8; w * h * 3];
    let cam_dir = Vec3::new(-0.62, -0.34, -0.72).normalize();
    let right = cam_dir.cross(Vec3::Y).normalize();
    let up = right.cross(cam_dir);
    // One thread for each picture of the row, at most three.
    let cells: Vec<Vec<[u8; 3]>> = std::thread::scope(|s| {
        let mut out = Vec::new();
        for group in scenes.chunks(3) {
            let jobs: Vec<_> = group
                .iter()
                .map(|scene| {
                    s.spawn(move || {
                        let target = Vec3::Y * shot.high * 0.40;
                        let eye = target - cam_dir * shot.high * 2.6;
                        let mut px = Vec::with_capacity(CELL * CELL);
                        for y in 0..CELL {
                            for x in 0..CELL {
                                let mut c = Vec3::ZERO;
                                for (i, j) in [(0.25, 0.25), (0.75, 0.75)] {
                                    let u = (x as f32 + i) / CELL as f32 - 0.5;
                                    let v = 0.5 - (y as f32 + j) / CELL as f32;
                                    let d = (cam_dir * 2.4 + right * u + up * v).normalize();
                                    let one = scene.color(eye, d, shot.night);
                                    c += one / (one + 0.55) * 1.45;
                                }
                                let c = (c * 0.5).clamp(Vec3::ZERO, Vec3::ONE).map(|v| v.powf(1.0 / 2.2)) * 255.0;
                                px.push([c.x as u8, c.y as u8, c.z as u8]);
                            }
                        }
                        px
                    })
                })
                .collect();
            out.extend(jobs.into_iter().filter_map(|j| j.join().ok()));
        }
        out
    });
    for (i, px) in cells.iter().enumerate() {
        for (k, c) in px.iter().enumerate() {
            let at = (k / CELL * w + i * CELL + k % CELL) * 3;
            rgb[at..at + 3].copy_from_slice(c);
        }
    }
    let path = folder.join(format!("{}.ppm", shot.name));
    let mut file = format!("P6\n{w} {h}\n255\n").into_bytes();
    file.extend(&rgb);
    match std::fs::write(&path, file) {
        Ok(()) => println!("{}", path.display()),
        Err(e) => eprintln!("{}: {e}", path.display()),
    }
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let only = std::env::args().nth(2);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/core");
    let core: Vec<PackFile> = ["pack.toml", "materials.toml"]
        .iter()
        .filter_map(|n| Some(PackFile { path: format!("core/{n}"), text: std::fs::read_to_string(dir.join(n)).ok()? }))
        .collect();
    let files = pack::builtin_files();
    let (set, bodies, problems) = load_bodies(&core, &files);
    problems.iter().for_each(|p| println!("{p}"));
    let rules: Rules = pack::load(&files);
    let mut world = Yard::empty(IVec3::splat(8));
    world.center = None;

    // Creature, and its states with the seconds in them and the speed.
    type Pose = (Mind, f32, Vec3);
    let nester = |state| Mind::Nester { state, nest: None, gift_day: 0 };
    let hill = |state| Mind::Hill { state };
    let night = |state| Mind::Night { state, lit: 0.0, brave: 0.0, bright: 0.0, wary: false };
    let fly = Vec3::new(0.0, 0.5, 6.0);
    let step = Vec3::Z;
    let rows: Vec<(Shot, &str, Vec<Pose>, bool)> = vec![
        (
            Shot { name: "crownwing", night: false, high: 1.9, cells: 5 },
            "adventure:crownwing",
            vec![
                (nester(NesterState::Sit), 1.0, Vec3::ZERO),
                (nester(NesterState::Build { at: Vec3::ZERO }), 0.2, Vec3::ZERO),
                (nester(NesterState::Roam), 0.12, fly),
                (nester(NesterState::Roam), 0.42, fly),
                (nester(NesterState::Roam), 4.6, Vec3::Z * 6.0),
            ],
            false,
        ),
        (
            Shot { name: "ambleknoll", night: false, high: 13.0, cells: 4 },
            "adventure:ambleknoll",
            vec![
                (hill(HillState::Walk { to: Vec3::Z }), 1.0, step * 0.45),
                (hill(HillState::Walk { to: Vec3::Z }), 4.0, step * 0.45),
                (hill(HillState::Stand { seconds: 9.0 }), 3.0, Vec3::ZERO),
                (hill(HillState::Rest), 9.0, Vec3::ZERO),
            ],
            false,
        ),
        (
            Shot { name: "gloamer", night: false, high: 2.9, cells: 5 },
            "adventure:gloamer",
            vec![
                (night(NightState::Lurk), 0.5, step * 2.2),
                (night(NightState::Come), 0.5, step * 5.2),
                (night(NightState::Wind), 0.55, Vec3::ZERO),
                (night(NightState::Rest), 0.25, Vec3::ZERO),
                (night(NightState::Stone), 1.0, Vec3::ZERO),
            ],
            false,
        ),
        (
            Shot { name: "gloamer_night", night: true, high: 2.9, cells: 3 },
            "adventure:gloamer",
            vec![
                (night(NightState::Lurk), 0.8, step * 2.2),
                (night(NightState::Wind), 0.55, Vec3::ZERO),
                (night(NightState::Dig), 0.8, Vec3::ZERO),
            ],
            false,
        ),
        (
            Shot { name: "gloamer_back", night: false, high: 2.9, cells: 3 },
            "adventure:gloamer",
            vec![
                (night(NightState::Lurk), 0.5, step * 2.2),
                (night(NightState::Come), 0.9, step * 5.2),
                (night(NightState::Flee), 0.7, step * 5.2),
            ],
            true,
        ),
    ];
    for (shot, key, poses, behind) in &rows {
        if only.as_deref().is_some_and(|o| o != shot.name) {
            continue;
        }
        let (Some(model), Some(def), Some(body)) = (set.creature(key), rules.beasts.get(*key), bodies.get(*key))
        else {
            println!("{key} is missing");
            continue;
        };
        let scenes: Vec<Scene> = poses
            .iter()
            .enumerate()
            .map(|(i, (mind, time, vel))| {
                let lift = if vel.length() > 5.5 { 0.6 } else { 0.0 };
                let mut c = Critter::new(key, def, 1, Vec3::Y * lift, &world);
                c.mind = mind.clone();
                c.time = *time;
                c.motion.vel = *vel;
                c.walked = i as f32 * 0.43 + 0.3;
                c.facing = if *behind { Vec3::new(-0.5, 0.0, -1.0) } else { Vec3::new(-0.05, 0.0, 1.0) }.normalize();
                let stone = c.is_stone();
                let things = c
                    .poses(def, body, &world)
                    .into_iter()
                    .zip(&model.parts)
                    .map(|((pos, turn), part)| Thing {
                        grid: &part.grid,
                        voxel_m: model.voxel_m,
                        pos,
                        back: turn.inverse(),
                        turn,
                        stone,
                    })
                    .collect();
                Scene { things, mats: &set.mats }
            })
            .collect();
        draw(&folder, shot, &scenes);
    }

    // The cart.
    if only.as_deref().is_none_or(|o| o == "cart")
        && let (Some(model), Some(body)) = (set.creature("adventure:cart"), bodies.get("adventure:cart"))
    {
        let scenes: Vec<Scene> = [Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.1), Vec3::new(-1.0, 0.0, 0.4)]
            .iter()
            .enumerate()
            .map(|(i, front)| {
                let mut c = Cart::new(1, Vec3::ZERO, *front, 1);
                c.rolled = i as f32 * 0.2;
                c.inside = Bag::new(1);
                let things = c
                    .poses(&world, body)
                    .into_iter()
                    .zip(&model.parts)
                    .map(|((pos, turn), p)| Thing {
                        grid: &p.grid,
                        voxel_m: model.voxel_m,
                        pos,
                        back: turn.inverse(),
                        turn,
                        stone: false,
                    })
                    .collect();
                Scene { things, mats: &set.mats }
            })
            .collect();
        draw(&folder, &Shot { name: "cart", night: false, high: 3.4, cells: 3 }, &scenes);
    }

    // The stations, built out of the voxels that the rules give.
    if only.as_deref().is_none_or(|o| o == "stations") {
        let keys = ["workbench", "campfire", "kiln", "bed", "chest"];
        let grids: Vec<VoxelGrid> = keys
            .iter()
            .filter_map(|k| rules.stations.get(&format!("adventure:{k}")))
            .map(|def| {
                let s = Station { key: def.key.clone(), at: Vec3::new(4.0, 0.0, 4.0), front: Vec3::Z, inside: Bag::new(0) };
                let mut g = VoxelGrid::for_voxels(IVec3::splat(32));
                for (p, m) in s.voxels(&world, def) {
                    if let Some(m) = set.mats.find(m) {
                        g.set(tp_core::voxel_at(p), m);
                    }
                }
                g
            })
            .collect();
        let scenes: Vec<Scene> = grids
            .iter()
            .map(|g| Scene {
                things: vec![Thing {
                    grid: g,
                    voxel_m: 0.25,
                    pos: Vec3::new(-4.0, 0.0, -4.0),
                    back: Quat::IDENTITY,
                    turn: Quat::IDENTITY,
                    stone: false,
                }],
                mats: &set.mats,
            })
            .collect();
        draw(&folder, &Shot { name: "stations", night: false, high: 3.4, cells: scenes.len() }, &scenes);
    }
}
