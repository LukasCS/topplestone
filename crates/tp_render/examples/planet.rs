//! Draws scenes of a round planet without a window and measures the graphics card.
//!
//! cargo run -p tp_render --example planet -- <folder> [scene ...]       pictures, 1600 x 900
//! cargo run -p tp_render --example planet -- --time [width height]      times only
//! With the word `small` the small planet is drawn.
//!
//! The planet and everything on it are made from `tp_core` alone; the real one comes from
//! `tp_worldgen`.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::math::{Quat, Vec3};
use bevy::prelude::{App, AssetServer};
use std::path::PathBuf;
use std::time::Instant;
use tp_core::glam::IVec3;
use tp_core::testkit::{ground_at, mat, materials, planet};
use tp_core::{Mat, MatTable, PlanetShape, VoxelGrid, WorldShape, hash01};
use tp_render::shot::{Shot, Studio};
use tp_render::{Burst, CrumbKind, Crumbs, Glow, GridStyle, Look};

const SEED: u64 = 5;

struct Site {
    g: VoxelGrid,
    t: MatTable,
    shape: PlanetShape,
    lamps: Vec<Vec3>,
    heart: Vec3,
}

impl Site {
    fn new(shape: PlanetShape) -> Site {
        let t = materials();
        let begin = Instant::now();
        let g = planet(&t, shape, SEED);
        println!("planet made in {:.2} s: {:?}", begin.elapsed().as_secs_f32(), g);
        let mut s = Site { g, t, shape, lamps: Vec::new(), heart: Vec3::ZERO };
        let begin = Instant::now();
        s.trees();
        s.village();
        s.wonders();
        println!("trees and houses in {:.2} s", begin.elapsed().as_secs_f32());
        s
    }

    /// Address on a face, counted from its middle, `up` voxels over the ground.
    fn spot(&self, face: usize, x: i32, z: i32, up: i32) -> IVec3 {
        let v = self.shape.atlas(face, IVec3::new(self.shape.face / 2 + x, self.shape.layers - 2, self.shape.face / 2 + z));
        ground_at(&self.g, &self.t, self.g.info().center(v)) + IVec3::Y * up
    }

    fn place(&self, face: usize, x: i32, z: i32, up: f32) -> Vec3 {
        let v = self.spot(face, x, z, 0);
        let sea = self.shape.natural_sea();
        let p = self.g.info().center(v.with_y(v.y.max(sea)));
        p + p.normalize() * up
    }

    /// A place over the level ground of the village.
    fn yard(&self, x: i32, z: i32, up: f32) -> Vec3 {
        let n = self.shape.face / 2;
        let v = self.shape.atlas(2, IVec3::new(n + x, self.shape.natural_sea() + 8, n + z));
        let p = self.g.info().center(v);
        p + p.normalize() * up
    }

    /// Fills a box that stands on `foot`; walls of houses may go over a border of a face.
    fn fill(&mut self, lo: IVec3, size: IVec3, m: Mat) {
        for y in lo.y..lo.y + size.y {
            for z in lo.z..lo.z + size.z {
                for x in lo.x..lo.x + size.x {
                    self.g.set(IVec3::new(x, y, z), m);
                }
            }
        }
    }

