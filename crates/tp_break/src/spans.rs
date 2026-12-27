//! Rule 3, Reach: each material can hang out only so far. Here the spans are stored and
//! kept up to date after edits.
//!
//! A leaf (1 m block) normally has one span. If its solids are in several parts that do not
//! touch inside the leaf, each part has its own, so that a flat cut through the middle of a
//! block really separates what is above from what is below.

use crate::Quake;
use crate::bits::{DIRS, cross, dir_of, fill, plane, shift};
use crate::leafmap::LeafMap;
use crate::near::{Near, turned};
use crate::reader::{Cell, Reader};
use glam::{IVec3, Vec3};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};
use tp_core::{ChunkView, Down, SupportView, VoxelGrid, voxel_at};

/// Not held.
pub const NONE: u8 = 255;
/// In `Spans::one`: look into `Spans::many`.
const MANY: u8 = 254;
const MAX_REACH: u8 = 250;

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Mood(pub Quake);

impl Mood {
    /// Is this point (metres) in the shaking area? Height does not matter: a high tower is
    /// not safe because of its height.
    pub fn shakes_at(&self, near: &Near, at: Vec3) -> bool {
        match self.0 {
            Quake::Calm => false,
            Quake::Shaking { center, radius } => near.along_ground(at, center) <= radius * radius,
        }
    }

    pub fn shakes(&self, near: &Near, leaf: IVec3) -> bool {
        self.0 != Quake::Calm && self.shakes_at(near, near.place(leaf))
    }

    /// The columns of leaves in the shaking area, as places in the lowest layer, and how many
    /// a box around them has.
    pub fn columns(&self, w: &VoxelGrid, near: &Near) -> (Vec<IVec3>, u32) {
        let Quake::Shaking { center, radius } = self.0 else { return (Vec::new(), 0) };
        let mut out = Vec::new();
        if w.info().is_planet() {
            for area in w.info().areas() {
                // An area is 8 m wide at the sea and at most 10 m wide on a mountain.
                let far = near.along_ground(w.info().area_middle(area), center);
                if far > (radius + 12.0) * (radius + 12.0) {
                    continue;
                }
                let corner = IVec3::new(area.x, 0, area.z) * 8;
                out.extend((0..64).map(|i| corner + IVec3::new(i & 7, 0, i >> 3)));
            }
            out.retain(|&leaf| self.shakes(near, leaf));
            let box_size = out.len() as u32 * 5 / 4;
            return (out, box_size);
        }
        let size = w.size_leaves();
        let (first, last): (IVec3, IVec3) =
            (voxel_at(center - radius) >> 2, voxel_at(center + radius) >> 2);
        let (lo, hi) = (first.clamp(IVec3::ZERO, size), (last + 1).clamp(IVec3::ZERO, size));
        for z in lo.z..hi.z {
            out.extend((lo.x..hi.x).map(|x| IVec3::new(x, 0, z)));
        }
        out.retain(|&leaf| self.shakes(near, leaf));
        (out, ((hi.x - lo.x) * (hi.z - lo.z)) as u32)
    }
}

/// One connected part of the solids in a leaf.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Part {
    pub mask: u64,
    pub anchor: bool,
    /// How far it can hang out, before a quake.
    pub reach: u8,
    /// Touching voxel pairs needed. A full block needs the `grip` of its material, a block
    /// that is a quarter full a quarter of it, but at least one pair.
    pub need: u8,
    /// Voxels of it that lie on a grain in the same leaf.
    pub on_grain: u8,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub grain: u64,
    pub down: Down,
    first: Option<Part>,
    rest: Vec<Part>,
}

impl Info {
    pub fn len(&self) -> usize {
        self.first.is_some() as usize + self.rest.len()
    }

    pub fn part(&self, i: usize) -> Option<Part> {
        if i == 0 { self.first } else { self.rest.get(i - 1).copied() }
    }

    pub fn read(r: &Reader, leaf: IVec3) -> Info {
        Info::of_cell(r, leaf, r.cell(leaf), None)
    }

