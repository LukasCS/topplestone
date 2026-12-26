//! Plays the whole round by script and prints what happens. No window.
//! `cargo run --release --locked -p tp_sim --example play -- [seed] [test|small|big]`

use tp_sim::scenes::Robot;
use tp_sim::{Event, PackSet, SimConfig, WorldSize};

fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let size = match args.next().as_deref() {
        Some("small") => WorldSize::Small,
        Some("big") => WorldSize::Big,
        _ => WorldSize::Test,
    };
    let mut r = Robot::new(SimConfig { seed, size, ..SimConfig::default() }, PackSet::builtin());
    let result = r.play_round();
    for e in &r.events {
        match e {
            Event::Hit { .. } | Event::Broke { .. } | Event::Placed { .. } => {}
            Event::Landed { voxels, .. } | Event::Loose { voxels, .. } if *voxels < 30 => {}
            e => println!("{e:?}"),
        }
    }
    println!("result: {result:?}\n{:?}\n{:?}", r.sim.goal(), r.sim.stats());
    println!("heart at {:?}, {} steps, worst step {:.1} ms at {}", r.sim.heart_place(), r.sim.steps(), r.worst_ms, r.worst_step);
}
