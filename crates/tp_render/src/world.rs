//! The processor's copy of the world, as the shader needs it, and what of it lies on the card.
//!
//! The world is a list of chunks (32 voxels). A chunk of one material with even light is one
//! word. Any other chunk has a table with 64 bricks. Bricks that no ray can reach, because
//! everything around them is full, are not copied: a planet is mostly such rock.
//!
//! If a world is too large for the memory of the card, the areas far from the eye keep one
//! material for each 1 m block instead of all voxels. The processor keeps everything, so what
//! was built or broken far away is still seen, and becomes exact when the eye comes near.

use crate::layout::*;
use crate::pool::{self, COARSE, Pool, Shelf, TABLE, Written, coarse, most_common, pointer_to, way_of, words_of};
use crate::scene::Staging;
use crate::sky::{Cells, SkyLight, class_of, in_chunk};
use bevy::log::warn;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use std::collections::{HashSet, VecDeque};
use tp_core::{Brick, ChunkView, Turn, VoxelGrid, WorldInfo, WorldShape};

/// Metres that the eye may move before the areas in full detail are chosen again.
const MOVE: f32 = 8.0;

const SIDES: [IVec3; 6] = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Y, IVec3::Y, IVec3::NEG_Z, IVec3::Z];
/// All 512 voxels of the brick stop light. The bits below say it for each of the six sides.
const FULL: u8 = 64;

fn is_clear(m: u8, clear: &[bool; 256]) -> bool {
    m == 0 || clear[m as usize]
}

/// Fill bits of the 8 leaves of a brick, without see-through voxels.
pub fn opaque_masks(b: &Brick, clear: &[bool; 256]) -> [u64; 8] {
    match b {
        Brick::Uniform(m) if clear[m.0 as usize] => [0; 8],
        Brick::Uniform(_) => b.masks(),
        Brick::Dense(d) => {
            let mut masks = *d.masks();
            for (i, &m) in d.mats().iter().enumerate() {
                if m != 0 && clear[m as usize] {
                    let (x, z, y) = (i & 7, i >> 3 & 7, i >> 6);
                    let leaf = (x >> 2) + 2 * (z >> 2) + 4 * (y >> 2);
                    masks[leaf] &= !(1 << ((x & 3) + 4 * (z & 3) + 16 * (y & 3)));
                }
            }
            masks
        }
    }
}

/// Which sides of a brick no ray can pass.
fn closed(masks: &[u64; 8]) -> u8 {
    if *masks == [u64::MAX; 8] {
        return FULL | 63;
    }
    const X: u64 = 0x1111_1111_1111_1111;
    const Y: u64 = 0xffff;
    const Z: u64 = 0x000f_000f_000f_000f;
    let sides = [(X, 1), (X << 3, 1), (Y, 4), (Y << 48, 4), (Z, 2), (Z << 12, 2)];
    let mut out = 0;
    for (side, (plane, axis)) in sides.into_iter().enumerate() {
        let far = side & 1;
        if (0..8).filter(|l| (l & axis != 0) as usize == far).all(|l| masks[l] & plane == plane) {
            out |= 1 << side;
        }
    }
    out
}

fn closed_brick(b: &Brick, clear: &[bool; 256]) -> u8 {
    match b {
        Brick::Dense(d) if *d.masks() == [0; 8] => 0,
        Brick::Uniform(m) => if is_clear(m.0, clear) { 0 } else { FULL | 63 },
        Brick::Dense(_) => closed(&opaque_masks(b, clear)),
    }
}

/// Place of leaf number `k` (0 to 7) inside its brick: x + 2 z + 4 y.
pub fn leaf_in_brick(k: usize) -> IVec3 {
    IVec3::new(k as i32 & 1, k as i32 >> 2, k as i32 >> 1 & 1)
}

/// Place of brick number `k` (0 to 63) inside its chunk: x + 4 z + 16 y.
fn brick_in_chunk(k: usize) -> IVec3 {
    IVec3::new(k as i32 & 3, k as i32 >> 4, k as i32 >> 2 & 3)
}

fn slot_in_chunk(brick: IVec3) -> usize {
    let p = brick & 3;
    (p.x + 4 * p.z + 16 * p.y) as usize
}

struct Table {
    /// The bricks in the processor's memory.
    home: [u32; 64],
    /// What the card has now.
    sent: [u32; 64],
    /// Place of the table on the card, 0 = none yet.
    at: u32,
    /// Words that the bricks need in full detail.
    words: u32,
    /// Is it in `WorldCopy::needed`?
    counted: bool,
}

