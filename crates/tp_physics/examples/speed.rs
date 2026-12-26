//! Measures the physics without a window. Numbers for design chapters 6.7 and 15.
//! `cargo run --locked --release -p tp_physics --example speed`

use glam::{IVec3, Quat, Vec3};
use std::time::Instant;
use tp_core::testkit::{block, flat_64, mat, materials, tower};
use tp_core::{Caps, Cause, Edits, Mat, MatTable, Piece, VoxelGrid, hash01, voxel_at, voxel_center};
use tp_physics::{Bodies, PhysOut};

fn piece(grid: VoxelGrid) -> Piece {
    Piece { grid, origin: IVec3::ZERO, burning: Vec::new(), cause: Cause::Cut }
}

/// Bodies of about 500 voxels: cube, wall, beam, plate, hollow box, rough lump.
fn kinds(m: Mat) -> Vec<VoxelGrid> {
    let mut hollow = VoxelGrid::for_voxels(IVec3::splat(16));
    tower(&mut hollow, IVec3::ZERO, 10, 14, 1, m);
    let mut lump = VoxelGrid::for_voxels(IVec3::splat(16));
    for n in 0..1728 {
        let v = IVec3::new(n % 12, n / 144, n / 12 % 12);
        if (v.as_vec3() - 5.5).length() + 1.5 * hash01(1, 0, v, 0) < 5.6 {
            lump.set(v, m);
        }
    }
    vec![
        block(IVec3::splat(8), m),
        block(IVec3::new(2, 16, 16), m),
        block(IVec3::new(4, 32, 4), m),
        block(IVec3::new(16, 4, 8), m),
        hollow,
        lump,
    ]
}

fn hills(t: &MatTable) -> VoxelGrid {
    let mut w = flat_64(t);
    for n in 0..256 * 256 {
        let (x, z) = (n % 256, n / 256);
        let (fx, fz) = (x as f32 * 0.25, z as f32 * 0.25);
        let h = 28.0
            + 4.0 * (fx * 0.5).sin() * (fz * 0.4).cos()
            + 1.6 * hash01(3, 0, IVec3::new(x, 0, z), 0);
        w.fill_box(IVec3::new(x, h as i32, z), IVec3::new(x + 1, 40, z + 1), Mat::AIR);
    }
    w
}

/// Runs the same scene three times and takes the fastest time of each step. All runs do
/// exactly the same work, so this leaves out the pauses that other programs cause.
fn run(name: &str, w: &VoxelGrid, t: &MatTable, make: &dyn Fn() -> Bodies, seconds: usize) -> Bodies {
    let (mut out, e) = (PhysOut::default(), Edits::new());
    let mut all = vec![f64::INFINITY; seconds * 60];
    let mut hits = Vec::new();
    let mut b = make();
    for again in 0..3 {
        if again > 0 {
            b = make();
        }
        hits.push(0);
        for ms in &mut all {
            let start = Instant::now();
            b.step(w, t, &e, &mut out);
            *ms = ms.min(start.elapsed().as_secs_f64() * 1e3);
            hits[again] += out.hits.len();
        }
    }
    assert!(hits.iter().all(|&h| h == hits[0]), "the runs differ: {hits:?}");
    let hits = hits[0];
    let average = all.iter().sum::<f64>() / all.len() as f64;
    let second = |s: usize| all[s * 60..(s + 1) * 60].iter().sum::<f64>() / 60.0;
    let busy = (0..seconds).map(second).fold(0.0, f64::max);
    all.sort_by(f64::total_cmp);
    let (mut inside, mut voxels) = (0, 0);
    for id in b.ids() {
        let (pos, rot) = b.pose(id);
        for (v, _) in b.piece(id).unwrap().grid.filled() {
            voxels += 1;
            inside += t.is_solid(w.get(voxel_at(pos + rot * voxel_center(v)))) as u32;
        }
    }
    println!(
        "{name}: average {average:.2} ms, busiest second {busy:.2} ms, 99 of 100 below {:.2} ms, \
         worst {:.2} ms, {hits} hits, {inside} of {voxels} voxels inside the ground, {} ground bricks",
        all[all.len() * 99 / 100],
        all[all.len() - 1],
        b.ground_bricks(),
    );
    b
}

fn main() {
    let t = materials();
    let stone = mat(&t, "stone");
    let flat = flat_64(&t);
    let hills = hills(&t);
    for (name, w) in [("flat", &flat), ("hills", &hills)] {
        for n in [64, 24] {
            let kinds = kinds(stone);
            let make = || {
                let mut b = Bodies::new(Caps::DESKTOP);
                for i in 0..n {
                    let at = Vec3::new((i % 3) as f32, (i / 9) as f32, (i / 3 % 3) as f32);
                    let axis = Vec3::new(1.0, 0.3, 0.5).normalize();
                    b.add_at(
                        &t,
                        piece(kinds[i % kinds.len()].clone()),
                        Vec3::new(24.0, 12.0, 24.0) + at * 6.5,
                        Quat::from_axis_angle(axis, i as f32 * 0.7),
                        Vec3::ZERO,
                        Vec3::ZERO,
                    );
                }
                b
            };
            run(&format!("{n} bodies of 500 voxels, {name}"), w, &t, &make, 10);
        }
        // The Topplestone of design chapter 11, already leaning.
        let mut g = VoxelGrid::for_voxels(IVec3::new(20, 96, 20));
        tower(&mut g, IVec3::ZERO, 20, 96, 4, stone);
        let make = || {
            let mut b = Bodies::new(Caps::DESKTOP);
            let at = Vec3::new(20.0, 9.5, 30.0);
            b.add_at(&t, piece(g.clone()), at, Quat::from_rotation_z(-0.3), Vec3::ZERO, Vec3::ZERO);
            b
        };
        let start = Instant::now();
        make();
        println!("tower of 24,576 voxels made in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        let b = run(&format!("one falling tower, {name}"), w, &t, &make, 8);
        let id = b.ids().next();
        let start = Instant::now();
        let plan = id.and_then(|id| b.stamp(id, w)).map_or(0, |p| p.len());
        println!("landing plan of {plan} voxels in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    }
}
