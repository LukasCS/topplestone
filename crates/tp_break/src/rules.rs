//! One call of the three rules: what changed, what must be looked at, what comes loose.

use crate::balance::{Balance, Memory};
use crate::bits::{DIRS, bit, cross, dir_of, grow, plane, plane_layer, shift};
use crate::flood::{End, Flood};
use crate::leafmap::LeafMap;
use crate::parts::{Leaves, to_loose};
use crate::reader::{Cell, Reader};
use crate::spans::{Infos, Mood, Spans, free_feet};
use crate::{Budget, Loose};
use glam::IVec3;
use std::collections::BTreeMap;
use tp_core::{Cause, Down, Edits};

/// Voxel layers that the balance rule looks at in one tick.
const LAYERS_PER_TICK: usize = 12;

/// "Look at everything connected to these voxels at or above this layer."
#[derive(Clone, Debug, Default)]
struct Job {
    starts: Leaves,
    /// How many voxels lost their footing in this layer.
    lost: u32,
    age: u32,
}

/// Goes down through the shaking area once and checks what stands there.
#[derive(Clone, Debug)]
struct Sweep {
    down: Down,
    lo: IVec3,
    hi: IVec3,
    /// Leaf layers that are done, counted from the top.
    done: i32,
}

/// Work that waits for the next tick.
#[derive(Clone, Debug, Default)]
pub struct Waiting {
    /// Loose parts handed out by the last call. They are gone from the world by now.
    pub handed_out: Leaves,
    /// Written by landed bodies since the last call.
    pub landed: Leaves,
    seeds: Leaves,
    search: Option<Box<Flood>>,
    jobs: BTreeMap<(usize, i32), Job>,
    sweep: Option<Sweep>,
    // Memory only, no meaning between two calls.
    place: LeafMap,
    infos: LeafMap,
    gone: LeafMap,
    held: LeafMap,
    spare: Option<Box<Flood>>,
    balance: Memory,
}

impl Waiting {
    pub fn any(&self) -> bool {
        !(self.handed_out.is_empty()
            && self.landed.is_empty()
            && self.seeds.is_empty()
            && self.search.is_none()
            && self.jobs.is_empty()
            && self.sweep.is_none())
    }
}

/// A leaf that changed.
struct Touched {
    leaf: IVec3,
    solid: u64,
    grain: u64,
    now: Cell,
    /// Voxels that this crate handed out as loose. No balance check for them.
    own: u64,
}

struct Intake<'a> {
    r: &'a Reader<'a>,
    list: Vec<Touched>,
    /// Place in the list plus one.
    place: LeafMap,
}

impl<'a> Intake<'a> {
    fn new(r: &'a Reader<'a>, memory: &mut LeafMap) -> Intake<'a> {
        Intake { r, list: Vec::new(), place: LeafMap::reuse(memory, r.w.size_leaves()) }
    }

    fn touch(&mut self, leaf: IVec3) -> &mut Touched {
        let mut n = self.place.get(leaf) as usize;
        if n == 0 {
            let now = self.r.cell(leaf);
            self.list.push(Touched { leaf, solid: now.solid, grain: now.grain, now, own: 0 });
            n = self.list.len();
            self.place.set(leaf, n as u64);
        }
        &mut self.list[n - 1]
    }

    /// Solids and grains of a leaf before the edits.
    fn before(&self, leaf: IVec3) -> (u64, u64) {
        match self.place.get(leaf) as usize {
            0 => {
                let c = self.r.cell(leaf);
                (c.solid, c.grain)
            }
            n => (self.list[n - 1].solid, self.list[n - 1].grain),
        }
    }
}

