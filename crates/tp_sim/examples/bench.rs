//! Measures the whole simulation against design chapter 15. No window.
//! `cargo run --release --locked -p tp_sim --example bench`
//!
//! Every scene runs three times. All runs do exactly the same work, so each step counts with
//! its fastest time: this leaves out the pauses that other programs cause.

use glam::{IVec3, UVec3, Vec3};
use std::time::Instant;
use tp_core::testkit::{self, mat};
use tp_core::{BlockShape, Caps, Mat, VoxelGrid, voxel_at};
use tp_sim::scenes::Robot;
use tp_sim::{
    Command, DigTool, Event, HeartState, Landmarks, MachineCommand, Mode, PackSet, PlanetSize, Sim, SimConfig, Stats,
    Target, WorldSize,
};

const RUNS: usize = 3;

/// One line of the list. `ms` is compared with the limit of the design.
fn row(name: &str, ms: f64, limit: Option<f64>, work: &str) {
    let (limit, word) = match limit {
        Some(l) if ms <= l => (format!("limit {l:>6.1}"), "ok"),
        Some(l) => (format!("limit {l:>6.1}"), "TOO SLOW"),
        None => ("no limit".into(), ""),
    };
    println!("{name:<44} {ms:>8.2} ms  {limit:<13} {word:<9} {work}");
}

struct Times {
    steps: Vec<f64>,
    robot: Robot,
    /// The longest lists seen.
    most: Stats,
}

impl Times {
    fn worst(&self) -> f64 {
        self.steps.iter().copied().fold(0.0, f64::max)
    }

    fn average(&self) -> f64 {
        self.steps.iter().sum::<f64>() / self.steps.len().max(1) as f64
    }

    fn events(&self, what: impl Fn(&Event) -> bool) -> usize {
        self.robot.events.iter().filter(|e| what(e)).count()
    }
}

/// `prepare` is not measured. `cmds` gives the commands of step `n`.
fn measure(prepare: impl Fn() -> Robot, steps: usize, cmds: impl Fn(&Robot, usize) -> Vec<Command>) -> Times {
    let mut best = vec![f64::INFINITY; steps];
    let mut last = None;
    let mut most = Stats::default();
    let mut hash = None;
    for _ in 0..RUNS {
        let mut r = prepare();
        r.events.clear();
        for (n, ms) in best.iter_mut().enumerate() {
            let c = cmds(&r, n);
            r.worst_ms = 0.0;
            r.act(&c);
            *ms = ms.min(r.worst_ms);
            let s = r.sim.stats();
            most.bodies = most.bodies.max(s.bodies);
            most.cells = most.cells.max(s.cells);
            most.burning = most.burning.max(s.burning);
        }
        let now = r.sim.world().hash();
        assert!(*hash.get_or_insert(now) == now, "the runs differ");
        last = Some(r);
    }
    Times { steps: best, robot: last.expect("at least one run"), most }
}

fn island(size: WorldSize) -> Robot {
    Robot::new(SimConfig::island(1, size), PackSet::builtin())
}

fn flat(change: impl FnOnce(&mut VoxelGrid, &PackSet)) -> Robot {
    let packs = PackSet::builtin();
    let mut w = testkit::flat(&packs.mats, UVec3::new(64, 32, 64), 64);
    change(&mut w, &packs);
    let marks = Landmarks { player: Vec3::new(20.0, 16.0, 20.0), ..Landmarks::default() };
    Robot::with(Sim::with_world(SimConfig::default(), packs, w, marks))
}

