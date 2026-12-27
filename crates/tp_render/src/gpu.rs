//! The link to Bevy: materials, uploads, lower drawing resolution, camera tremble, time measuring.

use crate::layout;
use crate::scene::{Staging, VoxelScene};
use crate::{GridStyle, VoxelCamera};
use bevy::asset::{RenderAssetUsages, embedded_asset, load_embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::camera::{Hdr, MainPassResolutionOverride};
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::DiagnosticsStore;
use bevy::ecs::query::QueryItem;
use bevy::mesh::{Indices, MeshTag, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::{RecordDiagnostics, RenderDiagnosticsPlugin};
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::sync_component::SyncComponent;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::{ShaderDefVal, ShaderRef, load_shader_library};

const SHADER: &str = "embedded://tp_render/gpu/voxels.wesl";

/// What a pipeline draws. All share one buffer and one shader file.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Part {
    World,
    Grid,
    Ghost,
    Crumbs,
}

/// The planet has its own shaders, so that the island does not pay for bent voxels.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct Kind {
    part: Part,
    planet: bool,
}

#[derive(Asset, AsBindGroup, TypePath, Clone)]
#[bind_group_data(Kind)]
struct VoxelMaterial {
    #[storage(0, read_only)]
    data: Handle<ShaderBuffer>,
    kind: Kind,
}

impl From<&VoxelMaterial> for Kind {
    fn from(m: &VoxelMaterial) -> Kind {
        m.kind
    }
}

impl Material for VoxelMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        if self.kind.part == Part::Ghost { AlphaMode::Blend } else { AlphaMode::Opaque }
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let Kind { part, planet } = key.bind_group_data;
        let (vertex, fragment) = match part {
            Part::World => ("world_vertex", "world_fragment"),
            Part::Grid => ("grid_vertex", "grid_fragment"),
            Part::Ghost => ("grid_vertex", "ghost_fragment"),
            Part::Crumbs => ("crumb_vertex", "crumb_fragment"),
        };
        let mut attributes = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        if part == Part::Crumbs {
            attributes.push(Mesh::ATTRIBUTE_NORMAL.at_shader_location(1));
            attributes.push(Mesh::ATTRIBUTE_UV_0.at_shader_location(2));
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attributes)?];
        // Back faces, so that a box is also drawn when the eye is inside it.
        descriptor.primitive.cull_mode = match part {
            Part::World => None,
            Part::Grid | Part::Ghost => Some(Face::Front),
            Part::Crumbs => Some(Face::Back),
        };
        descriptor.vertex.entry_point = Some(vertex.into());
        let defs = || {
            let numbers = layout::FOR_SHADER.map(|(name, value)| ShaderDefVal::UInt(name.into(), value));
            numbers.into_iter().chain([ShaderDefVal::Bool("TP_PLANET".into(), planet)])
        };
        descriptor.vertex.shader_defs.extend(defs());
        if let Some(f) = &mut descriptor.fragment {
            f.entry_point = Some(fragment.into());
            f.shader_defs.extend(defs());
        }
        Ok(())
    }
}

/// Entities and assets that draw the scene.
#[derive(Resource)]
struct Parts {
    data: Handle<ShaderBuffer>,
    /// Words in the buffer.
    length: u32,
    planet: bool,
    box_mesh: Handle<Mesh>,
    world: Handle<VoxelMaterial>,
    crumbs: Handle<VoxelMaterial>,
    grid: Handle<VoxelMaterial>,
    ghost: Handle<VoxelMaterial>,
}

#[derive(Component)]
pub(crate) struct CrumbMesh;

/// Boxes without a size that are drawn only at the start, see [`warm_up`].
#[derive(Component)]
struct Unseen;

/// Pictures with the world in them until everything was drawn once.
const WARM_UP: u32 = 60;

