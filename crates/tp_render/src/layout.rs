//! Where everything lies in the one storage buffer (design chapter 5.2), counted in 32-bit words.
//! The shader gets the same numbers as shader constants, so they are written only here.

pub const HEADER: u32 = 0;
pub const HEADER_LEN: u32 = 256;
pub const MATERIALS: u32 = HEADER + HEADER_LEN;
pub const MATERIAL_WORDS: u32 = 8;
/// Lights without a position in the voxels, see `Glow`.
pub const GLOWS: u32 = MATERIALS + 256 * MATERIAL_WORDS;
pub const MAX_GLOWS: usize = 64;
pub const GLOW_WORDS: u32 = 8;
pub const SUPPORT: u32 = GLOWS + MAX_GLOWS as u32 * GLOW_WORDS;
pub const SUPPORT_LEN: u32 = 32 * 32 * 32 / 4;
/// Planet: tangents of the borders of the voxels along a face.
pub const TANS: u32 = SUPPORT + SUPPORT_LEN;
pub const TANS_LEN: u32 = 1_281;
/// Planet: one byte for each cell of the clouds, 6 faces.
pub const CLOUDS: u32 = TANS + TANS_LEN;
pub const CLOUD_CELLS: u32 = 96;
pub const CLOUDS_LEN: u32 = 6 * CLOUD_CELLS * CLOUD_CELLS / 4;
pub const CRUMBS: u32 = CLOUDS + CLOUDS_LEN;
pub const MAX_CRUMBS: u32 = 2_048;
pub const CRUMB_WORDS: u32 = 8;
pub const GRIDS: u32 = CRUMBS + MAX_CRUMBS * CRUMB_WORDS;
pub const MAX_GRIDS: u32 = 256;
pub const GRID_WORDS: u32 = 40;
/// One word for each chunk of 32 x 32 x 32 voxels. With [`ONE_MATERIAL`]: the material is in the
/// low 8 bits, the sky light in the next 4. Otherwise the place of its table.
pub const CHUNKS: u32 = GRIDS + MAX_GRIDS * GRID_WORDS;
/// The large planet has 126 x 24 x 84 chunks.
pub const MAX_CHUNKS: u32 = 262_144;
pub const GRID_BRICKS: u32 = CHUNKS + MAX_CHUNKS;
pub const BRICKS_PER_GRID: u32 = 4_096;
/// Tables of chunks and bricks with mixed contents. How long it is depends on the world.
pub const POOL: u32 = GRID_BRICKS + MAX_GRIDS * BRICKS_PER_GRID;

/// Length of the whole buffer for the island and other small worlds: 60 MiB.
pub const SMALL: u32 = 60 << 18;
/// For planets: 128 MiB, the largest binding that every WebGPU device offers.
pub const LARGE: u32 = 128 << 18;
/// Planets in the browser.
pub const LARGE_BROWSER: u32 = 80 << 18;

/// Table of a chunk: 2 words that say which bricks are not empty, 64 brick pointers, 64 words
/// of sky light (4 bits for each of the 8 leaves of a brick).
pub const TABLE_POINTERS: u32 = 2;
pub const TABLE_LIGHT: u32 = 66;
pub const TABLE_WORDS: u32 = 130;

/// A brick pointer: 0 = empty. This bit = one material, whose number is in the low 8 bits.
/// Otherwise bits 28 and 29 say how the brick is written, and the low 28 bits where.
pub const ONE_MATERIAL: u32 = 1 << 31;
/// The brick holds at least one see-through voxel, so a filled voxel does not end a ray.
pub const HAS_CLEAR: u32 = 1 << 30;
pub const PLACE_MASK: u32 = 0xfff_ffff;

/// Name and value of every constant that the shader uses.
pub const FOR_SHADER: [(&str, u32); 14] = [
    ("TP_MATERIALS", MATERIALS),
    ("TP_GLOWS", GLOWS),
    ("TP_SUPPORT", SUPPORT),
    ("TP_TANS", TANS),
    ("TP_CLOUDS", CLOUDS),
    ("TP_CLOUD_CELLS", CLOUD_CELLS),
    ("TP_CRUMBS", CRUMBS),
    ("TP_GRIDS", GRIDS),
    ("TP_GRID_WORDS", GRID_WORDS),
    ("TP_CHUNKS", CHUNKS),
    ("TP_TABLE_LIGHT", TABLE_LIGHT),
    ("TP_PLACE_MASK", PLACE_MASK),
    ("TP_ONE_MATERIAL", ONE_MATERIAL),
    ("TP_HAS_CLEAR", HAS_CLEAR),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_buffer_fits() {
        // The largest binding that every WebGPU device offers is 128 MiB.
        assert!(LARGE as u64 * 4 <= 134_217_728);
        assert!(LARGE < PLACE_MASK);
        assert!(POOL < SMALL / 8, "the fixed part is small");
    }
}