fn main() {
    let none = |_: &Robot, _: usize| Vec::new();
    println!("The fastest of {RUNS} runs for every step. A whole step is measured, so for one part of\nthe work the limit is 1.5 ms for a normal step plus the limit of that part.");

    for size in [WorldSize::Small, WorldSize::Big] {
        let mut best = f64::INFINITY;
        let mut info = String::new();
        for _ in 0..RUNS {
            let start = Instant::now();
            let sim = Sim::new(SimConfig::island(1, size), PackSet::builtin());
            best = best.min(start.elapsed().as_secs_f64() * 1e3);
            info = format!("{:?}", sim.world());
        }
        row(&format!("new world, {size:?}"), best, Some(2000.0), &info);
    }

    for size in [WorldSize::Small, WorldSize::Big] {
        let t = measure(|| island(size), 900, |_, n| {
            // Walks in a circle.
            let a = n as f32 * 0.01;
            vec![Command::Move { dir: Vec3::new(a.cos(), 0.0, a.sin()), run: true, jump: n % 90 == 0, fly: false }]
        });
        row(&format!("normal step, {size:?}, average"), t.average(), Some(1.5), &format!("{} creatures", t.robot.sim.beasts().len()));
        row(&format!("normal step, {size:?}, worst"), t.worst(), None, "");
    }

    for size in [PlanetSize::Small, PlanetSize::Big] {
        let mut best = f64::INFINITY;
        let mut info = String::new();
        for _ in 0..RUNS {
            let start = Instant::now();
            let sim = Sim::new(SimConfig::planet(1, size), PackSet::builtin());
            best = best.min(start.elapsed().as_secs_f64() * 1e3);
            info = format!("{:?}", sim.world());
        }
        row(&format!("new planet, {size:?}"), best, None, &info);
        // By day and by night, with hunger, cold and the creatures of the night.
        for (name, mode, height) in [("free building, day", Mode::Free, 0.5), ("adventure, night", Mode::Adventure, -0.5)] {
            let start = || {
                let mut r = Robot::new(SimConfig::planet(1, size), PackSet::builtin());
                r.act(&[Command::SetMode { mode }]);
                let (rules, up, mut c) = (r.sim.rules().clone(), r.up(), *r.sim.clock());
                while (c.sun_height(&rules, up) - height).abs() > 0.05 {
                    c.seconds += 5.0;
                }
                r.sim.set_clock(c.seconds);
                r
            };
            let t = measure(start, 1800, |r, n| {
                let [a, b] = tp_core::sides_of(r.up());
                let turn = n as f32 * 0.004;
                let dir = a * turn.cos() + b * turn.sin();
                vec![Command::Move { dir, run: true, jump: n % 90 == 0, fly: false }]
            });
            let work = format!("{} creatures", t.robot.sim.beasts().len() + t.robot.sim.adventure().critters.len());
            row(&format!("planet {size:?}, {name}, average"), t.average(), Some(1.5), &work);
            let slow: Vec<_> = t.steps.iter().enumerate().filter(|s| *s.1 > 4.0).take(6).collect();
            row(&format!("planet {size:?}, {name}, worst"), t.worst(), None, &format!("above 4 ms: {slow:?}"));
        }
    }

    // A windmill turns, a cart is driven and a crane stands beside.
    let t = measure(
        || {
            let mut r = flat(|_, _| {});
            r.act(&[Command::Teleport { feet: Vec3::new(20.0, 16.0, 24.0) }]);
            for (key, x, z) in [("windmill", 100, 90), ("crane", 100, 130), ("cart", 70, 110)] {
                let key = format!("contraptions:{key}");
                r.act(&[Command::Machine(MachineCommand::Stamp { key, at: IVec3::new(x, 64, z), turns: 0, mirror: false })]);
            }
            r
        },
        900,
        |r, n| {
            let first = r.sim.machines().parts().nth(n / 10).and_then(|p| p.1.cells.first().map(|c| c.0));
            match first {
                Some(v) if n % 10 == 0 => vec![Command::Machine(MachineCommand::Use { target: Target::World(v) })],
                _ => Vec::new(),
            }
        },
    );
    row("windmill, crane and cart, average", t.average(), Some(1.5), &format!("{} moving bodies", t.most.bodies));
    row("windmill, crane and cart, worst", t.worst(), None, "");

    for (size, seed) in [(WorldSize::Small, 1), (WorldSize::Big, 1), (WorldSize::Big, 10)] {
        let fallen = || {
            let mut r = Robot::new(SimConfig::island(seed, size), PackSet::builtin());
            r.fell_tower();
            r
        };
        let t = measure(fallen, 900, none);
        let s = t.robot.sim.goal();
        let awake = matches!(s.heart, HeartState::Awake { .. });
        let work = format!("{} voxels toppled, Heart awake: {awake}", s.toppled);
        row(&format!("tower falls, {size:?} {seed}, worst step"), t.worst(), Some(10.0), &work);
        row(&format!("tower falls, {size:?} {seed}, average"), t.average(), None, "");
    }

    // On the smallest island the fallen tower lies in the ring, so the quake breaks it again.
    for (size, seed) in [(WorldSize::Big, 1), (WorldSize::Test, 11)] {
        let ready = || {
            let mut r = Robot::new(SimConfig::island(seed, size), PackSet::builtin());
            r.fell_tower();
            r.wait(20.0);
            let feet = r.sim.landmarks().bell + Vec3::new(2.0, 0.0, 2.0);
            r.act(&[Command::Teleport { feet }]);
            r
        };
        let t = measure(ready, 1300, |_, n| if n == 0 { vec![Command::RingBell] } else { Vec::new() });
        let work = format!("{} parts came loose", t.events(|e| matches!(e, Event::Loose { .. })));
        row(&format!("quake, {size:?} {seed}, worst step"), t.worst(), None, &work);
        row(&format!("quake, {size:?} {seed}, average"), t.average(), None, "");
    }

    // 64 cubes of 8 x 8 x 8 voxels lose their posts at once.
    let t = measure(
        || {
            flat(|w, p| {
                let stone = mat(&p.mats, "stone");
                for n in 0..64 {
                    let at = IVec3::new(100 + n % 8 * 12, 90, 100 + n / 8 * 12);
                    w.fill_box(at, at + 8, stone);
                    w.fill_box(IVec3::new(at.x + 3, 64, at.z + 3), IVec3::new(at.x + 5, 90, at.z + 5), stone);
                }
            })
        },
        600,
        |_, n| {
            if n != 0 {
                return Vec::new();
            }
            let mut c = Vec::new();
            for n in 0..64 {
                // Near enough to each half.
                if n % 32 == 0 {
                    c.push(Command::Teleport { feet: Vec3::new(37.0, 17.0, 30.0 + n as f32 * 0.375) });
                }
                for k in 0..4 {
                    let at = IVec3::new(103 + n % 8 * 12 + k % 2, 88, 103 + n / 8 * 12 + k / 2);
                    c.push(Command::SetVoxel { at, mat: Mat::AIR });
                }
            }
            c
        },
    );
    row("64 bodies of 500 voxels fall, worst step", t.worst(), None, &format!("{} bodies at once", t.most.bodies));
    row("64 bodies of 500 voxels fall, average", t.average(), Some(8.0), "");

    // Bites into the tower, two per second for each of 30 places.
    let t = measure(|| island(WorldSize::Small), 900, |r, n| {
        let Some(s) = r.sim.landmarks().stones.first() else { return Vec::new() };
        let feet = Vec3::new(s.min.x as f32 * 0.25 - 2.0, s.min.y as f32 * 0.25 + 2.0, s.min.z as f32 * 0.25 + 2.0);
        if n == 0 {
            return vec![Command::Teleport { feet }, Command::Move { dir: Vec3::ZERO, run: false, jump: false, fly: true }];
        }
        if n % 30 != 0 {
            return Vec::new();
        }
        let at = IVec3::new(s.min.x, s.min.y + 10 + (n as i32 / 90) % 5, s.min.z + 4 + (n as i32 / 90) % 8);
        vec![Command::Dig { target: Target::World(at), normal: IVec3::NEG_X, tool: DigTool::Pick }; 3]
    });
    row("pick bites, worst step", t.worst(), Some(1.5 + 1.0), &format!("{} bites broke something", t.events(|e| matches!(e, Event::Broke { .. }))));

    let jars = |count: i32| {
        measure(|| island(WorldSize::Small), 900, move |r, n| {
            if n != 0 {
                return Vec::new();
            }
            let hut = r.sim.landmarks().hut;
            let mut c = vec![Command::Teleport { feet: hut + Vec3::new(0.0, 9.0, 0.0) }];
            for n in 0..count {
                let at = hut + Vec3::new((n % 5) as f32 * 1.5 - 3.0, 0.3 + (n / 20) as f32 * 2.0, (n / 5 % 4) as f32 * 1.5 - 2.0);
                c.push(Command::UseItem { item: "core:blast_jar".into(), at: Some(if count == 1 { hut + Vec3::Y * 0.3 } else { at }) });
            }
            c
        })
    };
    for count in [1, 40] {
        let t = jars(count);
        row(
            &format!("{count} blast jar(s) in the hut, worst step"),
            t.worst(),
            (count == 1).then_some(1.5 + 6.0),
            &format!("{} blasts, {} parts, {} bodies at once", t.events(|e| matches!(e, Event::Blast { .. })), t.events(|e| matches!(e, Event::Loose { .. })), t.most.bodies),
        );
    }

    // Sand and water poured from high up beside a burning wood.
    let t = measure(
        || {
            let mut r = flat(|w, p| {
                w.fill_box(IVec3::new(60, 64, 60), IVec3::new(100, 90, 100), mat(&p.mats, "leaves"));
                w.fill_box(IVec3::new(110, 70, 60), IVec3::new(170, 100, 100), mat(&p.mats, "sand"));
                w.fill_box(IVec3::new(60, 70, 110), IVec3::new(120, 100, 170), Mat::WATER);
            });
            let mut c = vec![Command::Teleport { feet: Vec3::new(22.0, 24.0, 22.0) }];
            for n in 0..30 {
                c.push(Command::Ignite { target: Target::World(IVec3::new(62 + n % 6 * 6, 89, 62 + n / 6 * 6)) });
            }
            // Wakes the sand and the water.
            let sand = r.mat("sand");
            let water = voxel_at(Vec3::new(22.0, 25.2, 28.0));
            c.push(Command::Pour { at: water });
            c.push(Command::PlaceBlock { leaf: IVec3::new(30, 25, 20), shape: BlockShape::Cube, turn: 0, mat: sand });
            r.act(&c);
            r
        },
        600,
        none,
    );
    let work = format!("at most {} moving, {} burning", t.most.cells, t.most.burning);
    row("sand, water and fire, average step", t.average(), Some(1.5 + 3.0), &work);
    row("sand, water and fire, worst step", t.worst(), None, "");

    // Saving in the middle of the round, in the largest world.
    let mut r = island(WorldSize::Big);
    r.fell_tower();
    r.wait(6.0);
    r.wait_for(3.0, |r| r.sim.can_save());
    let (mut pack, mut load, mut bytes) = (f64::INFINITY, f64::INFINITY, Vec::new());
    for _ in 0..RUNS {
        let start = Instant::now();
        bytes = tp_save::encode(&r.sim.to_save());
        pack = pack.min(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        let back = tp_save::decode(&bytes).and_then(|s| Sim::from_save(s, PackSet::builtin(), Caps::here()));
        load = load.min(start.elapsed().as_secs_f64() * 1e3);
        assert!(back.is_ok_and(|b| b.world().hash() == r.sim.world().hash()), "the save is not the same");
    }
    row("save after the tower fell, Big", pack, Some(200.0), &format!("{} KB", bytes.len() / 1024));
    row("load it again, Big", load, None, "makes the world anew and puts the changes on top");
}
