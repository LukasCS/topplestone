//! Pictures for buttons, drawn from voxel models with a few rays. No image files.

use bevy::asset::RenderAssetUsages;
use bevy::image::Image;
use bevy::math::{IVec3, Vec3};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use tp_core::{Mat, MatTable, VOXEL_M, VoxelGrid, hash01};

/// From above and from the right, like the pieces on a game board.
pub const CORNER: Vec3 = Vec3::new(-1.0, -0.85, -1.0);
/// Almost from the front, for the title.
pub const FRONT: Vec3 = Vec3::new(0.16, -0.22, -1.0);

/// Draws `g` so that it fills a picture of this size. Around it the picture is clear.
pub fn draw(g: &VoxelGrid, t: &MatTable, look: Vec3, width: u32, height: u32) -> Image {
    let (lo, hi) = g.bounds().unwrap_or((IVec3::ZERO, IVec3::ONE));
    let (lo, hi) = (lo.as_vec3() * VOXEL_M, hi.as_vec3() * VOXEL_M);
    let ahead = look.normalize();
    let right = ahead.cross(Vec3::Y).normalize();
    let up = right.cross(ahead);
    // The shadow of the box on the picture plane.
    let (mut a, mut b) = (Vec3::MAX, Vec3::MIN);
    for k in 0..8 {
        let p = Vec3::select(Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32).cmpgt(Vec3::splat(0.5)), hi, lo);
        let q = Vec3::new(p.dot(right), p.dot(up), p.dot(ahead));
        (a, b) = (a.min(q), b.max(q));
    }
    let scale = ((b.x - a.x) / width as f32).max((b.y - a.y) / height as f32) * 1.04;
    let (cx, cy) = ((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    let far = b.z - a.z + 2.0;

    let ray = |x: f32, y: f32| -> Option<[f32; 3]> {
        let from = right * (cx + (x - width as f32 * 0.5) * scale)
            + up * (cy - (y - height as f32 * 0.5) * scale)
            + ahead * (a.z - 1.0);
        let hit = g.raycast_where(from, ahead, far, |m| m != Mat::AIR)?;
        let d = t.get(hit.mat);
        let mix = hash01(3, 0, hit.voxel, 5);
        let light = if d.glow > 0.0 {
            1.0
        } else if hit.normal.y != 0 {
            1.05
        } else if hit.normal.x != 0 {
            0.62
        } else {
            0.82
        };
        // A bright rim where voxels end, as in the game.
        let p = (from + ahead * hit.distance) / VOXEL_M - hit.voxel.as_vec3();
        let near = |v: f32| v.min(1.0 - v);
        let rim = (0..3).filter(|&k| hit.normal[k] == 0).map(|k| near(p[k])).fold(1.0, f32::min);
        let light = if rim < 0.07 { light * 1.12 } else { light };
        Some(std::array::from_fn(|k| (d.color_a[k] as f32 * (1.0 - mix) + d.color_b[k] as f32 * mix) * light))
    };

    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (mut sum, mut n) = ([0.0; 3], 0.0);
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                if let Some(c) = ray(x as f32 + dx, y as f32 + dy) {
                    n += 1.0;
                    for k in 0..3 {
                        sum[k] += c[k];
                    }
                }
            }
            let c = sum.map(|c| if n > 0.0 { (c / n).min(255.0) as u8 } else { 0 });
            bytes.extend([c[0], c[1], c[2], (n * 63.75) as u8]);
        }
    }
    Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Model, title};
    use tp_core::BlockShape;
    use tp_sim::PackSet;

    #[test]
    fn game_icons_show_something() {
        let packs = PackSet::builtin();
        let t = &packs.mats;
        let red = t.find("core:wool_red").unwrap();
        let cube = draw(&Model::Block(red, BlockShape::Cube, 0).build(t).grid, t, CORNER, 32, 32);
        let bytes = cube.data.unwrap();
        let pixel = |x: usize, y: usize| &bytes[(y * 32 + x) * 4..][..4];
        assert_eq!(pixel(0, 0)[3], 0, "the corner is clear");
        let middle = pixel(16, 16);
        assert!(middle[3] == 255 && middle[0] > middle[1] * 2, "{middle:?}");
        for m in [Model::Hand, Model::Pick, Model::Chisel(red), Model::Jar { cold: true }, Model::Torch, Model::Bucket] {
            let i = draw(&m.build(t).grid, t, CORNER, 32, 32).data.unwrap();
            let filled = i.chunks(4).filter(|p| p[3] > 0).count();
            assert!(filled > 60, "{m:?}: {filled}");
        }
        assert!(title(t).solid_count() > 1000);
    }
}
