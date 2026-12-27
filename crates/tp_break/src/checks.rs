//! Long random tests against slow, simple versions of the rules.

use crate::reader::Reader;
use crate::spans::Infos;
use crate::*;
use std::collections::HashSet;
use tp_core::{Effect, MatKind, PlanetShape, WorldShape, hash_u64, testkit};

struct Dice(u64);

impl Dice {
    /// 0 up to, but not including, `n`.
    fn roll(&mut self, n: i32) -> i32 {
        self.0 += 1;
        (hash_u64(99, self.0, IVec3::ZERO, 0) >> 33) as i32 % n
    }

    fn place(&mut self, size: IVec3) -> IVec3 {
        IVec3::new(self.roll(size.x), self.roll(size.y), self.roll(size.z))
    }
}

/// Every solid voxel that is held, found voxel by voxel from bedrock upward.
fn held(w: &VoxelGrid, t: &MatTable) -> HashSet<IVec3> {
    let solid = |v| t.kind(w.get(v)) == MatKind::Solid;
    let grain = |v| t.kind(w.get(v)) == MatKind::Grain;
    let anchor = |v: IVec3, m| m == Mat::BEDROCK || w.info().is_anchor(v) && t.is_solid(m);
    let mut seen: HashSet<IVec3> = w.filled().filter(|f| anchor(f.0, f.1)).map(|f| f.0).collect();
    let mut todo: Vec<IVec3> = seen.iter().copied().collect();
    while let Some(v) = todo.pop() {
        for d in bits::DIRS {
            let Some(n) = w.info().step(v, d) else { continue };
            let carries = d == IVec3::Y && (solid(n) || grain(n));
            if (carries || solid(v) && solid(n)) && seen.insert(n) {
                todo.push(n);
            }
        }
    }
    seen.retain(|&v| solid(v));
    seen
}

fn check_parts(w: &VoxelGrid, t: &MatTable, parts: &[Loose], seen: &mut HashSet<IVec3>) {
    for l in parts {
        let leaves: HashSet<_> = l.leaves.iter().map(|l| l.0).collect();
        assert_eq!(leaves.len(), l.leaves.len(), "a leaf appears twice");
        assert!(l.count() > 0 && l.count() <= Caps::MAX_BODY_VOXELS);
        if !w.info().is_planet() {
            let lo = l.voxels().reduce(IVec3::min).unwrap();
            let hi = l.voxels().reduce(IVec3::max).unwrap();
            assert!((hi - lo).max_element() < Caps::MAX_BODY_AXIS);
        }
        for v in l.voxels() {
            assert_eq!(w.info().canon(v), Some(v), "not a true address");
            assert!(seen.insert(v), "parts overlap");
            assert!(t.kind(w.get(v)) == MatKind::Solid && w.get(v) != Mat::BEDROCK);
        }
    }
}

struct Run {
    w: VoxelGrid,
    t: MatTable,
    reach: ReachMap,
    budget: Budget,
    fallen: u32,
    causes: HashSet<Cause>,
    /// Give the edits of `take_out` to the next call or not: both must work.
    tell: bool,
}

impl Run {
    fn tick(&mut self, e: Edits, mood: Quake) -> Edits {
        let parts = after_edit(&self.w, &self.t, &mut self.reach, &e, self.budget, mood);
        check_parts(&self.w, &self.t, &parts, &mut HashSet::new());
        let mut next = Edits::new();
        for l in &parts {
            let p = take_out(&mut self.w, l, &mut next);
            assert_eq!(p.grid.solid_count(), l.count());
            if let WorldShape::Patch(home) = p.grid.info().shape {
                // Every voxel is still where it was.
                let there: HashSet<_> = p.grid.filled().filter_map(|f| home.home(f.0)).collect();
                assert!(l.voxels().all(|v| there.contains(&v)));
                let size = p.grid.size_voxels().max_element();
                assert!(size <= Caps::MAX_BODY_AXIS + 8, "{size}");
            }
            self.fallen += l.count();
            self.causes.insert(l.cause);
        }
        if self.tell { next } else { Edits::new() }
    }

    fn calm(&mut self, mut e: Edits, mood: Quake) {
        for _ in 0..100_000 {
            e = self.tick(e, mood);
            if !self.reach.busy() {
                return;
            }
        }
        panic!("the rules never come to rest");
    }

    fn assert_right(&self) {
        let r = Reader::new(&self.w, &self.t);
        self.reach.spans.assert_right(&mut Infos::new(&r));
    }

    /// Nothing hangs in the air, voxel by voxel.
    fn assert_held(&self) {
        let ok = held(&self.w, &self.t);
        for (v, m) in self.w.filled() {
            assert!(self.t.kind(m) != MatKind::Solid || ok.contains(&v), "{v} hangs in the air");
        }
    }