impl Table {
    fn filled_with(pointer: u32) -> Box<Table> {
        Box::new(Table { home: [pointer; 64], sent: [0; 64], at: 0, words: 0, counted: false })
    }
}

pub struct WorldCopy {
    pub info: WorldInfo,
    /// In bricks.
    pub size: IVec3,
    chunks: IVec3,
    /// Pointer of all bricks of a chunk without a table.
    even: Vec<u32>,
    tables: Vec<Option<Box<Table>>>,
    /// The words of the chunks on the card.
    pub heads: Vec<u32>,
    sky: SkyLight,
    /// Bricks that wait for their turn, by chunk.
    waiting: HashMap<u32, u64>,
    order: VecDeque<u32>,
    lit: HashMap<u32, u64>,
    /// Areas in low detail, x + chunks.x * z.
    low: Vec<bool>,
    any_low: bool,
    middles: Vec<(u32, Vec3)>,
    /// Words that the whole world needs in full detail.
    needed: u64,
    /// Where the eye was then, what was needed and what was allowed.
    chosen: Option<(Vec3, u64, u64)>,
    warned: bool,
}

impl WorldCopy {
    pub fn new(g: &VoxelGrid, clear: &[bool; 256], shelf: &mut Shelf) -> WorldCopy {
        let (info, chunks) = (*g.info(), g.size_chunks());
        let count = g.chunk_count() as usize;
        // First what every brick stops: light as well as eyes.
        let mut class = Vec::with_capacity(count);
        let mut sides: Vec<Option<Box<[u8; 64]>>> = Vec::with_capacity(count);
        for i in 0..count {
            match g.chunk(i as u32) {
                ChunkView::Mixed(bricks) => {
                    let mut cells = Box::new([0u8; 512]);
                    let mut all = Box::new([0u8; 64]);
                    for (k, b) in bricks.iter().enumerate().filter(|(_, b)| !b.is_empty()) {
                        let masks = opaque_masks(b, clear);
                        all[k] = closed(&masks);
                        for (l, mask) in masks.into_iter().enumerate() {
                            cells[in_chunk(brick_in_chunk(k) * 2 + leaf_in_brick(l))] = class_of(mask);
                        }
                    }
                    let mut cells = Cells::Each(cells);
                    cells.join();
                    class.push(cells);
                    sides.push(Some(all));
                }
                ChunkView::Uniform(m) => {
                    class.push(Cells::Same(if is_clear(m.0, clear) { 0 } else { crate::sky::SOLID }));
                    sides.push(None);
                }
                ChunkView::Alias { .. } => {
                    class.push(Cells::Same(0));
                    sides.push(None);
                }
            }
        }
        let sky = SkyLight::new(info, g.size_leaves(), class);
        let closed_at = |b: IVec3| -> u8 {
            let Some(c) = g.chunk_index(b >> 2) else { return 0 };
            match (&sides[c as usize], g.chunk(c)) {
                (Some(all), _) => all[slot_in_chunk(b)],
                (None, ChunkView::Uniform(m)) if !is_clear(m.0, clear) => FULL | 63,
                _ => 0,
            }
        };
        let mut w = WorldCopy {
            info,
            size: g.size_bricks(),
            chunks,
            even: vec![0; count],
            tables: (0..count).map(|_| None).collect(),
            heads: vec![0; count],
            sky,
            waiting: HashMap::default(),
            order: VecDeque::new(),
            lit: HashMap::default(),
            low: vec![false; (chunks.x * chunks.z) as usize],
            any_low: false,
            middles: info.areas().iter().map(|a| ((a.x + chunks.x * a.z) as u32, info.area_middle(*a))).collect(),
            needed: 0,
            chosen: None,
            warned: false,
        };
        for c in 0..count {
            match g.chunk(c as u32) {
                ChunkView::Alias { .. } => {}
                ChunkView::Uniform(m) => {
                    w.even[c] = shelf.store(&Brick::Uniform(m), clear);
                    if w.sky.shown_by_all(c).is_none() {
                        w.tables[c] = Some(Table::filled_with(w.even[c]));
                    }
                }
                ChunkView::Mixed(bricks) => {
                    let at = g.chunk_pos(c as u32) * 4;
                    let mut home = [0; 64];
                    let mut buried = true;
                    for (k, b) in bricks.iter().enumerate() {
                        let hidden = is_hidden(&info, at + brick_in_chunk(k), &closed_at);
                        buried &= hidden;
                        home[k] = written(b, hidden, clear, shelf);
                    }
                    w.set_home(c, home, buried);
                }
            }
        }
        w
    }

