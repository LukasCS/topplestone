//! Speed of the cell rules at their caps. Run it with
//! `cargo run --locked --release -p tp_cells --example bench`

use glam::{IVec3, UVec3};
use std::time::Instant;
use tp_cells::{CellState, FIRE_EVERY, ignite_ball, step, wake, wake_bricks};
use tp_core::{Caps, Edits, Mat, VoxelGrid, hash01, testkit};

struct Row {
    name: &'static str,
    w: VoxelGrid,
    s: CellState,
    first: u64,
}

fn main() {
    let t = testkit::materials();
    let m = |n: &str| testkit::mat(&t, n);
    for (title, caps, limit) in [("desktop", Caps::DESKTOP, 3.0), ("browser caps", Caps::BROWSER, 4.0)] {
        // The real size of the island: 256 x 64 x 256 m.
        let flat = testkit::flat(&t, UVec3::new(128, 32, 128), 64);
        let mut rows = Vec::new();
        let mut add = |name, w: VoxelGrid, fire: bool, first| {
            let mut s = CellState::new(caps);
            if fire {
                ignite_ball(&mut s, &w, &t, glam::Vec3::new(105.0, 20.0, 105.0), 9.0);
            } else {
                wake_bricks(&mut s, &w, &t, 0..w.brick_count());
            }
            rows.push(Row { name, w, s, first });
        };
        let scatter = |part: f32, mat: Mat| {
            let mut w = flat.clone();
            for i in 0..90 * 90 * 40 {
                let v = IVec3::new(400 + i % 90, 80 + i / 8100, 400 + i / 90 % 90);
                if hash01(1, 0, v, 0) < part {
                    w.set(v, mat);
                }
            }
            w
        };
        let boxed = |lo: [i32; 3], hi: [i32; 3], mat| {
            let mut w = flat.clone();
            w.fill_box(lo.into(), hi.into(), mat);
            w
        };
        add("sand rain, 65,000 loose grains", scatter(0.2, m("sand")), false, 0);
        add("sand block 30 x 30 x 30 falls", boxed([400, 80, 400], [430, 110, 430], m("sand")), false, 0);
        add("water rain, 65,000 loose voxels", scatter(0.2, Mat::WATER), false, 0);
        add("water block 30 x 30 x 30 falls", boxed([400, 80, 400], [430, 110, 430], Mat::WATER), false, 0);
        add("water block spreads on the ground", boxed([400, 64, 400], [430, 94, 430], Mat::WATER), false, 0);
        let mut w = boxed([300, 40, 300], [500, 64, 500], Mat::AIR);
        w.set_sea_level(64);
        w.fill_box(IVec3::new(300, 40, 300), IVec3::new(302, 64, 500), Mat::SEA);
        add("sea fills a basin of 50 x 50 x 6 m", w, false, 0);
        add("fire in a block of planks", boxed([400, 64, 400], [440, 100, 440], m("planks")), true, FIRE_EVERY);
        println!("{title}: at most {} cells, {} flames, limit {limit} ms", caps.cells, caps.burning);
        for r in rows {
            // Each scene runs 5 times with the same result. For each tick the fastest run
            // counts, because other programs on the computer disturb the slower ones.
            let mut best: Vec<(f64, f64)> = Vec::new();
            let (mut most, mut moved, mut e) = (0, 0, Edits::new());
            for _ in 0..5 {
                let (mut w, mut s) = (r.w.clone(), r.s.clone());
                for i in 0..200 {
                    let busy = s.active() + s.burning().len();
                    if busy == 0 {
                        break;
                    }
                    let tick = if r.first > 0 { i as u64 * r.first } else { i as u64 };
                    e.clear();
                    let start = Instant::now();
                    step(&mut w, &t, &mut s, tick, 1, &mut e);
                    let half = start.elapsed();
                    wake(&mut s, &w, &e);
                    let (all, waking) = (start.elapsed(), start.elapsed() - half);
                    let (all, waking) = (all.as_secs_f64() * 1e3, waking.as_secs_f64() * 1e3);
                    if best.len() <= i {
                        best.push((all, waking));
                    } else {
                        best[i] = (best[i].0.min(all), best[i].1.min(waking));
                    }
                    most = most.max(busy);
                    moved = moved.max(e.changes.len());
                }
            }
            let n = best.len() as f64;
            println!(
                "  {:36} average {:5.2} ms ({:.2} for waking), worst {:5.2} ms, {n} ticks, up to {most} awake, {moved} edits per tick",
                r.name,
                best.iter().map(|b| b.0).sum::<f64>() / n,
                best.iter().map(|b| b.1).sum::<f64>() / n,
                best.iter().map(|b| b.0).fold(0.0, f64::max),
            );
        }
    }
}
