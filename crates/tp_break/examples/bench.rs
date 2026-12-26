//! Measures the rules on a 256 m world. No window.
//! `cargo run --release --locked -p tp_break --example bench`

use glam::{IVec3, UVec3, Vec3};
use std::hint::black_box;
use std::time::Instant;
use tp_break::{Budget, Quake, ReachMap, after_edit, blast, split, take_out};
use tp_core::testkit::{self, mat};
use tp_core::{Blast, Edits, Effect, Mat, MatTable, VoxelGrid, hash01, voxel_center, voxel_corner};

struct Game {
    t: MatTable,
    w: VoxelGrid,
    reach: ReachMap,
}

fn ball(at: Vec3, radius: f32, power: f32) -> Blast {
    Blast { at, effect: Effect { radius, power, ..Effect::default() } }
}

impl Game {
    /// Prints the worst tick and the number of ticks.
    fn run(&mut self, name: &str, mut e: Edits, mood: Quake) {
        let (mut worst, mut sum, mut take, mut ticks, mut voxels, mut parts) = (0.0f64, 0.0, 0.0f64, 0, 0, 0);
        loop {
            let start = Instant::now();
            let loose = after_edit(&self.w, &self.t, &mut self.reach, &e, Budget::default(), mood);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            e = Edits::new();
            for l in &loose {
                voxels += take_out(&mut self.w, l, &mut e).grid.solid_count();
                parts += 1;
            }
            take = take.max(start.elapsed().as_secs_f64() * 1000.0);
            worst = worst.max(ms);
            sum += ms;
            ticks += 1;
            if !self.reach.busy() {
                break;
            }
        }
        println!(
            "{name:<34} worst tick {worst:7.3} ms, sum {sum:8.3} ms in {ticks:3} ticks, \
             {parts:3} parts, {voxels:6} voxels, taking out {take:.3} ms"
        );
    }

    fn blast(&mut self, b: &[Blast]) -> Edits {
        let mut e = Edits::new();
        for b in b {
            let plan = blast(&self.w, &self.t, b);
            e.apply(&mut self.w, &plan);
        }
        e
    }
}

fn main() {
    let t = testkit::materials();
    let mut w = testkit::flat(&t, UVec3::new(128, 32, 128), 100);
    let stone = mat(&t, "stone");
    // Rolling hills, so that not every brick is uniform.
    for x in 0..256 {
        for z in 0..256 {
            let h = 8.0 * ((x as f32 / 23.0).sin() + (z as f32 / 31.0).cos()) + 20.0;
            let lo = IVec3::new(x * 4, 100, z * 4);
            w.fill_box(lo, lo + IVec3::new(4, h as i32, 4), stone);
            w.fill_box(lo + IVec3::Y * h as i32, lo + IVec3::new(4, h as i32 + 2, 4), mat(&t, "grass"));
        }
    }
    // A cave of 20 x 20 m with 5 m of rock above it.
    w.fill_box(IVec3::new(700, 60, 700), IVec3::new(780, 90, 780), Mat::AIR);
    let foot = IVec3::new(200, 150, 200);
    w.fill_box(foot - IVec3::new(30, 50, 30), foot + IVec3::new(50, 0, 50), stone);
    let clear = foot - IVec3::new(30, 0, 30);
    w.fill_box(clear, clear + IVec3::new(80, 106, 80), Mat::AIR);
    testkit::tower(&mut w, foot, 20, 96, 4, mat(&t, "old_stone"));
    // 60 trees.
    for i in 0..60u32 {
        let r = |salt| (hash01(3, 0, IVec3::splat(i as i32), salt) * 900.0) as i32 + 60;
        let (x, z) = (r(1), r(2));
        let y = (0..256).rev().find(|&y| !w.get(IVec3::new(x, y, z)).is_air()).unwrap_or(0);
        let foot = IVec3::new(x, y + 1, z);
        w.fill_box(foot + IVec3::new(-8, 16, -8), foot + IVec3::new(12, 32, 12), mat(&t, "leaves"));
        w.fill_box(foot, foot + IVec3::new(4, 24, 4), mat(&t, "oak_log"));
    }
    let start = Instant::now();
    let reach = ReachMap::new(&w, &t);
    println!("{:<34} {:.1} ms for {w:?}", "reading the world", start.elapsed().as_secs_f64() * 1000.0);
    let mut g = Game { t, w, reach };
    let top = |g: &Game, x: i32, z: i32| {
        let y = (0..256).rev().find(|&y| !g.w.get(IVec3::new(x, y, z)).is_air()).unwrap_or(0);
        voxel_center(IVec3::new(x, y, z))
    };

    g.run("nothing to do", Edits::new(), Quake::Calm);
    let at = top(&g, 500, 500);
    for i in 0..3 {
        let e = g.blast(&[ball(at - Vec3::Y * 0.5 * i as f32, 0.5, 300.0)]);
        g.run("pick bite in a hill", e, Quake::Calm);
    }
    let e = g.blast(&[ball(voxel_corner(foot + IVec3::new(0, 8, 10)), 0.5, 300.0)]);
    g.run("pick bite in the tower", e, Quake::Calm);
    let at = top(&g, 400, 500);
    let e = g.blast(&[ball(at, 3.0, 100.0)]);
    g.run("blast jar on a hill", e, Quake::Calm);
    let e = g.blast(&[ball(at - Vec3::Y * 3.0, 3.0, 100.0)]);
    g.run("blast jar 3 m deep", e, Quake::Calm);
    let quake = Quake::Shaking { center: voxel_corner(foot), radius: 24.0 };
    g.run("quake at the tower", Edits::new(), quake);
    g.run("end of the quake", Edits::new(), Quake::Calm);

    let mut e = Edits::new();
    for i in 0..12 * 2 * 20 {
        let at = foot + IVec3::new(i % 12, 4 + i / 12 % 2, i / 24);
        e.set(&mut g.w, at, Mat::AIR);
    }
    let start = Instant::now();
    let copy = Game { t: g.t.clone(), w: g.w.clone(), reach: g.reach.clone() };
    println!("{:<34} {:.1} ms", "(copy of world and spans)", start.elapsed().as_secs_f64() * 1000.0);
    g.run("tower topples", e, Quake::Calm);
    g = copy;
    let jars: Vec<Blast> =
        (0..40).map(|i| ball(top(&g, 300 + i % 8 * 20, 300 + i / 8 * 20), 3.0, 100.0)).collect();
    let e = g.blast(&jars);
    g.run("40 jars at once", e, Quake::Calm);
    let e = g.blast(&[ball(voxel_corner(IVec3::new(740, 90, 740)), 1.0, 300.0)]);
    g.run("cave-in, 20 m wide", e, Quake::Calm);

    // The worst case for rule 1: a floating slab with more leaves than one tick may visit.
    let mut e = Edits::new();
    let lo = IVec3::new(224, 240, 100);
    g.w.fill_box(lo, lo + IVec3::new(800, 4, 800), stone);
    g.reach = ReachMap::new(&g.w, &g.t);
    e.set(&mut g.w, lo, Mat::AIR);
    g.run("floating slab, 200 x 200 m", e, Quake::Calm);

    let body = testkit::block(IVec3::new(60, 24, 20), stone);
    let start = Instant::now();
    for _ in 0..20 {
        black_box(split(&body));
    }
    println!("{:<34} {:.3} ms", "split of a whole body, 28,800", start.elapsed().as_secs_f64() * 50.0);
}
