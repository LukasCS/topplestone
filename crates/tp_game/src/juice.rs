//! Turns events into things to see, hear and feel: crumbs, dust, shaking, light, words.

use crate::play::Game;
use crate::sounds::{Cues, stuff};
use crate::{Flow, Page, Part, feed::Feed, hands::Hands};
use bevy::prelude::*;
use tp_core::{BodyId, Cause, Mat, VOXEL_M, VoxelGrid, hash01, voxel_at, voxel_center};
use tp_render::{Burst, CrumbKind, Crumbs, Glow, GridHandle, GridStyle, VoxelScene};
use tp_sim::{Event, Sim};
use tp_sound::Sound;

/// Seconds that a line of text stays.
pub const SAY_SECONDS: f32 = 6.0;
const SAY_MOST: usize = 5;
const SQUASH_SECONDS: f32 = 0.16;

struct Flash {
    light: Glow,
    left: f32,
    of: f32,
}

/// A copy of a placed block that is a little too large at first and settles into its place.
struct Squash {
    grid: GridHandle,
    age: f32,
}

/// The large words in the middle of the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Banner {
    pub title: String,
    pub text: String,
    pub left: f32,
}

#[derive(Resource, Default)]
pub struct Juice {
    /// 0 to 1, fades by itself.
    pub shake: f32,
    /// 0 to 1: how far the player lies on the ground.
    pub fallen: f32,
    flashes: Vec<Flash>,
    squash: Vec<Squash>,
    /// Texts with the seconds they have left, oldest first.
    pub said: Vec<(String, f32)>,
    pub banner: Banner,
    made: i32,
    stepped: f32,
}

impl Juice {
    /// Shows a line of text. The same line again only stays longer.
    pub fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.said.retain(|s| s.0 != text);
        self.said.push((text, SAY_SECONDS));
        let extra = self.said.len().saturating_sub(SAY_MOST);
        self.said.drain(..extra);
    }

    pub fn flashes(&self) -> impl Iterator<Item = Glow> + '_ {
        self.flashes.iter().map(|f| {
            let s = (f.left / f.of).clamp(0.0, 1.0);
            Glow { color: f.light.color.map(|c| c * s * s), ..f.light }
        })
    }

    fn flash(&mut self, at: Vec3, color: [f32; 3], radius: f32, seconds: f32) {
        self.flashes.push(Flash { light: Glow { at, color, radius }, left: seconds, of: seconds });
    }

    fn random(&mut self) -> f32 {
        self.made = self.made.wrapping_add(1);
        hash01(17, 1, IVec3::new(self.made, 0, 0), 3)
    }

    /// Another world: nothing of the old one stays.
    pub fn clear(&mut self, scene: &mut VoxelScene) {
        for s in self.squash.drain(..) {
            scene.remove_grid(s.grid);
        }
        *self = Juice::default();
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Juice>();
    app.add_systems(Update, (react, fade).chain().in_set(Part::Show));
}

/// How strongly something at this distance is felt.
fn felt(at: Vec3, eye: Vec3, metres: f32) -> f32 {
    (1.0 - at.distance(eye) / metres).max(0.0)
}

