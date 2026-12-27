//! How much of the sky each 1 m block sees. Without this, a cave would be as bright as a hill.
//!
//! Light falls from the open side of the world without loss and loses one step of 15 for each
//! metre sideways. A block with a closed layer of voxels lets nothing through along that axis,
//! so thin walls and roofs are dark inside too. After an edit only the blocks near it change.
//! On the planet light comes from above only, and it runs on over the seams between the faces.

use bevy::prelude::*;
use tp_core::{WorldInfo, WorldShape};

pub const MAX: u8 = 15;

// What a block stops.
const STOPS_X: u8 = 1;
const STOPS_Y: u8 = 2;
const STOPS_Z: u8 = 4;
const FULL: u8 = 8;
/// Loss for light that crosses a partly filled block, in steps.
const LOSS_SHIFT: u8 = 4;

/// What a block with these opaque voxels does to light. Bit order of `VoxelGrid::leaf_mask`.
pub fn class_of(mask: u64) -> u8 {
    if mask == 0 {
        return 0;
    }
    if mask == u64::MAX {
        return FULL | STOPS_X | STOPS_Y | STOPS_Z;
    }
    const X: u64 = 0x1111_1111_1111_1111;
    const Y: u64 = 0xffff;
    const Z: u64 = 0x000f_000f_000f_000f;
    let mut c = 0;
    for i in 0..4 {
        let closed = |plane: u64| mask & plane == plane;
        if closed(X << i) {
            c |= STOPS_X;
        }
        if closed(Y << (16 * i)) {
            c |= STOPS_Y;
        }
        if closed(Z << (4 * i)) {
            c |= STOPS_Z;
        }
    }
    let loss = match mask.count_ones() {
        0..=7 => 0,
        8..=27 => 1,
        _ => 2,
    };
    c | loss << LOSS_SHIFT
}

const SIDES: [(IVec3, u8); 6] = [
    (IVec3::NEG_X, STOPS_X),
    (IVec3::X, STOPS_X),
    (IVec3::NEG_Y, STOPS_Y),
    (IVec3::Y, STOPS_Y),
    (IVec3::NEG_Z, STOPS_Z),
    (IVec3::Z, STOPS_Z),
];
const BELOW: usize = 2;
const ABOVE: usize = 3;
pub const SOLID: u8 = FULL | STOPS_X | STOPS_Y | STOPS_Z;

/// One number for each of the 512 leaves of a chunk. Most chunks are rock or open sky, and
/// have the same number everywhere. Order: x + 8 z + 64 y.
#[derive(Clone, Debug, PartialEq)]
pub enum Cells {
    Same(u8),
    Each(Box<[u8; 512]>),
}

impl Cells {
    #[inline]
    fn get(&self, i: usize) -> u8 {
        match self {
            Cells::Same(v) => *v,
            Cells::Each(all) => all[i],
        }
    }

    pub fn set(&mut self, i: usize, v: u8) {
        if let Cells::Same(old) = self {
            if *old == v {
                return;
            }
            *self = Cells::Each(Box::new([*old; 512]));
        }
        if let Cells::Each(all) = self {
            all[i] = v;
        }
    }

    /// Short again if all numbers are the same.
    pub fn join(&mut self) {
        if let Cells::Each(all) = self
            && all.iter().all(|v| *v == all[0])
        {
            *self = Cells::Same(all[0]);
        }
    }
}

/// Place of a leaf inside its chunk.
#[inline]
pub fn in_chunk(leaf: IVec3) -> usize {
    let p = leaf & 7;
    (p.x + 8 * p.z + 64 * p.y) as usize
}

fn leaf_of(i: usize) -> IVec3 {
    IVec3::new(i as i32 & 7, i as i32 >> 6, i as i32 >> 3 & 7)
}

pub struct SkyLight {
    info: WorldInfo,
    chunks: IVec3,
    /// In leaves.
    size: IVec3,
    class: Vec<Cells>,
    level: Vec<Cells>,
    // Kept to avoid new memory on every edit.
    buckets: Vec<Vec<u32>>,
}

impl SkyLight {
    /// `size` is in leaves; `class` has one entry for each chunk, x + size.x * (z + size.z * y).
    /// What lies in the gutter of a planet is never read.
    pub fn new(info: WorldInfo, size: IVec3, class: Vec<Cells>) -> SkyLight {
        let count = class.len();
        let mut s = SkyLight {
            info,
            chunks: (size + 7) >> 3,
            size,
            class,
            level: vec![Cells::Same(0); count],
            buckets: vec![Vec::new(); 16],
        };
        for cz in 0..s.chunks.z {
            for cx in 0..s.chunks.x {
                if s.is_real(IVec3::new(cx, 0, cz)) {
                    s.shine_down(cx, cz);
                }
            }
        }
        for c in 0..count {
            s.pull(c);
        }
        s.spread(&mut |_| {});
        s.level.iter_mut().for_each(Cells::join);
        s
    }