pub(crate) fn build(app: &mut App) {
    load_shader_library!(app, "gpu/data.wesl");
    load_shader_library!(app, "gpu/bent.wesl");
    load_shader_library!(app, "gpu/air.wesl");
    load_shader_library!(app, "gpu/shade.wesl");
    embedded_asset!(app, "gpu/voxels.wesl");
    embedded_asset!(app, "gpu/upscale.wesl");
    if !app.is_plugin_added::<RenderDiagnosticsPlugin>() {
        app.add_plugins(RenderDiagnosticsPlugin);
    }
    app.add_plugins((MaterialPlugin::<VoxelMaterial>::default(), ExtractComponentPlugin::<VoxelCamera>::default()))
        .add_systems(Startup, set_up)
        .add_systems(PreUpdate, (prepare_camera, read_gpu_time))
        .add_systems(PostUpdate, (place_grids.before(TransformSystems::Propagate), (fit_buffer, warm_up).chain().after(crate::crumbs::fly)));
    let preparing = crate::Preparing(std::sync::Arc::new(u32::MAX.into()));
    app.insert_resource(preparing.clone());
    let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
    render
        .insert_resource(preparing)
        .add_systems(Render, count_waiting.in_set(RenderSystems::Cleanup))
        .init_resource::<Uploads>()
        .add_systems(RenderStartup, set_up_upscale)
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            Render,
            (
                (tremble, lower_resolution).after(RenderSystems::ExtractCommands).before(RenderSystems::PrepareAssets),
                send.in_set(RenderSystems::PrepareResources),
                prepare_upscale.in_set(RenderSystems::Prepare),
            ),
        )
        .add_systems(Core3d, upscale.after(Core3dSystems::MainPass).before(Core3dSystems::EarlyPostProcess));
}

fn count_waiting(cache: Res<PipelineCache>, preparing: Res<crate::Preparing>) {
    preparing.0.store(cache.waiting_pipelines().count() as u32, std::sync::atomic::Ordering::Relaxed);
}

fn set_up(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut materials: ResMut<Assets<VoxelMaterial>>,
) {
    let length = layout::SMALL;
    let data = buffers.add(new_buffer(length));
    let mut material =
        |part| materials.add(VoxelMaterial { data: data.clone(), kind: Kind { part, planet: false } });
    let (world, crumbs) = (material(Part::World), material(Part::Crumbs));
    let triangle = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[-1.0f32, -1.0, 0.0], [3.0, -1.0, 0.0], [-1.0, 3.0, 0.0]],
        )
        .with_inserted_indices(Indices::U32(vec![0, 1, 2]));
    commands.spawn((
        Name::new("voxel world"),
        Mesh3d(meshes.add(triangle)),
        MeshMaterial3d(world.clone()),
        NoFrustumCulling,
    ));
    commands.spawn((
        Name::new("crumbs"),
        CrumbMesh,
        Mesh3d(meshes.add(crumb_mesh())),
        MeshMaterial3d(crumbs.clone()),
        NoFrustumCulling,
    ));
    let (grid, ghost) = (material(Part::Grid), material(Part::Ghost));
    let box_mesh = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    commands.insert_resource(Parts { box_mesh, world, crumbs, grid, ghost, data, length, planet: false });
}

fn new_buffer(length: u32) -> ShaderBuffer {
    ShaderBuffer {
        label: "voxels".into(),
        ..ShaderBuffer::with_size(length as u64 * 4, RenderAssetUsages::RENDER_WORLD)
    }
}

/// Another kind of world can need a longer buffer and other shaders.
fn fit_buffer(
    scene: Res<VoxelScene>,
    mut parts: ResMut<Parts>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut materials: ResMut<Assets<VoxelMaterial>>,
) {
    let (length, planet) = (scene.length(), scene.on_planet());
    if (length, planet) == (parts.length, parts.planet) {
        return;
    }
    if length != parts.length {
        // The old buffer goes when nobody uses it any more.
        parts.data = buffers.add(new_buffer(length));
    }
    (parts.length, parts.planet) = (length, planet);
    for h in [&parts.world, &parts.crumbs, &parts.grid, &parts.ghost] {
        if let Some(mut m) = materials.get_mut(h) {
            m.data = parts.data.clone();
            m.kind.planet = planet;
        }
    }
}

