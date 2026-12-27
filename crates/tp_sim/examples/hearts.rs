//! Raises all six Hearts of a round planet by script and lists the slowest steps. No window.
//! `cargo run --release --locked -p tp_sim --example hearts -- [seed] [test|small|big] [runs]`
//!
//! Equal runs do the same in every step, so the quickest time of a step over all runs is the
//! work of the game, and the rest is the work of other programs.

use std::collections::BTreeMap;
use tp_sim::scenes::Robot;
use tp_sim::{PackSet, PlanetSize, RAISE_HEIGHT, SimConfig};

fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let size = match args.next().as_deref() {
        Some("test") => PlanetSize::Test,
        Some("big") => PlanetSize::Big,
        _ => PlanetSize::Small,
    };
    let runs: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let mut quickest: BTreeMap<u64, (f64, usize)> = BTreeMap::new();
    let mut parts: Vec<(u64, String)> = Vec::new();
    let mut raised = 0;
    for run in 0..runs {
        let mut r = Robot::new(SimConfig::planet(seed, size), PackSet::builtin());
        let brick = r.mat("brick");
        let top = r.build_round_tower(glam::IVec3::ZERO, RAISE_HEIGHT + 0.4, brick);
        for i in 0..r.sim.hearts().len() {
            let way = r.sim.landmarks().stones[i].way;
            let done = r.raise_heart(i, top);
            raised += done.is_ok() as u32;
            if run == 0 {
                parts.push((r.sim.steps(), format!("{way:?}")));
            }
            println!("run {run} {way:?}: {done:?}, {:.0} s, worst step so far {:.1} ms at {}", r.sim.goal().seconds, r.worst_ms, r.worst_step);
        }
        for (step, ms) in r.slow {
            let e = quickest.entry(step).or_insert((ms, 0));
            *e = (e.0.min(ms), e.1 + 1);
        }
    }
    // A step that was quick in one of the runs is not slow.
    let mut slow: Vec<_> = quickest.into_iter().filter(|s| s.1.1 == runs).map(|(step, (ms, _))| (step, ms)).collect();
    slow.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("planet {seed} {size:?}: {raised} of {} Hearts raised; {} steps over {} ms in each of {runs} runs", 6 * runs, slow.len(), Robot::SLOW_MS);
    for (step, ms) in slow.iter().take(12) {
        let part = parts.iter().find(|p| p.0 >= *step).map_or("", |p| &p.1);
        println!("  step {step}: {ms:.1} ms ({part})");
    }
}