#[allow(clippy::too_many_arguments)]
fn react(
    flow: Res<Flow>,
    time: Res<Time>,
    game: Option<Res<Game>>,
    feed: Res<Feed>,
    mut hands: ResMut<Hands>,
    mut juice: ResMut<Juice>,
    mut cues: ResMut<Cues>,
    mut crumbs: ResMut<Crumbs>,
    mut scene: ResMut<VoxelScene>,
) {
    let Some(game) = game else { return };
    let (sim, j, cues) = (&game.sim, &mut *juice, &mut *cues);
    let eye = feed.eye(game.between());
    cues.ear = eye;
    // Behind the title only pictures, no words and sounds.
    let title = !game.started;
    let color = |m: Mat| sim.mats().get(m).color_a;
    let up = sim.player().down.up();
    let mut burst = |kind, at, radius, color, count: f32, speed| {
        crumbs.burst(Burst { kind, at, radius, color, count: count.max(1.0) as u32, speed });
    };

    for e in game.events.iter() {
        match e {
            Event::Message(text) if !title => j.say(text.clone()),
            Event::Broke { at, mat, voxels } => {
                let n = (*voxels as f32).sqrt();
                burst(CrumbKind::Chips, *at, 0.12 * n.min(8.0), color(*mat), (n * 4.0).min(60.0), 2.6);
                if *voxels > 12 {
                    burst(CrumbKind::Dust, *at, 0.15 * n.min(10.0), color(*mat), (n * 0.6).min(14.0), 0.9);
                }
                if !title {
                    cues.play_at(Sound::Hit(stuff(sim, *mat)), 0.55, *at, 12.0);
                }
            }
            Event::Placed { at, mat, voxels } => {
                cues.play_at(Sound::Place(stuff(sim, *mat)), 0.6, *at, 12.0);
                let n = (*voxels as f32 / 16.0).clamp(1.0, 24.0);
                burst(CrumbKind::Dust, *at, 0.4, [210, 200, 185], n * 1.5, 0.8);
                squash(j, sim, &mut scene, *at, *mat, *voxels);
            }
            Event::Loose { at, mat, voxels, cause } => {
                let n = (*voxels as f32).cbrt();
                burst(CrumbKind::Dust, *at, 0.1 * n, color(*mat), (n * 1.2).min(40.0), 1.0);
                burst(CrumbKind::Chips, *at, 0.1 * n, color(*mat), (n * 2.0).min(60.0), 1.5);
                if *voxels >= 32 && !matches!(cause, Cause::Blast) && !title {
                    let gain = (0.25 + *voxels as f32 / 6000.0).min(1.0);
                    cues.play_at(Sound::Crack(stuff(sim, *mat)), gain, *at, 18.0 + n);
                }
            }
            Event::Hit { at, mat, energy } => {
                if *energy <= 0.0 {
                    if !title {
                        cues.play_at(Sound::Hit(stuff(sim, *mat)), 0.35, *at, 10.0);
                    }
                    let metal = sim.mats().get(*mat).sound == "metal";
                    let kind = if metal { CrumbKind::Spark } else { CrumbKind::Chips };
                    burst(kind, *at, 0.1, color(*mat), 4.0, 2.0);
                    continue;
                }
                let force = (energy / 40_000.0).cbrt().min(3.0);
                burst(CrumbKind::Dust, *at, 0.3 + force * 0.5, color(*mat), 3.0 + force * 8.0, 1.5);
                if !title {
                    cues.play_at(Sound::Thud(stuff(sim, *mat)), (0.15 + force * 0.4).min(1.0), *at, 10.0 + force * 12.0);
                }
                j.shake = j.shake.max(0.35 * force.min(1.6) * felt(*at, eye, 45.0));
            }
            Event::Landed { at, mat, voxels } => {
                let n = (*voxels as f32).cbrt();
                burst(CrumbKind::Dust, *at, 0.14 * n, color(*mat), (n * 3.0).min(120.0), 0.4 + n * 0.05);
                if *voxels > 64 && !title {
                    cues.play_at(Sound::Thud(stuff(sim, *mat)), (n / 28.0).min(0.8), *at, 8.0 + n);
                }
                j.shake = j.shake.max((n / 40.0).min(0.7) * felt(*at, eye, 50.0));
            }
            Event::Blast { at, radius, cold: true } => {
                burst(CrumbKind::Dust, *at, radius * 0.7, [225, 240, 250], 90.0, 4.0);
                burst(CrumbKind::Chips, *at, radius * 0.4, [185, 220, 245], 60.0, 6.0);
                j.flash(*at, [1.6, 3.0, 5.0], radius * 5.0, 0.5);
                cues.play_at(Sound::Hit(tp_sound::Stuff::Glass), 1.0, *at, 30.0);
                cues.play_at(Sound::Splash, 0.6, *at, 20.0);
            }
            Event::Blast { at, radius, .. } => {
                burst(CrumbKind::Flame, *at, radius * 0.4, [255, 170, 60], 40.0, 7.0);
                burst(CrumbKind::Spark, *at, radius * 0.3, [255, 220, 130], 50.0, 12.0);
                burst(CrumbKind::Smoke, *at, radius * 0.7, [105, 100, 96], 30.0, 2.6);
                burst(CrumbKind::Dust, *at, *radius, [150, 135, 115], 60.0, 5.0);
                j.flash(*at, [6.0, 3.6, 1.6], radius * 6.0, 0.35);
                cues.play_at(Sound::Blast, 1.0, *at, 40.0);
                j.shake = j.shake.max(1.1 * felt(*at, eye, 40.0));
            }
            Event::FireStarted { at } => {
                burst(CrumbKind::Flame, *at, 0.25, [255, 160, 60], 10.0, 1.5);
                cues.play_at(Sound::Hit(tp_sound::Stuff::Soft), 0.3, *at, 10.0);
            }
            Event::Splash { at } => {
                burst(CrumbKind::Drops, *at + up * 0.3, 0.35, [150, 205, 235], 40.0, 3.4);
                cues.play_at(Sound::Splash, 0.6, *at, 12.0);
            }
            Event::HeartAwake { at } => {
                burst(CrumbKind::Spark, *at, 0.5, [255, 150, 90], 120.0, 7.0);
                j.flash(*at, [5.0, 1.8, 0.8], 30.0, 1.5);
                cues.play(Sound::Chord, 0.5);
                j.banner = Banner {
                    title: "The Heart is awake".into(),
                    text: "Find it in the rubble and carry it to the Hearth.".into(),
                    left: 6.0,
                };
            }
            Event::HeartHit { at } => {
                burst(CrumbKind::Spark, *at, 0.3, [255, 140, 90], 24.0, 3.5);
                j.flash(*at, [4.0, 1.4, 0.7], 12.0, 0.5);
                cues.play_at(Sound::HeartPing, 0.8, *at, 25.0);
            }
            Event::QuakeStart => {
                cues.play_at(Sound::Bell, 1.0, sim.landmarks().bell, 60.0);
                j.banner = Banner {
                    title: "The ground shakes".into(),
                    text: "Your tower has to hold the Heart for 20 seconds.".into(),
                    left: 4.0,
                };
            }
            Event::QuakeEnd { held: false } => j.say("The ground is quiet again. No Heart was high enough."),
            Event::HeartRaised { height, toppled, .. } => {
                cues.play(Sound::Chord, 1.0);
                if let Some(at) = sim.heart_place() {
                    burst(CrumbKind::Spark, at, 0.6, [255, 200, 120], 200.0, 9.0);
                    j.flash(at, [6.0, 3.0, 1.2], 60.0, 3.0);
                }
                let s = game.seconds() as u32;
                j.banner = Banner {
                    title: "The land wakes".into(),
                    text: format!(
                        "Your tower: {height:.1} m    Time: {}:{:02}    Voxels toppled: {toppled}\nKeep building. A higher tower beats this one.",
                        s / 60,
                        s % 60
                    ),
                    left: 14.0,
                };
            }
            Event::Used { fixture, .. } => {
                if let Some(cell) = sim.fixtures().get(*fixture as usize).and_then(|f| f.cells().first()) {
                    cues.play_at(Sound::Creak, 0.6, voxel_center(cell.0), 14.0);
                }
            }
            Event::Got { items } => {
                let names: Vec<&str> =
                    items.iter().map(|i| sim.packs().item(i).map_or(i.as_str(), |d| d.name.as_str())).collect();
                j.say(format!("You found: {}. Take tool 5 and press F to choose it.", names.join(", ")));
                cues.play(Sound::Place(tp_sound::Stuff::Glass), 0.6);
            }
            Event::Bonk { .. } => {
                cues.play(Sound::Bonk, 0.9);
                j.shake = j.shake.max(0.7);
            }
            _ => {}
        }
    }

    // ---- things that go on ----
    let dt = time.delta_secs();
    let playing = flow.page == Page::Play || title;
    if playing {
        flames(sim, eye, j, &mut burst, dt);
    }
    let p = sim.player();
    let pace = (p.vel - up * p.vel.dot(up)).length();
    if flow.page == Page::Play && p.on_ground && !p.flying && pace > 0.5 {
        hands.walked += pace * dt;
        // One step for every 1.6 m, longer steps when running.
        let step = if pace > 5.5 { 2.3 } else { 1.6 };
        j.stepped += pace * dt;
        if j.stepped > step {
            j.stepped = 0.0;
            let ground = sim.world().get(voxel_at(p.pos - up * 0.1));
            if !ground.is_air() {
                cues.play(Sound::Step(stuff(sim, ground)), 0.16);
            }
        }
    }
}

