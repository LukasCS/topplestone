//! Ready-made materials and small worlds, so that each crate can be tested alone.
//! The game itself takes its materials from `packs/`, not from here.

use crate::{Burn, Mat, MatDef, MatKind, MatTable, VoxelGrid};
use glam::{IVec3, UVec3};

/// All materials of design chapter 8 with their start values.
pub fn materials() -> MatTable {
    use MatKind::{Grain, Solid};
    let mut t = MatTable::new();
    let mut add = |name: &str, kind, rgb: [u8; 3], density: f32, toughness, reach, grip, sound: &str| {
        let darker = rgb.map(|c| (c as f32 * 0.88) as u8);
        t.add(MatDef {
            kind,
            color_a: rgb,
            color_b: darker,
            density,
            toughness,
            reach,
            grip,
            sound: sound.to_string(),
            ..MatDef::plain(&format!("core:{name}"))
        });
    };
    add("grass", Solid, [122, 176, 74], 1500.0, 10, 2, 4, "soft");
    add("dirt", Solid, [134, 98, 66], 1500.0, 10, 2, 4, "soft");
    add("sand", Grain, [226, 204, 146], 1600.0, 8, 0, 1, "soft");
    add("gravel", Grain, [140, 134, 128], 1600.0, 8, 0, 1, "stone");
    add("clay", Solid, [186, 126, 96], 1800.0, 15, 3, 4, "soft");
    add("stone", Solid, [142, 142, 148], 2500.0, 60, 6, 4, "stone");
    add("dark_stone", Solid, [84, 84, 96], 2900.0, 80, 7, 4, "stone");
    add("old_stone", Solid, [172, 164, 142], 2400.0, 50, 6, 4, "stone");
    add("brick", Solid, [176, 88, 68], 2000.0, 55, 5, 4, "stone");
    add("charcoal", Solid, [44, 42, 44], 400.0, 6, 2, 3, "wood");
    add("oak_log", Solid, [120, 86, 54], 700.0, 30, 8, 3, "wood");
    add("planks", Solid, [196, 154, 100], 600.0, 25, 6, 3, "wood");
    add("leaves", Solid, [82, 144, 62], 100.0, 3, 5, 1, "soft");
    add("thatch", Solid, [208, 178, 98], 150.0, 4, 3, 2, "soft");
    for (color, rgb) in [
        ("white", [236, 234, 226]),
        ("red", [198, 52, 48]),
        ("orange", [226, 132, 48]),
        ("yellow", [236, 202, 76]),
        ("green", [84, 158, 88]),
        ("blue", [66, 110, 190]),
        ("purple", [132, 84, 168]),
        ("black", [48, 46, 52]),
    ] {
        add(&format!("wool_{color}"), Solid, rgb, 200.0, 5, 3, 2, "soft");
    }
    add("glass", Solid, [206, 232, 236], 2500.0, 8, 3, 3, "glass");
    add("iron", Solid, [186, 188, 196], 7800.0, 120, 14, 1, "metal");
    add("copper", Solid, [206, 124, 82], 8900.0, 90, 12, 1, "metal");
    add("ice", Solid, [176, 218, 240], 900.0, 12, 4, 3, "glass");
    add("lamp", Solid, [255, 226, 154], 1500.0, 15, 3, 1, "glass");

    let mut change = |name: &str, f: &dyn Fn(&mut MatDef)| {
        let mut d = t.get(mat(&t, name)).clone();
        f(&mut d);
        t.add(d);
    };
    change("glass", &|d| d.see_through = true);
    change("ice", &|d| d.see_through = true);
    change("lamp", &|d| d.glow = 1.0);
    let charcoal = mat(&t, "charcoal");
    let mut burns = |name: &str, seconds, catch, leaves| {
        let mut d = t.get(mat(&t, name)).clone();
        d.burn = Some(Burn { seconds, catch, leaves });
        t.add(d);
    };
    burns("oak_log", 20.0, 0.04, charcoal);
    burns("planks", 12.0, 0.08, Mat::AIR);
    burns("leaves", 3.0, 0.2, Mat::AIR);
    burns("thatch", 4.0, 0.25, Mat::AIR);
    for color in ["white", "red", "orange", "yellow", "green", "blue", "purple", "black"] {
        burns(&format!("wool_{color}"), 5.0, 0.12, Mat::AIR);
    }
    t
}

/// Finds a core material by its short name, for example "stone". Panics if it does not exist.
pub fn mat(t: &MatTable, name: &str) -> Mat {
    t.find(&format!("core:{name}")).unwrap_or_else(|| panic!("no material core:{name}"))
}

/// Flat ground: 4 layers of bedrock, then stone, with grass on top.
/// The lowest free voxel layer is `ground`.
pub fn flat(t: &MatTable, size_bricks: UVec3, ground: i32) -> VoxelGrid {
    let mut g = VoxelGrid::new(size_bricks);
    let s = g.size_voxels();
    g.fill_box(IVec3::ZERO, s.with_y(ground), mat(t, "stone"));
    g.fill_box(IVec3::ZERO.with_y(ground - 1), s.with_y(ground), mat(t, "grass"));
    g.fill_box(IVec3::ZERO, s.with_y(4.min(ground)), Mat::BEDROCK);
    g
}

/// The usual world for tests: 64 x 64 x 64 m, ground at voxel layer 32 (8 m).
pub fn flat_64(t: &MatTable) -> VoxelGrid {
    flat(t, UVec3::splat(32), 32)
}

/// A hollow square tower standing on `foot` (its lowest corner), sizes in voxels.
pub fn tower(g: &mut VoxelGrid, foot: IVec3, edge: i32, height: i32, wall: i32, m: Mat) {
    g.fill_box(foot, foot + IVec3::new(edge, height, edge), m);
    let inner = IVec3::new(wall, 0, wall);
    g.fill_box(foot + inner, foot + IVec3::new(edge - wall, height, edge - wall), Mat::AIR);
}

/// A solid box as its own grid, for bodies and drawing tests. Size in voxels.
pub fn block(size: IVec3, m: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(size);
    g.fill_box(IVec3::ZERO, size, m);
    g
}
