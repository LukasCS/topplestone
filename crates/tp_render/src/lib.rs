//! Raymarched voxels in Bevy (design chapter 5).
//!
//! How the game uses it: add [`VoxelRenderPlugin`], put [`VoxelCamera`] on its 3D camera,
//! and change the resources [`VoxelScene`] and [`Crumbs`]. Everything written before
//! `PostUpdate` is seen in the same picture.
//!
//! How it works: the processor keeps a copy of all bricks and sends only what changed into one
//! storage buffer. One triangle over the whole picture walks a ray per pixel through the world.
//! Each moving grid is a box whose pixels do the same inside that grid. All write real depth,
//! so normal Bevy meshes and gizmos can be mixed in.

mod crumbs;
mod gpu;
mod layout;
mod scene;
#[cfg(not(target_arch = "wasm32"))]
pub mod shot;
mod sky;

use bevy::anti_alias::fxaa::Fxaa;
use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use tp_core::SupportView;

pub use crumbs::{Burst, CrumbKind, Crumbs};
pub use scene::VoxelScene;

pub struct VoxelRenderPlugin;

impl Plugin for VoxelRenderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VoxelScene>().init_resource::<Crumbs>();
        app.add_systems(PostUpdate, crumbs::fly);
        gpu::build(app);
    }
}

/// Marks the camera that sees the voxels. It brings its own look (bloom, tone mapping, smooth
/// edges); spawn those components next to it to change them. MSAA is always switched off.
#[derive(Component, Default, Clone, Copy, Debug)]
#[require(
    Camera3d,
    Hdr,
    Msaa = Msaa::Off,
    Bloom = soft_bloom(),
    Tonemapping = Tonemapping::KhronosPbrNeutral,
    Fxaa,
)]
pub struct VoxelCamera;

fn soft_bloom() -> Bloom {
    Bloom { intensity: 0.10, ..Bloom::NATURAL }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GridHandle(pub u32);

/// How a moving grid is drawn.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum GridStyle {
    #[default]
    Solid,
    /// Like `Solid`, but without a shadow: what the player holds right in front of the eye.
    InHand,
    /// See-through in one colour, without shadow: the preview of the builder.
    Ghost { color: [f32; 3], alpha: f32 },
}

/// A light without a shadow. At most 16 are drawn; the nearest win.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Glow {
    pub at: Vec3,
    pub color: [f32; 3],
    /// Metres.
    pub radius: f32,
}

/// Colours that run outward over the land when a Heart is raised.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Wave {
    pub center: Vec3,
    /// Metres. Inside, the land is awake and colourful.
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Toward the sun.
    pub sun_dir: Vec3,
    pub sun_color: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_edge: [f32; 3],
    /// Metres at which haze hides about two thirds.
    pub haze: f32,
    /// Seconds, for waves, clouds and flicker. Set by the caller, so pictures can be repeated.
    pub time: f32,
    /// Height of the sea surface in metres. `None` = no sea around the world.
    pub sea_height: Option<f32>,
    pub glows: Vec<Glow>,
    /// Colours blocks from green to red by how safe they are.
    pub support: Option<SupportView>,
    pub wave: Option<Wave>,
    /// 0 = nothing, 1 = strong. Everything near the camera trembles.
    pub shake: f32,
    /// Share of the full drawing resolution, 0.5 to 1.
    pub resolution: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            sun_dir: Vec3::new(0.45, 0.75, 0.35).normalize(),
            sun_color: [1.0, 0.94, 0.82],
            sky_top: [0.16, 0.42, 0.86],
            sky_edge: [0.60, 0.78, 0.94],
            haze: 380.0,
            time: 0.0,
            sea_height: None,
            glows: Vec::new(),
            support: None,
            wave: None,
            shake: 0.0,
            resolution: 1.0,
        }
    }
}
