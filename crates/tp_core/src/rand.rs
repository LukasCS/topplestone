use glam::IVec3;

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// 64 random bits from the same inputs as [`hash01`].
pub fn hash_u64(seed: u64, tick: u64, at: IVec3, salt: u32) -> u64 {
    const G: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = mix(seed.wrapping_add(G));
    h = mix(h ^ tick.wrapping_add(G));
    h = mix(h ^ (at.x as u32 as u64 | (at.y as u32 as u64) << 32).wrapping_add(G));
    mix(h ^ (at.z as u32 as u64 | (salt as u64) << 32).wrapping_add(G))
}

/// The only random source of the game: a number from 0 up to, but not including, 1.
/// The same inputs give the same number on every computer.
pub fn hash01(seed: u64, tick: u64, at: IVec3, salt: u32) -> f32 {
    (hash_u64(seed, tick, at, salt) >> 40) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_hash01() {
        let mut sum = 0.0;
        for i in 0..4096 {
            let r = hash01(7, 3, IVec3::new(i % 16, i / 256, -(i / 16 % 16)), 1);
            assert!((0.0..1.0).contains(&r));
            sum += r;
        }
        assert!((sum / 4096.0 - 0.5).abs() < 0.03, "average {}", sum / 4096.0);
        let at = IVec3::new(1, 2, 3);
        assert_eq!(hash01(1, 2, at, 3), hash01(1, 2, at, 3));
        assert_ne!(hash01(1, 2, at, 3), hash01(1, 2, at, 4));
        assert_ne!(hash01(1, 2, at, 3), hash01(1, 3, at, 3));
        // Stored on desktop. The browser build must give the same number.
        assert_eq!(hash_u64(1, 2, at, 3), 16_818_473_883_138_949_642);
    }
}
