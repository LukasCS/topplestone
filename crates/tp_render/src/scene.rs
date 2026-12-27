//! The processor's copy of what the graphics card holds, and the list of what must be sent.

use crate::layout::*;
use crate::pool::{Pool, Shelf, way_of};
use crate::world::{WorldCopy, leaf_in_brick, place_brick};
use bevy::platform::collections::HashMap;
use bevy::math::DVec3;
use bevy::prelude::*;
use tp_core::{BRICK_V, Caps, MatDef, MatKind, MatTable, SupportView, VOXEL_M, VoxelGrid, WorldShape};

use crate::{Glow, GridHandle, GridStyle, Look};

/// World voxels in one metre. The shader counts in world voxels, not in metres.
const PER_M: f32 = 1.0 / VOXEL_M;
/// Moving grids that throw shadows at once.
const MAX_SHADOW_GRIDS: usize = 32;

/// Words on their way into the storage buffer.
#[derive(Default)]
pub(crate) struct Staging {
    pub words: Vec<u32>,
    /// Target word, first word in `words`, number of words.
    pub ranges: Vec<(u32, u32, u32)>,
    /// Length in words of the buffer this is meant for.
    pub length: u32,
}

impl Staging {
    pub fn put(&mut self, target: u32, words: &[u32]) {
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

/// The birthplace of a piece that was cut out of the planet.
#[derive(Copy, Clone)]
struct Home {
    face: u32,
    corner: IVec3,
    /// Its zero point there, in world voxels from the middle of the planet.
    point: Vec3,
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
    home: Option<Home>,
    /// Box around the filled voxels in the grid's own metres: middle, turn and edges. It is
    /// upright at the birthplace of a piece of the planet.
    middle: Vec3,
    turn: Quat,
    edges: Vec3,
    /// Bricks on the shelf, and on the card.
    kept: Vec<u32>,
    sent: Vec<u32>,
    seed: u32,
}

impl GridCopy {
    /// Puts a box of 1 m, whose middle is the zero point, around the grid.
    pub fn transform(&self) -> Transform {
        Transform {
            translation: self.pos + self.rot * self.middle,
            rotation: self.rot * self.turn,
            scale: (self.edges * self.stretch).max(Vec3::splat(1e-4)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lo.cmpge(self.hi).any()
    }

    /// Calculates the box from `lo` and `hi`.
    fn measure(&mut self, g: &VoxelGrid) {
        self.turn = Quat::IDENTITY;
        self.middle = (self.lo + self.hi).as_vec3() * 0.5 * self.voxel_m;
        self.edges = (self.hi - self.lo).as_vec3() * self.voxel_m;
        self.home = None;
        let (WorldShape::Patch(p), false) = (&g.info().shape, self.is_empty()) else { return };
        self.home =
            Some(Home { face: p.face as u32, corner: p.corner, point: p.home_point().as_vec3() * PER_M });
        let info = g.info();
        let (lo, hi) = (self.lo.as_dvec3(), self.hi.as_dvec3());
        let mid = info.point((lo + hi) * 0.5);
        let up = info.up_at(mid);
        let along = info.point(DVec3::new(hi.x, (lo.y + hi.y) * 0.5, (lo.z + hi.z) * 0.5)) - mid;
        let x = (along - up * along.dot(up)).normalize_or(up.any_orthonormal_vector());
        self.turn = Quat::from_mat3(&Mat3::from_cols(x, up, x.cross(up)));
        let back = self.turn.inverse();
        let (mut a, mut b) = (Vec3::MAX, Vec3::MIN);
        for i in 0..5 * 5 * 2 {
            let part = DVec3::new((i % 5) as f64 / 4.0, (i / 25) as f64, (i / 5 % 5) as f64 / 4.0);
            let q = back * info.point(lo + (hi - lo) * part);
            (a, b) = (a.min(q), b.max(q));
        }
        // Between the points the floor and the roof are a little rounder. The error of a
        // chord grows with the square of its length.
        let step = (b - a).max_element() / 4.0;
        let more = Vec3::splat(0.004 + step * step / (8.0 * p.planet.radius(0).max(1.0) as f32));
        (a, b) = (a - more, b + more);
        self.middle = self.turn * ((a + b) * 0.5);
        self.edges = b - a;
    }

    fn words(&self, slot: u32, in_shadows: bool) -> [u32; GRID_WORDS as usize] {
        let mut w = [0u32; GRID_WORDS as usize];
        // Grid voxel = middle + turn back (world - pos) without the stretch.
        let back = Mat3::from_quat(self.rot.inverse());
        let own = Mat3::from_quat(self.turn);
        let shrink = Mat3::from_diagonal(1.0 / self.stretch.max(Vec3::splat(1e-3)));
        let shrink = own * shrink * own.transpose();
        let m = shrink * back * (VOXEL_M / self.voxel_m);
        let c = self.middle;
        let mut shift = (c + shrink * (back * -self.pos - c)) / self.voxel_m;
        if let Some(h) = &self.home {
            shift += h.point;
            w[32] = h.face + 1;
            for k in 0..3 {
                w[33 + k] = h.corner[k] as u32;
            }
        }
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
        let half = self.edges * 0.5 * self.stretch;
        ((self.pos + self.rot * self.middle) * PER_M).extend(half.length() * PER_M)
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
    shelf: Shelf,
    pool: Pool,
    detail: f32,
    /// Words of the buffer on the card.
    length: u32,
    pub(crate) grids: Vec<Option<GridCopy>>,
    handles: HashMap<u32, Option<u32>>,
    next: u32,
    pub(crate) gone: Vec<Entity>,
    sent_grids: Vec<u32>,
    sent_header: Vec<u32>,
    sent_glows: Vec<u32>,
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
            shelf: Shelf::default(),
            pool: Pool::new(POOL, SMALL),
            detail: 0.9,
            length: SMALL,
            grids: (0..MAX_GRIDS).map(|_| None).collect(),
            handles: HashMap::default(),
            next: 0,
            gone: Vec::new(),
            sent_grids: Vec::new(),
            sent_header: Vec::new(),
            sent_glows: Vec::new(),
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
        if let Some(w) = &mut self.world {
            w.mark_clear(&clear, &self.shelf);
        }
        for g in self.grids.iter_mut().flatten() {
            for p in g.kept.iter_mut().filter(|p| way_of(**p).is_some()) {
                *p = *p & !HAS_CLEAR | if self.shelf.holds_clear(*p, &clear) { HAS_CLEAR } else { 0 };
            }
        }
        self.whole = self.world.is_some() || self.grids.iter().any(Option::is_some);
    }

    /// Replaces the whole world, also with one of another size or shape.
    pub fn upload_world(&mut self, g: &VoxelGrid) {
        self.world = None;
        self.whole = true;
        // The bricks of the old world go; those of the moving grids stay.
        let old = std::mem::take(&mut self.shelf);
        for p in self.grids.iter_mut().flatten().flat_map(|g| &mut g.kept) {
            *p = self.shelf.take_over(&old, *p);
        }
        if g.chunk_count() > MAX_CHUNKS {
            error!("a world of {} bricks is too large to draw", g.size_bricks());
            return;
        }
        self.length = match (&g.info().shape, cfg!(target_arch = "wasm32")) {
            (WorldShape::Planet(_), false) => LARGE,
            (WorldShape::Planet(_), true) => LARGE_BROWSER,
            _ => SMALL,
        };
        self.world = Some(WorldCopy::new(g, &self.clear, &mut self.shelf));
    }

    /// Bricks that changed. At most `Caps::upload_bricks` go up per picture, the rest follow.
    pub fn update_bricks(&mut self, g: &VoxelGrid, bricks: &[u32]) {
        match &mut self.world {
            Some(w) if w.size == g.size_bricks() && w.info.shape == g.info().shape => {
                w.update(g, bricks, &self.clear, &mut self.shelf);
            }
            _ => self.upload_world(g),
        }
    }

    /// At most 256 grids of at most 4,096 bricks each. A grid that does not fit is not drawn
    /// and a warning is logged; the handle can still be used.
    ///
    /// A piece that was cut out of the planet keeps its bent shape. Its pose is the one of
    /// `Piece::home_point`: this place and no turn, until it moves.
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
            home: None,
            middle: Vec3::ZERO,
            turn: Quat::IDENTITY,
            edges: Vec3::ZERO,
            kept: Vec::new(),
            sent: Vec::new(),
            seed: h.0,
        });
        self.handles.insert(h.0, Some(slot as u32));
        self.fill_grid(slot, g);
    }

    /// A moving grid is always sent whole and at once: a half drawn piece would flicker.
    fn fill_grid(&mut self, slot: usize, g: &VoxelGrid) {
        let Some(copy) = &mut self.grids[slot] else { return };
        copy.size = g.size_bricks();
        copy.kept.drain(..).for_each(|p| self.shelf.remove(p));
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::ZERO);
        for i in 0..g.brick_count() {
            let b = g.brick(i);
            copy.kept.push(self.shelf.store(b, &self.clear));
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
        copy.measure(g);
        self.send_grid(slot);
    }

    fn send_grid(&mut self, slot: usize) {
        // With `whole` everything is sent later, into an empty pool.
        let (false, Some(g)) = (self.whole, &mut self.grids[slot]) else { return };
        g.sent.drain(..).for_each(|p| self.pool.give_back_brick(p));
        for &p in &g.kept {
            g.sent.push(place_brick(p, false, &self.shelf, &mut self.pool, &mut self.ready));
        }
        self.ready.put(GRID_BRICKS + slot as u32 * BRICKS_PER_GRID, &g.sent);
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
    /// In a piece of the planet y is upright at its birthplace.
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
        g.kept.into_iter().for_each(|p| self.shelf.remove(p));
        g.sent.into_iter().for_each(|p| self.pool.give_back_brick(p));
    }

    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// The look that is used now.
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Share of the graphics memory that the world may use, 0 to 1. With less, the areas far from
    /// the eye are drawn from blocks of 1 m. For weak machines; the start value is 0.9.
    pub fn set_detail(&mut self, share: f32) {
        self.detail = share.clamp(0.0, 0.9);
    }

    pub(crate) fn has_world(&self) -> bool {
        self.world.is_some()
    }

    pub(crate) fn on_planet(&self) -> bool {
        self.world.as_ref().is_some_and(|w| w.info.is_planet())
    }

    /// Words of the buffer that this scene needs.
    pub(crate) fn length(&self) -> u32 {
        self.length
    }

    /// Time the graphics card needed for the last measured picture, if it reports it.
    pub fn gpu_ms(&self) -> Option<f32> {
        self.gpu_ms
    }

    /// World bricks that still wait to be sent to the graphics card.
    pub fn waiting(&self) -> usize {
        self.world.as_ref().map_or(0, WorldCopy::waiting)
    }

    /// Bricks with mixed contents that are kept for drawing. Buried ones are not kept.
    pub fn pool_used(&self) -> usize {
        self.shelf.count
    }

    /// Share of the graphics memory for bricks that is in use, 0 to 1.
    pub fn pool_share(&self) -> f32 {
        1.0 - self.pool.free_pages() as f32 / (self.pool.capacity() / 4096).max(1) as f32
    }

    /// Is there a filled voxel at this point (in metres)? For crumbs that bounce.
    pub(crate) fn filled(&self, p: Vec3) -> bool {
        let Some(w) = &self.world else { return false };
        let m = w.mat_at(p, &self.shelf);
        m != 0 && !self.clear[m as usize]
    }

    pub(crate) fn up(&self, p: Vec3) -> Vec3 {
        self.world.as_ref().map_or(Vec3::Y, |w| w.info.up_at(p))
    }

    /// Fills `out` with everything that goes to the graphics card for the next picture.
    pub(crate) fn collect(&mut self, out: &mut Staging) {
        out.length = self.length;
        if std::mem::take(&mut self.whole) {
            self.ready = Staging::default();
            self.pool = Pool::new(POOL, self.length);
            self.materials_sent = false;
            self.sent_grids.clear();
            self.sent_header.clear();
            self.sent_glows.clear();
            self.support_sent = None;
            // The moving grids first: they always get all their voxels.
            for g in self.grids.iter_mut().flatten() {
                g.sent.clear();
            }
            for slot in 0..self.grids.len() {
                self.send_grid(slot);
            }
            if let Some(w) = &mut self.world {
                w.send_all(self.camera, self.detail, &self.shelf, &mut self.pool, out);
                if let WorldShape::Planet(p) = &w.info.shape {
                    out.put(TANS, &crate::clouds::tangents(p));
                    out.put(CLOUDS, &crate::clouds::map());
                }
            }
        } else if let Some(w) = &mut self.world {
            w.send(self.camera, self.detail, self.caps.upload_bricks, &self.shelf, &mut self.pool, out);
        }
        for (to, from, n) in self.ready.ranges.drain(..) {
            out.put(to, &self.ready.words[from as usize..(from + n) as usize]);
        }
        self.ready.words.clear();
        if !self.materials_sent {
            self.materials_sent = true;
            out.put(MATERIALS, &self.materials);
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
        let glows = self.glow_words();
        if glows != self.sent_glows {
            out.put(GLOWS, &glows);
            self.sent_glows = glows;
        }
        let header = self.header(&near);
        if header != self.sent_header {
            out.put(HEADER, &header);
            self.sent_header = header;
        }
    }

    /// The nearest lights.
    fn glow_words(&self) -> Vec<u32> {
        let mut glows: Vec<&Glow> = self.look.glows.iter().collect();
        glows.sort_by(|a, b| (a.at - self.camera).length().total_cmp(&(b.at - self.camera).length()));
        glows.truncate(if self.on_planet() { MAX_GLOWS } else { 16 });
        let words = |g: &Glow| {
            let p = g.at * PER_M;
            [p.x, p.y, p.z, g.radius * PER_M, g.color[0], g.color[1], g.color[2], 0.0].map(f32::to_bits)
        };
        glows.into_iter().flat_map(words).collect()
    }

    fn header(&self, near: &[(f32, u32, Vec4)]) -> Vec<u32> {
        let look = &self.look;
        let mut h = vec![0u32; HEADER_LEN as usize];
        let mut put = |at: usize, v: &[f32]| {
            for (k, x) in v.iter().enumerate() {
                h[at + k] = x.to_bits();
            }
        };
        let up = self.up(self.camera);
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
        put(40, &look.moon_dir.normalize_or(-up).to_array());
        put(47, &[look.clouds.clamp(0.0, 1.0)]);
        if let Some(w) = &self.world
            && let WorldShape::Planet(p) = &w.info.shape
        {
            let sea = if w.info.sea_level > 0 { w.info.sea_level } else { p.natural_sea() };
            // The clouds drift around an axis of their own.
            let drift = Quat::from_axis_angle(Vec3::new(0.35, 0.9, 0.2).normalize(), -look.time * 0.0045);
            put(48, &Mat3::from_quat(drift).to_cols_array());
            put(60, &[(p.core + sea) as f32, (p.layers - sea) as f32]);
            h[44] = p.face as u32;
            h[45] = p.layers as u32;
            h[46] = p.core as u32;
        }
        h[19] = self.sent_glows.len() as u32 / GLOW_WORDS;
        h[23] = near.len() as u32;
        if let Some(w) = &self.world {
            for (k, v) in (w.size * BRICK_V).to_array().into_iter().enumerate() {
                h[k] = v as u32;
            }
        }
        h[3] = (look.sea_height.is_some() && !self.on_planet()) as u32
            | (look.support.is_some() as u32) << 1
            | (look.wave.is_some() as u32) << 2
            | (look.lamp_shadows as u32) << 3;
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
    use tp_core::testkit::{block, flat_64, mat, materials, planet, tower};
    use tp_core::{Mat, PlanetShape, hash_u64};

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

        fn word(&self, at: u32) -> u32 {
            self.0[at as usize]
        }

        fn grid_pointer(&self, size: IVec3, v: IVec3) -> u32 {
            let b: IVec3 = v >> 3;
            self.word(GRID_BRICKS + (b.x + size.x * (b.z + size.z * b.y)) as u32)
        }

        /// Head of the chunk and pointer of the brick.
        fn world_pointer(&self, size: IVec3, v: IVec3) -> u32 {
            let (c, chunks): (IVec3, IVec3) = (v >> 5, (size + 3) >> 2);
            let head = self.word(CHUNKS + (c.x + chunks.x * (c.z + chunks.z * c.y)) as u32);
            if head & ONE_MATERIAL != 0 {
                return if head & 255 == 0 { 0 } else { ONE_MATERIAL | head & 255 };
            }
            let b: IVec3 = (v >> 3) & 3;
            let k = (b.x + 4 * b.z + 16 * b.y) as u32;
            let p = self.word(head + 2 + k);
            assert_eq!(self.word(head + k / 32) >> (k % 32) & 1 == 1, p != 0, "mask bit at {v}");
            p
        }

        /// Reads a voxel the way the shader does (`mat_in_brick`).
        fn mat(&self, p: u32, v: IVec3) -> u8 {
            if p & ONE_MATERIAL != 0 || p == 0 {
                return p as u8;
            }
            let at = p & PLACE_MASK;
            let (l, q): (IVec3, IVec3) = ((v >> 2) & 1, v & 3);
            let way = p >> 28 & 3;
            if way == 3 {
                return (self.word(at + l.y as u32) >> (8 * l.x + 16 * l.z)) as u8;
            }
            let bit = (q.x + 4 * q.z + 16 * q.y) as u32;
            if self.word(at + 2 * (l.x + 2 * l.z + 4 * l.y) as u32 + bit / 32) >> (bit % 32) & 1 == 0 {
                return 0;
            }
            let (n, at) = (tp_core::voxel_in_brick(v) as u32, at + 16);
            match way {
                2 => self.word(at) as u8,
                1 => {
                    let i = self.word(at + 1 + n / 16) >> (n % 16 * 2) & 3;
                    (self.word(at) >> (8 * i)) as u8
                }
                _ => (self.word(at + n / 4) >> (n % 4 * 8)) as u8,
            }
        }

        fn same_grid(&self, g: &VoxelGrid) {
            for i in 0..4000 {
                let v = random(i, g.size_voxels());
                assert_eq!(self.mat(self.grid_pointer(g.size_bricks(), v), v), g.get(v).0, "voxel {v}");
            }
        }

        /// Everything that a ray can meet is the same. Buried voxels only have to be filled.
        /// Far away, in low detail, a full leaf must not be empty and an empty one not full.
        fn same_world(&self, g: &VoxelGrid) {
            for i in 0..60_000 {
                self.same_voxel(g, random(i, g.size_voxels()));
            }
        }

        fn same_voxel(&self, g: &VoxelGrid, v: IVec3) {
            if g.info().canon(v) != Some(v) {
                return;
            }
            let (p, want) = (self.world_pointer(g.size_bricks(), v), g.get(v));
            let got = self.mat(p, v);
            if p != 0 && p & ONE_MATERIAL == 0 && p >> 28 & 3 == 3 {
                let first = v & !3;
                let filled = (0..64).any(|i| !g.get(first + IVec3::new(i & 3, i >> 4, i >> 2 & 3)).is_air());
                assert_eq!(got != 0, filled, "leaf of {v}");
                return;
            }
            let sides = [IVec3::X, IVec3::Y, IVec3::Z].into_iter().flat_map(|d| [d, -d]);
            let seen = sides.into_iter().any(|d| g.get(v + d).is_air());
            if seen || want.is_air() {
                assert_eq!(got, want.0, "voxel {v}");
            } else {
                assert!(got != 0, "hole at {v}");
            }
        }
    }

    fn random(i: u64, size: IVec3) -> IVec3 {
        let r = |k| (hash_u64(1, i, IVec3::ZERO, k) >> 20) as i32 & 0xfffff;
        IVec3::new(r(0), r(1), r(2)) % size
    }

    /// Bricks of a box, for `update_bricks`.
    fn bricks_of(g: &VoxelGrid, lo: IVec3, hi: IVec3) -> Vec<u32> {
        let (a, b): (IVec3, IVec3) = (lo >> 3, (hi - 1) >> 3);
        let mut bricks = Vec::new();
        for y in a.y..=b.y {
            for z in a.z..=b.z {
                bricks.extend((a.x..=b.x).filter_map(|x| g.brick_index(IVec3::new(x, y, z))));
            }
        }
        bricks
    }

    #[test]
    fn render_scene_copy() {
        let t = materials();
        let mut g = flat_64(&t);
        tower(&mut g, IVec3::new(100, 32, 100), 24, 120, 4, mat(&t, "old_stone"));
        let mut s = VoxelScene::default();
        let mut card = Card(vec![0; SMALL as usize]);
        s.set_materials(&t);
        s.upload_world(&g);
        card.take(&mut s);
        card.same_world(&g);
        let quiet = card.take(&mut s);
        assert!(quiet <= HEADER_LEN as usize, "{quiet} words for a picture without a change");

        // Random holes and blocks, sent in portions, and a piece that is added and removed.
        let stone = mat(&t, "stone");
        for round in 0..40u64 {
            let r = |k| (hash_u64(2, round, IVec3::ZERO, k) >> 33) as i32;
            let lo = IVec3::new(r(0) % 200, r(1) % 150, r(2) % 200);
            let hi = lo + IVec3::new(r(3) % 40, r(4) % 40, r(5) % 40) + 1;
            g.fill_box(lo, hi, if r(6) % 2 == 0 { Mat::AIR } else { stone });
            s.update_bricks(&g, &bricks_of(&g, lo, hi));
            let piece = block(IVec3::new(9 + round as i32 % 7, 20, 11), stone);
            let h = s.add_grid(&piece, 0.25);
            card.take(&mut s);
            card.same_grid(&piece);
            s.remove_grid(h);
        }
        while s.waiting() > 0 {
            card.take(&mut s);
        }
        card.take(&mut s);
        card.same_world(&g);
        // Nothing was lost on the way: a scene that is made new needs the same.
        let mut fresh = VoxelScene::default();
        fresh.set_materials(&t);
        fresh.upload_world(&g);
        let mut other = Card(vec![0; SMALL as usize]);
        other.take(&mut fresh);
        other.same_world(&g);
        assert_eq!(s.pool_used(), fresh.pool_used(), "bricks were lost");
    }

    #[test]
    fn render_planet_copy() {
        let t = materials();
        let mut g = planet(&t, PlanetShape::TEST, 5);
        let mut s = VoxelScene::default();
        let mut card = Card(vec![0; LARGE as usize]);
        s.set_materials(&t);
        s.camera = Vec3::new(0.0, 60.0, 0.0);
        s.upload_world(&g);
        card.take(&mut s);
        card.same_world(&g);
        // Holes and towers everywhere, also over the borders of the faces.
        let stone = mat(&t, "stone");
        for round in 0..60u64 {
            let r = |k| (hash_u64(3, round, IVec3::ZERO, k) >> 33) as i32;
            let on = if round % 2 == 0 { r(8) % 256 } else { 250 };
            let lo = IVec3::new(32 + on, 60 + r(1) % 60, 32 + r(2) % 250);
            let hi = lo + IVec3::new(r(3) % 24, r(4) % 30, r(5) % 24) + 1;
            let m = if r(6) % 2 == 0 { Mat::AIR } else { stone };
            for y in lo.y..hi.y {
                for z in lo.z..hi.z {
                    for x in lo.x..hi.x {
                        g.set(IVec3::new(x, y, z), m);
                    }
                }
            }
            s.update_bricks(&g, &bricks_of(&g, lo, hi));
            card.take(&mut s);
        }
        while s.waiting() > 0 {
            card.take(&mut s);
        }
        card.take(&mut s);
        card.same_world(&g);
        for x in 270..320 {
            for i in 0..4000 {
                let v = random(i, g.size_voxels()).with_x(x);
                card.same_voxel(&g, v);
            }
        }
        let mut fresh = VoxelScene::default();
        fresh.set_materials(&t);
        fresh.upload_world(&g);
        assert_eq!(s.pool_used(), fresh.pool_used(), "bricks were lost");

        // With little memory the far areas get low detail, and walking around changes which.
        let full = s.pool_share();
        s.set_detail(full * 0.6);
        for place in [Vec3::Y, Vec3::X, Vec3::new(0.0, -1.0, 1.0)] {
            s.camera = place.normalize() * 40.0;
            card.take(&mut s);
            while s.waiting() > 0 {
                card.take(&mut s);
            }
            let (low, all) = s.world.as_ref().unwrap().low_chunks();
            assert!(low > all / 20 && low < all * 4 / 5, "{low} of {all} chunks in low detail");
            assert!(s.pool_share() < full, "{} of {full}", s.pool_share());
            card.same_world(&g);
        }
        s.set_detail(0.9);
        card.take(&mut s);
        while s.waiting() > 0 {
            card.take(&mut s);
        }
        assert_eq!(s.world.as_ref().unwrap().low_chunks().0, 0);
        card.same_world(&g);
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

    /// A block beside the player is there at once, also when thousands of bricks far away wait.
    #[test]
    fn render_near_things_come_first() {
        let t = materials();
        let mut g = flat_64(&t);
        let mut s = VoxelScene::default();
        s.set_materials(&t);
        s.upload_world(&g);
        s.collect(&mut Staging::default());
        g.fill_box(IVec3::new(0, 28, 0), IVec3::new(256, 32, 256), Mat::AIR);
        let bricks: Vec<u32> = (0..g.brick_count()).filter(|&i| g.brick_pos(i).y == 3).collect();
        // The queue begins at one corner, the player stands in the other one.
        s.camera = Vec3::new(62.0, 9.0, 62.0);
        s.update_bricks(&g, &bricks);
        let waits = |s: &VoxelScene, b: IVec3| s.world.as_ref().unwrap().waits(b);
        assert!(waits(&s, IVec3::new(31, 3, 31)));
        s.collect(&mut Staging::default());
        assert!(!waits(&s, IVec3::new(31, 3, 31)), "near");
        assert!(waits(&s, IVec3::new(0, 3, 0)), "far");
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