/// Finds out what the edits mean for each rule.
fn take_in(r: &Reader, x: &mut Infos, spans: &mut Spans, wait: &mut Waiting, e: &Edits) {
    let mut new = Intake::new(r, &mut wait.place);
    // Newest first, back to the state before the edits.
    for c in e.changes.iter().rev().filter(|c| r.w.contains(c.at)) {
        let b = bit(c.at);
        let t = new.touch(c.at >> 2);
        t.solid = if r.is_solid(c.old) { t.solid | b } else { t.solid & !b };
        t.grain = if r.is_grain(c.old) { t.grain | b } else { t.grain & !b };
    }
    for (leaf, mask) in std::mem::take(&mut wait.handed_out) {
        let t = new.touch(leaf);
        t.solid |= mask;
        t.grain &= !mask;
        t.own = mask;
        // Should it still be there, it is found again.
        let left = mask & t.now.solid;
        if left != 0 {
            wait.seeds.push((leaf, left));
        }
    }
    for (leaf, mask) in std::mem::take(&mut wait.landed) {
        let t = new.touch(leaf);
        t.solid |= mask & t.now.solid;
        t.grain |= mask & t.now.grain;
    }

    let mut changed = Vec::new();
    for t in &new.list {
        let down = r.w.down_at(t.leaf * 4);
        let (dn, up) = (dir_of(down), dir_of(down) ^ 1);
        let above = t.leaf + DIRS[up];
        let (firm, firm_now) = (t.solid | t.grain, t.now.firm());
        let no_solid = t.solid & !t.now.solid;
        let no_footing = firm & !firm_now;
        let added = t.now.solid & !t.solid;
        if let Some(search) = &mut wait.search
            && (firm != firm_now || no_solid | added != 0)
        {
            search.look_again(t.leaf);
        }
        // Grains only matter where a solid stands on them.
        let grains = t.grain ^ t.now.grain;
        let carries = |m: u64| shift(m, up) & t.now.solid != 0 || cross(m, up) & r.cell(above).solid != 0;
        // A landed leaf comes here without a difference, but its span is new.
        let same = firm == firm_now && t.solid == t.now.solid;
        if !same && no_solid | added == 0 && !carries(grains) {
            continue;
        }
        changed.push(t.leaf);

        // Rule 1: what touched a lost voxel, or stood on it, may hang in the air now.
        if added != 0 {
            wait.seeds.push((t.leaf, added));
        }
        let loose_here = (grow(no_solid) | shift(no_footing, up)) & t.now.solid;
        if loose_here != 0 {
            wait.seeds.push((t.leaf, loose_here));
        }
        for (d, step) in DIRS.into_iter().enumerate() {
            let lost = if d == up { no_solid | no_footing } else { no_solid };
            let next = cross(lost, d);
            let there = if next == 0 { 0 } else { next & r.cell(t.leaf + step).solid };
            if there != 0 {
                wait.seeds.push((t.leaf + step, there));
                spans.unpin(t.leaf + step);
            }
        }
        if no_solid | no_footing != 0 {
            spans.unpin(t.leaf);
        }

        // Rule 2: only for layers where something lost its footing.
        let lost = (no_solid | no_footing) & !t.own;
        if lost == 0 {
            continue;
        }
        let (s, g) = new.before(t.leaf + DIRS[dn]);
        let stood = lost & t.solid & (shift(firm, up) | cross(s | g, up));
        let carried = lost & (shift(t.solid, dn) | cross(new.before(above).0, dn));
        for i in 0..4 {
            let part = plane(down.axis(), i);
            let layer = plane_layer(t.leaf, down, i);
            let mut add = |layer: i32, from: u64, sideways: bool| {
                if from == 0 {
                    return;
                }
                let mut starts = Leaves::new();
                let dirs = (0..6).filter(|&d| d == up || sideways && d != dn);
                let mut here = 0;
                for d in dirs {
                    here |= shift(from, d) & t.now.solid;
                    let out = cross(from, d);
                    let there = if out == 0 { 0 } else { out & r.cell(t.leaf + DIRS[d]).solid };
                    if there != 0 {
                        starts.push((t.leaf + DIRS[d], there));
                    }
                }
                if here != 0 {
                    starts.push((t.leaf, here));
                }
                if !starts.is_empty() {
                    let job = wait.jobs.entry((dn, layer)).or_default();
                    job.starts.append(&mut starts);
                    job.lost += from.count_ones();
                }
            };
            add(layer, stood & part, true);
            add(layer + 1, carried & part, false);
        }
        // While the ground shakes, new weight can tip things too.
        if added != 0 && spans.mood.shakes(tp_core::voxel_corner(t.leaf * 4 + 2), down) {
            for i in (0..4).filter(|&i| added & plane(down.axis(), i) != 0) {
                let job = wait.jobs.entry((dn, plane_layer(t.leaf, down, i))).or_default();
                job.starts.push((t.leaf, added & plane(down.axis(), i)));
                job.lost += 1;
            }
        }
    }
    spans.changed(x, &changed);
    wait.place = new.place;
}