    /// `extra`: these voxels are thought to have this material.
    pub fn of_cell(r: &Reader, leaf: IVec3, cell: Cell, extra: Option<(u64, tp_core::Mat)>) -> Info {
        let down = r.w.down_at(leaf * 4);
        let mut info = Info { grain: cell.grain, down, first: None, rest: Vec::new() };
        let mut left = cell.solid;
        while left != 0 {
            let mask = fill(left & left.wrapping_neg(), left);
            left &= !mask;
            // The most common material decides. If two are equal, the stronger one.
            let mut most = (0, 0, 0);
            let mut count = |m: tp_core::Mat, n: u32| {
                let d = r.t.get(m);
                most = most.max((n, d.reach.min(MAX_REACH), 255 - d.grip.clamp(1, 16)));
            };
            let (new, m) = extra.unwrap_or((0, tp_core::Mat::AIR));
            let mut new_left = (mask & new).count_ones();
            if mask & !new != 0 {
                r.mats_in(leaf, mask & !new, |old, part| {
                    let more = if old == m { std::mem::take(&mut new_left) } else { 0 };
                    count(old, part.count_ones() + more);
                });
            }
            if new_left > 0 {
                count(m, new_left);
            }
            let grip = 255 - most.2 as u32;
            let part = Part {
                mask,
                anchor: mask & cell.anchor != 0,
                reach: most.1,
                need: (grip * mask.count_ones()).div_ceil(64).max(1) as u8,
                on_grain: (shift(mask, dir_of(down)) & cell.grain).count_ones() as u8,
            };
            match info.first {
                None => info.first = Some(part),
                Some(_) => info.rest.push(part),
            }
        }
        info
    }
}

/// Facts about leaves, read once per call of the rules.
pub struct Infos<'a> {
    pub r: &'a Reader<'a>,
    pub place: LeafMap,
    all: Vec<Info>,
}

impl<'a> Infos<'a> {
    pub fn new(r: &'a Reader<'a>) -> Infos<'a> {
        Infos::with(r, &mut LeafMap::default())
    }

    /// Takes over the memory of a map.
    pub fn with(r: &'a Reader<'a>, memory: &mut LeafMap) -> Infos<'a> {
        Infos { r, place: LeafMap::reuse(memory, r.w.size_leaves()), all: Vec::new() }
    }

    pub fn at(&mut self, leaf: IVec3) -> &Info {
        let mut n = self.place.get(leaf) as usize;
        if n == 0 {
            self.all.push(Info::read(self.r, leaf));
            n = self.all.len();
            self.place.set(leaf, n as u64);
            // Leaves outside the world are not remembered, but the answer is still right.
        }
        &self.all[n - 1]
    }
}

/// One number per leaf for a whole world. Chunks in which all numbers are equal need no memory,
/// and that is nearly all of a planet: sky, sea and deep rock.
#[derive(Clone, Debug)]
enum Page {
    All(u8),
    Each(Box<[u8; 512]>),
}

#[derive(Clone, Debug, Default)]
struct Field(Vec<Page>);

impl Field {
    #[inline]
    fn get(&self, i: u32) -> u8 {
        match &self.0[i as usize >> 9] {
            Page::All(v) => *v,
            Page::Each(all) => all[i as usize & 511],
        }
    }

    fn set(&mut self, i: u32, v: u8) {
        let page = &mut self.0[i as usize >> 9];
        match page {
            Page::All(old) if *old == v => {}
            Page::All(old) => {
                let mut all = Box::new([*old; 512]);
                all[i as usize & 511] = v;
                *page = Page::Each(all);
            }
            Page::Each(all) => all[i as usize & 511] = v,
        }
    }

