//! How long one step of the game takes while a Topplestone of the planet falls: the rules after
//! each bite, making the body, its fall, its landing, and sand and water after that. Every scene runs three times, and for
//! each step the quickest run counts, because other programs use the processor too.
//!
//! `cargo run --release -p tp_worldgen --example fall [small|big]`

use glam::{IVec3, Vec3};
use std::time::Instant;
use tp_break::{Budget, Quake, ReachMap, after_edit, take_out};
use tp_core::*;
use tp_data::PackSet;
use tp_physics::{Bodies, PhysOut};
use tp_worldgen::{PlanetSize, WorldKind, climate_pack, generate_world};

fn packs() -> PackSet {
    let read = |path: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/");
        let text = std::fs::read_to_string(format!("{dir}{path}")).unwrap_or_default();
        tp_data::PackFile { path: path.into(), text }
    };
    let mut files: Vec<_> = ["core/pack.toml", "core/materials.toml", "core/items.toml"].map(read).into();
    files.extend(climate_pack());
    PackSet::from_files(&files, None)
}

/// Times of all steps in milliseconds, and what the slowest one did.
type Steps = Vec<(f64, [f64; 4])>;

fn fall(world: &VoxelGrid, reach: &ReachMap, t: &MatTable, stone: &tp_worldgen::Stone) -> (Steps, f32) {
    let (mut w, mut reach) = (world.clone(), reach.clone());
    let info = *w.info();
    let mut b = Bodies::new(Caps::DESKTOP);
    let mut out = PhysOut::default();
    let mut cells = tp_cells::CellState::new(Caps::DESKTOP);
    let mut after = None;
    // What landed in the last step. The rules know it from `settle`.
    let mut still = Edits::new();
    let mut steps = Vec::new();
    let mut e = Edits::new();
    let heart = info.corner(stone.heart + 1);
    let mut low = heart.length();
    let mut mine: Option<(BodyId, Vec3)> = None;
    let foot = stone.heart.with_y(stone.min.y) - IVec3::new(9, 0, 9);
    for n in 0..60 * 24 {
        let start = Instant::now();
        // The player: a bite of 1 m every 6 steps, all through the foot from one side to the
        // other, and through everything that holds the tower from outside.
        // Sand, water and fire, 20 times per second. They see what the last step changed.
        if n % 3 == 0 {
            tp_cells::step(&mut w, t, &mut cells, n / 3, 1, &mut e);
        }
        if n % 6 == 0 && mine.is_none() && after.is_none() {
            let k = n as i32 / 6;
            let (row, col) = (k / 9 - 2, k % 9 - 2);
            for v in 0..6 * 4 * 4 {
                let at = foot + IVec3::new(row * 4 + v % 4, 3 + v / 16, col * 4 + v / 4 % 4);
                if t.is_solid(w.get(at)) && w.get(at) != Mat::HEART {
                    e.set(&mut w, at, Mat::AIR);
                }
            }
        }
        let mut rule = Edits::new();
        rule.changes.extend(e.changes.iter().skip(still.changes.len()));
        rule.bricks.extend(&e.bricks);
        let parts = after_edit(&w, t, &mut reach, &rule, Budget::default(), Quake::Calm);
        tp_cells::wake(&mut cells, &w, &e);
        let rules = start.elapsed().as_secs_f64();
        for l in parts {
            let p = take_out(&mut w, &l, &mut e);
            let has = p.grid.filled().any(|(_, m)| m == Mat::HEART);
            let at = heart - p.home_point();
            if p.grid.solid_count() >= Caps::MIN_BODY_VOXELS
                && let Some(id) = b.add(t, p, Vec3::ZERO, Vec3::ZERO)
                && has
            {
                mine = Some((id, at));
            }
        }
        let made = start.elapsed().as_secs_f64();
        b.step(&w, t, &e, &mut out);
        let moved = start.elapsed().as_secs_f64();
        let mut next = Edits::new();
        still.clear();
        let mut landed = false;
        for id in out.rested.clone() {
            // One landing in each step.
            if !landed && let Some(plan) = b.stamp(id, &w) {
                next.apply(&mut w, &plan);
                reach.settle(&w, t, &plan);
                still.append(&next);
                b.remove(id);
                landed = true;
            }
        }
        e = next;
        let all = start.elapsed().as_secs_f64();
        steps.push((all * 1e3, [rules, made - rules, moved - made, all - moved].map(|s| s * 1e3)));
        if let Some((id, at)) = mine {
            if !b.contains(id) {
                // The step after the landing has all of its voxels to look at.
                after = Some(n);
                mine = None;
                continue;
            }
            let (pos, turn) = b.pose(id);
            low = low.min((pos + turn * at).length());
        }
        if after.is_some_and(|at| n > at + 30) {
            break;
        }
    }
    (steps, heart.length() - low)
}

fn main() {
    let packs = packs();
    let t = &packs.mats;
    let size = match std::env::args().nth(1).as_deref() {
        Some("big") => PlanetSize::Big,
        _ => PlanetSize::Small,
    };
    let start = Instant::now();
    let (w, marks) = generate_world(1, WorldKind::Planet(size), &packs);
    println!("{size:?} planet made in {:.2} s, {} MB", start.elapsed().as_secs_f64(), w.memory() >> 20);
    let start = Instant::now();
    let reach = ReachMap::new(&w, t);
    println!("reach map in {:.2} s", start.elapsed().as_secs_f64());
    for stone in &marks.stones {
        let runs: Vec<_> = (0..3).map(|_| fall(&w, &reach, t, stone)).collect();
        let n = runs.iter().map(|r| r.0.len()).min().unwrap_or(0);
        let best: Steps = (0..n)
            .map(|i| runs.iter().map(|r| r.0[i]).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default())
            .collect();
        let slow = (0..n).max_by(|&a, &b| best[a].0.total_cmp(&best[b].0)).unwrap_or(0);
        let (ms, [rules, made, moved, landed]) = best.get(slow).copied().unwrap_or_default();
        let raw = runs.iter().flat_map(|r| &r.0).map(|s| s.0).fold(0.0, f64::max);
        println!(
            "{:?}: {n} steps, the Heart falls {:.1} m, worst step {ms:.2} ms (step {slow}: rules {rules:.2}, \
             body {made:.2}, physics {moved:.2}, landing {landed:.2}), worst of any run {raw:.2} ms",
            stone.way, runs[0].1
        );
    }
}
