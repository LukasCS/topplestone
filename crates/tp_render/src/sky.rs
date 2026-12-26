//! How much of the sky each 1 m block sees. Without this, a cave would be as bright as a hill.
//!
//! Light falls from the open side of the world without loss and loses one step of 15 for each
//! metre sideways. A block with a closed layer of voxels lets nothing through along that axis,
//! so thin walls and roofs are dark inside too. After an edit only the blocks near it change.

use bevy::prelude::*;
use tp_core::{Down, WorldInfo, down_at};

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

pub struct SkyLight {
    info: WorldInfo,
    size: IVec3,
    class: Vec<u8>,
    level: Vec<u8>,
    // Kept to avoid new memory on every edit.
    buckets: Vec<Vec<u32>>,
}

impl SkyLight {
    /// `size` is in leaves; `class` has the order x + size.x * (z + size.z * y).
    pub fn new(info: WorldInfo, size: IVec3, class: Vec<u8>) -> SkyLight {
        let count = class.len();
        let mut s = SkyLight { info, size, class, level: vec![0; count], buckets: vec![Vec::new(); 16] };
        // Everything outside the world is open sky, except on the lower side.
        let (sx, sy, sz) = (size.x, size.y, size.z);
        for y in 0..sy {
            for z in 0..sz {
                let inner = y > 0 && y < sy - 1 && z > 0 && z < sz - 1;
                let step = if inner && sx > 1 { sx - 1 } else { 1 };
                let mut x = 0;
                while x < sx {
                    let p = IVec3::new(x, y, z);
                    let i = s.index(p);
                    let l = s.from_outside(p, i);
                    s.raise(i, l);
                    x += step;
                }
            }
        }
        s.spread(&mut |_| {});
        s
    }

    fn index(&self, p: IVec3) -> usize {
        p.x as usize + self.size.x as usize * (p.z as usize + self.size.z as usize * p.y as usize)
    }

    fn pos(&self, i: usize) -> IVec3 {
        let (i, sx, sz) = (i as i32, self.size.x, self.size.z);
        IVec3::new(i % sx, i / (sx * sz), i / sx % sz)
    }

    fn inside(&self, p: IVec3) -> bool {
        p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all()
    }

    fn down(&self, p: IVec3) -> Down {
        down_at(&self.info, p.as_vec3() + 0.5)
    }

    /// 0 = a full block, 1 = open but dark, up to 15 = open sky.
    pub fn shown(&self, leaf: IVec3) -> u32 {
        let i = self.index(leaf);
        if self.class[i] & FULL != 0 { 0 } else { self.level[i].max(1) as u32 }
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

    fn from_outside(&self, p: IVec3, i: usize) -> u8 {
        if self.class[i] & FULL != 0 {
            return 0;
        }
        let down = self.down(p).step();
        SIDES
            .iter()
            .filter(|(d, _)| !self.inside(p + *d) && *d != down)
            .map(|(d, _)| Self::pass(0, MAX, 0, -*d == down))
            .max()
            .unwrap_or(0)
    }

    fn raise(&mut self, i: usize, level: u8) {
        if level > self.level[i] {
            self.level[i] = level;
            self.buckets[level as usize].push(i as u32);
        }
    }

    /// Lets the light of all waiting blocks run on, brightest first.
    fn spread(&mut self, changed: &mut impl FnMut(IVec3)) {
        for l in (2..=MAX).rev() {
            while let Some(i) = self.buckets[l as usize].pop() {
                let i = i as usize;
                if self.level[i] != l {
                    continue;
                }
                let p = self.pos(i);
                changed(p);
                let (down, class) = (self.down(p).step(), self.class[i]);
                for (d, stops) in SIDES {
                    let n = p + d;
                    if !self.inside(n) {
                        continue;
                    }
                    let to = Self::pass(class, l, stops, d == down);
                    let j = self.index(n);
                    if to > self.level[j] && self.class[j] & FULL == 0 {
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
    pub fn update(&mut self, blocks: &[(IVec3, u8)], mut changed: impl FnMut(IVec3)) {
        // 1. Take away all light that could have come through a changed block.
        let mut dark: Vec<(u32, u8)> = Vec::new();
        for &(p, class) in blocks {
            let i = self.index(p);
            if self.class[i] != class {
                self.class[i] = class;
                dark.push((i as u32, self.level[i]));
                self.level[i] = 0;
                changed(p);
            }
        }
        let mut edge: Vec<u32> = Vec::new();
        let mut next = 0;
        while next < dark.len() {
            let (i, old) = dark[next];
            next += 1;
            let p = self.pos(i as usize);
            let down = self.down(p).step();
            for (d, _) in SIDES {
                let n = p + d;
                if !self.inside(n) {
                    continue;
                }
                let j = self.index(n);
                let l = self.level[j];
                if l == 0 {
                    continue;
                }
                if l < old || (d == down && l == MAX && old == MAX) {
                    dark.push((j as u32, l));
                    self.level[j] = 0;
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
            let l = self.level[i as usize];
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
    use tp_core::{WorldShape, hash_u64};

    fn world(size: IVec3, class: Vec<u8>) -> SkyLight {
        let info = WorldInfo { shape: WorldShape::Flat, size_voxels: size * 4, sea_level: i32::MIN };
        SkyLight::new(info, size, class)
    }

    #[test]
    fn render_sky_room() {
        // A closed stone room is dark. A door lets light in, and it gets weaker inside.
        let size = IVec3::splat(12);
        let mut class = vec![0; 12 * 12 * 12];
        let at = |p: IVec3| (p.x + 12 * (p.z + 12 * p.y)) as usize;
        for i in 0..class.len() as i32 {
            let p = IVec3::new(i % 12, i / 144, i / 12 % 12);
            let wall = p.cmpge(IVec3::splat(2)).all() && p.cmple(IVec3::splat(9)).all();
            let room = p.cmpge(IVec3::splat(3)).all() && p.cmple(IVec3::splat(8)).all();
            if wall && !room {
                class[at(p)] = class_of(u64::MAX);
            }
        }
        let mut s = world(size, class);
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
        let mut s = world(size, class.clone());
        for round in 1..60u64 {
            let edits: Vec<(IVec3, u8)> = (0..6)
                .map(|k| {
                    let i = r(round, k) as usize % n;
                    let c = class_of(mask(r(round + 1000, k)));
                    class[i] = c;
                    (s.pos(i), c)
                })
                .collect();
            // The same place twice in one round: the last one counts.
            let edits: Vec<_> = edits.iter().map(|&(p, _)| (p, class[s.index(p)])).collect();
            s.update(&edits, |_| {});
            assert!(s.level == world(size, class.clone()).level, "round {round}");
        }
    }
}