/// The graphics card prepares a shader when it is first used. That stopped the browser version
/// for 0.6 s at the first blast. So crumbs, pieces and preview are all drawn once at the start,
/// so small that nobody sees them. Again when the kind of world changes.
fn warm_up(
    mut commands: Commands,
    scene: Res<VoxelScene>,
    parts: Res<Parts>,
    crumbs: Res<crate::Crumbs>,
    unseen: Query<Entity, With<Unseen>>,
    mut mesh: Query<&mut Visibility, With<CrumbMesh>>,
    mut pictures: Local<u32>,
    mut planet: Local<Option<bool>>,
) {
    if !scene.has_world() {
        return;
    }
    if *planet != Some(parts.planet) {
        (*planet, *pictures) = (Some(parts.planet), 0);
        unseen.iter().for_each(|e| commands.entity(e).despawn());
        for m in [&parts.grid, &parts.ghost] {
            commands.spawn((
                Unseen,
                Mesh3d(parts.box_mesh.clone()),
                MeshMaterial3d(m.clone()),
                NoFrustumCulling,
                Transform::from_scale(Vec3::splat(1e-6)),
            ));
        }
        mesh.iter_mut().for_each(|mut v| *v = Visibility::Inherited);
    }
    if *pictures > WARM_UP {
        return;
    }
    *pictures += 1;
    if *pictures > WARM_UP {
        unseen.iter().for_each(|e| commands.entity(e).despawn());
        if crumbs.count() == 0 {
            mesh.iter_mut().for_each(|mut v| *v = Visibility::Hidden);
        }
    }
}

/// One cube per crumb. The first texture coordinate is the number of the crumb.
fn crumb_mesh() -> Mesh {
    let one = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
    let read = |a: MeshVertexAttribute| one.attribute(a).and_then(|v| v.as_float3()).map(<[_]>::to_vec).unwrap_or_default();
    let (positions, normals) = (read(Mesh::ATTRIBUTE_POSITION), read(Mesh::ATTRIBUTE_NORMAL));
    let indices: Vec<u32> = one.indices().map(|i| i.iter().map(|i| i as u32).collect()).unwrap_or_default();
    let count = layout::MAX_CRUMBS as usize;
    let corners = positions.len();
    let places: Vec<[f32; 2]> = (0..count * corners).map(|i| [(i / corners) as f32, 0.0]).collect();
    let all: Vec<u32> = (0..count).flat_map(|c| indices.iter().map(move |i| i + (c * corners) as u32)).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions.repeat(count))
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals.repeat(count))
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, places)
        .with_inserted_indices(Indices::U32(all))
}

/// The shaders write depth and bright light: the camera needs HDR and no MSAA.
fn prepare_camera(mut commands: Commands, mut cameras: Query<(Entity, &mut Msaa, Has<Hdr>), With<VoxelCamera>>) {
    for (e, mut msaa, hdr) in &mut cameras {
        if *msaa != Msaa::Off {
            *msaa = Msaa::Off;
        }
        if !hdr {
            commands.entity(e).insert(Hdr);
        }
    }
}