    /// Takes over the bricks of a chunk. A chunk that nobody can look into gets one material.
    fn set_home(&mut self, c: usize, home: [u32; 64], buried: bool) {
        let even = way_of(home[0]).is_none() && (buried || home.iter().all(|p| *p == home[0]));
        if even && self.sky.shown_by_all(c).is_some() && self.tables[c].is_none() {
            self.even[c] = home[0];
            return;
        }
        let t = self.tables[c].get_or_insert_with(|| Table::filled_with(0));
        t.home = if even { [home[0]; 64] } else { home };
    }

    fn chunk_index(&self, chunk: IVec3) -> usize {
        (chunk.x + self.chunks.x * (chunk.z + self.chunks.z * chunk.y)) as usize
    }

    fn chunk_pos(&self, c: usize) -> IVec3 {
        let (i, sx, sz) = (c as i32, self.chunks.x, self.chunks.z);
        IVec3::new(i % sx, i / (sx * sz), i / sx % sz)
    }

    fn area(&self, c: usize) -> usize {
        c % (self.chunks.x * self.chunks.z) as usize
    }

    fn pointer(&self, brick: IVec3) -> u32 {
        let c = self.chunk_index(brick >> 2);
        self.tables[c].as_ref().map_or(self.even[c], |t| t.home[slot_in_chunk(brick)])
    }

    /// Material at a place in metres.
    pub fn mat_at(&self, p: Vec3, shelf: &Shelf) -> u8 {
        let v = self.info.voxel_at(p);
        let b: IVec3 = v >> 3;
        if v.cmplt(IVec3::ZERO).any() || b.cmpge(self.size).any() {
            return 0;
        }
        shelf.read(self.pointer(b), tp_core::voxel_in_brick(v))
    }

    /// Bricks that wait to be sent.
    pub fn waiting(&self) -> usize {
        self.waiting.values().map(|m| m.count_ones() as usize).sum()
    }

    #[cfg(test)]
    pub fn waits(&self, brick: IVec3) -> bool {
        self.waiting.contains_key(&(self.chunk_index(brick >> 2) as u32))
    }

    /// Chunks in low detail, and all chunks with a table.
    #[cfg(test)]
    pub fn low_chunks(&self) -> (usize, usize) {
        let with = |c: &usize| self.tables[*c].is_some();
        let all = (0..self.tables.len()).filter(with);
        (all.clone().filter(|c| self.low[self.area(*c)]).count(), all.count())
    }

    fn wait(&mut self, c: usize, bricks: u64) {
        let order = &mut self.order;
        *self.waiting.entry(c as u32).or_insert_with(|| {
            order.push_back(c as u32);
            0
        }) |= bricks;
    }

