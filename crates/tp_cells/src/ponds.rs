//! Remembers which parts of the world have no fresh water in reach. Falling sand far from any
//! water then does not have to look for water that could flow into its gaps.

use crate::Class;
use glam::IVec3;
use tp_core::{Brick, CHUNK_V, VoxelGrid, WorldShape};

const UNKNOWN: u8 = 0;
const DRY: u8 = 1;
const WET: u8 = 2;

/// Two notes per chunk (8 m). A chunk that was wet once stays wet: that costs a little time,
/// but it is never wrong.
#[derive(Clone, Debug, Default)]
pub struct Ponds {
    size: IVec3,
    /// Is there fresh water in this chunk?
    own: Vec<u8>,
    /// Is there fresh water in this chunk or in one of its 26 neighbours?
    around: Vec<u8>,
}

impl Ponds {
    pub fn clear(&mut self) {
        *self = Ponds::default();
    }

    fn index(&self, c: IVec3) -> Option<usize> {
        let ok = c.cmpge(IVec3::ZERO).all() && c.cmplt(self.size).all();
        ok.then(|| (c.x + self.size.x * (c.z + self.size.z * c.y)) as usize)
    }

    /// The chunk itself and its 26 neighbours that exist.
    fn block(w: &VoxelGrid, c: IVec3) -> impl Iterator<Item = IVec3> {
        let shape = match w.info().shape {
            WorldShape::Planet(p) => Some(p),
            _ => None,
        };
        (0..27).map(move |n| c + crate::flow::offset(n)).filter_map(move |c| match shape {
            Some(p) => p.canon_chunk(c).map(|c| c.0),
            None => Some(c),
        })
    }

    fn fit(&mut self, w: &VoxelGrid) {
        if self.size != w.size_chunks() {
            let n = w.size_chunks().element_product() as usize;
            *self = Ponds { size: w.size_chunks(), own: vec![UNKNOWN; n], around: vec![UNKNOWN; n] };
        }
    }

    /// Fresh water is at this voxel now.
    pub fn add(&mut self, w: &VoxelGrid, v: IVec3) {
        self.fit(w);
        let c = v.div_euclid(IVec3::splat(CHUNK_V));
        let Some(i) = self.index(c) else { return };
        if self.own[i] != WET {
            self.own[i] = WET;
            for n in Ponds::block(w, c) {
                if let Some(i) = self.index(n) {
                    self.around[i] = WET;
                }
            }
        }
    }

    /// False if there is surely no fresh water within 8 m of this voxel.
    #[inline]
    pub fn near(&mut self, w: &VoxelGrid, classes: &[Class; 256], v: IVec3) -> bool {
        self.fit(w);
        let c = v.div_euclid(IVec3::splat(CHUNK_V));
        let Some(i) = self.index(c) else { return false };
        if self.around[i] == UNKNOWN {
            let wet = Ponds::block(w, c).any(|n| self.look(w, classes, n));
            self.around[i] = if wet { WET } else { DRY };
        }
        self.around[i] == WET
    }

    /// Reads one chunk, once.
    fn look(&mut self, w: &VoxelGrid, classes: &[Class; 256], c: IVec3) -> bool {
        let Some(i) = self.index(c) else { return false };
        if self.own[i] == UNKNOWN {
            let mut left = w.chunk_mask(c);
            let mut wet = false;
            while left != 0 && !wet {
                let b = left.trailing_zeros() as i32;
                left &= left - 1;
                let brick = w.brick_index((c << 2) + IVec3::new(b & 3, b >> 4, b >> 2 & 3));
                wet = brick.is_some_and(|b| match w.brick(b) {
                    Brick::Uniform(m) => classes[m.0 as usize] == Class::Liquid,
                    Brick::Dense(d) => d.mats().iter().any(|&m| classes[m as usize] == Class::Liquid),
                });
            }
            self.own[i] = if wet { WET } else { DRY };
        }
        self.own[i] == WET
    }
}