/// Keeps one box entity for every moving grid.
fn place_grids(
    mut commands: Commands,
    mut scene: ResMut<VoxelScene>,
    parts: Res<Parts>,
    camera: Query<&Transform, (With<VoxelCamera>, Without<MeshTag>)>,
    mut boxes: Query<(&mut Transform, &mut Visibility, &mut MeshMaterial3d<VoxelMaterial>), With<MeshTag>>,
) {
    if let Some(t) = camera.iter().next() {
        scene.camera = t.translation;
    }
    for e in std::mem::take(&mut scene.gone) {
        commands.entity(e).despawn();
    }
    for (slot, grid) in scene.grids.iter_mut().enumerate() {
        let Some(grid) = grid else { continue };
        let transform = grid.transform();
        let material = if matches!(grid.style, GridStyle::Ghost { .. }) { &parts.ghost } else { &parts.grid };
        let visible = if grid.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
        match grid.entity {
            None => {
                let e = commands.spawn((
                    Mesh3d(parts.box_mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    MeshTag::new(slot as u32),
                    transform,
                    visible,
                ));
                grid.entity = Some(e.id());
            }
            Some(e) => {
                let Ok((mut t, mut v, mut m)) = boxes.get_mut(e) else { continue };
                t.set_if_neq(transform);
                v.set_if_neq(visible);
                if m.0 != *material {
                    m.0 = material.clone();
                }
            }
        }
    }
}

/// Adds up all passes of the last measured picture.
fn read_gpu_time(mut scene: ResMut<VoxelScene>, store: Option<Res<DiagnosticsStore>>) {
    let Some(store) = store else { return };
    let mut sum = 0.0;
    for d in store.iter() {
        // "render/<pass>/elapsed_gpu". Deeper paths are parts of a pass that is counted already.
        let mut parts = d.path().components();
        if parts.next() == Some("render")
            && parts.next().is_some()
            && parts.next() == Some("elapsed_gpu")
            && parts.next().is_none()
        {
            sum += d.value().unwrap_or(0.0);
        }
    }
    scene.gpu_ms = (sum > 0.0).then_some(sum as f32);
}

// ---- in the render world ----

impl SyncComponent<RenderApp> for VoxelCamera {
    type Target = VoxelCamera;
}

impl ExtractComponent<RenderApp> for VoxelCamera {
    type QueryData = &'static VoxelCamera;
    type QueryFilter = With<Camera3d>;
    type Out = VoxelCamera;

    fn extract_component(c: QueryItem<'_, '_, Self::QueryData>) -> Option<VoxelCamera> {
        Some(*c)
    }
}

/// Data on its way. Waits here until Bevy has made the buffer.
#[derive(Resource)]
struct Uploads {
    waiting: Vec<Staging>,
    data: Option<AssetId<ShaderBuffer>>,
    resolution: f32,
    shake: f32,
    time: f32,
}

impl Default for Uploads {
    fn default() -> Self {
        Uploads { waiting: Vec::new(), data: None, resolution: 1.0, shake: 0.0, time: 0.0 }
    }
}

fn extract(mut main: ResMut<MainWorld>, mut up: ResMut<Uploads>) {
    let Some(parts) = main.get_resource::<Parts>() else { return };
    up.data = Some(parts.data.id());
    let Some(mut scene) = main.get_resource_mut::<VoxelScene>() else { return };
    let mut out = Staging::default();
    scene.collect(&mut out);
    if !out.ranges.is_empty() {
        up.waiting.push(out);
    }
    let look = &scene.look;
    (up.resolution, up.shake, up.time) = (look.resolution, look.shake, look.time);
}

fn send(mut up: ResMut<Uploads>, buffers: Res<RenderAssets<GpuShaderBuffer>>, queue: Res<RenderQueue>) {
    let Some(gpu) = up.data.and_then(|id| buffers.get(id)) else { return };
    for s in up.waiting.drain(..) {
        // Meant for the buffer of the world before. The new one gets everything again.
        if s.length as u64 * 4 != gpu.buffer.size() {
            continue;
        }
        for (target, start, count) in s.ranges {
            let words = &s.words[start as usize..(start + count) as usize];
            queue.write_buffer(&gpu.buffer, target as u64 * 4, bytemuck::cast_slice(words));
        }
    }
}

/// Moves the eye a little for all passes alike. The camera of the game itself stays still.
fn tremble(up: Res<Uploads>, mut views: Query<&mut ExtractedView, With<VoxelCamera>>) {
    let k = up.shake.clamp(0.0, 1.0);
    if k <= 0.0 {
        return;
    }
    let wave = |f: f32, p: f32| (up.time * f + p).sin() * 0.6 + (up.time * f * 2.3 + p * 1.7).sin() * 0.4;
    let turn = Quat::from_euler(
        EulerRot::YXZ,
        wave(41.0, 0.3) * 0.006 * k,
        wave(47.0, 1.9) * 0.008 * k,
        wave(37.0, 4.1) * 0.010 * k,
    );
    let step = Vec3::new(wave(43.0, 2.2), wave(53.0, 0.7), 0.0) * 0.035 * k;
    for mut v in &mut views {
        let moved = Transform::from_translation(step).with_rotation(turn);
        v.world_from_view = v.world_from_view * GlobalTransform::from(moved);
    }
}

fn lower_resolution(
    mut commands: Commands,
    up: Res<Uploads>,
    cameras: Query<(Entity, &ExtractedCamera, Has<MainPassResolutionOverride>), With<VoxelCamera>>,
) {
    let share = up.resolution.clamp(0.5, 1.0);
    for (e, camera, has) in &cameras {
        match camera.physical_viewport_size {
            Some(size) if share < 0.995 => {
                let small = (size.as_vec2() * share).round().as_uvec2().max(UVec2::ONE);
                commands.entity(e).insert(MainPassResolutionOverride(small));
            }
            _ if has => {
                commands.entity(e).remove::<MainPassResolutionOverride>();
            }
            _ => {}
        }
    }
}

#[derive(Resource)]
struct UpscalePipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    vertex: FullscreenShader,
    shader: Handle<Shader>,
}