    fn is_real(&self, chunk: IVec3) -> bool {
        match &self.info.shape {
            WorldShape::Planet(p) => p.is_face_chunk(chunk),
            _ => true,
        }
    }

    fn chunk_index(&self, c: IVec3) -> usize {
        (c.x + self.chunks.x * (c.z + self.chunks.z * c.y)) as usize
    }

    fn chunk_pos(&self, i: usize) -> IVec3 {
        let (i, sx, sz) = (i as i32, self.chunks.x, self.chunks.z);
        IVec3::new(i % sx, i / (sx * sz), i / sx % sz)
    }

    /// One number for a leaf: its chunk and its place there.
    fn index(&self, leaf: IVec3) -> usize {
        self.chunk_index(leaf >> 3) * 512 + in_chunk(leaf)
    }

    fn pos(&self, i: usize) -> IVec3 {
        self.chunk_pos(i / 512) * 8 + leaf_of(i % 512)
    }

    fn class(&self, i: usize) -> u8 {
        self.class[i / 512].get(i % 512)
    }

    fn level(&self, i: usize) -> u8 {
        self.level[i / 512].get(i % 512)
    }

    /// The neighbour of a leaf. `None` = outside.
    #[inline]
    fn next(&self, i: usize, leaf: IVec3, d: IVec3) -> Option<(usize, IVec3)> {
        let n = leaf + d;
        if (n >> 3) == (leaf >> 3) {
            return n.cmplt(self.size).all().then(|| (i - i % 512 + in_chunk(n), n));
        }
        let (n, _) = self.info.canon_leaf(n)?;
        Some((self.index(n), n))
    }

    /// 0 = a full block, 1 = open but dark, up to 15 = open sky.
    pub fn shown(&self, leaf: IVec3) -> u32 {
        let i = self.index(leaf);
        if self.class(i) & FULL != 0 { 0 } else { self.level(i).max(1) as u32 }
    }

    /// The number that all leaves of a chunk show, if it is one.
    pub fn shown_by_all(&self, chunk: usize) -> Option<u32> {
        match (&self.class[chunk], &self.level[chunk]) {
            (Cells::Same(c), _) if c & FULL != 0 => Some(0),
            (Cells::Same(_), Cells::Same(l)) => Some((*l).max(1) as u32),
            _ => None,
        }
    }

    /// Light that gets from a block of this class and level to its neighbour.
    fn pass(class: u8, level: u8, stops: u8, downward: bool) -> u8 {
        if class & stops != 0 {
            return 0;
        }
        let loss = class >> LOSS_SHIFT;
        let step = if downward && level == MAX && loss == 0 { 0 } else { 1 };
        level.saturating_sub(loss + step)
    }

    /// Light from outside of the world: open sky on all sides, except the lower one. A planet
    /// has no sides.
    fn from_outside(&self, leaf: IVec3, i: usize) -> u8 {
        let side = |v: i32, n: i32| v == 0 || v == n - 1;
        if self.class(i) & FULL != 0 {
            0
        } else if leaf.y == self.size.y - 1 {
            MAX
        } else if !self.info.is_planet() && (side(leaf.x, self.size.x) || side(leaf.z, self.size.z)) {
            MAX - 1
        } else {
            0
        }
    }

    /// Full light straight down from the sky, for one column of chunks.
    fn shine_down(&mut self, cx: i32, cz: i32) {
        let mut open = [true; 64];
        for cy in (0..self.chunks.y).rev() {
            if !open.contains(&true) {
                return;
            }
            let c = self.chunk_index(IVec3::new(cx, cy, cz));
            let whole = 8 * (cy + 1) <= self.size.y;
            if whole && self.class[c] == Cells::Same(0) && !open.contains(&false) {
                self.level[c] = Cells::Same(MAX);
                continue;
            }
            let mut level = Box::new([0u8; 512]);
            for y in (0..8).rev().filter(|y| 8 * cy + y < self.size.y) {
                for (n, open) in open.iter_mut().enumerate() {
                    let i = n + 64 * y as usize;
                    let class = self.class[c].get(i);
                    *open &= class & FULL == 0;
                    if *open {
                        level[i] = MAX;
                        *open = Self::pass(class, MAX, STOPS_Y, true) == MAX;
                    }
                }
            }
            self.level[c] = Cells::Each(level);
        }
    }

