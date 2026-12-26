use crate::leaf_bit;
use serde::{Deserialize, Serialize};

/// Shapes of the builder tool. Each is a set of voxels inside one 1 m block.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlockShape {
    #[default]
    Cube,
    /// Lower half.
    Slab,
    /// Lower half plus the back half: one stair step.
    Step,
    /// 0.5 x 0.5 m bar lying along z, on the floor of its block, so that it rests on what is below.
    Beam,
    /// 0.5 x 0.5 m bar standing up.
    Post,
    /// Slope that rises along z.
    Wedge,
    /// Quarter of a standing cylinder, round side toward +x and +z.
    Quarter,
}

impl BlockShape {
    pub const ALL: [BlockShape; 7] = [
        BlockShape::Cube,
        BlockShape::Slab,
        BlockShape::Step,
        BlockShape::Beam,
        BlockShape::Post,
        BlockShape::Wedge,
        BlockShape::Quarter,
    ];
    /// Number of different values for `turn`.
    pub const TURNS: u8 = 24;

    /// Filled voxels, in the bit order of `VoxelGrid::leaf_mask`.
    /// `turn % 4` = quarter turns around y. `turn / 4` then tips the shape:
    /// 0 upright, 1 upside down, 2 to 5 onto one of the four sides.
    pub fn mask(self, turn: u8) -> u64 {
        let turn = turn % Self::TURNS;
        let mut mask = 0;
        for y in 0..4 {
            for z in 0..4 {
                for x in 0..4 {
                    if !self.has(x, y, z) {
                        continue;
                    }
                    let (mut x, mut y, mut z) = (x, y, z);
                    for _ in 0..turn % 4 {
                        (x, z) = (z, 3 - x);
                    }
                    (x, y, z) = match turn / 4 {
                        0 => (x, y, z),
                        1 => (x, 3 - y, 3 - z),
                        2 => (x, 3 - z, y),
                        3 => (x, z, 3 - y),
                        4 => (3 - y, x, z),
                        _ => (y, 3 - x, z),
                    };
                    mask |= 1 << leaf_bit(x, y, z);
                }
            }
        }
        mask
    }

    fn has(self, x: i32, y: i32, z: i32) -> bool {
        let mid = |v| v == 1 || v == 2;
        match self {
            BlockShape::Cube => true,
            BlockShape::Slab => y < 2,
            BlockShape::Step => y < 2 || z >= 2,
            BlockShape::Beam => mid(x) && y < 2,
            BlockShape::Post => mid(x) && mid(z),
            BlockShape::Wedge => y <= z,
            BlockShape::Quarter => (2 * x + 1).pow(2) + (2 * z + 1).pow(2) <= 64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_shapes() {
        assert_eq!(BlockShape::Cube.mask(0), u64::MAX);
        assert_eq!(BlockShape::Slab.mask(0), 0xffff_ffff);
        assert_eq!(BlockShape::Slab.mask(4), 0xffff_ffff_0000_0000);
        for s in BlockShape::ALL {
            let full = s.mask(0).count_ones();
            let mut seen = std::collections::HashSet::new();
            for turn in 0..BlockShape::TURNS {
                assert_eq!(s.mask(turn).count_ones(), full, "{s:?} turn {turn}");
                seen.insert(s.mask(turn));
            }
            let want = match s {
                BlockShape::Cube => 1,
                BlockShape::Slab => 6,
                BlockShape::Post => 3,
                BlockShape::Beam | BlockShape::Step | BlockShape::Wedge | BlockShape::Quarter => 12,
            };
            assert_eq!(seen.len(), want, "{s:?}");
        }
    }
}