    /// Bricks of `g` that changed.
    pub fn update(&mut self, g: &VoxelGrid, bricks: &[u32], clear: &[bool; 256], shelf: &mut Shelf) {
        let mut blocks = Vec::with_capacity(bricks.len() * 8);
        let mut touched: Vec<[i32; 3]> = Vec::with_capacity(bricks.len() * 7);
        let mut changed = HashSet::new();
        for &i in bricks {
            if i >= g.brick_count() {
                continue;
            }
            let Some((at, _)) = canon_brick(&self.info, g.brick_pos(i)) else { continue };
            for (k, mask) in opaque_masks(g.brick_at(at), clear).into_iter().enumerate() {
                blocks.push((at * 2 + leaf_in_brick(k), class_of(mask)));
            }
            touched.push(at.to_array());
            changed.insert(at.to_array());
            let next = SIDES.iter().filter_map(|d| canon_brick(&self.info, at + *d));
            touched.extend(next.map(|n| n.0.to_array()));
        }
        touched.sort_unstable();
        touched.dedup();

        let mut lit: Vec<(u32, u64)> = Vec::new();
        let (chunks, sky) = (self.chunks, &mut self.sky);
        sky.update(&blocks, |leaf| {
            let c: IVec3 = leaf >> 3;
            let c = (c.x + chunks.x * (c.z + chunks.z * c.y)) as u32;
            lit.push((c, 1 << slot_in_chunk(leaf >> 1)));
        });
        for (c, bit) in lit {
            *self.lit.entry(c).or_default() |= bit;
        }

        // Neighbours ask for the same bricks again and again.
        let known = std::cell::RefCell::new(std::collections::HashMap::<[i32; 3], u8>::new());
        let closed_at = |b: IVec3| {
            *known.borrow_mut().entry(b.to_array()).or_insert_with(|| closed_brick(g.brick_at(b), clear))
        };
        for b in touched {
            let b = IVec3::from_array(b);
            let (c, k, brick) = (self.chunk_index(b >> 2), slot_in_chunk(b), g.brick_at(b));
            let is_new = changed.contains(&b.to_array());
            if !is_new && brick.is_empty() {
                continue;
            }
            let hidden = is_hidden(&self.info, b, &closed_at);
            if self.tables[c].is_none() {
                // A buried chunk has one material here, but not in the world.
                if is_new || (!hidden && matches!(g.chunk(c as u32), ChunkView::Mixed(_))) {
                    self.open(g, c, clear, shelf);
                }
                continue;
            }
            if !is_new {
                // A neighbour changes only by coming to light or by being covered.
                let Brick::Dense(_) = brick else { continue };
                let was_hidden = way_of(self.pointer(b)).is_none();
                if was_hidden == hidden {
                    continue;
                }
            }
            let Some(t) = &mut self.tables[c] else { continue };
            shelf.remove(t.home[k]);
            t.home[k] = written(brick, hidden, clear, shelf);
            self.wait(c, 1 << k);
        }
    }

    /// Gives a chunk a table, with what `g` holds there now.
    fn open(&mut self, g: &VoxelGrid, c: usize, clear: &[bool; 256], shelf: &mut Shelf) {
        let first = self.chunk_pos(c) * 4;
        let mut t = Table::filled_with(self.even[c]);
        for (k, home) in t.home.iter_mut().enumerate() {
            let b = first + brick_in_chunk(k);
            let hidden = is_hidden(&self.info, b, &|b| closed_brick(g.brick_at(b), clear));
            *home = written(g.brick_at(b), hidden, clear, shelf);
        }
        self.tables[c] = Some(t);
        self.wait(c, u64::MAX);
    }

    /// Other materials are see-through now: corrects the marks in the pointers.
    pub fn mark_clear(&mut self, clear: &[bool; 256], shelf: &Shelf) {
        for t in self.tables.iter_mut().flatten() {
            for p in t.home.iter_mut().filter(|p| way_of(**p).is_some()) {
                *p = *p & !HAS_CLEAR | if shelf.holds_clear(*p, clear) { HAS_CLEAR } else { 0 };
            }
        }
    }

    // ---- sending ----

    /// Everything again, into an empty pool.
    pub fn send_all(&mut self, eye: Vec3, share: f32, shelf: &Shelf, pool: &mut Pool, out: &mut Staging) {
        self.waiting.clear();
        self.order.clear();
        self.lit.clear();
        self.needed = 0;
        for t in self.tables.iter_mut().flatten() {
            (t.sent, t.at) = ([0; 64], 0);
            t.words = t.home.iter().map(|p| words_of(*p)).sum();
            t.counted = true;
            self.needed += (t.words + TABLE_WORDS) as u64;
        }
        self.chosen = None;
        self.low.fill(false);
        self.choose_detail(eye, share, pool);
        self.waiting.clear();
        self.order.clear();
        for c in 0..self.heads.len() {
            self.send_chunk(c, u64::MAX, u64::MAX, shelf, pool, out);
        }
        out.put(CHUNKS, &self.heads);
    }