/// Fire on the ground and on falling pieces.
fn flames(
    sim: &Sim,
    eye: Vec3,
    j: &mut Juice,
    burst: &mut impl FnMut(CrumbKind, Vec3, f32, [u8; 3], f32, f32),
    dt: f32,
) {
    // Some licks per burning voxel and second, at most 900 per second in all.
    let mut lick = |j: &mut Juice, all: usize, at: &dyn Fn(usize) -> Vec3| {
        let mut wish = (all as f32 * 5.0).min(900.0) * dt + j.random();
        while wish >= 1.0 {
            wish -= 1.0;
            let p = at((j.random() * all as f32) as usize % all);
            if p.distance(eye) > 90.0 {
                continue;
            }
            burst(CrumbKind::Flame, p, 0.16, [255, 160, 60], 1.0, 1.0);
            if j.random() < 0.05 {
                burst(CrumbKind::Smoke, p, 0.3, [120, 116, 114], 1.0, 0.9);
            }
        }
    };
    let burning = sim.burning();
    if !burning.is_empty() {
        lick(j, burning.len(), &|i| voxel_center(burning[i]));
    }
    let ids: Vec<BodyId> = sim.bodies().ids().collect();
    for id in ids {
        let Some(piece) = sim.bodies().piece(id).filter(|p| !p.burning.is_empty()) else { continue };
        let (pos, rot) = sim.bodies().pose(id);
        lick(j, piece.burning.len(), &|i| pos + rot * voxel_center(piece.burning[i]));
    }
}

