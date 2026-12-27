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
//!
//! The island and the round planet are drawn by the same code with other shaders. Upload a
//! planet with [`VoxelScene::upload_world`], and everything here changes to it: places are then
//! metres from its middle. Give the camera its own "up" (`WorldInfo::up_at`).
//!
//! Day and night follow from [`Look::sun_dir`] alone: the light at a place depends on how high
//! the sun stands over the ground there. So on the planet it is always night somewhere.

mod clouds;
mod crumbs;
mod gpu;
mod layout;
mod pool;
mod scene;
#[cfg(not(target_arch = "wasm32"))]
pub mod shot;
mod sky;
mod world;

use bevy::anti_alias::fxaa::Fxaa;
use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use tp_core::SupportView;

pub use crumbs::{Burst, CrumbKind, Crumbs, SmallBox};
pub use scene::VoxelScene;

pub struct VoxelRenderPlugin;

impl Plugin for VoxelRenderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VoxelScene>().init_resource::<Crumbs>();
        app.add_systems(PostUpdate, crumbs::fly);
        gpu::build(app);
    }
}

/// How many shaders the graphics card still prepares. At the very first start of the game that
/// takes a while, and the world cannot be drawn before. `u32::MAX` = not known yet.
#[derive(Resource, Clone)]
pub struct Preparing(pub(crate) std::sync::Arc<std::sync::atomic::AtomicU32>);

impl Preparing {
    pub fn waiting(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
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

/// A light. At most 16 are drawn on the island and 64 on the planet; the nearest win. Without
/// shadows, unless [`Look::lamp_shadows`] is on.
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
    /// Toward the sun. A sun below the ground makes a night with stars.
    pub sun_dir: Vec3,
    /// Toward the moon. It is seen and shines when the sun is down.
    pub moon_dir: Vec3,
    pub sun_color: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_edge: [f32; 3],
    /// Metres at which haze hides about two thirds. On the planet it also says how thick the air
    /// looks from space.
    pub haze: f32,
    /// 1 = the usual clouds, 0 = none.
    pub clouds: f32,
    /// Seconds, for waves, clouds and flicker. Set by the caller, so pictures can be repeated.
    pub time: f32,
    /// Height of the sea surface in metres. `None` = no sea around the world. Only for the
    /// island: the sea of a planet is made of voxels.
    pub sea_height: Option<f32>,
    pub glows: Vec<Glow>,
    /// The strongest light at a point throws a shadow. Good at night and in caves; costs one
    /// more ray for each pixel near a light.
    pub lamp_shadows: bool,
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
            moon_dir: Vec3::new(-0.30, -0.80, -0.52).normalize(),
            sun_color: [1.0, 0.94, 0.82],
            sky_top: [0.16, 0.42, 0.86],
            sky_edge: [0.60, 0.78, 0.94],
            haze: 380.0,
            clouds: 1.0,
            time: 0.0,
            sea_height: None,
            glows: Vec::new(),
            lamp_shadows: false,
            support: None,
            wave: None,
            shake: 0.0,
            resolution: 1.0,
        }
    }
}