    fn trees(&mut self) {
        let (log, leaves, grass) = (mat(&self.t, "oak_log"), mat(&self.t, "leaves"), mat(&self.t, "grass"));
        let n = self.shape.face;
        let count = n * n / 160;
        for k in 0..count {
            let r = |s| hash01(31, 0, IVec3::new(k, 0, 0), s);
            let (face, x, z) = ((r(0) * 6.0) as usize, (r(1) * n as f32) as i32 - n / 2, (r(2) * n as f32) as i32 - n / 2);
            // Forests with clearings between them.
            let v = self.spot(face, x, z, 0);
            let up = self.g.info().up_at(self.g.info().center(v)) * n as f32 / 90.0;
            let wood = (up.x * 1.3 + (up.y * 1.1).sin() * 2.0).sin() + (up.z * 1.2 + up.x * 0.7).cos();
            if wood < 0.45 || self.g.get(v - IVec3::Y) != grass || (face == 2 && x.abs().max(z.abs()) < 90) {
                continue;
            }
            let height = 9 + (r(3) * 9.0) as i32;
            self.fill(v - IVec3::new(1, 0, 1), IVec3::new(2, height, 2), log);
            let wide = 5 + (r(4) * 3.0) as i32;
            for (y, w) in [(height - 3, wide), (height, wide), (height + 3, wide - 2)] {
                self.fill(v + IVec3::new(-w, y, 1 - w), IVec3::new(2 * w - 1, 3, 2 * w - 3), leaves);
                self.fill(v + IVec3::new(1 - w, y, -w), IVec3::new(2 * w - 3, 3, 2 * w - 1), leaves);
            }
        }
    }

    fn house(&mut self, v: IVec3, size: IVec3, wall: &str) {
        let [wall, beam, roof, floor, glass, lamp] =
            [wall, "oak_log", "thatch", "planks", "glass", "lamp"].map(|n| mat(&self.t, n));
        let (w, h, d) = (size.x, size.y, size.z);
        self.fill(v - IVec3::Y * 4, IVec3::new(w, 4, d), mat(&self.t, "old_stone"));
        self.fill(v, size, wall);
        for (x, z) in [(0, 0), (w - 2, 0), (0, d - 2), (w - 2, d - 2)] {
            self.fill(v + IVec3::new(x, 0, z), IVec3::new(2, h, 2), beam);
        }
        self.fill(v + IVec3::new(2, 0, 2), IVec3::new(w - 4, h, d - 4), Mat::AIR);
        self.fill(v + IVec3::new(2, 0, 2), IVec3::new(w - 4, 1, d - 4), floor);
        self.fill(v + IVec3::new(w / 2 - 2, 1, 0), IVec3::new(4, 8, 2), Mat::AIR);
        for x in [5, w - 9] {
            self.fill(v + IVec3::new(x, 5, 0), IVec3::new(4, 4, 1), glass);
            self.fill(v + IVec3::new(x, 5, 1), IVec3::new(4, 4, 1), Mat::AIR);
            self.fill(v + IVec3::new(x, 5, d - 1), IVec3::new(4, 4, 1), glass);
            self.fill(v + IVec3::new(x, 5, d - 2), IVec3::new(4, 4, 1), Mat::AIR);
        }
        for k in 0..=d / 2 {
            self.fill(v + IVec3::new(-2, h + k, k - 2), IVec3::new(w + 4, 2, d + 4 - 2 * k), roof);
            if k > 1 {
                self.fill(v + IVec3::new(2, h + k - 2, k + 1), IVec3::new(w - 4, 2, (d - 2 - 2 * k).max(0)), Mat::AIR);
            }
        }
        // A lamp inside, and one beside the door.
        let inside = v + IVec3::new(w / 2, h - 3, d / 2);
        let outside = v + IVec3::new(w / 2 + 5, 9, -2);
        for (at, edge) in [(inside, 3), (outside, 2)] {
            self.fill(at, IVec3::splat(edge), lamp);
            let middle = self.g.info().point(at.as_dvec3() + edge as f64 * 0.5);
            self.lamps.push(middle);
        }
    }