/// Only for one block: a wall of 1,000 blocks that wobbles would look like jelly.
fn squash(j: &mut Juice, sim: &Sim, scene: &mut VoxelScene, at: Vec3, mat: Mat, voxels: u32) {
    if voxels > 64 || j.squash.len() > 8 {
        return;
    }
    let corner = (voxel_at(at) >> 2) * 4;
    let mut g = VoxelGrid::for_voxels(IVec3::splat(4));
    for b in 0..64 {
        let v = IVec3::new(b & 3, b >> 4, b >> 2 & 3);
        if sim.world().get(corner + v) == mat {
            g.set(v, mat);
        }
    }
    if g.solid_count() == 0 {
        return;
    }
    let grid = scene.add_grid(&g, VOXEL_M);
    scene.set_pose(grid, tp_core::voxel_corner(corner), Quat::IDENTITY);
    scene.set_style(grid, GridStyle::InHand);
    scene.set_stretch(grid, Vec3::splat(1.1));
    j.squash.push(Squash { grid, age: 0.0 });
}

fn fade(
    time: Res<Time>,
    flow: Res<Flow>,
    game: Option<Res<Game>>,
    mut juice: ResMut<Juice>,
    mut scene: ResMut<VoxelScene>,
) {
    if flow.page == Page::Pause {
        return;
    }
    let (dt, j) = (time.delta_secs(), &mut *juice);
    j.shake = (j.shake - dt * 1.6).max(0.0);
    if let Some(game) = &game {
        if let Some(left) = game.sim.goal().quake_left {
            j.shake = j.shake.max(0.28 * (left * 0.7).min(1.0));
        }
        let want = game.sim.knocked_down() as i32 as f32;
        j.fallen += (want - j.fallen) * (dt * 9.0).min(1.0);
    }
    j.flashes.iter_mut().for_each(|f| f.left -= dt);
    j.flashes.retain(|f| f.left > 0.0);
    j.said.iter_mut().for_each(|s| s.1 -= dt);
    j.said.retain(|s| s.1 > 0.0);
    j.banner.left = (j.banner.left - dt).max(0.0);
    j.squash.retain_mut(|s| {
        s.age += dt;
        let x = s.age / SQUASH_SECONDS;
        if x >= 1.0 {
            scene.remove_grid(s.grid);
            return false;
        }
        // Wide and flat first, then tall and thin, then still.
        let wave = (x * std::f32::consts::TAU).cos() * (1.0 - x) * 0.09;
        scene.set_stretch(s.grid, Vec3::new(1.012 + wave, 1.012 - wave * 0.8, 1.012 + wave));
        true
    });
}