    /// Gives the memory of a chunk back if all its numbers are equal.
    fn tidy(&mut self, page: usize) {
        if let Page::Each(all) = &self.0[page]
            && all.iter().all(|&v| v == all[0])
        {
            self.0[page] = Page::All(all[0]);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Spans {
    pub size: IVec3, // leaves
    pub near: Near,
    chunks: IVec3,
    one: Field,
    many: BTreeMap<u32, Vec<u8>>,
    /// 1 for leaves that are "just held".
    pins: Field,
    pub mood: Mood,
    /// Parts whose support must be checked.
    check: VecDeque<(u32, u8)>,
    /// Possible new spans: (span, leaf, part), lowest first.
    offers: BinaryHeap<Reverse<(u8, u32, u8)>>,
    /// Leaves that may hold parts without support when the update is finished.
    open: BTreeSet<u32>,
}

impl Spans {
    /// Number of a leaf: its chunk, then its place in there.
    #[inline]
    pub fn index(&self, leaf: IVec3) -> Option<u32> {
        let s = self.size;
        let ok = (leaf.x as u32) < s.x as u32
            && (leaf.y as u32) < s.y as u32
            && (leaf.z as u32) < s.z as u32;
        ok.then(|| {
            let (c, p): (IVec3, IVec3) = (leaf >> 3, leaf & 7);
            let chunk = c.x + self.chunks.x * (c.z + self.chunks.z * c.y);
            (chunk as u32) << 9 | (p.x + 8 * p.z + 64 * p.y) as u32
        })
    }

    fn leaf(&self, index: u32) -> IVec3 {
        let (c, p) = ((index >> 9) as i32, index as i32 & 511);
        let (sx, sz) = (self.chunks.x, self.chunks.z);
        IVec3::new(c % sx, c / (sx * sz), c / sx % sz) * 8 + IVec3::new(p & 7, p >> 6, p >> 3 & 7)
    }

    fn pinned(&self, i: u32) -> bool {
        self.pins.get(i) != 0
    }

    pub fn pin(&mut self, leaf: IVec3) {
        if let Some(i) = self.index(leaf) {
            self.pins.set(i, 1);
        }
    }

    pub fn unpin(&mut self, leaf: IVec3) {
        if let Some(i) = self.index(leaf) {
            self.pins.set(i, 0);
        }
    }

    pub fn value(&self, i: u32, part: u8) -> u8 {
        match self.one.get(i) {
            MANY => self.many.get(&i).and_then(|m| m.get(part as usize)).copied().unwrap_or(NONE),
            v if part == 0 => v,
            _ => NONE,
        }
    }

    fn put(&mut self, i: u32, part: u8, v: u8) {
        if self.one.get(i) == MANY {
            if let Some(x) = self.many.get_mut(&i).and_then(|m| m.get_mut(part as usize)) {
                *x = v;
            }
        } else if part == 0 {
            self.one.set(i, v);
        }
    }

    /// Makes room for so many parts, all without a span.
    fn reset(&mut self, i: u32, parts: usize) {
        self.many.remove(&i);
        self.one.set(i, if parts > 1 { MANY } else { NONE });
        if parts > 1 {
            self.many.insert(i, vec![NONE; parts]);
        }
    }

    pub fn reach_now(&self, leaf: IVec3, reach: u8) -> u8 {
        if self.mood.shakes(&self.near, leaf) {
            (reach as u16 * 2 / 3) as u8
        } else {
            reach
        }
    }

    /// The span that the neighbour in direction `d` passes on through the shared face,
    /// before the step sideways is added.
    fn through(&self, x: &mut Infos, leaf: IVec3, p: &Part, d: usize, down: usize) -> u8 {
        let mut out = cross(p.mask, d);
        let mut pairs = if d == down { p.on_grain as u32 } else { 0 };
        if out == 0 && pairs == 0 {
            return NONE;
        }
        let (next, turn) = self.near.next(leaf, d);
        out = turn.mask(out);
        let need = p.need as u32;
        let info = x.at(next);
        if d == down {
            pairs += (out & info.grain).count_ones();
            if pairs >= need {
                return 0; // it stands on sand
            }
        }
        let Some(n) = self.index(next) else { return NONE };
        let Some(first) = info.first else { return NONE };
        if info.rest.is_empty() {
            let more = (out & first.mask).count_ones();
            return if more > 0 && pairs + more >= need { self.value(n, 0) } else { NONE };
        }
        // Several parts help together, the best held ones first.
        let mut help: Vec<(u8, u32)> = (0..info.len())
            .filter_map(|i| Some((self.value(n, i as u8), (out & info.part(i)?.mask).count_ones())))
            .filter(|h| h.0 != NONE && h.1 > 0)
            .collect();
        help.sort_unstable();
        for (v, more) in help {
            pairs += more;
            if pairs >= need {
                return v;
            }
        }
        NONE
    }

    /// The span that follows from the neighbours and the pins.
    pub fn eval(&self, x: &mut Infos, leaf: IVec3, p: &Part, down: Down) -> u8 {
        if p.anchor {
            return 0;
        }
        let dn = dir_of(down);
        let pinned = self.index(leaf).is_some_and(|i| self.pinned(i));
        let mut best = if pinned { p.reach } else { NONE };
        let below = self.through(x, leaf, p, dn, dn);
        if below == 0 {
            return 0;
        }
        best = best.min(below);
        let reach = self.reach_now(leaf, p.reach);
        for d in (0..6).filter(|&d| d != dn) {
            let v = self.through(x, leaf, p, d, dn);
            if v < reach {
                best = best.min(v + 1);
            }
        }
        best
    }

    fn offer(&mut self, x: &mut Infos, i: u32) {
        let leaf = self.leaf(i);
        let info = x.at(leaf).clone();
        for c in 0..info.len() {
            let Some(p) = info.part(c) else { continue };
            let v = self.eval(x, leaf, &p, info.down);
            if v < self.value(i, c as u8) {
                self.offers.push(Reverse((v, i, c as u8)));
            }
        }
    }

    /// These leaves have other voxels than before. Call it once with all of them.
    pub fn changed(&mut self, x: &mut Infos, leaves: &[IVec3]) {
        for &leaf in leaves {
            let Some(i) = self.index(leaf) else { continue };
            let parts = x.at(leaf).len();
            if parts != 1 || self.one.get(i) == MANY {
                self.reset(i, parts);
            }
            // With one part before and after, the old span stays until the check below.
            self.open.insert(i);
        }
        for &leaf in leaves {
            self.look(x, leaf);
            for d in 0..6 {
                self.look(x, self.near.next(leaf, d).0);
            }
        }
    }

    /// Checks a leaf again although its voxels are the same.
    pub fn look(&mut self, x: &mut Infos, leaf: IVec3) {
        let Some(i) = self.index(leaf) else { return };
        for c in 0..x.at(leaf).len() as u8 {
            self.check.push_back((i, c));
        }
        self.offer(x, i);
    }

    pub fn busy(&self) -> bool {
        !(self.check.is_empty() && self.offers.is_empty() && self.open.is_empty())
    }

    /// Goes on with the update: first takes the span from every part that lost its source,
    /// then fills up again from the edges. True = finished.
    pub fn run(&mut self, x: &mut Infos, budget: &mut u32) -> bool {
        loop {
            if self.check.is_empty() && self.offers.is_empty() {
                return true;
            }
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            if let Some((i, c)) = self.check.pop_front() {
                let now = self.value(i, c);
                let leaf = self.leaf(i);
                let (down, Some(p)) = (x.at(leaf).down, x.at(leaf).part(c as usize)) else { continue };
                if now == NONE {
                    continue;
                }
                let v = self.eval(x, leaf, &p, down);
                if v > now {
                    self.put(i, c, NONE);
                    self.open.insert(i);
                    for d in 0..6 {
                        if cross(p.mask, d) == 0 {
                            continue;
                        }
                        let (next, out) = self.near.cross(leaf, p.mask, d);
                        let Some(n) = self.index(next) else { continue };
                        let info = x.at(next);
                        for k in 0..info.len() {
                            if info.part(k).is_some_and(|q| q.mask & out != 0)
                                && self.value(n, k as u8) != NONE
                            {
                                self.check.push_back((n, k as u8));
                            }
                        }
                    }
                }
                if v < now || v > now && v != NONE {
                    self.offers.push(Reverse((v, i, c)));
                }
            } else if let Some(Reverse((offer, i, c))) = self.offers.pop() {
                if offer >= self.value(i, c) {
                    continue;
                }
                let leaf = self.leaf(i);
                let (down, Some(p)) = (x.at(leaf).down, x.at(leaf).part(c as usize)) else { continue };
                // The offer can be old: ask again.
                let v = self.eval(x, leaf, &p, down);
                if v >= self.value(i, c) {
                    continue;
                }
                if v > offer {
                    self.offers.push(Reverse((v, i, c)));
                    continue;
                }
                self.put(i, c, v);
                for d in 0..6 {
                    if cross(p.mask, d) == 0 {
                        continue;
                    }
                    let (next, turn) = self.near.next(leaf, d);
                    let out = turn.mask(cross(p.mask, d));
                    let Some(n) = self.index(next) else { continue };
                    // The way back, in the directions of the neighbour.
                    let back = turned(d, turn) ^ 1;
                    let (parts, dn) = (x.at(next).len(), dir_of(x.at(next).down));
                    for k in 0..parts {
                        let Some(q) = x.at(next).part(k) else { continue };
                        let old = self.value(n, k as u8);
                        if q.mask & out == 0 || old <= v {
                            continue;
                        }
                        let mut w = self.through(x, next, &q, back, dn);
                        if back != dn && w != NONE {
                            w = if w < self.reach_now(next, q.reach) { w + 1 } else { NONE };
                        }
                        if w < old {
                            self.offers.push(Reverse((w, n, k as u8)));
                        }
                    }
                }
            }
        }
    }

    /// Parts that will fall take "just held" blocks that touch them out of their rest. So a
    /// roof that was wider than allowed comes down in large pieces, not in single blocks.
    /// True = something changed and the update must go on.
    pub fn wake_neighbours(&mut self, x: &mut Infos) -> bool {
        let mut woken = BTreeSet::new();
        for &i in &self.open {
            let leaf = self.leaf(i);
            let falling = (0..x.at(leaf).len())
                .filter(|&c| self.value(i, c as u8) == NONE)
                .filter_map(|c| x.at(leaf).part(c))
                .fold(0, |m, p| m | p.mask);
            for d in 0..6 {
                if cross(falling, d) == 0 {
                    continue;
                }
                let (next, out) = self.near.cross(leaf, falling, d);
                if let Some(n) = self.index(next)
                    && self.pinned(n)
                    && x.r.cell(next).solid & out != 0
                {
                    woken.insert(n);
                }
            }
        }
        for &n in &woken {
            self.unpin(self.leaf(n));
            self.look(x, self.leaf(n));
        }
        !woken.is_empty()
    }

    /// Everything that is not held, once the update is finished.
    pub fn take_unheld(&mut self, x: &mut Infos) -> Vec<(IVec3, u64)> {
        let mut out = Vec::new();
        for i in std::mem::take(&mut self.open) {
            let leaf = self.leaf(i);
            let mut mask = 0;
            for c in 0..x.at(leaf).len() {
                if self.value(i, c as u8) == NONE {
                    mask |= x.at(leaf).part(c).map_or(0, |p| p.mask);
                }
            }
            if mask != 0 {
                out.push((leaf, mask));
            }
        }
        out
    }

    /// Another mood: checks every hanging block in the area of the old and of the new one.
    pub fn set_mood(&mut self, x: &mut Infos, mood: Mood) {
        let old = std::mem::replace(&mut self.mood, mood);
        if old == mood {
            return;
        }
        let w = x.r.w;
        for m in [old, mood] {
            let (columns, _) = m.columns(w, &self.near);
            for y in 0..self.size.y {
                for &column in &columns {
                    let leaf = column.with_y(y);
                    if self.index(leaf).is_some_and(|i| !matches!(self.one.get(i), 0 | NONE)) {
                        self.look(x, leaf);
                    }
                }
            }
        }
    }

    /// Reads a whole world. What is not held becomes "just held".
    pub fn read(x: &mut Infos, mood: Mood) -> Spans {
        let r = x.r;
        let w = r.w;
        let chunks = w.size_chunks();
        let mut s = Spans {
            size: w.size_leaves(),
            near: r.near,
            chunks,
            one: Field(vec![Page::All(NONE); chunks.element_product() as usize]),
            pins: Field(vec![Page::All(0); chunks.element_product() as usize]),
            mood,
            ..Spans::default()
        };
        // Upward once: nearly everything rests on the ground.
        let dn = dir_of(Down::NegY);
        let mut rest = Vec::new();
        for page in 0..chunks.element_product() as usize {
            // Chunks are counted from below, so what is under this one is known.
            match w.chunk(page as u32) {
                ChunkView::Alias { .. } => continue,
                ChunkView::Uniform(m) if !r.is_solid(m) => continue,
                ChunkView::Uniform(_) => {
                    let level = (chunks.x * chunks.z) as usize;
                    let whole = s.size & 7 == IVec3::ZERO;
                    if whole && page >= level && matches!(s.one.0[page - level], Page::All(0)) {
                        s.one.0[page] = Page::All(0);
                        continue;
                    }
                }
                ChunkView::Mixed(_) => {}
            }
            let first = (page as u32) << 9;
            for i in first..first + 512 {
                let leaf = s.leaf(i);
                let cell = r.cell(leaf);
                if cell.solid == 0 {
                    continue;
                }
                if cell.solid == u64::MAX {
                    let below = leaf + DIRS[dn];
                    let under = cross(u64::MAX, dn);
                    let held = s
                        .index(below)
                        .is_some_and(|n| s.one.get(n) == 0 && r.cell(below).solid & under == under);
                    if held || cell.anchor != 0 {
                        s.one.set(i, 0);
                        continue;
                    }
                }
                let info = x.at(leaf).clone();
                s.reset(i, info.len());
                let mut all = true;
                for c in 0..info.len() {
                    let Some(p) = info.part(c) else { continue };
                    if p.anchor || s.through(x, leaf, &p, dn, dn) == 0 {
                        s.put(i, c as u8, 0);
                    } else {
                        all = false;
                    }
                }
                if !all {
                    rest.push(i);
                }
            }
            s.one.tidy(page);
        }
        // Then sideways and around.
        for &i in &rest {
            s.offer(x, i);
        }
        s.run(x, &mut u32::MAX.clone());
        let unheld: Vec<u32> = rest
            .into_iter()
            .filter(|&i| (0..x.at(s.leaf(i)).len()).any(|c| s.value(i, c as u8) == NONE))
            .collect();
        for &i in &unheld {
            s.pin(s.leaf(i));
        }
        for &i in &unheld {
            s.offer(x, i);
        }
        s.run(x, &mut u32::MAX.clone());
        s.open.clear();
        s
    }

    /// The worst span in a leaf. `None` = no solids, or one part is not held.
    pub fn worst(&self, leaf: IVec3) -> Option<u8> {
        let i = self.index(leaf)?;
        match self.one.get(i) {
            NONE => None,
            MANY => self.many.get(&i)?.iter().copied().max().filter(|&v| v != NONE),
            v => Some(v),
        }
    }

    /// Colour number of one part with this span.
    fn level(&self, leaf: IVec3, p: &Part, span: u8) -> u8 {
        if span == NONE {
            return SupportView::NOTHING;
        }
        if span == 0 {
            return 0;
        }
        let reach = self.reach_now(leaf, p.reach).max(1) as u32;
        (span as u32 * SupportView::LIMIT as u32 / reach).min(SupportView::LIMIT as u32) as u8
    }

    /// Colour number of a whole leaf: 255 = no solids here.
    pub fn view_level(&self, x: &mut Infos, leaf: IVec3) -> u8 {
        let Some(i) = self.index(leaf) else { return SupportView::NOTHING };
        if self.one.get(i) == 0 {
            return 0;
        }
        let info = x.at(leaf).clone();
        (0..info.len())
            .filter_map(|c| {
                let p = info.part(c)?;
                Some(self.level(leaf, &p, self.value(i, c as u8)).min(SupportView::LIMIT))
            })
            .max()
            .unwrap_or(SupportView::NOTHING)
    }

    /// Colour number of the placed voxels if `mask` of this leaf were filled with `m` now.
    pub fn level_with(&self, x: &mut Infos, leaf: IVec3, mask: u64, m: tp_core::Mat) -> u8 {
        let r = x.r;
        let mut cell = r.cell(leaf);
        let new = mask & !cell.firm();
        if new == 0 || self.index(leaf).is_none() {
            return 0;
        }
        if r.is_grain(m) {
            // Sand stays where every voxel has something below it.
            let dn = dir_of(r.w.down_at(leaf * 4));
            let below = r.cell(leaf + DIRS[dn]);
            let firm = shift(cell.firm() | new, dn ^ 1) | cross(below.firm(), dn ^ 1);
            return if new & !firm == 0 { 0 } else { SupportView::NOTHING };
        }
        if !r.is_solid(m) {
            return 0;
        }
        cell.solid |= new;
        let info = Info::of_cell(r, leaf, cell, Some((new, m)));
        (0..info.len())
            .filter_map(|c| info.part(c))
            .filter(|p| p.mask & new != 0)
            .map(|p| self.level(leaf, &p, self.eval(x, leaf, &p, info.down)))
            .max()
            .unwrap_or(0)
    }

    /// Test only: compares all spans with a slow calculation from nothing.
    #[cfg(test)]
    pub fn assert_right(&self, x: &mut Infos) {
        let mut slow = self.clone();
        // Worlds do not always end at a whole chunk.
        let count = (self.one.0.len() as u32) << 9;
        let all: Vec<u32> = (0..count).filter(|&i| self.index(self.leaf(i)) == Some(i)).collect();
        for &i in &all {
            let parts = x.at(self.leaf(i)).len();
            slow.reset(i, parts);
        }
        loop {
            let mut calm = true;
            for &i in &all {
                let leaf = self.leaf(i);
                let info = x.at(leaf).clone();
                for c in 0..info.len() {
                    let v = slow.eval(x, leaf, &info.part(c).unwrap(), info.down);
                    if v < slow.value(i, c as u8) {
                        slow.put(i, c as u8, v);
                        calm = false;
                    }
                }
            }
            if calm {
                break;
            }
        }
        for &i in &all {
            let leaf = self.leaf(i);
            for c in 0..x.at(leaf).len() as u8 {
                assert_eq!(self.value(i, c), slow.value(i, c), "leaf {leaf} part {c}");
            }
        }
    }
}

/// Leaves of one height that stand on something and are free on at least one side: where a
/// quake can tip something. Returns the starts for each of the four voxel layers.
pub fn free_feet(r: &Reader, down: Down, leaf: IVec3) -> [u64; 4] {
    let cell = r.cell(leaf);
    if cell.solid == 0 {
        return [0; 4];
    }
    let dn = dir_of(down);
    let below = r.cell(leaf + DIRS[dn]);
    let ground = shift(cell.firm(), dn ^ 1) | cross(below.firm(), dn ^ 1);
    let mut buried = u64::MAX;
    for d in (0..6).filter(|&d| d >> 1 != dn >> 1) {
        let (next, turn) = r.near.next(leaf, d);
        let there = r.near.touched(turn, r.cell(next).firm(), d);
        buried &= shift(cell.firm(), d ^ 1) | there;
    }
    let feet = cell.solid & ground & !buried;
    std::array::from_fn(|i| feet & plane(down.axis(), i as i32))
}
