use crate::near::Near;
use glam::IVec3;
use tp_core::{Brick, Mat, MatKind, MatTable, VoxelGrid};

const NOTHING: u8 = 0;
const SOLID: u8 = 1;
const GRAIN: u8 = 2;
const ANCHOR: u8 = 3;

/// What the rules see of one leaf. `solid` contains `anchor`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub solid: u64,
    pub grain: u64,
    /// The ground that holds everything: bedrock on the island, the lowest block of the planet.
    pub anchor: u64,
}

impl Cell {
    /// Everything something can rest on.
    pub fn firm(&self) -> u64 {
        self.solid | self.grain
    }

    fn all(class: u8, mask: u64) -> Cell {
        match class {
            SOLID => Cell { solid: mask, ..Cell::default() },
            GRAIN => Cell { grain: mask, ..Cell::default() },
            ANCHOR => Cell { solid: mask, anchor: mask, ..Cell::default() },
            _ => Cell::default(),
        }
    }
}

/// Reads whole leaves out of a grid.
pub struct Reader<'a> {
    pub w: &'a VoxelGrid,
    pub t: &'a MatTable,
    pub near: Near,
    class: [u8; 256],
    /// Blocks below this height hold everything although they can be broken.
    anchors: i32,
}

impl<'a> Reader<'a> {
    pub fn new(w: &'a VoxelGrid, t: &'a MatTable) -> Reader<'a> {
        let class = std::array::from_fn(|i| match (Mat(i as u8), t.kind(Mat(i as u8))) {
            (Mat::BEDROCK, _) => ANCHOR,
            (_, MatKind::Solid) => SOLID,
            (_, MatKind::Grain) => GRAIN,
            _ => NOTHING,
        });
        let anchors = w.info().is_planet() as i32;
        Reader { w, t, near: Near::of(w.info()), class, anchors }
    }

    pub fn is_solid(&self, m: Mat) -> bool {
        matches!(self.class[m.0 as usize], SOLID | ANCHOR)
    }

    pub fn is_grain(&self, m: Mat) -> bool {
        self.class[m.0 as usize] == GRAIN
    }

    /// The leaf needs a true address. What lies beside a face of the planet reads as empty.
    #[inline]
    pub fn cell(&self, leaf: IVec3) -> Cell {
        let mut c = self.contents(leaf);
        if leaf.y < self.anchors {
            c.anchor = c.solid;
        }
        c
    }

    fn contents(&self, leaf: IVec3) -> Cell {
        let d = match self.w.brick_at(leaf >> 1) {
            Brick::Uniform(m) => return Cell::all(self.class[m.0 as usize], u64::MAX),
            Brick::Dense(d) => d,
        };
        let p: IVec3 = leaf & 1;
        let filled = d.masks()[(p.x + 2 * p.z + 4 * p.y) as usize];
        if filled == 0 {
            return Cell::default();
        }
        let first = (4 * p.x + 32 * p.z + 256 * p.y) as usize;
        let mats = d.mats();
        let row = |n: usize| -> [u8; 4] {
            let at = first + 8 * (n & 3) + 64 * (n >> 2);
            [mats[at], mats[at + 1], mats[at + 2], mats[at + 3]]
        };
        if filled == u64::MAX {
            let m = mats[first];
            if (0..16).all(|n| row(n) == [m; 4]) {
                return Cell::all(self.class[m as usize], u64::MAX);
            }
        }
        let mut c = Cell::default();
        let mut add = |class: u8, bits: u64| match class {
            SOLID => c.solid |= bits,
            GRAIN => c.grain |= bits,
            ANCHOR => {
                c.solid |= bits;
                c.anchor |= bits;
            }
            _ => {}
        };
        for n in 0..16 {
            if filled >> (4 * n) & 15 == 0 {
                continue;
            }
            let four = row(n);
            if four == [four[0]; 4] {
                add(self.class[four[0] as usize], 15 << (4 * n));
            } else {
                for (x, m) in four.into_iter().enumerate() {
                    add(self.class[m as usize], 1 << (4 * n + x));
                }
            }
        }
        c
    }

    /// Material of a voxel, given as leaf and bit.
    #[inline]
    pub fn mat(&self, leaf: IVec3, bit: u32) -> Mat {
        self.w.get(crate::bits::voxel(leaf, bit))
    }

    /// The material of the whole leaf, if its brick has only one.
    pub fn uniform(&self, leaf: IVec3) -> Option<Mat> {
        match self.w.brick_at(leaf >> 1) {
            Brick::Uniform(m) => Some(*m),
            Brick::Dense(_) => None,
        }
    }

    /// How often each material occurs in a part of a leaf, with its voxels.
    pub fn mats_in(&self, leaf: IVec3, mask: u64, mut f: impl FnMut(Mat, u64)) {
        if let Some(m) = self.uniform(leaf) {
            return f(m, mask);
        }
        let mats: [u8; 64] = std::array::from_fn(|b| {
            if mask >> b & 1 == 1 { self.mat(leaf, b as u32).0 } else { 0 }
        });
        let mut left = mask;
        while left != 0 {
            let m = mats[left.trailing_zeros() as usize];
            let same = crate::bits::each(left)
                .filter(|&b| mats[b as usize] == m)
                .fold(0u64, |a, b| a | 1 << b);
            f(Mat(m), same);
            left &= !same;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec3;
    use tp_core::{hash_u64, testkit};

    #[test]
    fn reader_agrees_with_voxels() {
        let t = testkit::materials();
        let mut w = VoxelGrid::new(UVec3::splat(3));
        w.fill_box(IVec3::ZERO, IVec3::splat(8), Mat::BEDROCK);
        w.fill_box(IVec3::splat(8), IVec3::splat(16), testkit::mat(&t, "stone"));
        w.fill_box(IVec3::new(12, 16, 0), IVec3::new(16, 24, 9), testkit::mat(&t, "sand"));
        for n in 0..600u64 {
            let h = hash_u64(1, n, IVec3::ZERO, 0);
            let v = IVec3::new((h % 24) as i32, (h >> 8) as i32 % 24, (h >> 16) as i32 % 24).abs();
            w.set(v, Mat((h >> 40) as u8 % 20));
        }
        let r = Reader::new(&w, &t);
        for i in 0..216 {
            let leaf = IVec3::new(i % 6, i / 36, i / 6 % 6);
            let c = r.cell(leaf);
            let mut total = 0;
            for b in 0..64 {
                let m = r.mat(leaf, b);
                assert_eq!(c.solid >> b & 1 == 1, t.kind(m) == MatKind::Solid);
                assert_eq!(c.grain >> b & 1 == 1, t.kind(m) == MatKind::Grain);
                assert_eq!(c.anchor >> b & 1 == 1, m == Mat::BEDROCK);
            }
            r.mats_in(leaf, c.solid, |m, part| {
                assert!(crate::bits::each(part).all(|b| r.mat(leaf, b) == m));
                total += part.count_ones();
            });
            assert_eq!(total, c.solid.count_ones());
        }
    }
}