    /// Starts the light that comes from beside or from above into leaves without full light.
    fn pull(&mut self, c: usize) {
        let at = self.chunk_pos(c);
        if self.class[c] == Cells::Same(SOLID) || self.level[c] == Cells::Same(MAX) || !self.is_real(at) {
            return;
        }
        let dark = |c: usize| self.level[c] == Cells::Same(0);
        if self.info.is_planet() && dark(c) {
            let lit = |d: IVec3| {
                self.info.canon_leaf((at + d) * 8).is_some_and(|(l, _)| !dark(self.chunk_index(l >> 3)))
            };
            if !SIDES.iter().any(|s| lit(s.0)) {
                return;
            }
        }
        for n in 0..512 {
            let (i, leaf) = (c * 512 + n, at * 8 + leaf_of(n));
            if leaf.cmpge(self.size).any() || self.class(i) & FULL != 0 || self.level(i) == MAX {
                continue;
            }
            let mut best = self.from_outside(leaf, i);
            for (side, (d, stops)) in SIDES.iter().enumerate() {
                if let Some((j, _)) = self.next(i, leaf, *d)
                    && self.level(j) == MAX
                {
                    best = best.max(Self::pass(self.class(j), MAX, *stops, side == ABOVE));
                }
            }
            self.raise(i, best);
        }
    }

    fn raise(&mut self, i: usize, level: u8) {
        if level > self.level(i) {
            self.level[i / 512].set(i % 512, level);
            self.buckets[level as usize].push(i as u32);
        }
    }

    /// Lets the light of all waiting blocks run on, brightest first.
    fn spread(&mut self, changed: &mut impl FnMut(IVec3)) {
        for l in (2..=MAX).rev() {
            while let Some(i) = self.buckets[l as usize].pop() {
                let i = i as usize;
                if self.level(i) != l {
                    continue;
                }
                let p = self.pos(i);
                changed(p);
                let class = self.class(i);
                for (side, (d, stops)) in SIDES.into_iter().enumerate() {
                    let to = Self::pass(class, l, stops, side == BELOW);
                    if to == 0 {
                        continue;
                    }
                    let Some((j, _)) = self.next(i, p, d) else { continue };
                    if to > self.level(j) && self.class(j) & FULL == 0 {
                        self.raise(j, to);
                    }
                }
            }
        }
        for p in std::mem::take(&mut self.buckets[1]) {
            changed(self.pos(p as usize));
        }
    }

