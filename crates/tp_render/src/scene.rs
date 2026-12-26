//! The processor's copy of what the graphics card holds, and the list of what must be sent.

use crate::layout::*;
use crate::sky::{SkyLight, class_of};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use std::collections::VecDeque;
use tp_core::{BRICK_V, Brick, Caps, MatDef, MatKind, MatTable, SupportView, VOXEL_M, VoxelGrid, WorldInfo, down_at};

use crate::{Glow, GridHandle, GridStyle, Look};

/// World voxels in one metre. The shader counts in world voxels, not in metres.
const PER_M: f32 = 1.0 / VOXEL_M;

/// Words on their way into the storage buffer.
#[derive(Default)]
pub(crate) struct Staging {
    pub words: Vec<u32>,
    /// Target word, first word in `words`, number of words.
    pub ranges: Vec<(u32, u32, u32)>,
}

impl Staging {
    fn put(&mut self, target: u32, words: &[u32]) {
        let start = self.words.len() as u32;
        self.words.extend_from_slice(words);
        // Neighbours are joined, so that one call can send them.
        if let Some(last) = self.ranges.last_mut()
            && last.0 + last.2 == target
            && last.1 + last.2 == start
        {
            last.2 += words.len() as u32;
            return;
        }
        self.ranges.push((target, start, words.len() as u32));
    }
}

/// Slots for bricks with mixed contents.
#[derive(Default)]
struct Pool {
    bits: Vec<u32>,
    mats: Vec<u32>,
    free: Vec<u32>,
    /// Given back, but the card may still show them until all waiting pointers are sent.
    cooling: Vec<u32>,
    warned: bool,
}

impl Pool {
    fn len(&self) -> u32 {
        self.bits.len() as u32 / BITS_WORDS
    }

    fn take(&mut self) -> Option<u32> {
        if let Some(s) = self.free.pop() {
            return Some(s);
        }
        let s = self.len();
        if s < POOL {
            self.bits.resize(((s + 1) * BITS_WORDS) as usize, 0);
            self.mats.resize(((s + 1) * MATS_WORDS) as usize, 0);
            return Some(s);
        }
        self.cooling.pop()
    }

    fn give_back(&mut self, pointer: u32) {
        if let Some(s) = slot_of(pointer) {
            self.cooling.push(s);
        }
    }

    fn bits_of(&self, slot: u32) -> &[u32] {
        &self.bits[(slot * BITS_WORDS) as usize..((slot + 1) * BITS_WORDS) as usize]
    }

    fn mats_of(&self, slot: u32) -> &[u32] {
        &self.mats[(slot * MATS_WORDS) as usize..((slot + 1) * MATS_WORDS) as usize]
    }

    /// Writes a brick and returns its new pointer. `old` is the pointer it had before.
    fn store(&mut self, b: &Brick, clear: &[bool; 256], old: u32) -> u32 {
        let d = match b {
            Brick::Uniform(m) => {
                self.give_back(old);
                return if m.is_air() { 0 } else { ONE_MATERIAL | m.0 as u32 };
            }
            Brick::Dense(d) => d,
        };
        let Some(slot) = slot_of(old).or_else(|| self.take()) else {
            if !self.warned {
                self.warned = true;
                warn!("the brick pool is full: some bricks are drawn in one colour");
            }
            return ONE_MATERIAL | most_common(d.mats()) as u32;
        };
        let bits = &mut self.bits[(slot * BITS_WORDS) as usize..((slot + 1) * BITS_WORDS) as usize];
        for (pair, mask) in bits.as_chunks_mut::<2>().0.iter_mut().zip(d.masks()) {
            *pair = [*mask as u32, (*mask >> 32) as u32];
        }
        let mats = &mut self.mats[(slot * MATS_WORDS) as usize..((slot + 1) * MATS_WORDS) as usize];
        for (word, four) in mats.iter_mut().zip(d.mats().as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*four);
        }
        let has_clear = d.mats().iter().any(|&m| clear[m as usize]);
        (slot + 1) | if has_clear { HAS_CLEAR } else { 0 }
    }

    fn send(&self, pointer: u32, out: &mut Staging) {
        if let Some(s) = slot_of(pointer) {
            out.put(BITS + s * BITS_WORDS, self.bits_of(s));
            out.put(MATS + s * MATS_WORDS, self.mats_of(s));
        }
    }
}

fn slot_of(pointer: u32) -> Option<u32> {
    (pointer != 0 && pointer & ONE_MATERIAL == 0).then(|| (pointer & SLOT_MASK) - 1)
}

