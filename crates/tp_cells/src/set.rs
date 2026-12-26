use glam::IVec3;
use tp_core::{BRICK_V, VoxelGrid, voxel_in_brick};

const NONE: u32 = u32::MAX;

/// A set of world voxels, stored as 512 bits per brick. A voxel can be in it only once,
/// so it can never grow beyond the world. The order is fixed: brick by brick, first in, first out.
#[derive(Clone, Default)]
pub struct VoxelSet {
    /// Size of the world in bricks. Zero until the first use.
    size: IVec3,
    /// For each brick of the world its place in `bricks`, or `NONE`.
    slots: Vec<u32>,
    /// World places of the bricks in use.
    bricks: Vec<IVec3>,
    bits: Vec<[u64; 8]>,
    count: usize,
}

impl std::fmt::Debug for VoxelSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VoxelSet({} voxels in {} bricks)", self.count, self.bricks.len())
    }
}

impl VoxelSet {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    fn index(&self, brick: IVec3) -> Option<usize> {
        let (b, s) = (brick.as_uvec3(), self.size.as_uvec3());
        (b.x < s.x && b.y < s.y && b.z < s.z).then(|| (b.x + s.x * (b.z + s.z * b.y)) as usize)
    }

    /// True if the voxel is new. Places outside the world are refused.
    /// A world of another size empties the set first.
    pub fn insert(&mut self, w: &VoxelGrid, v: IVec3) -> bool {
        if self.size != w.size_bricks() {
            *self = VoxelSet {
                size: w.size_bricks(),
                slots: vec![NONE; w.brick_count() as usize],
                ..VoxelSet::default()
            };
        }
        let Some(brick) = self.index(v >> 3) else { return false };
        let slot = &mut self.slots[brick];
        if *slot == NONE {
            *slot = self.bricks.len() as u32;
            self.bricks.push(v >> 3);
            self.bits.push([0; 8]);
        }
        let i = voxel_in_brick(v);
        let word = &mut self.bits[*slot as usize][i >> 6];
        let bit = 1u64 << (i & 63);
        let new = *word & bit == 0;
        *word |= bit;
        self.count += new as usize;
        new
    }

    /// The 64-bit word of a voxel and its bit.
    #[inline]
    fn find(&self, v: IVec3) -> Option<(usize, usize, u64)> {
        if self.count == 0 {
            return None;
        }
        let slot = self.slots[self.index(v >> 3)?];
        let i = voxel_in_brick(v);
        (slot != NONE).then_some((slot as usize, i >> 6, 1 << (i & 63)))
    }

    #[inline]
    pub fn contains(&self, v: IVec3) -> bool {
        self.find(v).is_some_and(|(slot, word, bit)| self.bits[slot][word] & bit != 0)
    }

    /// True if it was in the set.
    pub fn remove(&mut self, v: IVec3) -> bool {
        let Some((slot, word, bit)) = self.find(v) else { return false };
        let had = self.bits[slot][word] & bit != 0;
        self.bits[slot][word] &= !bit;
        self.count -= had as usize;
        if self.count == 0 {
            self.release(self.bricks.len());
        }
        had
    }

    /// Empties the set and keeps its memory for the next use.
    pub fn clear(&mut self) {
        self.count = 0;
        self.release(self.bricks.len());
    }

    /// Takes out up to `max` voxels, the longest waiting bricks first.
    pub fn take(&mut self, max: usize, mut f: impl FnMut(IVec3)) {
        let (mut left, mut done) = (max, 0);
        'bricks: while done < self.bricks.len() {
            let corner = self.bricks[done] * BRICK_V;
            for (y, word) in self.bits[done].iter_mut().enumerate() {
                while *word != 0 {
                    if left == 0 {
                        break 'bricks;
                    }
                    let b = word.trailing_zeros() as i32;
                    *word &= *word - 1;
                    left -= 1;
                    f(corner + IVec3::new(b & 7, y as i32, b >> 3));
                }
            }
            done += 1;
        }
        self.count -= max - left;
        self.release(done);
    }

    /// Forgets the first `done` bricks.
    fn release(&mut self, done: usize) {
        if done == 0 {
            return;
        }
        for i in 0..done {
            if let Some(b) = self.index(self.bricks[i]) {
                self.slots[b] = NONE;
            }
        }
        self.bricks.drain(..done);
        self.bits.drain(..done);
        for i in 0..self.bricks.len() {
            if let Some(b) = self.index(self.bricks[i]) {
                self.slots[b] = i as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tp_core::hash_u64;

    #[test]
    fn set_equals_plain_set() {
        let w = VoxelGrid::for_voxels(IVec3::splat(32));
        let (mut a, mut b) = (VoxelSet::default(), BTreeSet::new());
        for n in 0..20_000 {
            let r = hash_u64(3, n, IVec3::ZERO, 0);
            let v = IVec3::new(r as i32 & 31, (r >> 8) as i32 & 31, (r >> 16) as i32 & 31);
            match r >> 60 {
                0..9 => assert_eq!(a.insert(&w, v), b.insert(v.to_array())),
                9..15 => assert_eq!(a.remove(v), b.remove(&v.to_array())),
                _ => a.take(20, |v| assert!(b.remove(&v.to_array()))),
            }
            assert_eq!(a.contains(v), b.contains(&v.to_array()));
            assert_eq!(a.len(), b.len());
        }
        assert!(!a.insert(&w, IVec3::new(0, -1, 0)) && !a.insert(&w, IVec3::new(32, 0, 0)));
        a.take(usize::MAX, |v| assert!(b.remove(&v.to_array())));
        assert!(a.is_empty() && b.is_empty() && a.bricks.is_empty());
    }
}