/// Rule 1. Returns what is loose and writes it into `gone`.
fn cut(r: &Reader, wait: &mut Waiting, gone: &mut LeafMap, budget: &mut u32) -> Vec<Leaves> {
    let mut out = Vec::new();
    let size = r.w.size_leaves();
    let mut held = LeafMap::reuse(&mut wait.held, size);
    let nowhere = LeafMap::default();
    if let Some(mut search) = wait.search.take() {
        match search.run(r, gone, &nowhere, u32::MAX, budget) {
            End::Unfinished => {
                wait.search = Some(search);
                wait.held = held;
                return out;
            }
            End::Closed => {
                let set: Leaves = search.solids(r, gone).collect();
                set.iter().for_each(|l| gone.add(l.0, l.1));
                out.push(set);
            }
            End::Stopped => {}
        }
        wait.spare = Some(search);
    }
    // The low ones first: their short ways down answer the question for the others.
    wait.seeds.sort_by_key(|l| {
        let down = r.w.down_at(l.0 * 4);
        (std::cmp::Reverse(down.layer(l.0)), l.0.to_array())
    });
    while let Some((leaf, mask)) = wait.seeds.pop() {
        let solid = r.cell(leaf).solid & !gone.get(leaf);
        let left = mask & solid & !held.get(leaf);
        if left == 0 {
            continue;
        }
        let seed = left & left.wrapping_neg();
        let mut search = wait
            .spare
            .take()
            .filter(|s| s.size == size)
            .unwrap_or_else(|| Box::new(Flood::new(size)));
        search.start(leaf, seed, r.w.down_at(leaf * 4), None);
        let end = search.run(r, gone, &held, u32::MAX, budget);
        let rest = left & !crate::bits::fill(seed, solid);
        if rest != 0 {
            wait.seeds.push((leaf, rest));
        }
        match end {
            End::Unfinished => {
                wait.search = Some(search);
                break;
            }
            End::Closed => {
                let set: Leaves = search.solids(r, gone).collect();
                set.iter().for_each(|l| gone.add(l.0, l.1));
                out.push(set);
            }
            End::Stopped if search.crossed => held.add(leaf, crate::bits::fill(seed, solid)),
            End::Stopped => held.add_all(&search.seen),
        }
        wait.spare = Some(search);
    }
    wait.held = held;
    out
}

