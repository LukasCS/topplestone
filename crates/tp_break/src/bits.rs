//! Work on the 64 voxels of one leaf (1 m block) at once. Bit order: x + 4 z + 16 y.
//!
//! Directions are numbered like `Down::ALL`: -x, +x, -y, +y, -z, +z. `d ^ 1` is the opposite.

use glam::IVec3;
use tp_core::Down;

pub const DIRS: [IVec3; 6] =
    [IVec3::NEG_X, IVec3::X, IVec3::NEG_Y, IVec3::Y, IVec3::NEG_Z, IVec3::Z];

const X0: u64 = 0x1111_1111_1111_1111;
const X3: u64 = X0 << 3;
const Z0: u64 = 0x000f_000f_000f_000f;
const Z3: u64 = Z0 << 12;
const Y0: u64 = 0xffff;

/// Number of a direction.
pub fn dir_of(d: Down) -> usize {
    match d {
        Down::NegX => 0,
        Down::PosX => 1,
        Down::NegY => 2,
        Down::PosY => 3,
        Down::NegZ => 4,
        Down::PosZ => 5,
    }
}

/// Moves all voxels one step. Voxels that leave the leaf are dropped.
#[inline]
pub fn shift(m: u64, d: usize) -> u64 {
    match d {
        0 => (m & !X0) >> 1,
        1 => (m & !X3) << 1,
        2 => m >> 16,
        3 => m << 16,
        4 => (m & !Z0) >> 4,
        _ => (m & !Z3) << 4,
    }
}

/// The voxels that leave the leaf in one step, in the bits of the next leaf.
#[inline]
pub fn cross(m: u64, d: usize) -> u64 {
    match d {
        0 => (m & X0) << 3,
        1 => (m & X3) >> 3,
        2 => (m & Y0) << 48,
        3 => m >> 48,
        4 => (m & Z0) << 12,
        _ => (m & Z3) >> 12,
    }
}

/// All voxels that touch one of these through a face, inside the leaf.
#[inline]
pub fn grow(m: u64) -> u64 {
    (0..6).fold(0, |a, d| a | shift(m, d))
}

/// Everything in `within` that is connected to `seed` through faces.
pub fn fill(seed: u64, within: u64) -> u64 {
    let mut v = seed & within;
    if v == within || within == u64::MAX && v != 0 {
        return within;
    }
    loop {
        let next = v | (grow(v) & within);
        if next == v {
            return v;
        }
        v = next;
    }
}

/// Like [`fill`] for solids `s` with grains `g`: a solid leads to its solid neighbours, and
/// everything leads to what lies directly below it, because it may rest there.
pub fn fill_resting(seed: u64, s: u64, g: u64, down: usize) -> u64 {
    if g == 0 {
        return fill(seed, s);
    }
    let mut v = seed & (s | g);
    loop {
        let next = v | (grow(v & s) & s) | (shift(v, down) & (s | g));
        if next == v {
            return v;
        }
        v = next;
    }
}

/// The 16 voxels with coordinate `i` (0 to 3) on an axis (0 = x, 1 = y, 2 = z).
#[inline]
pub fn plane(axis: usize, i: i32) -> u64 {
    match axis {
        0 => X0 << i,
        1 => Y0 << (16 * i),
        _ => Z0 << (4 * i),
    }
}

/// Height of the voxel plane `i` of a leaf, in the counting of `Down::layer`.
pub fn plane_layer(leaf: IVec3, down: Down, i: i32) -> i32 {
    let v = leaf[down.axis()] * 4 + i;
    if dir_of(down) & 1 == 0 { v } else { -v }
}

/// The voxels of a leaf that lie in layer `floor` or above it.
#[inline]
pub fn at_or_above(leaf: IVec3, down: Down, floor: i32) -> u64 {
    let lowest = plane_layer(leaf, down, 0).min(plane_layer(leaf, down, 3));
    if lowest >= floor {
        return u64::MAX;
    }
    if lowest + 3 < floor {
        return 0;
    }
    (0..4)
        .filter(|&i| plane_layer(leaf, down, i) >= floor)
        .fold(0, |m, i| m | plane(down.axis(), i))
}

/// Sums of the x, y and z places (0 to 3) of all voxels in the mask.
#[inline]
pub fn place_sums(m: u64) -> [u32; 3] {
    std::array::from_fn(|axis| (1..4).map(|i| i as u32 * (m & plane(axis, i)).count_ones()).sum())
}

/// The single bits of a mask.
pub fn each(mut m: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        (m != 0).then(|| {
            let b = m.trailing_zeros();
            m &= m - 1;
            b
        })
    })
}

/// The voxel inside a leaf that a bit stands for.
#[inline]
pub fn voxel(leaf: IVec3, bit: u32) -> IVec3 {
    let b = bit as i32;
    leaf * 4 + IVec3::new(b & 3, b >> 4, b >> 2 & 3)
}

#[inline]
pub fn bit(v: IVec3) -> u64 {
    1 << tp_core::leaf_bit(v.x & 3, v.y & 3, v.z & 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_steps_agree_with_coordinates() {
        for d in 0..6 {
            assert_eq!(dir_of(Down::ALL[d]), d);
            assert_eq!(Down::ALL[d].step(), DIRS[d]);
            for b in 0..64 {
                let from = voxel(IVec3::splat(5), b);
                let to = from + DIRS[d];
                let inside = to >> 2 == IVec3::splat(5);
                assert_eq!(shift(1 << b, d), if inside { bit(to) } else { 0 });
                assert_eq!(cross(1 << b, d), if inside { 0 } else { bit(to) });
            }
        }
        for down in Down::ALL {
            let leaf = IVec3::new(3, 2, 1);
            for floor in -20..20 {
                let want = (0..64)
                    .filter(|&b| down.layer(voxel(leaf, b)) >= floor)
                    .fold(0u64, |m, b| m | 1 << b);
                assert_eq!(at_or_above(leaf, down, floor), want, "{down:?} {floor}");
            }
        }
        assert_eq!(place_sums(bit(IVec3::new(3, 1, 2)) | bit(IVec3::new(1, 1, 0))), [4, 2, 2]);
    }
}
