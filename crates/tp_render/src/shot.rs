//! Pictures without a window. Used by the example of this crate and by `tp_game --shot`.

use crate::{VoxelCamera, VoxelRenderPlugin, VoxelScene};
use bevy::app::PluginsState;
use bevy::audio::AudioPlugin;
use bevy::camera::RenderTarget;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::RenderApp;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{PollType, TextureFormat, TextureUsages};
use bevy::render::renderer::RenderDevice;
use bevy::time::TimeUpdateStrategy;
use bevy::ui_widgets::TextInputPlugin;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// One picture.
#[derive(Clone, Debug)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub eye: Vec3,
    pub look_at: Vec3,
    /// `None` = away from the ground.
    pub up: Option<Vec3>,
    /// View from top to bottom, in degrees.
    pub view_degrees: f32,
    /// Pictures to draw before the one that is saved, so that all uploads are done.
    pub warm_up: u32,
}

impl Default for Shot {
    fn default() -> Self {
        Shot {
            width: 1280,
            height: 720,
            eye: Vec3::new(-10.0, 20.0, -10.0),
            look_at: Vec3::ZERO,
            up: None,
            view_degrees: 70.0,
            warm_up: 30,
        }
    }
}

/// What was measured while drawing.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ShotReport {
    /// Average time of the graphics card per picture, if it reports it.
    pub gpu_ms: Option<f32>,
    /// All pixels have the same colour: something is wrong.
    pub flat: bool,
}

/// A finished picture: 4 bytes (red, green, blue, alpha) per pixel, top row first.
#[derive(Clone, Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub report: ShotReport,
}

impl Picture {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y.min(self.height - 1) * self.width + x.min(self.width - 1)) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }

    pub fn save(&self, file: &Path) -> Result<(), String> {
        if let Some(folder) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let mut image = Image::new_target_texture(self.width, self.height, TextureFormat::Rgba8UnormSrgb, None);
        image.data = Some(self.pixels.clone());
        let picture = image.try_into_dynamic().map_err(|e| format!("{e:?}"))?;
        picture.to_rgb8().save(file).map_err(|e| format!("{}: {e}", file.display()))
    }
}

#[derive(Resource, Default)]
struct Got(Option<Vec<u8>>);

#[derive(Component)]
struct ShotCamera;

/// An app that draws into memory. No window is opened and nothing is played.
/// Time runs in steps of 1/60 second per picture, so pictures can be repeated.
pub struct Studio {
    app: App,
}