    fn village(&mut self) {
        let shape = self.shape;
        let ground = [("dirt", 4, 3), ("grass", 1, 1), ("", 0, 0)];
        for (name, below, high) in ground {
            // Level ground for the houses. The hills around it stay.
            for x in -70i32..70 {
                for z in -60i32..64 {
                    let edge = ((x.abs() - 58).max(z.abs() - 50).max(0) as f32 * 1.4) as i32;
                    let foot = shape.atlas(2, IVec3::new(shape.face / 2 + x, shape.natural_sea() + 8, shape.face / 2 + z));
                    if below > 0 {
                        self.fill(foot - IVec3::Y * below, IVec3::new(1, high, 1), mat(&self.t, name));
                    } else if !self.g.get(foot + IVec3::Y * edge).is_air() {
                        self.fill(foot + IVec3::Y * edge, IVec3::new(1, 200, 1), Mat::AIR);
                        self.fill(foot + IVec3::Y * (edge - 1), IVec3::ONE, mat(&self.t, "grass"));
                    }
                }
            }
        }
        let at = |x: i32, z: i32| shape.atlas(2, IVec3::new(shape.face / 2 + x, shape.natural_sea() + 8, shape.face / 2 + z));
        let houses = [(-52, -34, "old_stone"), (-14, -48, "brick"), (30, -36, "old_stone"), (-56, 14, "planks"), (38, 12, "brick")];
        for (x, z, wall) in houses {
            self.house(at(x, z), IVec3::new(26, 13, 20), wall);
        }
        // Paths between the houses, and lamp posts.
        let gravel = mat(&self.t, "gravel");
        self.fill(at(-60, -8) - IVec3::Y, IVec3::new(120, 1, 6), gravel);
        self.fill(at(-3, -50) - IVec3::Y, IVec3::new(6, 1, 90), gravel);
        for (x, z) in [(-30, -10), (18, -10), (-6, 24), (52, -10)] {
            self.fill(at(x, z), IVec3::new(2, 11, 2), mat(&self.t, "oak_log"));
            self.fill(at(x, z) + IVec3::Y * 11, IVec3::splat(2), mat(&self.t, "lamp"));
            self.lamps.push(self.g.info().point((at(x, z) + IVec3::new(1, 12, 1)).as_dvec3()));
        }
        // The tower with the Heart on top.
        let foot = at(-10, 34);
        let stone = mat(&self.t, "old_stone");
        for k in 0..7 {
            let w = 20 - k;
            self.fill(foot + IVec3::new(k, k * 10, k), IVec3::new(2 * w - 20, 10, 2 * w - 20), stone);
            self.fill(foot + IVec3::new(k + 2, k * 10, k + 2), IVec3::new(2 * w - 24, 9, 2 * w - 24), Mat::AIR);
            self.fill(foot + IVec3::new(k - 1, k * 10 + 8, k - 1), IVec3::new(2 * w - 18, 2, 2 * w - 18), mat(&self.t, "brick"));
        }
        self.fill(foot + IVec3::new(8, 70, 8), IVec3::splat(4), Mat::HEART);
        self.heart = self.g.info().point((foot + IVec3::new(10, 72, 10)).as_dvec3());
    }

    /// A wall over the border of two faces, a tower on the point where three faces meet.
    fn wonders(&mut self) {
        let n = self.shape.face;
        let brick = mat(&self.t, "brick");
        let old = mat(&self.t, "old_stone");
        let v = self.spot(2, n / 2 - 1, 40, 0);
        for x in -40..40 {
            let foot = v + IVec3::new(x, -4, 0);
            let high = if (x + 40) / 4 % 2 == 0 { 20 } else { 17 };
            self.fill(foot, IVec3::new(1, high, 4), brick);
        }
        let corner = Vec3::new(1.0, 1.0, 1.0).normalize();
        let top = self.shape.radius(self.shape.natural_sea()) as f32 + 12.0;
        for (v, away) in self.g.ball(corner * top, 5.0) {
            self.g.set(v, if away > 4.0 { old } else { Mat::AIR });
        }
    }
}

/// The sun `hour` hours after midnight at the village.
fn sun(hour: f32) -> Vec3 {
    let axis = Vec3::new(0.25, 0.30, 0.95).normalize();
    let noon = (Vec3::Y - axis * axis.y).normalize();
    Quat::from_axis_angle(axis, (hour / 24.0 - 0.5) * std::f32::consts::TAU) * noon
}

