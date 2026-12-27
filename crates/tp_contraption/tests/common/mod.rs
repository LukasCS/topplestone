//! A small simulation around `Machines`: break rules, physics, hits and landing in the order
//! that `tp_contraption` asks for. The real one is `tp_sim`.
#![allow(dead_code)]

pub mod rigs;

use glam::{IVec3, Vec3};
use tp_break::{Budget, Quake, ReachMap};
use tp_contraption::*;
use tp_core::*;
use tp_physics::{Bodies, PhysOut, Struck};

pub const G: i32 = 16;

pub struct Lab {
    pub t: MatTable,
    pub w: VoxelGrid,
    pub reach: ReachMap,
    pub bodies: Bodies,
    pub m: Machines,
    /// For the break rules.
    pub edits: Edits,
    /// Became ground again: for all but the break rules.
    pub parked: Edits,
    pub events: Vec<Event>,
    pub wind: Vec3,
    pub steps: u32,
    /// Voxels broken by hits.
    pub crushed: usize,
    /// Slowest `Machines::step` so far.
    pub slowest: std::time::Duration,
    pub total: std::time::Duration,
}

pub fn parts(t: &MatTable) -> Parts {
    let mut p = Parts::default();
    let text = include_str!("../../pack/contraptions/machines/parts.machine");
    assert_eq!(p.read("contraptions", "parts.machine", text, t), []);
    p
}

pub fn mats() -> MatTable {
    let set = tp_data::PackSet::builtin();
    for m in ["iron", "copper", "dark_stone", "oak_log", "planks", "wool_white", "wool_red", "brick", "stone"] {
        assert!(set.mats.find(&format!("core:{m}")).is_some(), "{m}");
    }
    set.mats
}

impl Lab {
    /// Flat stone ground; the lowest free layer is `G`.
    pub fn new(size: IVec3) -> Lab {
        let t = mats();
        let w = testkit::flat(&t, (size / 8).as_uvec3(), G);
        Lab::with(t, w)
    }

    pub fn with(t: MatTable, w: VoxelGrid) -> Lab {
        let m = Machines::new(parts(&t));
        let reach = ReachMap::new(&w, &t);
        Lab {
            t,
            w,
            reach,
            bodies: Bodies::new(Caps::DESKTOP),
            m,
            edits: Edits::new(),
            parked: Edits::new(),
            events: Vec::new(),
            wind: Vec3::ZERO,
            steps: 0,
            crushed: 0,
            slowest: Default::default(),
            total: Default::default(),
        }
    }

    pub fn mat(&self, n: &str) -> Mat {
        testkit::mat(&self.t, n)
    }

    /// Box with size, on the ground: y counts from `G`.
    pub fn fill(&mut self, at: [i32; 3], size: [i32; 3], m: &str) {
        let m = if m == "air" { Mat::AIR } else { self.mat(m) };
        let lo = IVec3::from(at) + IVec3::new(0, G, 0);
        for y in 0..size[1] {
            for z in 0..size[2] {
                for x in 0..size[0] {
                    self.edits.set(&mut self.w, lo + IVec3::new(x, y, z), m);
                }
            }
        }
    }

    /// The world is as it is now: nothing that was built so far falls.
    pub fn settled(&mut self) {
        self.edits = Edits::new();
        self.reach = ReachMap::new(&self.w, &self.t);
    }

    pub fn act<T>(&mut self, f: impl FnOnce(&mut Machines, &mut Site, &mut News) -> T) -> T {
        let mut news = News::default();
        let mut site =
            Site { world: &mut self.w, mats: &self.t, bodies: &mut self.bodies, edits: &mut self.edits };
        let r = f(&mut self.m, &mut site, &mut news);
        self.reach.settle(&self.w, &self.t, &news.parked.changes);
        self.events.append(&mut news.events);
        let e = std::mem::take(&mut news.parked);
        self.parked.append(&e);
        r
    }

    /// Puts a part on the side `normal` of the voxel `on` (y counts from `G`).
    pub fn part(&mut self, key: &str, on: [i32; 3], normal: IVec3, look: Vec3, turned: bool) -> PartId {
        let on = IVec3::from(on) + IVec3::new(0, G, 0);
        let key = format!("contraptions:{key}");
        self.act(|m, s, _| {
            let f = m.fit(s.world, s.mats, &key, on, normal, look, turned).expect("fits nowhere");
            assert!(f.free, "{key} at {on} is not free");
            m.place(s, &f).expect("not placed")
        })
    }

    pub fn rope(&mut self, a: [i32; 3], na: IVec3, b: [i32; 3], nb: IVec3, length: Option<f32>) -> PartId {
        let spot = |v: [i32; 3]| Spot { host: Host::World, voxel: IVec3::from(v) + IVec3::new(0, G, 0) };
        self.m
            .tie(&self.w, &self.t, &self.bodies, [(spot(a), na), (spot(b), nb)], length)
            .expect("rope")
    }