impl Studio {
    /// `setup` gets the app after `VoxelRenderPlugin` was added.
    pub fn new(setup: impl FnOnce(&mut App)) -> Studio {
        // A process has only one log, and the first app sets it up.
        static LOG: AtomicBool = AtomicBool::new(false);
        let mut plugins = DefaultPlugins.build();
        if LOG.swap(true, Ordering::Relaxed) {
            plugins = plugins.disable::<LogPlugin>();
        }
        let mut app = App::new();
        app.add_plugins(
            plugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .disable::<WinitPlugin>()
                .disable::<AudioPlugin>()
                // It needs the picking plugins of Bevy, which are not switched on in Cargo.toml.
                .disable::<TextInputPlugin>()
                .disable::<PipelinedRenderingPlugin>(),
        )
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 60.0)))
        .init_resource::<Got>()
        .add_plugins(VoxelRenderPlugin);
        setup(&mut app);
        while app.plugins_state() == PluginsState::Adding {
            std::thread::sleep(Duration::from_millis(1));
        }
        app.finish();
        app.cleanup();
        Studio { app }
    }

    pub fn world(&mut self) -> &mut World {
        self.app.world_mut()
    }

    pub fn scene(&mut self) -> Mut<'_, VoxelScene> {
        self.app.world_mut().resource_mut::<VoxelScene>()
    }

    /// One turn of the app without a picture, for scripts that press keys.
    pub fn update(&mut self) {
        self.app.update();
        // A window waits for the screen. Without one, pictures would pile up in front of the
        // graphics card, and with them gigabytes of memory.
        if let Some(device) = self.app.get_sub_app(RenderApp).and_then(|r| r.world().get_resource::<RenderDevice>()) {
            let _ = device.poll(PollType::wait_indefinitely());
        }
    }

    /// Draws one picture after `shot.warm_up` others. `each` is called before every one.
    pub fn draw(&mut self, shot: &Shot, mut each: impl FnMut(&mut World)) -> Result<Picture, String> {
        let (width, height) = (shot.width.clamp(1, 8192), shot.height.clamp(1, 8192));
        let away = shot.up.unwrap_or_else(|| self.scene().up(shot.eye));
        let world = self.app.world_mut();
        let mut target = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
        target.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let target = world.resource_mut::<Assets<Image>>().add(target);
        let old: Vec<Entity> = world.query_filtered::<Entity, With<ShotCamera>>().iter(world).collect();
        for e in old {
            world.despawn(e);
        }
        // Straight down has no upward direction of its own: take another one.
        let ahead = (shot.look_at - shot.eye).normalize_or(Vec3::NEG_Z);
        let up = if ahead.dot(away).abs() > 0.999 { away.cross(away.zxy()).normalize_or(Vec3::X) } else { away };
        world.spawn((
            ShotCamera,
            VoxelCamera,
            IsDefaultUiCamera,
            RenderTarget::Image(target.clone().into()),
            Projection::Perspective(PerspectiveProjection {
                fov: shot.view_degrees.clamp(1.0, 170.0).to_radians(),
                near: 0.05,
                ..default()
            }),
            Transform::from_translation(shot.eye).looking_to(ahead, up),
        ));

        // Shaders are translated in the background: until they are ready, pictures stay empty.
        let begin = Instant::now();
        let (mut drawn, mut sum, mut measured) = (0, 0.0, 0);
        while drawn < shot.warm_up.max(2) {
            each(self.app.world_mut());
            self.update();
            match self.waiting_shaders() {
                Ok(0) => drawn += 1,
                Ok(_) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(e),
            }
            // The first times still belong to pictures of before.
            if drawn > shot.warm_up / 3
                && let Some(ms) = self.scene().gpu_ms()
            {
                sum += ms;
                measured += 1;
            }
            if begin.elapsed() > Duration::from_secs(180) {
                return Err("the shaders were not ready after 180 seconds".to_string());
            }
        }

        let world = self.app.world_mut();
        world.resource_mut::<Got>().0 = None;
        let reader = world
            .spawn(Readback::texture(target))
            .observe(|e: On<ReadbackComplete>, mut got: ResMut<Got>| {
                if got.0.is_none() {
                    got.0 = Some(e.data.clone());
                }
            })
            .id();
        let mut pixels = None;
        for _ in 0..200 {
            self.update();
            pixels = self.app.world_mut().resource_mut::<Got>().0.take();
            if pixels.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.app.world_mut().despawn(reader);
        let mut pixels = pixels.ok_or("the picture did not come back from the graphics card")?;
        // The card fills every row up to a multiple of 256 bytes.
        let row = width as usize * 4;
        let filled = row.next_multiple_of(256);
        if filled != row && pixels.len() == filled * height as usize {
            pixels = pixels.chunks_exact(filled).flat_map(|r| &r[..row]).copied().collect();
        }
        if pixels.len() != (width * height * 4) as usize {
            return Err(format!("the picture has {} bytes", pixels.len()));
        }
        let first = [pixels[0], pixels[1], pixels[2]];
        let flat = pixels.as_chunks::<4>().0.iter().all(|p| p[..3] == first);
        let gpu_ms = (measured > 0).then(|| sum / measured as f32);
        Ok(Picture { width, height, pixels, report: ShotReport { gpu_ms, flat } })
    }

    /// Pipelines that are not ready yet. A shader with a mistake is an error.
    fn waiting_shaders(&mut self) -> Result<usize, String> {
        use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
        use bevy::shader::ShaderCacheError;
        let Some(render) = self.app.get_sub_app(RenderApp) else { return Err("no graphics card".to_string()) };
        let Some(cache) = render.world().get_resource::<PipelineCache>() else {
            return Err("no graphics card".to_string());
        };
        let mut waiting = 0;
        for p in cache.pipelines() {
            match &p.state {
                CachedPipelineState::Ok(_) => {}
                CachedPipelineState::Err(ShaderCacheError::ProcessShaderError(e))
                | CachedPipelineState::Err(ShaderCacheError::CreateShaderModule(e)) => {
                    return Err(format!("a shader has a mistake: {e}"));
                }
                _ => waiting += 1,
            }
        }
        Ok(waiting)
    }
}

/// Draws one picture into a PNG file without opening a window, then returns.
/// `setup` gets the app after `VoxelRenderPlugin` was added and fills the `VoxelScene`.
/// For more than one picture in a process use [`Studio`].
pub fn take(shot: Shot, file: &Path, setup: impl FnOnce(&mut App)) -> Result<ShotReport, String> {
    let file: PathBuf = file.to_path_buf();
    let picture = Studio::new(setup).draw(&shot, |_| {})?;
    picture.save(&file)?;
    Ok(picture.report)
}