fn look(s: &Site, hour: f32) -> Look {
    let mut glows: Vec<Glow> =
        s.lamps.iter().map(|&at| Glow { at, color: [1.0, 0.66, 0.30], radius: 7.5 }).collect();
    glows.push(Glow { at: s.heart, color: [1.0, 0.45, 0.22], radius: 16.0 });
    Look { sun_dir: sun(hour), moon_dir: sun(hour + 11.0), glows, time: 12.0, lamp_shadows: true, ..Look::default() }
}

const SCENES: [&str; 22] = [
    "day", "street", "forest", "hill", "shore", "seam", "corner", "dawn", "dusk", "night", "stars", "moon", "lamps", "leave", "low_orbit",
    "space", "terminator", "dark_side", "limb", "clouds", "shaft", "falling",
];

struct View {
    eye: Vec3,
    at: Vec3,
    up: Option<Vec3>,
    hour: f32,
}

fn view(s: &Site, name: &str) -> View {
    let n = s.shape.face;
    let r = s.shape.radius(s.shape.natural_sea()) as f32;
    let v = |eye: Vec3, at: Vec3, hour: f32| View { eye, at, up: None, hour };
    let town = s.place(2, 0, 0, 0.0);
    // From the side of the village where the hills are.
    match name {
        "street" => v(s.yard(62, 2, 1.7), s.yard(-30, 8, 4.0), 10.0),
        "forest" => v(s.place(2, 100, 60, 1.8), s.place(2, 190, 130, 4.0), 9.0),
        "hill" => v(s.place(2, 150, -150, 9.0), s.place(2, 0, 0, 2.0), 15.5),
        "shore" => v(s.place(4, 0, -120, 2.4), s.place(4, 60, 0, 0.0), 6.5),
        "seam" => v(s.place(2, n / 2 - 60, 70, 7.0), s.place(2, n / 2 - 1, 40, 2.0), 11.0),
        "corner" => v(Vec3::new(1.0, 1.35, 1.0).normalize() * (r + 27.0), Vec3::ONE.normalize() * (r + 8.0), 9.0),
        "dawn" => v(s.yard(-56, -2, 2.5), s.yard(40, 4, 8.0), 6.35),
        "dusk" => v(s.yard(58, -14, 3.0), s.yard(-30, 8, 9.0), 17.9),
        "night" => v(s.yard(30, -78, 9.0), s.yard(-10, 10, 4.0), 23.0),
        "stars" => v(s.yard(16, -76, 5.0), s.yard(0, 20, 22.0), 1.5),
        "lamps" => v(s.yard(26, 0, 1.7), s.yard(-18, -40, 1.6), 22.0),
        "low_orbit" => v(town.normalize() * (r + 95.0) + Vec3::new(60.0, 0.0, -60.0), town, 9.5),
        "space" => View { up: Some(Vec3::Y), ..v(Vec3::new(330.0, 420.0, 330.0), Vec3::ZERO, 10.5) },
        "terminator" => View { up: Some(Vec3::Y), ..v(Vec3::new(-120.0, 560.0, -330.0), Vec3::ZERO, 18.0) },
        "dark_side" => View { up: Some(Vec3::Y), ..v(Vec3::new(60.0, 470.0, 90.0), Vec3::ZERO, 22.5) },
        "limb" => View { up: Some(Vec3::Y), ..v(Vec3::new(0.0, 170.0, -350.0), Vec3::new(0.0, 235.0, 0.0), 7.0) },
        "clouds" => v(town.normalize() * (r + 72.0), s.place(2, 330, 330, 20.0), 10.0),
        "shaft" => {
            let side = Vec3::new(-0.5, 0.0, 0.8).normalize() * 14.0;
            v(s.place(2, 200, 200, 14.0) + side, s.place(2, 200, 200, -6.0), 12.0)
        }
        "falling" => v(s.yard(24, -6, 3.0), s.yard(-6, 40, 7.0), 14.0),
        "moon" => {
            let eye = s.place(2, 90, 100, 3.0);
            v(eye, eye + sun(3.0 + 11.0) * 30.0 - eye.normalize() * 8.0, 3.0)
        }
        "leave" => v(town.normalize() * (r + 48.0) + Vec3::new(30.0, 0.0, 40.0), town + Vec3::new(-70.0, 0.0, -90.0), 10.0),
        _ => v(s.yard(80, -80, 10.0), s.yard(-10, 10, 6.0), 10.5),
    }
}

