//! The camera, the tool in the hand, the preview of the builder, and the light of the scene.

use crate::feed::Feed;
use crate::hands::{Hands, Tool};
use crate::juice::Juice;
use crate::models::{Held, Model};
use crate::play::Game;
use crate::settings::Settings;
use crate::{Flow, Page, Part, feed, plan};
use bevy::prelude::*;
use tp_core::{BlockShape, Mat, SupportView, VOXEL_M, VoxelGrid, voxel_center};
use tp_render::{Glow, GridHandle, GridStyle, Look, VoxelScene, Wave};
use tp_sim::{HeartState, Sim};

/// The place and direction that the player sees from. In the window it is also the camera.
#[derive(Component, Default)]
#[require(Transform)]
pub struct Eye;

/// The held tool is drawn small and close, so that it never sticks into a wall. The picture is
/// the same as at arm's length, because size and distance shrink together.
const CLOSE: f32 = 0.36;

/// Colours of the preview, from safe to falling: upper end of the level, colour, alpha.
const BANDS: [(u8, [f32; 3], f32); 4] = [
    (84, [0.30, 0.95, 0.45], 0.30),
    (169, [0.95, 0.88, 0.25], 0.32),
    (254, [1.0, 0.55, 0.15], 0.36),
    (255, [1.0, 0.16, 0.12], 0.48),
];

/// What a preview is made of. The voxels change only when this changes.
#[derive(Clone, PartialEq, Debug)]
struct Ghost {
    lo: IVec3,
    hi: IVec3,
    mask: u64,
    mat: Mat,
    levels: Vec<u8>,
    /// Steps of the last change of the world near it.
    world: u64,
}

#[derive(Resource, Default)]
pub struct View {
    held: Option<(Model, Held, GridHandle)>,
    ghost: Option<Ghost>,
    bands: Vec<(usize, GridHandle)>,
    /// Blocks of the preview that would fall, of all its blocks.
    pub would_fall: (usize, usize),
    support: Option<(SupportView, u32)>,
    pictures: u32,
    title_height: Option<f32>,
}

impl View {
    /// Another world: the numbers of materials can be different.
    pub fn clear(&mut self, scene: &mut VoxelScene) {
        if let Some(h) = self.held.take() {
            scene.remove_grid(h.2);
        }
        self.bands.drain(..).for_each(|b| scene.remove_grid(b.1));
        *self = View::default();
    }