#[derive(Component)]
struct UpscaleView(CachedRenderPipelineId);

fn set_up_upscale(
    mut commands: Commands,
    device: Res<RenderDevice>,
    vertex: Res<FullscreenShader>,
    assets: Res<AssetServer>,
) {
    commands.insert_resource(UpscalePipeline {
        layout: BindGroupLayoutDescriptor::new(
            "voxel_upscale",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                    uniform_buffer::<Vec4>(false),
                ),
            ),
        ),
        sampler: device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        vertex: vertex.clone(),
        shader: load_embedded_asset!(assets.as_ref(), "gpu/upscale.wesl"),
    });
}

impl UpscalePipeline {
    fn describe(&self, format: TextureFormat) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("voxel_upscale".into()),
            layout: vec![self.layout.clone()],
            vertex: self.vertex.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        }
    }
}

fn prepare_upscale(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    pipeline: Res<UpscalePipeline>,
    mut made: Local<Vec<(TextureFormat, CachedRenderPipelineId)>>,
    views: Query<(Entity, &ExtractedView), With<VoxelCamera>>,
) {
    // Made before it is needed, so that a change of the setting does not cost a picture.
    for (e, view) in &views {
        let format = view.target_format;
        let id = match made.iter().find(|m| m.0 == format) {
            Some(m) => m.1,
            None => {
                let id = cache.queue_render_pipeline(pipeline.describe(format));
                made.push((format, id));
                id
            }
        };
        commands.entity(e).insert(UpscaleView(id));
    }
}

fn upscale(
    view: ViewQuery<(&ViewTarget, &UpscaleView, &MainPassResolutionOverride)>,
    pipeline: Res<UpscalePipeline>,
    cache: Res<PipelineCache>,
    queue: Res<RenderQueue>,
    mut uniform: Local<Option<UniformBuffer<Vec4>>>,
    mut ctx: RenderContext,
) {
    let (target, id, drawn) = view.into_inner();
    let Some(ready) = cache.get_render_pipeline(id.0) else { return };
    let full = target.main_texture().size();
    let sizes = drawn.0.as_vec2().extend(1.0 / full.width as f32).extend(1.0 / full.height as f32);
    let uniform = uniform.get_or_insert_with(|| UniformBuffer::from(Vec4::ZERO));
    uniform.set(sizes);
    uniform.write_buffer(ctx.render_device(), &queue);
    let Some(binding) = uniform.binding() else { return };
    let post = target.post_process_write();
    let group = ctx.render_device().create_bind_group(
        "voxel_upscale",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((post.source, &pipeline.sampler, binding)),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("voxel_upscale"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: post.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        })],
        ..default()
    });
    let span = diagnostics.pass_span(&mut pass, "voxel_upscale");
    pass.set_pipeline(ready);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
    span.end(&mut pass);
}