/// Cuts the tower into pieces and lets them fall to the side.
fn cut_tower(s: &mut Site, studio: &mut Studio) -> Vec<tp_render::GridHandle> {
    let begin = Instant::now();
    let foot = s.shape.atlas(2, IVec3::new(s.shape.face / 2 - 10, s.shape.natural_sea() + 8, s.shape.face / 2 + 34));
    let mut handles = Vec::new();
    let mut bricks = std::collections::BTreeSet::new();
    for part in 0..3 {
        let mut leaves: std::collections::BTreeMap<[i32; 3], u64> = Default::default();
        for y in 20 + part * 20..40 + part * 20 {
            for z in -4..26 {
                for x in -4..26 {
                    let at = foot + IVec3::new(x, y, z);
                    if !s.g.get(at).is_air() {
                        let q = at & 3;
                        *leaves.entry((at >> 2i32).to_array()).or_default() |= 1 << (q.x + 4 * q.z + 16 * q.y);
                    }
                }
            }
        }
        let leaves: Vec<_> = leaves.into_iter().map(|(l, m)| (IVec3::from_array(l), m)).collect();
        let (piece, _) = s.g.copy_out(&leaves);
        let WorldShape::Patch(home) = piece.info().shape else { continue };
        for (l, _) in &leaves {
            for i in 0..64 {
                let v = *l * 4 + IVec3::new(i & 3, i >> 4, i >> 2 & 3);
                if v.y >= foot.y + 20 {
                    s.g.set(v, Mat::AIR);
                    bricks.extend(s.g.brick_index_of_voxel(v));
                }
            }
        }
        let h = studio.scene().add_grid(&piece, 0.25);
        let k = part as f32;
        let turn = Quat::from_axis_angle(Vec3::new(0.4, 0.1, 0.9).normalize(), 0.10 + 0.32 * k);
        let middle = s.place(2, 0, 44, 5.0 + 5.0 * k);
        let home = home.home_point().as_vec3();
        let pos = middle + turn * (home - middle) + Vec3::new(-2.4 * k * k, 0.5 - 0.9 * k, 0.0);
        studio.scene().set_pose(h, pos, turn);
        handles.push(h);
    }
    let bricks: Vec<u32> = bricks.into_iter().collect();
    studio.scene().update_bricks(&s.g, &bricks);
    println!("tower cut in {:.1} ms", begin.elapsed().as_secs_f32() * 1e3);
    handles
}

/// A hole straight through the planet.
fn dig_shaft(s: &mut Site, studio: &mut Studio) {
    let up = s.place(2, 200, 200, 0.0).normalize().as_dvec3();
    let top = s.shape.radius(s.shape.layers - 1);
    let begin = Instant::now();
    let mut bricks = std::collections::BTreeSet::new();
    let mut d = -top;
    while d < top {
        if d.abs() > s.shape.radius(0) - 4.0 {
            for (v, _) in s.g.ball((up * d).as_vec3(), 5.0) {
                if !s.g.set(v, Mat::AIR).is_air() {
                    bricks.extend(s.g.brick_index_of_voxel(v));
                }
            }
        }
        d += 1.5;
    }
    let bricks: Vec<u32> = bricks.into_iter().collect();
    let dug = begin.elapsed();
    let begin = Instant::now();
    studio.scene().update_bricks(&s.g, &bricks);
    println!("shaft: {} bricks dug in {:.0} ms, copied in {:.1} ms", bricks.len(), dug.as_secs_f32() * 1e3, begin.elapsed().as_secs_f32() * 1e3);
}