    /// Takes over new classes and corrects the light. `changed` hears of every touched block.
    /// The places must be true addresses.
    pub fn update(&mut self, blocks: &[(IVec3, u8)], mut changed: impl FnMut(IVec3)) {
        // 1. Take away all light that could have come through a changed block.
        let mut dark: Vec<(u32, u8)> = Vec::new();
        for &(p, class) in blocks {
            let i = self.index(p);
            if self.class(i) != class {
                self.class[i / 512].set(i % 512, class);
                dark.push((i as u32, self.level(i)));
                self.level[i / 512].set(i % 512, 0);
                changed(p);
            }
        }
        let mut edge: Vec<u32> = Vec::new();
        let mut next = 0;
        while next < dark.len() {
            let (i, old) = dark[next];
            next += 1;
            let p = self.pos(i as usize);
            for (side, (d, _)) in SIDES.into_iter().enumerate() {
                let Some((j, n)) = self.next(i as usize, p, d) else { continue };
                let l = self.level(j);
                if l == 0 {
                    continue;
                }
                if l < old || (side == BELOW && l == MAX && old == MAX) {
                    dark.push((j as u32, l));
                    self.level[j / 512].set(j % 512, 0);
                    changed(n);
                } else {
                    edge.push(j as u32);
                }
            }
        }
        // 2. Let it flow back from the light that is left.
        for (i, _) in dark {
            let l = self.from_outside(self.pos(i as usize), i as usize);
            self.raise(i as usize, l);
        }
        for i in edge {
            let l = self.level(i as usize);
            if l > 0 {
                self.buckets[l as usize].push(i);
            }
        }
        self.spread(&mut changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tp_core::{PlanetShape, VoxelGrid, hash_u64};

    fn place(size: IVec3, i: usize) -> IVec3 {
        let i = i as i32;
        IVec3::new(i % size.x, i / (size.x * size.z), i / size.x % size.z)
    }

    fn world(size: IVec3, class: &[u8]) -> SkyLight {
        let info = WorldInfo { shape: WorldShape::Flat, size_voxels: size * 4, sea_level: i32::MIN };
        let chunks: IVec3 = (size + 7) >> 3;
        let mut cells = vec![Cells::Same(0); chunks.element_product() as usize];
        for (i, c) in class.iter().enumerate() {
            let p = place(size, i);
            let at: IVec3 = p >> 3;
            cells[(at.x + chunks.x * (at.z + chunks.z * at.y)) as usize].set(in_chunk(p), *c);
        }
        SkyLight::new(info, size, cells)
    }

    fn all(s: &SkyLight) -> Vec<u8> {
        (0..s.level.len() * 512).map(|i| s.level(i)).collect()
    }

    #[test]
    fn render_sky_room() {
        // A closed stone room is dark. A door lets light in, and it gets weaker inside.
        let size = IVec3::splat(12);
        let mut class = vec![0; 12 * 12 * 12];
        for (i, c) in class.iter_mut().enumerate() {
            let p = place(size, i);
            let wall = p.cmpge(IVec3::splat(2)).all() && p.cmple(IVec3::splat(9)).all();
            let room = p.cmpge(IVec3::splat(3)).all() && p.cmple(IVec3::splat(8)).all();
            if wall && !room {
                *c = class_of(u64::MAX);
            }
        }
        let mut s = world(size, &class);
        assert_eq!(s.shown(IVec3::splat(5)), 1);
        assert_eq!(s.shown(IVec3::new(5, 11, 5)), 15);
        let door = IVec3::new(2, 3, 5);
        s.update(&[(door, 0)], |_| {});
        assert!(s.shown(IVec3::new(3, 3, 5)) > s.shown(IVec3::new(8, 3, 5)));
        assert!(s.shown(IVec3::new(8, 3, 5)) > 1);
        s.update(&[(door, class_of(u64::MAX))], |_| {});
        assert_eq!(s.shown(IVec3::splat(5)), 1);
    }

    #[test]
    fn render_sky_same_after_edits() {
        // Random edits, each followed by the small correction, equal a full calculation.
        let size = IVec3::new(14, 12, 10);
        let n = size.element_product() as usize;
        let mask = |k: u64| match k % 7 {
            0 | 1 => u64::MAX,
            2 => 0xffff,
            3 => 0x1111_1111_1111_1111,
            4 => 0x0000_0660_0660_0660,
            _ => 0,
        };
        let r = |a: u64, b: usize| hash_u64(5, a, IVec3::new(b as i32, 0, 0), 1);
        let mut class: Vec<u8> = (0..n).map(|i| class_of(mask(r(0, i)))).collect();
        let mut s = world(size, &class);
        for round in 1..60u64 {
            let touched: Vec<usize> = (0..6).map(|k| r(round, k) as usize % n).collect();
            for (k, i) in touched.iter().enumerate() {
                class[*i] = class_of(mask(r(round + 1000, k)));
            }
            // The same place twice in one round: the last one counts.
            let edits: Vec<_> = touched.iter().map(|&i| (place(size, i), class[i])).collect();
            s.update(&edits, |_| {});
            assert!(all(&s) == all(&world(size, &class)), "round {round}");
        }
    }

    #[test]
    fn render_sky_on_the_planet() {
        // Rock with a cave right under one of the eight points, over three faces. A shaft lets
        // light in, which runs over the seams. Corrections equal a full calculation.
        let shape = PlanetShape::TEST;
        let g = VoxelGrid::planet(shape);
        let (info, chunks) = (*g.info(), g.size_chunks());
        let rock = |y: i32| if y < 2 { Cells::Same(SOLID) } else { Cells::Same(0) };
        let mut class: Vec<Cells> =
            (0..chunks.element_product()).map(|i| rock(i / (chunks.x * chunks.z))).collect();
        let new = |class: &[Cells]| SkyLight::new(info, g.size_leaves(), class.to_vec());
        let mut s = new(&class);
        let point = Vec3::ONE.normalize() * (shape.radius(40) as f32);
        let cave: std::collections::BTreeSet<[i32; 3]> =
            g.ball(point, 3.0).iter().map(|(v, _)| (*v >> 2i32).to_array()).collect();
        let cave: Vec<IVec3> = cave.into_iter().map(IVec3::from_array).collect();
        let faces: std::collections::BTreeSet<_> =
            cave.iter().map(|l| shape.split(*l * 4).map(|f| f.0)).collect();
        assert_eq!(faces.len(), 3);
        let edit = |s: &mut SkyLight, class: &mut Vec<Cells>, blocks: Vec<(IVec3, u8)>| {
            for &(p, c) in &blocks {
                class[s.chunk_index(p >> 3)].set(in_chunk(p), c);
            }
            s.update(&blocks, |_| {});
            assert!(all(s) == all(&new(class)));
        };
        edit(&mut s, &mut class, cave.iter().map(|l| (*l, 0)).collect());
        assert!(cave.iter().all(|l| s.shown(*l) == 1), "closed and dark");
        let shaft: Vec<_> = (cave[0].y..16).map(|y| (IVec3::new(cave[0].x, y, cave[0].z), 0)).collect();
        edit(&mut s, &mut class, shaft.clone());
        assert!(cave.iter().all(|l| s.shown(*l) > 1), "light reaches all three faces");
        edit(&mut s, &mut class, vec![(shaft[shaft.len() - 1].0, class_of(0xffff))]);
        assert!(cave.iter().all(|l| s.shown(*l) == 1), "a lid makes it dark again");
    }
}