fn most_common(mats: &[u8; 512]) -> u8 {
    let mut n = [0u16; 256];
    for &m in mats {
        n[m as usize] += 1;
    }
    (1..=255u8).max_by_key(|&m| n[m as usize]).unwrap_or(0)
}

/// Fill bits of the 8 leaves of a brick, without see-through voxels.
fn opaque_masks(b: &Brick, clear: &[bool; 256]) -> [u64; 8] {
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

/// Place of leaf number `k` (0 to 7) inside its brick: x + 2 z + 4 y.
fn leaf_in_brick(k: usize) -> IVec3 {
    IVec3::new(k as i32 & 1, k as i32 >> 2, k as i32 >> 1 & 1)
}

struct WorldCopy {
    info: WorldInfo,
    size: IVec3, // in bricks
    pointers: Vec<u32>,
    chunks: Vec<u64>,
    sky: SkyLight,
}

impl WorldCopy {
    fn index(&self, brick: IVec3) -> usize {
        (brick.x + self.size.x * (brick.z + self.size.z * brick.y)) as usize
    }

    fn light_word(&self, i: u32) -> u32 {
        let (i, sx, sz) = (i as i32, self.size.x, self.size.z);
        let b = IVec3::new(i % sx, i / (sx * sz), i / sx % sz);
        (0..8).fold(0, |w, k| w | self.sky.shown(b * 2 + leaf_in_brick(k)) << (4 * k))
    }
}

pub(crate) struct GridCopy {
    pub entity: Option<Entity>,
    size: IVec3, // in bricks
    /// Tight box around the filled voxels.
    pub lo: IVec3,
    pub hi: IVec3,
    pub voxel_m: f32,
    pub pos: Vec3,
    pub rot: Quat,
    pub stretch: Vec3,
    pub style: GridStyle,
    pointers: Vec<u32>,
    seed: u32,
}

impl GridCopy {
    /// Middle of the filled box, in the grid's own metres.
    fn middle(&self) -> Vec3 {
        (self.lo + self.hi).as_vec3() * 0.5 * self.voxel_m
    }

    /// Puts a box of 1 m, whose middle is the zero point, around the grid.
    pub fn transform(&self) -> Transform {
        Transform {
            translation: self.pos + self.rot * self.middle(),
            rotation: self.rot,
            scale: ((self.hi - self.lo).as_vec3() * self.voxel_m * self.stretch).max(Vec3::splat(1e-4)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lo.cmpge(self.hi).any()
    }

    fn words(&self, slot: u32, in_shadows: bool) -> [u32; GRID_WORDS as usize] {
        let mut w = [0u32; GRID_WORDS as usize];
        // Grid voxel = middle + turn back (world - pos) without the stretch.
        let back = Mat3::from_quat(self.rot.inverse());
        let shrink = Mat3::from_diagonal(1.0 / self.stretch.max(Vec3::splat(1e-3)));
        let m = shrink * back * (VOXEL_M / self.voxel_m);
        let c = self.middle();
        let shift = (c + shrink * (back * -self.pos - c)) / self.voxel_m;
        for row in 0..3 {
            let r = m.row(row);
            for (k, v) in [r.x, r.y, r.z, shift[row]].into_iter().enumerate() {
                w[row * 4 + k] = v.to_bits();
            }
        }
        let turn = Mat3::from_quat(self.rot).to_cols_array();
        for (k, v) in turn.into_iter().enumerate() {
            w[12 + k] = v.to_bits();
        }
        let pack = |v: IVec3| v.x as u32 | (v.y as u32) << 10 | (v.z as u32) << 20;
        w[21] = GRID_BRICKS + slot * BRICKS_PER_GRID;
        w[22] = pack(self.size);
        w[23] = pack(self.lo);
        w[24] = pack(self.hi);
        w[25] = in_shadows as u32;
        if let GridStyle::Ghost { color, alpha } = self.style {
            for (k, v) in color.into_iter().chain([alpha]).enumerate() {
                w[26 + k] = v.to_bits();
            }
        }
        w[30] = (self.voxel_m * PER_M).to_bits();
        w[31] = self.seed;
        w
    }

    /// Middle and radius in world voxels.
    fn sphere(&self) -> Vec4 {
        let half = (self.hi - self.lo).as_vec3() * 0.5 * self.voxel_m * self.stretch;
        ((self.pos + self.rot * self.middle()) * PER_M).extend(half.length() * PER_M)
    }
}

/// Everything made of voxels that is drawn.
#[derive(Resource)]
pub struct VoxelScene {
    clear: [bool; 256],
    materials: Vec<u32>,
    materials_sent: bool,
    world: Option<WorldCopy>,
    /// The whole world must be sent again.
    whole: bool,
    pool: Pool,
    /// World bricks that wait for their turn, oldest first.
    queue: VecDeque<u32>,
    queued: HashSet<u32>,
    light_changed: HashSet<u32>,
    pub(crate) grids: Vec<Option<GridCopy>>,
    handles: HashMap<u32, Option<u32>>,
    next: u32,
    pub(crate) gone: Vec<Entity>,
    sent_grids: Vec<u32>,
    sent_header: Vec<u32>,
    support_sent: Option<SupportView>,
    /// Pieces of the buffer that are ready to go.
    ready: Staging,
    pub(crate) crumbs: Vec<u32>,
    pub(crate) look: Look,
    pub(crate) camera: Vec3,
    pub(crate) gpu_ms: Option<f32>,
    caps: Caps,
}

impl Default for VoxelScene {
    fn default() -> Self {
        let mut s = VoxelScene {
            clear: [false; 256],
            materials: Vec::new(),
            materials_sent: false,
            world: None,
            whole: false,
            pool: Pool::default(),
            queue: VecDeque::new(),
            queued: HashSet::default(),
            light_changed: HashSet::default(),
            grids: (0..MAX_GRIDS).map(|_| None).collect(),
            handles: HashMap::default(),
            next: 0,
            gone: Vec::new(),
            sent_grids: Vec::new(),
            sent_header: Vec::new(),
            support_sent: None,
            ready: Staging::default(),
            crumbs: Vec::new(),
            look: Look::default(),
            camera: Vec3::ZERO,
            gpu_ms: None,
            caps: Caps::here(),
        };
        s.set_materials(&MatTable::new());
        s
    }
}

fn material_words(d: &MatDef) -> [u32; MATERIAL_WORDS as usize] {
    let linear = |c: [u8; 3]| LinearRgba::from(Color::srgb_u8(c[0], c[1], c[2]));
    let (a, b) = (linear(d.color_a), linear(d.color_b));
    let mut flags = 0;
    let mut flag = |bit: u32, on: bool| flags |= (on as u32) << bit;
    flag(0, d.see_through);
    flag(1, matches!(d.kind, MatKind::Liquid | MatKind::Sea));
    flag(2, d.sound == "metal");
    flag(3, d.sound == "glass");
    [
        a.red.to_bits(),
        a.green.to_bits(),
        a.blue.to_bits(),
        b.red.to_bits(),
        b.green.to_bits(),
        b.blue.to_bits(),
        d.glow.to_bits(),
        flags,
    ]
}

impl VoxelScene {
    /// Also after a reload of the packs.
    pub fn set_materials(&mut self, t: &MatTable) {
        let mut clear = [false; 256];
        self.materials = vec![0; 256 * MATERIAL_WORDS as usize];
        for (m, d) in t.iter() {
            clear[m.0 as usize] = d.see_through && !m.is_air();
            let at = m.0 as usize * MATERIAL_WORDS as usize;
            self.materials[at..at + MATERIAL_WORDS as usize].copy_from_slice(&material_words(d));
        }
        self.materials_sent = false;
        if clear == self.clear {
            return;
        }
        self.clear = clear;
        // Mixed bricks carry a mark that says "has see-through voxels".
        let (pool, whole) = (&self.pool, &mut self.whole);
        let mark = |p: &mut u32| {
            if let Some(s) = slot_of(*p) {
                let any = pool.mats_of(s).iter().any(|w| w.to_le_bytes().iter().any(|&m| clear[m as usize]));
                *p = *p & !HAS_CLEAR | if any { HAS_CLEAR } else { 0 };
            }
        };
        if let Some(w) = &mut self.world {
            w.pointers.iter_mut().for_each(mark);
            *whole = true;
        }
        for (slot, g) in self.grids.iter_mut().enumerate() {
            if let Some(g) = g {
                g.pointers.iter_mut().for_each(mark);
                self.ready.put(GRID_BRICKS + slot as u32 * BRICKS_PER_GRID, &g.pointers);
            }
        }
    }

    /// Replaces the whole world, also with one of another size.
    pub fn upload_world(&mut self, g: &VoxelGrid) {
        for p in self.world.take().into_iter().flat_map(|w| w.pointers) {
            if let Some(s) = slot_of(p) {
                self.pool.free.push(s);
            }
        }
        self.queue.clear();
        self.queued.clear();
        self.light_changed.clear();
        self.whole = true;
        let (size, chunks) = (g.size_bricks(), g.size_chunks());
        if g.brick_count() > MAX_WORLD_BRICKS || chunks.element_product() as u32 > MAX_CHUNKS {
            error!("a world of {size} bricks is too large to draw");
            return;
        }
        // Low slots first, so that the used part of the pool stays short.
        self.pool.free.sort_unstable_by(|a, b| b.cmp(a));
        let leaves = g.size_leaves();
        let mut class = vec![0u8; leaves.element_product() as usize];
        let mut pointers = Vec::with_capacity(g.brick_count() as usize);
        for i in 0..g.brick_count() {
            let b = g.brick(i);
            pointers.push(self.pool.store(b, &self.clear, 0));
            if b.is_empty() {
                continue;
            }
            let first = g.brick_pos(i) * 2;
            for (k, mask) in opaque_masks(b, &self.clear).into_iter().enumerate() {
                let p = first + leaf_in_brick(k);
                class[(p.x + leaves.x * (p.z + leaves.z * p.y)) as usize] = class_of(mask);
            }
        }
        let masks = (0..chunks.element_product()).map(|i| {
            g.chunk_mask(IVec3::new(i % chunks.x, i / (chunks.x * chunks.z), i / chunks.x % chunks.z))
        });
        self.world = Some(WorldCopy {
            info: *g.info(),
            size,
            chunks: masks.collect(),
            pointers,
            sky: SkyLight::new(*g.info(), leaves, class),
        });
    }

    /// Bricks that changed. At most `Caps::upload_bricks` go up per picture, the rest follow.
    pub fn update_bricks(&mut self, g: &VoxelGrid, bricks: &[u32]) {
        let same = self.world.as_ref().is_some_and(|w| w.size == g.size_bricks());
        if !same {
            if g.brick_count() <= MAX_WORLD_BRICKS {
                self.upload_world(g);
            }
            return;
        }
        let Some(w) = &mut self.world else { return };
        let chunks = g.size_chunks();
        let mut blocks = Vec::with_capacity(bricks.len() * 8);
        for &i in bricks {
            if i >= g.brick_count() {
                continue;
            }
            let (b, at) = (g.brick(i), g.brick_pos(i));
            w.pointers[i as usize] = self.pool.store(b, &self.clear, w.pointers[i as usize]);
            for (k, mask) in opaque_masks(b, &self.clear).into_iter().enumerate() {
                blocks.push((at * 2 + leaf_in_brick(k), class_of(mask)));
            }
            let c: IVec3 = at >> 2;
            let ci = c.x + chunks.x * (c.z + chunks.z * c.y);
            let mask = g.chunk_mask(c);
            if w.chunks[ci as usize] != mask {
                w.chunks[ci as usize] = mask;
                if !self.whole {
                    self.ready.put(CHUNKS + 2 * ci as u32, &[mask as u32, (mask >> 32) as u32]);
                }
            }
            if self.queued.insert(i) {
                self.queue.push_back(i);
            }
        }
        let (size, lit) = (w.size, &mut self.light_changed);
        w.sky.update(&blocks, |leaf| {
            let b: IVec3 = leaf >> 1;
            lit.insert((b.x + size.x * (b.z + size.z * b.y)) as u32);
        });
    }

    /// At most 256 grids of at most 4,096 bricks each. A grid that does not fit is not drawn
    /// and a warning is logged; the handle can still be used.
    pub fn add_grid(&mut self, g: &VoxelGrid, voxel_m: f32) -> GridHandle {
        self.next += 1;
        self.handles.insert(self.next, None);
        let h = GridHandle(self.next);
        self.place_grid(h, g, voxel_m);
        h
    }

    fn place_grid(&mut self, h: GridHandle, g: &VoxelGrid, voxel_m: f32) {
        let longest = g.size_bricks().max_element();
        let free = self.grids.iter().position(Option::is_none);
        let (true, Some(slot)) = (g.brick_count() <= BRICKS_PER_GRID && longest < 128, free) else {
            warn!("a grid of {} bricks cannot be drawn", g.size_bricks());
            return;
        };
        self.grids[slot] = Some(GridCopy {
            entity: None,
            size: g.size_bricks(),
            lo: IVec3::ZERO,
            hi: IVec3::ZERO,
            voxel_m,
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
            stretch: Vec3::ONE,
            style: GridStyle::Solid,
            pointers: Vec::new(),
            seed: h.0,
        });
        self.handles.insert(h.0, Some(slot as u32));
        self.fill_grid(slot, g);
    }

    /// A moving grid is always sent whole and at once: a half drawn piece would flicker.
    fn fill_grid(&mut self, slot: usize, g: &VoxelGrid) {
        let Some(copy) = &mut self.grids[slot] else { return };
        copy.size = g.size_bricks();
        let count = g.brick_count() as usize;
        for p in copy.pointers.drain(count.min(copy.pointers.len())..) {
            self.pool.give_back(p);
        }
        copy.pointers.resize(count, 0);
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::ZERO);
        for i in 0..g.brick_count() {
            let (b, old) = (g.brick(i), copy.pointers[i as usize]);
            let new = self.pool.store(b, &self.clear, old);
            copy.pointers[i as usize] = new;
            self.pool.send(new, &mut self.ready);
            let corner = g.brick_pos(i) * BRICK_V;
            for (k, mask) in b.masks().into_iter().enumerate() {
                let first = corner + leaf_in_brick(k) * 4;
                let mut left = mask;
                while left != 0 {
                    let n = left.trailing_zeros() as i32;
                    left &= left - 1;
                    let v = first + IVec3::new(n & 3, n >> 4, n >> 2 & 3);
                    lo = lo.min(v);
                    hi = hi.max(v + 1);
                }
            }
        }
        (copy.lo, copy.hi) = (lo.min(hi), hi);
        self.ready.put(GRID_BRICKS + slot as u32 * BRICKS_PER_GRID, &copy.pointers);
    }

    fn slot(&self, h: GridHandle) -> Option<usize> {
        self.handles.get(&h.0).copied().flatten().map(|s| s as usize)
    }

    fn grid_mut(&mut self, h: GridHandle) -> Option<&mut GridCopy> {
        let slot = self.slot(h)?;
        self.grids[slot].as_mut()
    }

    pub fn update_grid(&mut self, h: GridHandle, g: &VoxelGrid) {
        let Some(slot) = self.slot(h) else { return };
        if g.brick_count() > BRICKS_PER_GRID || g.size_bricks().max_element() >= 128 {
            warn!("a grid of {} bricks cannot be drawn", g.size_bricks());
            return;
        }
        self.fill_grid(slot, g);
    }

    /// Corner of voxel (0, 0, 0) and the turn around that corner.
    pub fn set_pose(&mut self, h: GridHandle, pos: Vec3, rot: Quat) {
        if let Some(g) = self.grid_mut(h) {
            (g.pos, g.rot) = (pos, rot);
        }
    }

    /// Stretches a grid around the middle of its filled voxels, for the squash of a placed block.
    pub fn set_stretch(&mut self, h: GridHandle, stretch: Vec3) {
        if let Some(g) = self.grid_mut(h) {
            g.stretch = stretch;
        }
    }

    pub fn set_style(&mut self, h: GridHandle, style: GridStyle) {
        if let Some(g) = self.grid_mut(h) {
            g.style = style;
        }
    }

    pub fn remove_grid(&mut self, h: GridHandle) {
        let slot = self.slot(h);
        self.handles.remove(&h.0);
        let Some(g) = slot.and_then(|s| self.grids[s].take()) else { return };
        self.gone.extend(g.entity);
        for p in g.pointers {
            self.pool.give_back(p);
        }
    }

    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// The look that is used now.
    pub fn look(&self) -> &Look {
        &self.look
    }

    pub(crate) fn has_world(&self) -> bool {
        self.world.is_some()
    }

    /// Time the graphics card needed for the last measured picture, if it reports it.
    pub fn gpu_ms(&self) -> Option<f32> {
        self.gpu_ms
    }

    /// World bricks that still wait to be sent to the graphics card.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// Pool slots in use, of 98,304.
    pub fn pool_used(&self) -> usize {
        self.pool.len() as usize - self.pool.free.len() - self.pool.cooling.len()
    }

    /// Is there a filled voxel at this point (in metres)? For crumbs that bounce.
    pub(crate) fn filled(&self, p: Vec3) -> bool {
        let Some(w) = &self.world else { return false };
        let v = tp_core::voxel_at(p);
        let b: IVec3 = v >> 3;
        if v.cmplt(IVec3::ZERO).any() || b.cmpge(w.size).any() {
            return false;
        }
        let pointer = w.pointers[w.index(b)];
        let mat = match slot_of(pointer) {
            Some(s) => {
                let i = tp_core::voxel_in_brick(v);
                self.pool.mats_of(s)[i / 4].to_le_bytes()[i % 4]
            }
            None => (pointer & 255) as u8,
        };
        mat != 0 && !self.clear[mat as usize]
    }

    pub(crate) fn down(&self, p: Vec3) -> Vec3 {
        self.world.as_ref().map_or(Vec3::NEG_Y, |w| down_at(&w.info, p).dir())
    }

    /// Fills `out` with everything that goes to the graphics card for the next picture.
    pub(crate) fn collect(&mut self, out: &mut Staging) {
        std::mem::swap(out, &mut self.ready);
        if !self.materials_sent {
            self.materials_sent = true;
            out.put(MATERIALS, &self.materials);
        }
        if std::mem::take(&mut self.whole) {
            self.queue.clear();
            self.queued.clear();
            self.light_changed.clear();
            if let Some(w) = &self.world {
                let masks: Vec<u32> = w.chunks.iter().flat_map(|m| [*m as u32, (*m >> 32) as u32]).collect();
                out.put(CHUNKS, &masks);
                out.put(WORLD_BRICKS, &w.pointers);
                let light: Vec<u32> = (0..w.pointers.len() as u32).map(|i| w.light_word(i)).collect();
                out.put(LIGHT, &light);
                out.put(BITS, &self.pool.bits);
                out.put(MATS, &self.pool.mats);
            }
        }
        if let Some(w) = &self.world {
            let now = self.queue.len().min(self.caps.upload_bricks);
            for i in self.queue.drain(..now) {
                self.queued.remove(&i);
                let p = w.pointers[i as usize];
                self.pool.send(p, out);
                out.put(WORLD_BRICKS + i, &[p]);
            }
            if !self.light_changed.is_empty() {
                let mut lit: Vec<u32> = self.light_changed.drain().collect();
                lit.sort_unstable();
                for i in lit {
                    out.put(LIGHT + i, &[w.light_word(i)]);
                }
            }
        }
        if self.queue.is_empty() {
            self.pool.free.append(&mut self.pool.cooling);
        }
        if !self.crumbs.is_empty() {
            out.put(CRUMBS, &self.crumbs);
            self.crumbs.clear();
        }
        self.collect_grids_and_header(out);
    }

    fn collect_grids_and_header(&mut self, out: &mut Staging) {
        // The nearest grids throw shadows.
        let eye = self.camera * PER_M;
        let mut near: Vec<(f32, u32, Vec4)> = Vec::new();
        for (slot, g) in self.grids.iter().enumerate() {
            if let Some(g) = g
                && !g.is_empty()
                && g.style == GridStyle::Solid
            {
                let s = g.sphere();
                near.push(((s.truncate() - eye).length() - s.w, slot as u32, s));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(self.caps.shadow_grids.min(MAX_SHADOW_GRIDS));

        let last = self.grids.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
        let mut words = Vec::with_capacity(last * GRID_WORDS as usize);
        for (slot, g) in self.grids[..last].iter().enumerate() {
            let lit = near.iter().any(|n| n.1 == slot as u32);
            words.extend_from_slice(&match g {
                Some(g) => g.words(slot as u32, lit),
                None => [0; GRID_WORDS as usize],
            });
        }
        if words != self.sent_grids {
            out.put(GRIDS, &words);
            self.sent_grids = words;
        }

        let look = &self.look;
        if let Some(s) = &look.support
            && self.support_sent.as_ref() != Some(s)
        {
            let mut bytes = s.levels.clone();
            bytes.resize(SUPPORT_LEN as usize * 4, SupportView::NOTHING);
            let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            out.put(SUPPORT, &words);
            self.support_sent = Some(s.clone());
        }
        let header = self.header(&near);
        if header != self.sent_header {
            out.put(HEADER, &header);
            self.sent_header = header;
        }
    }

    fn header(&self, near: &[(f32, u32, Vec4)]) -> Vec<u32> {
        let look = &self.look;
        let mut h = vec![0u32; HEADER_LEN as usize];
        let mut put = |at: usize, v: &[f32]| {
            for (k, x) in v.iter().enumerate() {
                h[at + k] = x.to_bits();
            }
        };
        let up = -self.down(self.camera);
        put(4, &up.to_array());
        put(7, &[look.sea_height.unwrap_or(0.0) * PER_M]);
        put(8, &look.sun_dir.normalize_or(up).to_array());
        put(11, &[look.time]);
        put(12, &look.sun_color);
        put(15, &[look.haze.max(1.0) * PER_M]);
        put(16, &look.sky_top);
        put(20, &look.sky_edge);
        if let Some(w) = look.wave {
            put(24, &(w.center * PER_M).to_array());
            put(27, &[w.radius * PER_M]);
        }
        // One ball around all shadow grids lets most shadow rays skip them.
        if let Some(first) = near.first() {
            let ball = near.iter().fold(first.2, |a, (_, _, b)| join(a, *b));
            put(36, &ball.to_array());
        }
        let mut glows: Vec<&Glow> = look.glows.iter().collect();
        glows.sort_by(|a, b| (a.at - self.camera).length().total_cmp(&(b.at - self.camera).length()));
        glows.truncate(MAX_GLOWS);
        for (i, g) in glows.iter().enumerate() {
            let p = g.at * PER_M;
            put(64 + i * 8, &[p.x, p.y, p.z, g.radius * PER_M, g.color[0], g.color[1], g.color[2]]);
        }
        h[19] = glows.len() as u32;
        h[23] = near.len() as u32;
        if let Some(w) = &self.world {
            for (k, v) in (w.size * BRICK_V).to_array().into_iter().enumerate() {
                h[k] = v as u32;
            }
        }
        h[3] = look.sea_height.is_some() as u32
            | (look.support.is_some() as u32) << 1
            | (look.wave.is_some() as u32) << 2;
        if let Some(s) = &look.support {
            for k in 0..3 {
                h[28 + k] = s.min_leaf[k] as u32;
                h[32 + k] = s.size[k];
            }
        }
        for (k, n) in near.iter().enumerate() {
            h[192 + k] = n.1;
        }
        h
    }
}

/// The smallest ball around two balls.
fn join(a: Vec4, b: Vec4) -> Vec4 {
    let (pa, pb) = (a.truncate(), b.truncate());
    let d = pa.distance(pb);
    if d + b.w <= a.w {
        return a;
    }
    if d + a.w <= b.w {
        return b;
    }
    let r = (d + a.w + b.w) * 0.5;
    (pa + (pb - pa) * ((r - a.w) / d.max(1e-6))).extend(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tp_core::testkit::{block, flat_64, mat, materials, tower};
    use tp_core::{Mat, hash_u64};

    /// A stand-in for the graphics card: applies what is sent.
    struct Card(Vec<u32>);

    impl Card {
        fn take(&mut self, s: &mut VoxelScene) -> usize {
            let mut out = Staging::default();
            s.collect(&mut out);
            for &(to, from, n) in &out.ranges {
                self.0[to as usize..(to + n) as usize]
                    .copy_from_slice(&out.words[from as usize..(from + n) as usize]);
            }
            out.words.len()
        }

        /// Reads a voxel the way the shader does.
        fn mat(&self, first_pointer: u32, size: IVec3, v: IVec3) -> u8 {
            let b: IVec3 = v >> 3;
            let p = self.0[(first_pointer as i32 + b.x + size.x * (b.z + size.z * b.y)) as usize];
            let Some(s) = slot_of(p) else { return (p & 255) as u8 };
            let i = tp_core::voxel_in_brick(v) as u32;
            let m = self.0[(MATS + s * MATS_WORDS + i / 4) as usize].to_le_bytes()[(i % 4) as usize];
            let (l, q): (IVec3, IVec3) = ((v >> 2) & 1, v & 3);
            let bit = (q.x + 4 * q.z + 16 * q.y) as u32;
            let word = BITS + s * BITS_WORDS + 2 * (l.x + 2 * l.z + 4 * l.y) as u32 + bit / 32;
            assert_eq!(self.0[word as usize] >> (bit % 32) & 1 == 1, m != 0, "fill bit at {v}");
            m
        }

        fn same(&self, first: u32, g: &VoxelGrid) {
            for i in 0..4000u64 {
                let r = |k| (hash_u64(1, i, IVec3::ZERO, k) >> 20) as i32 & 0xfffff;
                let v = IVec3::new(r(0), r(1), r(2)) % g.size_voxels();
                assert_eq!(self.mat(first, g.size_bricks(), v), g.get(v).0, "voxel {v}");
            }
        }
    }

    #[test]
    fn render_scene_copy() {
        let t = materials();
        let mut g = flat_64(&t);
        tower(&mut g, IVec3::new(100, 32, 100), 24, 120, 4, mat(&t, "old_stone"));
        let mut s = VoxelScene::default();
        let mut card = Card(vec![0; TOTAL as usize]);
        s.set_materials(&t);
        s.upload_world(&g);
        card.take(&mut s);
        card.same(WORLD_BRICKS, &g);
        let quiet = card.take(&mut s);
        assert!(quiet <= HEADER_LEN as usize, "{quiet} words for a picture without a change");

        // Random holes and blocks, sent in portions, and a piece that is added and removed.
        let stone = mat(&t, "stone");
        for round in 0..40u64 {
            let r = |k| (hash_u64(2, round, IVec3::ZERO, k) >> 33) as i32;
            let lo = IVec3::new(r(0) % 200, r(1) % 150, r(2) % 200);
            let hi = lo + IVec3::new(r(3) % 40, r(4) % 40, r(5) % 40) + 1;
            g.fill_box(lo, hi, if r(6) % 2 == 0 { Mat::AIR } else { stone });
            let mut bricks = Vec::new();
            for y in lo.y >> 3..=(hi.y - 1) >> 3 {
                for z in lo.z >> 3..=(hi.z - 1) >> 3 {
                    for x in lo.x >> 3..=(hi.x - 1) >> 3 {
                        bricks.extend(g.brick_index(IVec3::new(x, y, z)));
                    }
                }
            }
            s.update_bricks(&g, &bricks);
            let piece = block(IVec3::new(9 + round as i32 % 7, 20, 11), stone);
            let h = s.add_grid(&piece, 0.25);
            card.take(&mut s);
            card.same(GRID_BRICKS, &piece);
            s.remove_grid(h);
        }
        while s.waiting() > 0 {
            card.take(&mut s);
        }
        card.take(&mut s);
        card.same(WORLD_BRICKS, &g);
        let dense = (0..g.brick_count()).filter(|&i| matches!(g.brick(i), Brick::Dense(_))).count();
        assert_eq!(s.pool_used(), dense, "pool slots were lost");
    }

    #[test]
    fn render_upload_cap() {
        let t = materials();
        let mut g = flat_64(&t);
        let mut s = VoxelScene::default();
        s.set_materials(&t);
        s.upload_world(&g);
        let mut out = Staging::default();
        s.collect(&mut out);
        // Half a layer less in 1,024 bricks: every one becomes a mixed brick.
        g.fill_box(IVec3::new(0, 28, 0), IVec3::new(256, 32, 256), Mat::AIR);
        let bricks: Vec<u32> = (0..g.brick_count()).filter(|&i| g.brick_pos(i).y == 3).collect();
        s.update_bricks(&g, &bricks);
        assert_eq!(s.waiting(), 1024);
        s.collect(&mut Staging::default());
        assert_eq!(s.waiting(), 1024 - Caps::DESKTOP.upload_bricks);
    }

    #[test]
    fn render_too_large_is_no_crash() {
        let t = materials();
        let mut s = VoxelScene::default();
        s.upload_world(&VoxelGrid::new(UVec3::new(512, 64, 512)));
        let h = s.add_grid(&VoxelGrid::new(UVec3::splat(20)), 0.25);
        s.set_pose(h, Vec3::ONE, Quat::IDENTITY);
        s.set_style(h, GridStyle::Solid);
        s.update_grid(h, &block(IVec3::ONE, mat(&t, "stone")));
        s.remove_grid(h);
        s.remove_grid(h);
        let handles: Vec<_> = (0..300).map(|_| s.add_grid(&block(IVec3::ONE, Mat::HEART), 0.25)).collect();
        handles.into_iter().for_each(|h| s.remove_grid(h));
        s.collect(&mut Staging::default());
    }

    #[test]
    fn render_grid_matrix() {
        // The matrix for the shader undoes the pose and the stretch.
        let mut s = VoxelScene::default();
        let h = s.add_grid(&block(IVec3::new(4, 8, 4), Mat::HEART), 0.0625);
        let rot = Quat::from_euler(EulerRot::XYZ, 0.3, 1.1, -0.7);
        s.set_pose(h, Vec3::new(10.0, 5.0, -3.0), rot);
        s.set_stretch(h, Vec3::new(1.2, 0.5, 1.2));
        let g = s.grids[0].as_ref().unwrap();
        let w = g.words(0, false).map(f32::from_bits);
        let mid = IVec3::new(2, 4, 2).as_vec3();
        let corner = mid + (Vec3::ZERO - mid) * g.stretch;
        let world = (g.pos + rot * (corner * 0.0625)) * PER_M;
        let back = Vec3::from_array([0, 4, 8].map(|r| Vec3::new(w[r], w[r + 1], w[r + 2]).dot(world) + w[r + 3]));
        assert!(back.length() < 1e-3, "{back}");
        let t = g.transform();
        assert!((t.transform_point(Vec3::splat(-0.5)) * PER_M).distance(world) < 1e-3);
    }
}