/// With TP_SHADERS=<folder of the .wesl files> the shaders are read from there, so that a change
/// in them is seen without building the program again.
fn other_shaders(app: &mut App) {
    let Some(folder) = std::env::var_os("TP_SHADERS").map(PathBuf::from) else { return };
    for name in ["data", "bent", "air", "shade", "voxels"] {
        let file = folder.join(format!("{name}.wesl"));
        let Ok(text) = std::fs::read(&file) else {
            eprintln!("{} cannot be read", file.display());
            continue;
        };
        let path = PathBuf::from(format!("tp_render/gpu/{name}.wesl"));
        app.world_mut().resource_mut::<EmbeddedAssetRegistry>().insert_asset(file, &path, text);
        app.world().resource::<AssetServer>().reload(format!("embedded://tp_render/gpu/{name}.wesl"));
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let small = args.iter().any(|a| a == "small");
    args.retain(|a| a != "small");
    let time_only = args.first().is_some_and(|a| a == "--time");
    let folder = PathBuf::from(args.first().cloned().unwrap_or_else(|| "target/pictures/planet".into()));
    let mut size = (1600, 900);
    if time_only {
        let number = |k: usize, or| args.get(k).and_then(|a| a.parse().ok()).unwrap_or(or);
        size = (number(1, 2560), number(2, 1440));
    }
    let wanted: Vec<&String> = args.iter().skip(1).collect();

    let mut s = Site::new(if small { PlanetShape::SMALL } else { PlanetShape::BIG });
    let mut studio = Studio::new(other_shaders);
    let mut first = true;
    let begin = Instant::now();
    studio.scene().set_materials(&s.t);
    studio.scene().upload_world(&s.g);
    println!("scene copy in {:.0} ms, {} mixed bricks", begin.elapsed().as_secs_f32() * 1e3, studio.scene().pool_used());

    for name in SCENES {
        if !time_only && !wanted.is_empty() && !wanted.iter().any(|w| *w == name) {
            continue;
        }
        let v = view(&s, name);
        let mut handles = Vec::new();
        let mut bursts = Vec::new();
        match name {
            "shaft" => dig_shaft(&mut s, &mut studio),
            "falling" => {
                handles = cut_tower(&mut s, &mut studio);
                for k in 0..5 {
                    let at = s.place(2, -8 + 6 * k, 32, 0.6);
                    bursts.push(Burst { kind: CrumbKind::Dust, at, radius: 1.5, color: [190, 180, 160], count: 40, speed: 3.0 });
                    bursts.push(Burst { kind: CrumbKind::Chips, at, radius: 1.5, color: [170, 160, 140], count: 40, speed: 6.0 });
                }
            }
            _ => {}
        }
        let mut look = look(&s, v.hour);
        if name == "falling" {
            look.glows.pop();
        }
        studio.scene().set_look(look);
        let shot = Shot {
            width: size.0,
            height: size.1,
            eye: v.eye,
            look_at: v.at,
            up: v.up,
            view_degrees: if name == "space" { 45.0 } else { 70.0 },
            warm_up: 60,
        };
        let mut n = 0;
        let begin = Instant::now();
        let picture = studio.draw(&shot, |w| {
            n += 1;
            if n % 40 == 14 {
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
                if std::mem::take(&mut first) {
                    println!("first picture after {:.1} s: the shaders were made", begin.elapsed().as_secs_f32());
                }
                println!("{name:10} {} x {}  gpu {:.2} ms", p.width, p.height, p.report.gpu_ms.unwrap_or(-1.0));
                if !time_only && let Err(e) = p.save(&folder.join(format!("{name}.png"))) {
                    eprintln!("{e}");
                }
            }
        }
        for h in handles {
            studio.scene().set_style(h, GridStyle::Solid);
            studio.scene().remove_grid(h);
        }
    }
    println!("graphics memory for bricks in use: {:.0} %", studio.scene().pool_share() * 100.0);
}