    /// What changed: all light, and at most `most` bricks (in whole chunks).
    pub fn send(&mut self, eye: Vec3, share: f32, most: usize, shelf: &Shelf, pool: &mut Pool, out: &mut Staging) {
        self.choose_detail(eye, share, pool);
        // With more work than fits into one picture, what is near the eye comes first. Otherwise
        // a block that was just placed waits behind thousands of bricks on the other side.
        if self.order.len() > 1 && self.waiting() > most {
            let far = |c: &u32| {
                let middle = self.info.center(self.chunk_pos(*c as usize) * 32 + 16);
                middle.distance_squared(eye) as i64
            };
            let mut list: Vec<(i64, u32)> = self.order.iter().map(|c| (far(c), *c)).collect();
            list.sort_unstable();
            self.order = list.into_iter().map(|c| c.1).collect();
        }
        let mut left = most as i64;
        let mut heads: Vec<u32> = Vec::new();
        while left > 0
            && let Some(c) = self.order.pop_front()
        {
            let bricks = self.waiting.remove(&c).unwrap_or(0);
            left -= bricks.count_ones() as i64;
            let light = self.lit.remove(&c).unwrap_or(0);
            self.send_chunk(c as usize, bricks, light, shelf, pool, out);
            heads.push(c);
        }
        for (c, light) in std::mem::take(&mut self.lit) {
            self.send_chunk(c as usize, 0, light, shelf, pool, out);
            heads.push(c);
        }
        heads.sort_unstable();
        for c in heads {
            out.put(CHUNKS + c, &[self.heads[c as usize]]);
        }
    }

    fn send_chunk(&mut self, c: usize, bricks: u64, light: u64, shelf: &Shelf, pool: &mut Pool, out: &mut Staging) {
        let shown = self.sky.shown_by_all(c);
        let low = self.low[self.area(c)];
        // A table that says the same 64 times is not needed.
        if let (Some(_), Some(t)) = (shown, &self.tables[c])
            && way_of(t.home[0]).is_none()
            && t.home.iter().all(|p| *p == t.home[0])
        {
            self.even[c] = t.home[0];
            t.sent.iter().for_each(|p| pool.give_back_brick(*p));
            if t.at != 0 {
                pool.give_back(TABLE, t.at);
            }
            if t.counted {
                self.needed -= (t.words + TABLE_WORDS) as u64;
            }
            self.tables[c] = None;
        }
        if shown.is_none() && self.tables[c].is_none() {
            self.tables[c] = Some(Table::filled_with(self.even[c]));
        }
        let Some(t) = &mut self.tables[c] else {
            self.heads[c] = ONE_MATERIAL | shown.unwrap_or(1) << 8 | self.even[c] & 255;
            return;
        };
        let (mut bricks, mut light) = (bricks, light);
        if t.at == 0 {
            let Some(at) = pool.take(TABLE) else {
                if !self.warned {
                    self.warned = true;
                    warn!("the graphics memory for voxels is full: some parts are drawn in one colour");
                }
                let p = t.home.iter().find(|p| **p != 0).copied().unwrap_or(0);
                self.heads[c] = ONE_MATERIAL | 15 << 8 | simple(p, shelf) & 255;
                return;
            };
            t.at = at;
            (bricks, light) = (u64::MAX, u64::MAX);
        }
        if !t.counted {
            t.counted = true;
            self.needed += TABLE_WORDS as u64;
        }
        if bricks != 0 {
            let mut left = bricks;
            while left != 0 {
                let k = left.trailing_zeros() as usize;
                left &= left - 1;
                pool.give_back_brick(t.sent[k]);
                t.sent[k] = place_brick(t.home[k], low, shelf, pool, out);
            }
            let mut words = [0u32; 66];
            for (k, p) in t.sent.iter().enumerate() {
                words[k / 32] |= ((*p != 0) as u32) << (k % 32);
                words[TABLE_POINTERS as usize + k] = *p;
            }
            out.put(t.at, &words);
            let new = t.home.iter().map(|p| words_of(*p)).sum();
            self.needed = self.needed + new as u64 - t.words as u64;
            t.words = new;
        }
        if light != 0 {
            let first = {
                let (i, sx, sz) = (c as i32, self.chunks.x, self.chunks.z);
                IVec3::new(i % sx, i / (sx * sz), i / sx % sz) * 4
            };
            let inside = |b: IVec3| b.cmplt(self.size).all();
            let mut left = light;
            while left != 0 {
                let k = left.trailing_zeros() as usize;
                left &= left - 1;
                let b = first + brick_in_chunk(k);
                let word = if inside(b) {
                    (0..8).fold(0, |w, l| w | self.sky.shown(b * 2 + leaf_in_brick(l)) << (4 * l))
                } else {
                    0
                };
                out.put(t.at + TABLE_LIGHT + k as u32, &[word]);
            }
        }
        self.heads[c] = t.at;
    }

    // ---- detail ----