    /// Some place. On the planet mostly near the seams, also with addresses beside a face.
    fn place(&self, dice: &mut Dice) -> IVec3 {
        let WorldShape::Planet(p) = self.w.info().shape else {
            return dice.place(self.w.size_voxels());
        };
        let mut side = |far: i32| match dice.roll(3) {
            0 => dice.roll(p.face),
            1 => dice.roll(24) - far,
            _ => p.face - 24 + dice.roll(24 + far),
        };
        let (x, z) = (side(20), side(0));
        p.atlas(dice.roll(6) as usize, IVec3::new(x, dice.roll(40), z))
    }

    fn random_edit(&mut self, dice: &mut Dice, e: &mut Edits) {
        let names = ["stone", "planks", "iron", "dirt", "sand", "leaves", "brick", "wool_red"];
        let at = self.place(dice);
        match dice.roll(10) {
            0..5 => {
                // A box that starts at something that exists, on blocks or anywhere.
                let m = testkit::mat(&self.t, names[dice.roll(8) as usize]);
                let mut at = at;
                while at.y > 4 && self.w.get(at - IVec3::Y).is_air() {
                    at.y -= 1;
                }
                let mut edge = IVec3::new(1 + dice.roll(20), 1 + dice.roll(12), 1 + dice.roll(20));
                if dice.roll(3) > 0 {
                    at = at >> 2 << 2;
                    edge = (edge + 3) >> 2 << 2;
                }
                for y in at.y..at.y + edge.y {
                    for z in at.z..at.z + edge.z {
                        for x in at.x..at.x + edge.x {
                            let v = IVec3::new(x, y, z);
                            if self.w.get(v).is_air() {
                                e.set(&mut self.w, v, m);
                            }
                        }
                    }
                }
            }
            5 => {
                let m = testkit::mat(&self.t, names[dice.roll(8) as usize]);
                if self.w.get(at).is_air() {
                    e.set(&mut self.w, at, m);
                }
            }
            6 => {
                if self.w.get(at) != Mat::BEDROCK {
                    e.set(&mut self.w, at, Mat::AIR);
                }
            }
            _ => {
                let effect = Effect {
                    radius: 0.5 + dice.roll(8) as f32 * 0.25,
                    power: 90.0,
                    ..Effect::default()
                };
                let mut low = at;
                while low.y > 4 && self.w.get(low).is_air() {
                    low.y -= 1;
                }
                let at = self.w.info().center(low);
                let plan = blast(&self.w, &self.t, &Blast { at, effect });
                e.apply(&mut self.w, &plan);
            }
        }
    }
}

/// A tiny ball: 6 faces of 16 x 16 m, 16 m of layers around a hollow middle of 5 m.
const BALL: PlanetShape = PlanetShape { face: 64, layers: 64, core: 20 };

fn ball(t: &MatTable) -> VoxelGrid {
    let mut w = VoxelGrid::planet(BALL);
    for face in 0..6 {
        let corner = BALL.atlas(face, IVec3::ZERO);
        w.fill_box(corner, corner + IVec3::new(64, 9, 64), testkit::mat(t, "stone"));
    }
    w
}

fn start(budget: Budget, tell: bool) -> Run {
    start_on(budget, tell, false)
}

fn start_on(budget: Budget, tell: bool, planet: bool) -> Run {
    let t = testkit::materials();
    let w = if planet { ball(&t) } else { testkit::flat(&t, UVec3::new(6, 6, 6), 9) };
    let reach = ReachMap::new(&w, &t);
    Run { w, t, reach, budget, fallen: 0, causes: HashSet::new(), tell }
}

#[test]
fn break_reach_same() {
    for (tell, planet) in [(true, false), (false, false), (true, true)] {
        let mut run = start_on(Budget::default(), tell, planet);
        let mut dice = Dice(if tell { 0 } else { 1 << 20 });
        for n in 0..500 {
            let mut e = Edits::new();
            run.random_edit(&mut dice, &mut e);
            run.calm(e, Quake::Calm);
            if n % if planet { 50 } else { 10 } == 9 {
                run.assert_right();
                run.assert_held();
                // Nothing is "just held" here, so a world read from nothing is the same too.
                let new = ReachMap::new(&run.w, &run.t);
                let s = run.w.size_leaves();
                for i in 0..s.element_product() {
                    let leaf = IVec3::new(i % s.x, i / (s.x * s.z), i / s.x % s.z);
                    assert_eq!(run.reach.span(leaf), new.span(leaf), "{leaf}");
                }
            }
        }
        assert!(run.fallen > 1000 && run.causes.len() == 3, "{} {:?}", run.fallen, run.causes);
    }
}

