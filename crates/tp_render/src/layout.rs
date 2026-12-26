//! Where everything lies in the one storage buffer (design chapter 5.2), counted in 32-bit words.
//! The shader gets the same numbers as shader constants, so they are written only here.

pub const HEADER: u32 = 0;
pub const HEADER_LEN: u32 = 256;
pub const MATERIALS: u32 = HEADER + HEADER_LEN;
pub const MATERIAL_WORDS: u32 = 8;
pub const CHUNKS: u32 = MATERIALS + 256 * MATERIAL_WORDS;
pub const MAX_CHUNKS: u32 = 8_192;
pub const SUPPORT: u32 = CHUNKS + MAX_CHUNKS * 2;
pub const SUPPORT_LEN: u32 = 32 * 32 * 32 / 4;
pub const CRUMBS: u32 = SUPPORT + SUPPORT_LEN;
pub const MAX_CRUMBS: u32 = 2_048;
pub const CRUMB_WORDS: u32 = 8;
pub const GRIDS: u32 = CRUMBS + MAX_CRUMBS * CRUMB_WORDS;
pub const MAX_GRIDS: u32 = 256;
pub const GRID_WORDS: u32 = 32;
pub const WORLD_BRICKS: u32 = GRIDS + MAX_GRIDS * GRID_WORDS;
pub const MAX_WORLD_BRICKS: u32 = 524_288;
/// Sky light: one word per world brick, 4 bits for each of its 8 leaves.
pub const LIGHT: u32 = WORLD_BRICKS + MAX_WORLD_BRICKS;
pub const GRID_BRICKS: u32 = LIGHT + MAX_WORLD_BRICKS;
pub const BRICKS_PER_GRID: u32 = 4_096;
pub const BITS: u32 = GRID_BRICKS + MAX_GRIDS * BRICKS_PER_GRID;
pub const POOL: u32 = 98_304;
pub const BITS_WORDS: u32 = 16;
pub const MATS: u32 = BITS + POOL * BITS_WORDS;
pub const MATS_WORDS: u32 = 128;
pub const TOTAL: u32 = MATS + POOL * MATS_WORDS;

/// A brick pointer: 0 = empty. This bit = one material, whose number is in the low 8 bits.
/// Otherwise the low 24 bits are the pool slot plus 1.
pub const ONE_MATERIAL: u32 = 1 << 31;
/// The brick holds at least one see-through voxel, so a filled voxel does not end a ray.
pub const HAS_CLEAR: u32 = 1 << 30;
pub const SLOT_MASK: u32 = 0xff_ffff;

pub const MAX_GLOWS: usize = 16;
pub const MAX_SHADOW_GRIDS: usize = 32;

/// Name and value of every constant that the shader uses.
pub const FOR_SHADER: [(&str, u32); 11] = [
    ("TP_MATERIALS", MATERIALS),
    ("TP_CHUNKS", CHUNKS),
    ("TP_SUPPORT", SUPPORT),
    ("TP_CRUMBS", CRUMBS),
    ("TP_GRIDS", GRIDS),
    ("TP_WORLD_BRICKS", WORLD_BRICKS),
    ("TP_LIGHT", LIGHT),
    ("TP_BITS", BITS),
    ("TP_MATS", MATS),
    ("TP_ONE_MATERIAL", ONE_MATERIAL),
    ("TP_HAS_CLEAR", HAS_CLEAR),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_buffer_fits() {
        let mib = TOTAL as f64 * 4.0 / 1024.0 / 1024.0;
        assert!(mib < 128.0, "{mib} MiB do not fit into one WebGPU binding");
        assert!(POOL < SLOT_MASK);
    }
}