    /// Chooses which areas are sent with all voxels, if not all of them fit.
    fn choose_detail(&mut self, eye: Vec3, share: f32, pool: &Pool) {
        let limit = (pool.capacity() as f32 * share) as u64;
        if self.needed <= limit && !self.any_low {
            return;
        }
        if let Some((at, needed, old)) = self.chosen
            && at.distance(eye) < MOVE
            && old == limit
            && needed.abs_diff(self.needed) < limit / 100
        {
            return;
        }
        self.chosen = Some((eye, self.needed, limit));
        let mut words = vec![(0u32, 0u32); self.low.len()];
        for (c, t) in self.tables.iter().enumerate() {
            if let Some(t) = t {
                let a = &mut words[c % self.low.len()];
                a.0 += t.words;
                a.1 += TABLE_WORDS + 2 * t.home.iter().filter(|p| way_of(**p).is_some()).count() as u32;
            }
        }
        self.middles.sort_by(|a, b| a.1.distance_squared(eye).total_cmp(&b.1.distance_squared(eye)));
        let mut used: u64 = words.iter().map(|w| w.1 as u64).sum();
        let mut low = vec![true; self.low.len()];
        for (a, _) in &self.middles {
            used += words[*a as usize].0 as u64;
            if used > limit {
                break;
            }
            low[*a as usize] = false;
        }
        self.any_low = self.middles.iter().any(|(a, _)| low[*a as usize]);
        self.low = low;
        // Nearest first, so that the ground under the feet is never the last one.
        let layers = self.chunks.y as usize;
        for (a, _) in self.middles.clone() {
            for y in 0..layers {
                let c = a as usize + y * self.low.len();
                let Some(t) = &self.tables[c] else { continue };
                let low = self.low[a as usize];
                let mut wrong = 0u64;
                for (k, (home, sent)) in t.home.iter().zip(&t.sent).enumerate() {
                    if way_of(*home).is_some() && (way_of(*sent) == Some(COARSE)) != low {
                        wrong |= 1 << k;
                    }
                }
                if wrong != 0 {
                    self.wait(c, wrong);
                }
            }
        }
    }
}

/// Can no ray reach this brick? It is full, and so are the sides that touch it.
fn is_hidden(info: &WorldInfo, b: IVec3, closed_at: &impl Fn(IVec3) -> u8) -> bool {
    closed_at(b) & FULL != 0
        && SIDES.iter().all(|d| {
            let Some((n, turn)) = canon_brick(info, b + *d) else { return false };
            let toward = turn.dir(-*d);
            let side = SIDES.iter().position(|s| *s == toward).unwrap_or(0);
            closed_at(n) >> side & 1 == 1
        })
}

fn canon_brick(info: &WorldInfo, b: IVec3) -> Option<(IVec3, Turn)> {
    if let WorldShape::Planet(p) = &info.shape {
        return p.canon_brick(b);
    }
    let size: IVec3 = info.size_voxels >> 3;
    (b.cmpge(IVec3::ZERO).all() && b.cmplt(size).all()).then_some((b, Turn::NONE))
}

fn written(b: &Brick, hidden: bool, clear: &[bool; 256], shelf: &mut Shelf) -> u32 {
    match b {
        Brick::Dense(_) if hidden => ONE_MATERIAL | most_common(b) as u32,
        Brick::Dense(d) => shelf.put(&Written::new(d.mats(), d.masks(), clear)),
        _ => shelf.store(b, clear),
    }
}

/// One material for a whole brick, if there is no room for more.
fn simple(home: u32, shelf: &Shelf) -> u32 {
    if way_of(home).is_none() {
        return home;
    }
    let low = coarse(home, shelf.words(home));
    let m = low.iter().flat_map(|w| w.to_le_bytes()).rfind(|m| *m != 0);
    m.map_or(0, |m| ONE_MATERIAL | m as u32)
}

/// Sends one brick and returns its pointer on the card.
pub fn place_brick(home: u32, low: bool, shelf: &Shelf, pool: &mut Pool, out: &mut Staging) -> u32 {
    let Some(way) = way_of(home) else { return home };
    let words = shelf.words(home);
    if !low && let Some(at) = pool.take(way) {
        out.put(at, words);
        return pool::pointer_to(way, at, home & HAS_CLEAR != 0);
    }
    if let Some(at) = pool.take(COARSE) {
        out.put(at, &coarse(home, words));
        return pointer_to(COARSE, at, home & HAS_CLEAR != 0);
    }
    simple(home, shelf)
}