/// Rule 2. Returns what tips over.
fn balance(r: &Reader, wait: &mut Waiting, mood: Mood, gone: &LeafMap, budget: &mut u32) -> Vec<Leaves> {
    if wait.jobs.is_empty() && wait.sweep.is_none() {
        return Vec::new();
    }
    let mut b = Balance::new(r, mood, &mut wait.balance);
    // Where most of the footing was lost comes first, but nobody waits for ever.
    let mut keys: Vec<_> = wait
        .jobs
        .iter_mut()
        .map(|(&key, job)| {
            job.age += 1;
            (std::cmp::Reverse(job.lost as u64 * job.age as u64), key)
        })
        .collect();
    keys.sort_unstable();
    keys.truncate(LAYERS_PER_TICK);
    keys.sort_unstable_by_key(|&(_, (dn, layer))| (dn, std::cmp::Reverse(layer)));
    for (_, key) in keys {
        if *budget == 0 {
            break;
        }
        if let Some(job) = wait.jobs.remove(&key) {
            let cost = b.check(Down::ALL[key.0], key.1, &job.starts, gone);
            *budget = budget.saturating_sub(cost);
        }
    }
    let mut out = std::mem::take(&mut b.unstable);
    b.give_back(&mut wait.balance);
    if let Some(s) = &mut wait.sweep
        && out.is_empty()
    {
        // From the top down. A new list of hills, because the layers start high again.
        let mut b = Balance::new(r, mood, &mut wait.balance);
        let axis = s.down.axis();
        let layers = s.hi[axis] - s.lo[axis];
        // A quake lasts long enough to take only a part of the budget.
        let mut share = *budget / 4 + 1;
        while s.done < layers && share > 0 {
            let h = if dir_of(s.down) & 1 == 0 { s.hi[axis] - 1 - s.done } else { s.lo[axis] + s.done };
            let (p, q) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut starts: [Leaves; 4] = Default::default();
            for u in s.lo[p]..s.hi[p] {
                for v in s.lo[q]..s.hi[q] {
                    let mut leaf = IVec3::ZERO;
                    (leaf[axis], leaf[p], leaf[q]) = (h, u, v);
                    if !mood.shakes(tp_core::voxel_corner(leaf * 4 + 2), s.down) {
                        continue;
                    }
                    for (i, feet) in free_feet(r, s.down, leaf).into_iter().enumerate() {
                        if feet != 0 {
                            starts[i].push((leaf, feet));
                        }
                    }
                }
            }
            let mut cost = ((s.hi[p] - s.lo[p]) * (s.hi[q] - s.lo[q])) as u32 / 8;
            let mut planes = [0, 1, 2, 3].map(|i| {
                let mut leaf = IVec3::ZERO;
                leaf[axis] = h;
                (plane_layer(leaf, s.down, i), i as usize)
            });
            planes.sort_unstable_by_key(|l| std::cmp::Reverse(l.0));
            for (layer, i) in planes {
                cost += b.check(s.down, layer, &starts[i], gone);
            }
            share = share.saturating_sub(cost);
            s.done += 1;
            if !b.unstable.is_empty() {
                break; // what is further down stands without it from the next tick on
            }
        }
        if s.done >= layers {
            wait.sweep = None;
        }
        out.append(&mut b.unstable);
        b.give_back(&mut wait.balance);
    }
    out
}

pub fn run(r: &Reader, spans: &mut Spans, wait: &mut Waiting, e: &Edits, b: Budget, mood: Mood) -> Vec<Loose> {
    let mut x = Infos::with(r, &mut wait.infos);
    if mood != spans.mood {
        spans.set_mood(&mut x, mood);
        wait.sweep = mood.area(r.w).map(|(lo, hi)| Sweep {
            down: r.w.down_at((lo + hi) * 2),
            lo,
            hi,
            done: 0,
        });
    }
    take_in(r, &mut x, spans, wait, e);

    let mut gone = LeafMap::reuse(&mut wait.gone, r.w.size_leaves());
    let mut leaves = b.leaves.max(1);
    let sets = cut(r, wait, &mut gone, &mut leaves);
    let mut out: Vec<Loose> = sets.into_iter().flat_map(|s| to_loose(s, Cause::Cut)).collect();
    let mut hand_out = |sets: Vec<Leaves>, cause: Cause, gone: &mut LeafMap| {
        for mut set in sets {
            for (leaf, mask) in &mut set {
                *mask &= !gone.get(*leaf);
                gone.add(*leaf, *mask);
            }
            set.retain(|l| l.1 != 0);
            out.extend(to_loose(set, cause));
        }
    };
    // One check always runs, so that a long search of rule 1 does not hold up rule 2.
    let mut leaves = leaves.max(1);
    let sets = balance(r, wait, mood, &gone, &mut leaves);
    hand_out(sets, Cause::Balance, &mut gone);
    let mut blocks = b.spans.max(1);
    while spans.run(&mut x, &mut blocks) {
        if !spans.wake_neighbours(&mut x) {
            let set = spans.take_unheld(&mut x);
            hand_out(vec![set], Cause::Reach, &mut gone);
            break;
        }
    }
    wait.handed_out = gone.iter().collect();
    wait.gone = gone;
    wait.infos = x.place;
    out
}