/// A tiny budget and new edits in the middle of unfinished work lead to a right end too.
#[test]
fn break_small_budget() {
    for planet in [false, true] {
        small_budget(planet);
    }
}

fn small_budget(planet: bool) {
    let mut run = start_on(Budget { leaves: 7, spans: 5 }, true, planet);
    let mut dice = Dice(1 << 30);
    let mut e = Edits::new();
    for n in 0..400 {
        run.random_edit(&mut dice, &mut e);
        e = run.tick(e, Quake::Calm);
        if n % 40 == 39 {
            run.calm(std::mem::take(&mut e), Quake::Calm);
            run.assert_right();
            run.assert_held();
        }
    }
    assert!(run.fallen > 1000);
}

/// "Just held" blocks and quakes keep the spans right as well.
#[test]
fn break_reach_pins_and_quake() {
    let mut run = start(Budget::default(), true);
    let mut dice = Dice(1 << 40);
    let stone = testkit::mat(&run.t, "stone");
    for _ in 0..25 {
        let at = dice.place(run.w.size_voxels());
        run.w.fill_box(at, at + IVec3::splat(4 + dice.roll(8)), stone);
    }
    run.reach = ReachMap::new(&run.w, &run.t);
    assert!(run.tick(Edits::new(), Quake::Calm).is_empty() && !run.reach.busy());
    run.assert_right();
    let quake = Quake::Shaking { center: Vec3::new(4.0, 2.0, 6.0), radius: 5.0 };
    for n in 0..300 {
        let mood = if n / 25 % 2 == 1 { quake } else { Quake::Calm };
        let mut e = Edits::new();
        run.random_edit(&mut dice, &mut e);
        run.calm(e, mood);
        if n % 10 == 0 {
            // A piece lands somewhere.
            let at = dice.place(run.w.size_voxels());
            let mut landed = Edits::new();
            for v in (0..60).map(|i| at + IVec3::new(i % 5, i / 25, i / 5 % 5)) {
                if run.w.get(v).is_air() {
                    landed.set(&mut run.w, v, stone);
                }
            }
            run.reach.settle(&run.w, &run.t, &landed.changes);
            let before = run.w.hash();
            run.calm(Edits::new(), mood);
            assert_eq!(run.w.hash(), before, "a landed piece fell again");
        }
        run.assert_right();
    }
}

/// The same edits give the same parts in the same order.
#[test]
fn break_twice_the_same() {
    let go = || {
        let mut run = start(Budget { leaves: 500, spans: 500 }, true);
        let mut dice = Dice(1 << 45);
        let (mut e, mut all) = (Edits::new(), Vec::new());
        for _ in 0..200 {
            run.random_edit(&mut dice, &mut e);
            let parts = after_edit(&run.w, &run.t, &mut run.reach, &e, run.budget, Quake::Calm);
            e = Edits::new();
            for l in &parts {
                take_out(&mut run.w, l, &mut e);
            }
            all.extend(parts);
        }
        (run.w.hash(), all)
    };
    let (a, b) = (go(), go());
    assert!(a == b && a.1.len() > 20);
}

#[test]
fn break_split_same() {
    let mut dice = Dice(1 << 50);
    for _ in 0..40 {
        let mut g = VoxelGrid::for_voxels(IVec3::splat(24));
        for _ in 0..14 {
            let at = dice.place(IVec3::splat(24));
            g.fill_box(at, at + 1 + dice.place(IVec3::splat(7)), Mat(6 + dice.roll(5) as u8));
        }
        let mut left: HashSet<IVec3> = g.filled().map(|f| f.0).collect();
        let parts = split(&g);
        let mut together = VoxelGrid::for_voxels(IVec3::splat(24));
        for p in &parts {
            let mine: HashSet<IVec3> = p.grid.filled().map(|f| f.0 + p.origin).collect();
            for (v, m) in p.grid.filled() {
                assert!(together.set(v + p.origin, m).is_air());
            }
            // Slow search: exactly one connected part.
            let mut todo = vec![*mine.iter().next().unwrap()];
            left.remove(&todo[0]);
            let mut n = 0;
            while let Some(v) = todo.pop() {
                n += 1;
                assert!(mine.contains(&v));
                todo.extend(bits::DIRS.iter().map(|d| v + d).filter(|v| left.remove(v)));
            }
            assert_eq!(n, mine.len());
        }
        assert!(left.is_empty());
        assert_eq!(together.hash(), g.hash());
        assert!(parts.is_sorted_by_key(|p| std::cmp::Reverse(p.grid.solid_count())));
    }
}