    pub fn use_it(&mut self, id: PartId, eye: Vec3, look: Vec3) -> Result<(), Refused> {
        self.act(|m, s, n| m.use_part(s, id, eye, look, n))
    }

    pub fn step(&mut self) {
        let e = std::mem::take(&mut self.edits);
        let mut all = e.clone();
        let loose =
            tp_break::after_edit(&self.w, &self.t, &mut self.reach, &e, Budget::default(), Quake::Calm);
        for l in loose {
            let small = l.count() < Caps::MIN_BODY_VOXELS;
            let p = tp_break::take_out(&mut self.w, &l, &mut all);
            if !small && let Some(b) = self.bodies.add(&self.t, p.clone(), Vec3::ZERO, Vec3::ZERO) {
                self.m.came_loose(&p, b);
            }
        }
        let start = std::time::Instant::now();
        let wind = self.wind;
        self.act(|m, s, n| m.step(s, wind, n));
        let took = start.elapsed();
        self.slowest = self.slowest.max(took);
        self.total += took;
        all.append(&self.edits);
        all.append(&std::mem::take(&mut self.parked));
        let mut out = PhysOut::default();
        self.bodies.step(&self.w, &self.t, &all, &mut out);
        self.hits(&out);
        for b in out.rested {
            if let Some(plan) = self.bodies.stamp(b, &self.w) {
                let mut e = Edits::new();
                e.apply(&mut self.w, &plan);
                self.reach.settle(&self.w, &self.t, &e.changes);
                self.m.landed(b, &self.w, &self.bodies);
                self.bodies.remove(b);
                self.parked.append(&e);
            }
        }
        for b in out.lost {
            self.bodies.remove(b);
            self.m.forget_body(b);
        }
        self.steps += 1;
    }

    pub fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            self.step();
        }
    }

    fn hits(&mut self, out: &PhysOut) {
        for h in out.hits.iter().take(6) {
            let Some(c) = Crush::from_energy(h.at, h.energy) else { continue };
            self.crush_body(h.body, &c);
            match h.other {
                Struck::Body(b) => self.crush_body(b, &c),
                Struck::World => {
                    let plan = tp_break::crush(&self.w, &self.t, &c);
                    self.edits.apply(&mut self.w, &plan);
                    self.crushed += plan.len();
                    if !plan.is_empty() {
                        let (old, now) = (self.bodies.velocity_before(h.body), self.bodies.velocity(h.body));
                        self.bodies.set_velocity(h.body, now.0.lerp(old.0, 0.5), now.1.lerp(old.1, 0.5));
                    }
                }
                Struck::Player => {}
            }
        }
    }

    pub fn crush_body(&mut self, id: BodyId, c: &Crush) {
        if !self.bodies.contains(id) {
            return;
        }
        let (pos, rot) = self.bodies.pose(id);
        let local = Crush { at: rot.inverse() * (c.at - pos), ..*c };
        let Some(piece) = self.bodies.piece(id) else { return };
        let plan = tp_break::crush(&piece.grid, &self.t, &local);
        self.damage(id, &plan);
    }

    /// Changes voxels of a body, and splits it if it falls apart.
    pub fn damage(&mut self, id: BodyId, plan: &[Change]) {
        if plan.is_empty() {
            return;
        }
        let Some(piece) = self.bodies.piece(id) else { return };
        let mut grid = piece.grid.clone();
        for c in plan {
            grid.set(c.at, c.new);
        }
        let mut parts = tp_break::split(&grid);
        if parts.len() == 1 && grid.solid_count() >= Caps::MIN_BODY_VOXELS {
            let whole = parts.pop().unwrap().grid;
            self.bodies.set_grid(&self.t, id, whole);
            return;
        }
        let (pos, rot) = self.bodies.pose(id);
        let (vel, spin) = self.bodies.velocity(id);
        let info = *grid.info();
        let mut new = Vec::new();
        self.bodies.remove(id);
        for p in parts {
            if p.grid.solid_count() < Caps::MIN_BODY_VOXELS {
                continue;
            }
            let origin = p.origin;
            let place = pos + rot * info.corner(origin);
            if let Some(b) = self.bodies.add_at(&self.t, p, place, rot, vel, spin) {
                new.push((b, origin));
            }
        }
        self.m.body_split(id, &info, &new, &self.bodies);
    }

    pub fn saw(&self, f: impl Fn(&Event) -> bool) -> bool {
        self.events.iter().any(f)
    }

    /// Breaks world voxels, like a pickaxe.
    pub fn dig(&mut self, at: [i32; 3], size: [i32; 3]) {
        self.fill(at, size, "air");
    }

    pub fn arm_body(&self, id: PartId) -> BodyId {
        match self.m.part(id).and_then(|p| p.arm.as_ref()).map(|a| a.host) {
            Some(Host::Body(b)) => b,
            x => panic!("no body: {x:?}"),
        }
    }

    pub fn host_body(&self, id: PartId) -> BodyId {
        match self.m.part(id).map(|p| p.host) {
            Some(Host::Body(b)) => b,
            x => panic!("no body: {x:?}"),
        }
    }
}