    pub fn shows_preview(&self) -> bool {
        !self.bands.is_empty()
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<View>();
    app.add_systems(Update, (camera, held_tool, preview, light).chain().in_set(Part::Show));
}

fn camera(
    time: Res<Time>,
    game: Option<Res<Game>>,
    feed: Res<Feed>,
    hands: Res<Hands>,
    juice: Res<Juice>,
    settings: Res<Settings>,
    mut view: ResMut<View>,
    mut eyes: Query<(&mut Transform, Option<&mut Projection>), With<Eye>>,
) {
    let Some(game) = game else { return };
    let sim = &game.sim;
    let up = sim.player().down.up();
    let now = time.elapsed_secs();
    let (at, look, roll) = if game.started {
        let eye = feed.eye(game.between());
        // Lying on the ground: lower, and turned to the side.
        let eye = eye - up * juice.fallen * 1.1;
        let s = juice.shake * juice.shake;
        let wave = |f: f32| (now * f).sin();
        let look = hands.look(sim);
        let side = look.cross(up).normalize_or(Vec3::X);
        let look = (look + side * wave(47.0) * s * 0.02 + up * wave(53.0) * s * 0.02).normalize();
        (eye, look, juice.fallen * 0.5 + wave(41.0) * s * 0.015)
    } else {
        let (at, middle) = title_eye(sim, now, &mut view, time.delta_secs());
        (at, (middle - at).normalize(), 0.0)
    };
    for (mut t, projection) in &mut eyes {
        *t = Transform::from_translation(at).looking_to(look, up);
        t.rotate_axis(Dir3::new(look).unwrap_or(Dir3::NEG_Z), roll);
        if let Some(mut p) = projection
            && let Projection::Perspective(now) = &*p
            && (now.fov != settings.view_degrees.to_radians() || now.near != 0.05)
        {
            *p = Projection::Perspective(PerspectiveProjection {
                fov: settings.view_degrees.to_radians(),
                near: 0.05,
                far: 2000.0,
                ..default()
            });
        }
    }
}

/// Behind the title the view circles slowly around the island, above hills and trees.
fn title_eye(sim: &Sim, now: f32, view: &mut View, dt: f32) -> (Vec3, Vec3) {
    let marks = sim.landmarks();
    let down = sim.player().down;
    let (up, [a, b]) = (down.up(), down.sides().map(|s| s.as_vec3()));
    let stone = marks.stones.first().map_or(marks.hearth, |s| voxel_center((s.min + s.max) / 2));
    let middle = marks.hearth.lerp(stone, 0.6) + up * 2.0;
    let far = marks.hearth.distance(stone).clamp(25.0, 90.0) * 0.85;
    let angle = 0.6 + now * 0.035;
    let level = middle + (a * angle.cos() + b * angle.sin()) * far;
    let sky = level + up * 60.0;
    let ground = sim.world().raycast(sim.mats(), sky, -up, 120.0).map_or(0.0, |h| down.height(sky) - h.distance);
    let want = (ground + 5.0).max(down.height(marks.hearth) + 9.0);
    let high = view.title_height.get_or_insert(want);
    *high += (want - *high) * (dt * 0.8).min(1.0);
    (level + up * (*high - down.height(level)), middle)
}

fn held_tool(
    time: Res<Time>,
    flow: Res<Flow>,
    game: Option<Res<Game>>,
    hands: Res<Hands>,
    juice: Res<Juice>,
    eyes: Query<&Transform, With<Eye>>,
    mut view: ResMut<View>,
    mut scene: ResMut<VoxelScene>,
) {
    let Some(game) = game else { return };
    let sim = &game.sim;
    let carries = sim.held().is_some() || sim.held_beast().is_some();
    let want = match hands.tool {
        _ if !game.started || carries || flow.page == Page::Title => None,
        Tool::Hand => Some(Model::Hand),
        Tool::Pick => Some(Model::Pick),
        Tool::Builder => {
            // Seen from the side that the player stands on, like the block in the world.
            Some(Model::Block(hands.material(sim), hands.shape, hands.tip * 4 + hands.quarter))
        }
        Tool::Chisel => Some(Model::Chisel(hands.material(sim))),
        Tool::Jar => hands.jar_name(sim).map(|j| Model::Jar { cold: feed::is_cold(sim, &j) }),
        Tool::Torch => Some(Model::Torch),
        Tool::Bucket => Some(Model::Bucket),
    };
    if view.held.as_ref().map(|h| h.0) != want {
        if let Some(h) = view.held.take() {
            scene.remove_grid(h.2);
        }
        if let Some(model) = want {
            let held = model.build(sim.mats());
            let grid = scene.add_grid(&held.grid, held.voxel_m * CLOSE);
            scene.set_style(grid, GridStyle::InHand);
            view.held = Some((model, held, grid));
        }
    }
    let (Some((model, held, grid)), Some(eye)) = (&view.held, eyes.iter().next()) else { return };
    let (turn, at) = held_pose(*model, held, hands.swing, hands.walked, time.elapsed_secs(), juice.fallen);
    let corner = at - turn * (held.grip * held.voxel_m);
    scene.set_pose(*grid, eye.translation + eye.rotation * (corner * CLOSE), eye.rotation * turn);
}

/// Turn and place of the grip in the space of the eye, with the movement of a blow.
fn held_pose(model: Model, held: &Held, swing: f32, walked: f32, now: f32, fallen: f32) -> (Quat, Vec3) {
    // Fast forward, slow back.
    let u = 1.0 - swing;
    let blow = if swing <= 0.0 { 0.0 } else { (u.powf(0.55) * std::f32::consts::PI).sin() };
    let bob = Vec3::new((walked * 2.1).sin() * 0.014, -(walked * 2.1).cos().abs() * 0.016, 0.0);
    let breath = Vec3::Y * (now * 1.6).sin() * 0.004;
    let (tilt, push) = match model {
        Model::Pick => (-1.05, Vec3::new(-0.10, 0.06, -0.10)),
        Model::Hand => (-0.15, Vec3::new(-0.12, 0.12, -0.28)),
        Model::Block(..) => (-0.35, Vec3::new(-0.08, 0.06, -0.16)),
        Model::Chisel(_) | Model::Torch => (-0.45, Vec3::new(-0.08, 0.06, -0.18)),
        Model::Jar { .. } => (-0.9, Vec3::new(-0.05, 0.16, -0.22)),
        Model::Bucket => (-1.1, Vec3::new(-0.08, 0.04, -0.12)),
    };
    let turn = Quat::from_rotation_x(tilt * blow) * held.turn;
    (turn, held.at + push * blow + bob + breath - Vec3::Y * fallen * 0.5)
}

fn preview(
    flow: Res<Flow>,
    game: Option<Res<Game>>,
    feed: Res<Feed>,
    hands: Res<Hands>,
    mut view: ResMut<View>,
    mut scene: ResMut<VoxelScene>,
) {
    let Some(game) = game else { return };
    let sim = &game.sim;
    let view = &mut *view;
    view.pictures = view.pictures.wrapping_add(1);
    let active = game.started
        && matches!(flow.page, Page::Play | Page::Pause)
        && sim.held().is_none()
        && sim.held_beast().is_none();
    let (eye, look) = (feed.eye(game.between()), hands.look(sim));
    let mat = hands.material(sim);
    let place = match (hands.tool, &hands.stroke, hands.free) {
        _ if !active => None,
        (Tool::Builder, Some(s), _) => Some((s.lo(), s.hi(), hands.shape.mask(s.turn), s.turn)),
        (Tool::Builder, None, Some((v, _))) => {
            let turn = hands.turn(sim, eye, look);
            Some((v >> 2, v >> 2, hands.shape.mask(turn), turn))
        }
        (Tool::Chisel, _, Some((v, _))) => {
            let p = v & 3;
            Some((v >> 2, v >> 2, 1 << tp_core::leaf_bit(p.x, p.y, p.z), 0))
        }
        _ => None,
    };
    let Some((lo, hi, mask, turn)) = place else {
        view.bands.drain(..).for_each(|b| scene.remove_grid(b.1));
        view.ghost = None;
        view.would_fall = (0, 0);
        return;
    };
    // One block is asked again in every picture; a wall when it changes and four times a second.
    let old = view.ghost.as_ref();
    let same = old.is_some_and(|g| (g.lo, g.hi, g.mask, g.mat) == (lo, hi, mask, mat));
    let single = lo == hi;
    if same && !single && view.pictures % 15 != 0 {
        return;
    }
    let levels = if hands.tool == Tool::Chisel {
        vec![0]
    } else if single {
        vec![sim.preview_level(lo, hands.shape, turn, mat)]
    } else {
        plan::levels(sim, lo, hi, hands.shape, turn, mat)
    };
    // What is solid there already is not part of the preview.
    let size = hi - lo + 1;
    let mut world = 0u64;
    for y in 0..size.y {
        for z in 0..size.z {
            for x in 0..size.x {
                world = world.rotate_left(5) ^ sim.world().leaf_solid_mask(sim.mats(), lo + IVec3::new(x, y, z));
            }
        }
    }
    let ghost = Ghost { lo, hi, mask, mat, levels, world };
    if view.ghost.as_ref() == Some(&ghost) {
        return;
    }
    view.would_fall = (ghost.levels.iter().filter(|l| **l == SupportView::NOTHING).count(), ghost.levels.len());
    let grids = band_grids(sim, &ghost);
    // A band that stays keeps its grid, so nothing blinks.
    for (n, g) in grids.into_iter().enumerate() {
        let i = view.bands.iter().position(|b| b.0 == n);
        match (g, i) {
            (Some(g), Some(i)) => scene.update_grid(view.bands[i].1, &g),
            (Some(g), None) => {
                let h = scene.add_grid(&g, VOXEL_M);
                scene.set_style(h, GridStyle::Ghost { color: BANDS[n].1, alpha: BANDS[n].2 });
                view.bands.push((n, h));
            }
            (None, Some(i)) => scene.remove_grid(view.bands.remove(i).1),
            (None, None) => {}
        }
    }
    for b in &view.bands {
        scene.set_pose(b.1, tp_core::voxel_corner(lo * 4), Quat::IDENTITY);
    }
    view.ghost = Some(ghost);
}

/// The voxels of the preview, one grid per colour.
fn band_grids(sim: &Sim, g: &Ghost) -> [Option<VoxelGrid>; 4] {
    let size = g.hi - g.lo + 1;
    let mut out: [Option<VoxelGrid>; 4] = Default::default();
    let mut i = 0;
    for y in 0..size.y {
        for z in 0..size.z {
            for x in 0..size.x {
                let leaf = IVec3::new(x, y, z);
                let band = BANDS.iter().position(|b| g.levels[i] <= b.0).unwrap_or(3);
                i += 1;
                let new = g.mask & !sim.world().leaf_solid_mask(sim.mats(), g.lo + leaf);
                if new == 0 {
                    continue;
                }
                let grid = out[band].get_or_insert_with(|| VoxelGrid::for_voxels(size * 4));
                for b in (0..64).filter(|b| new >> b & 1 == 1) {
                    grid.set(leaf * 4 + IVec3::new(b & 3, b >> 4, b >> 2 & 3), g.mat);
                }
            }
        }
    }
    out
}

/// All glowing things: at most 64, the drawing takes the nearest 16.
fn glows(sim: &Sim, feed: &Feed, eye: Vec3) -> Vec<Glow> {
    let mut all = Vec::new();
    // One light for every 2 m of fire.
    let mut fires: Vec<IVec3> = sim.burning().iter().map(|v| *v >> 3).collect();
    fires.sort_unstable_by_key(|v| v.to_array());
    fires.dedup();
    all.extend(fires.iter().map(|f| Glow { at: voxel_center(*f * 8 + 4), color: [1.0, 0.45, 0.12], radius: 7.0 }));
    for id in sim.bodies().ids() {
        if let Some(v) = sim.bodies().piece(id).and_then(|p| p.burning.first()) {
            let (pos, rot) = sim.bodies().pose(id);
            all.push(Glow { at: pos + rot * voxel_center(*v), color: [1.0, 0.45, 0.12], radius: 7.0 });
        }
    }
    all.extend(
        feed.lamps()
            .filter(|l| l.at.distance(eye) < 70.0)
            .map(|l| Glow { at: l.at, color: l.color, radius: 6.0 }),
    );
    // The nearest first, counted from the edge of their light.
    all.sort_by(|a, b| (a.at.distance(eye) - a.radius).total_cmp(&(b.at.distance(eye) - b.radius)));
    all.truncate(13);
    all
}

fn light(
    time: Res<Time>,
    flow: Res<Flow>,
    game: Option<Res<Game>>,
    feed: Res<Feed>,
    hands: Res<Hands>,
    juice: Res<Juice>,
    settings: Res<Settings>,
    eyes: Query<&Transform, With<Eye>>,
    mut view: ResMut<View>,
    mut scene: ResMut<VoxelScene>,
) {
    let (Some(game), Some(eye)) = (game, eyes.iter().next()) else { return };
    let sim = &game.sim;
    let at = eye.translation;
    let now = time.elapsed_secs();
    let mut look = scene_look(sim, &feed, at, now);
    look.glows.extend(juice.flashes().take(2));
    if game.started && hands.tool == Tool::Torch && flow.page != Page::Title {
        let flicker = 0.85 + 0.1 * (now * 11.0).sin() + 0.05 * (now * 23.0).sin();
        let hand = at + eye.rotation * Vec3::new(0.35, 0.0, -0.5);
        look.glows.push(Glow { at: hand, color: [1.0 * flicker, 0.62 * flicker, 0.3 * flicker], radius: 9.0 });
    }
    look.support = if hands.safety_view && flow.page == Page::Play {
        // Four times per second: it looks at 32,768 blocks.
        let old = view.support.take().filter(|s| view.pictures.wrapping_sub(s.1) < 15);
        let (s, when) = old.unwrap_or_else(|| (sim.support_view(at), view.pictures));
        view.support = Some((s.clone(), when));
        Some(s)
    } else {
        view.support = None;
        None
    };
    look.shake = juice.shake.min(1.0);
    look.resolution = settings.resolution;
    scene.set_look(look);
}

/// Sea, wave and lights of a world, without the things of the player.
pub fn scene_look(sim: &Sim, feed: &Feed, eye: Vec3, now: f32) -> Look {
    let mut glows = glows(sim, feed, eye);
    if let Some(at) = sim.heart_place() {
        let awake = matches!(sim.goal().heart, HeartState::Awake { .. });
        let beat = 1.0 + 0.18 * (now * if awake { 4.2 } else { 1.5 }).sin();
        let radius = if awake { 11.0 } else { 6.0 };
        glows.push(Glow { at, color: [1.0 * beat, 0.42 * beat, 0.2 * beat], radius });
    }
    Look {
        sea_height: Some(sim.world().info().sea_level as f32 * VOXEL_M).filter(|y| *y > 0.0),
        time: now,
        wave: sim.wave().map(|(center, radius)| Wave { center, radius }),
        glows,
        ..Look::default()
    }
}

/// Where a point of the world is on the screen, from (0, 0) at the top left to (1, 1), and
/// whether it lies in front of the eye.
pub fn on_screen(eye: &Transform, degrees: f32, aspect: f32, p: Vec3) -> (Vec2, bool) {
    let v = eye.rotation.inverse() * (p - eye.translation);
    let depth = (-v.z).abs().max(1e-3);
    let scale = 1.0 / (degrees.to_radians() * 0.5).tan();
    let ndc = Vec2::new(v.x * scale / aspect, v.y * scale) / depth;
    (Vec2::new(0.5 + ndc.x * 0.5, 0.5 - ndc.y * 0.5), v.z < 0.0)
}

/// For the icons: every shape in the same turn.
pub fn shape_icon(shape: BlockShape, m: Mat) -> VoxelGrid {
    crate::models::shaped(shape, if shape == BlockShape::Quarter { 0 } else { 2 }, m)
}
