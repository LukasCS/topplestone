//! Pictures without a window: `tp_game --shot <name> <file.png> [seed] [full] [2560x1440]`.
//!
//! The names of `tp_sim::scenes` show the world as in design chapter 18. The names that begin
//! with `ui_` show a screen of the game. `all` and `ui_all` write every one into a folder.
//! With `full` the island is as large as in the desktop game.
//! A picture that is empty, or whose colours do not fit the world, is an error.

use crate::feed::Feed;
use crate::play::Game;
use crate::settings::Settings;
use crate::{Flow, GamePlugin, Page, Part, fingers, view};
use bevy::prelude::*;
use std::path::{Path, PathBuf};
use tp_core::{BlockShape, voxel_at, voxel_center};
use tp_render::shot::{Picture, Shot, Studio};
use tp_render::{Burst, CrumbKind, Crumbs, VoxelCamera};
use tp_sim::scenes::Scene;
use tp_sim::{Command, PackSet, Sim, SimConfig, WorldSize};

const SEED: u64 = 1;

pub const SCREENS: [&str; 15] = [
    "ui_title", "ui_play", "ui_build", "ui_falls", "ui_drag", "ui_safety", "ui_pick", "ui_pause", "ui_options",
    "ui_help", "ui_blast", "ui_goal", "ui_carry", "ui_fire", "ui_numbers",
];

/// Handles the arguments that need no window. Returns the exit code, or `None` to play.
pub fn tools_without_window(args: &[String]) -> Option<i32> {
    let at = args.iter().position(|a| a == "--shot")?;
    let (Some(name), Some(file)) = (args.get(at + 1), args.get(at + 2)) else {
        let names: Vec<&str> = Scene::ALL.iter().map(|s| s.name()).chain(SCREENS).collect();
        eprintln!("--shot <name> <file.png> [seed] [full] [2560x1440]\nnames: all, ui_all, {}", names.join(", "));
        return Some(2);
    };
    let (mut seed, mut size, mut pixels) = (SEED, WorldSize::Small, UVec2::new(1280, 720));
    for word in &args[at + 3..] {
        if let Ok(n) = word.parse() {
            seed = n;
        } else if let Some((w, h)) = word.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) {
            pixels = UVec2::new(w, h);
        } else if word == "full" {
            size = WorldSize::here();
        } else {
            eprintln!("{word}: not a seed, not \"full\" and not a size like 2560x1440");
            return Some(2);
        }
    }
    let file = PathBuf::from(file);
    let list: Vec<(String, PathBuf)> = match name.as_str() {
        "all" => Scene::ALL.iter().map(|s| (s.name().into(), file.join(format!("{}.png", s.name())))).collect(),
        "ui_all" => SCREENS.iter().map(|s| (s.to_string(), file.join(format!("{s}.png")))).collect(),
        one => vec![(one.to_string(), file)],
    };
    let mut studio = None;
    let mut errors = 0;
    for (name, file) in list {
        let done = if let Some(scene) = Scene::find(&name) {
            let studio = studio.get_or_insert_with(|| Studio::new(|_| {}));
            scene_picture(studio, scene, seed, size, pixels, &file)
        } else if SCREENS.contains(&name.as_str()) {
            screen_picture(&name, seed, size, pixels, &file)
        } else {
            Err("no such picture".to_string())
        };
        match done {
            Ok(words) => println!("{name}: {} {words}", file.display()),
            Err(e) => {
                eprintln!("{name}: {e}");
                errors += 1;
            }
        }
    }
    Some(if errors > 0 { 1 } else { 0 })
}

fn time_words(p: &Picture) -> String {
    p.report.gpu_ms.map_or("graphics card: time unknown".into(), |ms| format!("graphics card: {ms:.2} ms"))
}

fn scene_picture(
    studio: &mut Studio,
    scene: Scene,
    seed: u64,
    size: WorldSize,
    pixels: UVec2,
    file: &Path,
) -> Result<String, String> {
    let cfg = SimConfig { seed, size, ..SimConfig::default() };
    let (r, mut eye, look_at) = scene.prepare(cfg, PackSet::builtin());
    let sim = &r.sim;
    let up = r.up();
    for _ in 0..60 {
        if sim.world().get(voxel_at(eye)).is_air() {
            break;
        }
        eye += up * 0.5;
    }
    // The same path as in the game: the feed fills the scene.
    let mut feed = Feed::default();
    feed.reset(sim, &mut studio.scene());
    feed.pose(0.0, &mut studio.scene());
    studio.scene().set_look(view::scene_look(sim, &feed, eye, sim.steps() as f32 / 60.0));
    let mut flames: Vec<Vec3> = sim.burning().iter().step_by(12).map(|v| voxel_center(*v)).collect();
    flames.truncate(400);
    let shot = Shot { eye, look_at, warm_up: 50, width: pixels.x, height: pixels.y, ..Shot::default() };
    let picture = studio.draw(&shot, |w| {
        let mut c = w.resource_mut::<Crumbs>();
        for &at in &flames {
            c.burst(Burst { kind: CrumbKind::Flame, at, radius: 0.3, color: [255, 160, 60], count: 1, speed: 1.5 });
        }
    });
    feed.clear(&mut studio.scene());
    let picture = picture?;
    picture.save(file)?;
    let seen = check(&picture, sim, &shot)?;
    Ok(format!("{}, {seen}", time_words(&picture)))
}

/// Compares points of the picture with what the simulation says is there.
pub fn check(p: &Picture, sim: &Sim, shot: &Shot) -> Result<String, String> {
    if p.report.flat {
        return Err("the picture has one single colour".into());
    }
    let up = sim.player().down.up();
    let eye = Transform::from_translation(shot.eye).looking_at(shot.look_at, up);
    let half = (shot.view_degrees.to_radians() * 0.5).tan();
    let aspect = p.width as f32 / p.height as f32;
    let (mut sky, mut land) = ((0, 0), (0, 0));
    for j in 0..18 {
        for i in 0..32 {
            let at = Vec2::new((i as f32 + 0.5) / 32.0, (j as f32 + 0.5) / 18.0);
            let ndc = Vec2::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
            let dir = eye.rotation * Vec3::new(ndc.x * half * aspect, ndc.y * half, -1.0).normalize();
            // Average of a few pixels: materials are speckled.
            let (x, y) = ((at.x * p.width as f32) as u32, (at.y * p.height as f32) as u32);
            let mut c = Vec3::ZERO;
            for d in 0..25 {
                c += Vec3::from(p.pixel(x + d % 5 * 2, y + d / 5 * 2).map(|c| c as f32 / 255.0)) / 25.0;
            }
            let t = sim.mats();
            let first = sim.world().raycast_where(shot.eye, dir, 300.0, |m| !m.is_air());
            let hit = sim.aim_from(shot.eye, dir, 300.0);
            match (first, hit) {
                (None, None) if dir.dot(up) > 0.05 => {
                    sky.1 += 1;
                    sky.0 += (c.z >= c.x * 0.95 && c.max_element() > 0.35) as i32;
                }
                (Some(first), Some(a)) if first.voxel == a.hit.voxel && a.hit.distance < 60.0 => {
                    let d = t.get(a.hit.mat);
                    let want = (Vec3::from(d.color_a.map(|c| c as f32)) + Vec3::from(d.color_b.map(|c| c as f32))) / 510.0;
                    land.1 += 1;
                    land.0 += (c.normalize_or_zero().dot(want.normalize_or_zero()) > 0.95) as i32;
                }
                _ => {}
            }
        }
    }
    let words = format!("sky {}/{}, land {}/{} as expected", sky.0, sky.1, land.0, land.1);
    let good = |(right, all): (i32, i32), least: f32| all < 12 || right as f32 >= all as f32 * least;
    if !good(sky, 0.8) || !good(land, 0.6) || sky.1 + land.1 < 60 {
        return Err(format!("wrong colours: {words}"));
    }
    Ok(words)
}

/// A game that draws into memory.
pub fn game_studio(seed: u64, size: WorldSize) -> Studio {
    Studio::new(|app| {
        app.add_plugins(GamePlugin { seed: Some(seed), size: Some(size), places: None })
            .add_systems(Startup, |mut c: Commands| {
                c.spawn(view::Eye);
            })
            .add_systems(
                Update,
                (|eye: Query<&Transform, (With<view::Eye>, Without<VoxelCamera>)>,
                  settings: Res<Settings>,
                  mut cameras: Query<(&mut Transform, &mut Projection), With<VoxelCamera>>| {
                    let Ok(eye) = eye.single() else { return };
                    for (mut t, mut p) in &mut cameras {
                        *t = *eye;
                        if let Projection::Perspective(p) = &mut *p {
                            p.fov = settings.view_degrees.to_radians();
                        }
                    }
                })
                .after(Part::Show),
            );
        app.insert_resource(UiScale(0.8));
    })
}

struct Script {
    studio: Studio,
}

impl Script {
    fn turns(&mut self, n: u32) {
        (0..n).for_each(|_| self.studio.update());
    }

    fn tap(&mut self, k: KeyCode) {
        fingers::key(self.studio.world(), k, true);
        self.turns(1);
        fingers::key(self.studio.world(), k, false);
        self.turns(1);
    }

    fn press(&mut self, b: MouseButton, down: bool) {
        fingers::button(self.studio.world(), b, down);
        self.turns(1);
    }

    fn sim<T>(&mut self, f: impl FnOnce(&Sim) -> T) -> T {
        f(&self.studio.world().resource::<Game>().sim)
    }

    fn send(&mut self, c: Command) {
        self.studio.world().resource_mut::<Game>().send(c);
        self.turns(1);
    }

    /// Stands somewhere, flying, and looks at a point.
    fn stand(&mut self, feet: Vec3, look: Vec3) {
        self.studio.world().resource_mut::<crate::hands::Hands>().flying = true;
        self.send(Command::Teleport { feet });
        self.turns(3);
        fingers::look_at(self.studio.world(), look);
        self.turns(2);
    }
}

fn screen_picture(name: &str, seed: u64, size: WorldSize, pixels: UVec2, file: &Path) -> Result<String, String> {
    let mut s = Script { studio: game_studio(seed, size) };
    s.turns(5);
    if s.studio.world().get_resource::<Game>().is_none() {
        return Err("the island was not made".into());
    }
    let marks = s.sim(|s| s.landmarks().clone());
    let up = s.sim(|s| s.player().down.up());
    let screen = &name[3..];
    if screen != "title" {
        fingers::start(s.studio.world());
        s.turns(30);
    }
    let shot = Shot { view_degrees: 80.0, warm_up: 40, width: pixels.x, height: pixels.y, ..Shot::default() };
    s.studio.world().resource_mut::<UiScale>().0 = pixels.y as f32 / 900.0;
    if screen != "play" {
        s.studio.world().resource_mut::<crate::juice::Juice>().banner = Default::default();
    }
    // A free place for building beside the hearth.
    let floor = marks.hearth;
    let stand = floor + Vec3::X * -9.0 + up * 0.2;
    match screen {
        "build" => {
            s.stand(stand, floor + Vec3::X * -4.0);
            s.tap(KeyCode::Digit3);
            s.studio.world().resource_mut::<crate::hands::Hands>().shape = BlockShape::Step;
        }
        "falls" | "safety" => {
            let brick = s.sim(|s| s.mats().find("core:brick")).unwrap_or(tp_core::Mat::RUBBLE);
            let foot = voxel_at(floor + Vec3::X * -4.0 + up * 0.1) / 4;
            let fill = |a: IVec3, b: IVec3| Command::Fill {
                min: foot + a,
                max: foot + b,
                shape: BlockShape::Cube,
                turn: 0,
                mat: brick,
            };
            s.send(fill(IVec3::ZERO, IVec3::new(0, 4, 0)));
            s.turns(10);
            s.send(fill(IVec3::new(0, 4, 1), IVec3::new(0, 4, 5)));
            s.turns(10);
            let end = voxel_center(foot * 4) + Vec3::new(0.0, 4.0, 5.4);
            s.stand(end + Vec3::new(-5.0, -1.0, 2.0), end - Vec3::Y * 0.1 + Vec3::Z * 0.05);
            s.tap(KeyCode::Digit3);
            if screen == "safety" {
                fingers::key(s.studio.world(), KeyCode::KeyV, true);
            }
        }
        "drag" => {
            s.stand(stand + up * 1.5, floor + Vec3::X * -3.0);
            s.tap(KeyCode::Digit3);
            fingers::key(s.studio.world(), KeyCode::ShiftLeft, true);
            s.press(MouseButton::Right, true);
            // From the floor to the wall that faces the player.
            s.tap(KeyCode::KeyR);
            s.tap(KeyCode::KeyR);
            let far = floor + Vec3::X * -2.5 + up * 3.4 + Vec3::Z * 6.0;
            fingers::look_at(s.studio.world(), far);
        }
        "pick" => {
            s.tap(KeyCode::Digit3);
            s.tap(KeyCode::Tab);
        }
        "numbers" => s.tap(KeyCode::F3),
        "pause" => s.tap(KeyCode::Escape),
        "options" => s.studio.world().resource_mut::<Flow>().go(Page::Options),
        "help" => s.studio.world().resource_mut::<Flow>().go(Page::Help),
        "blast" => {
            let front = marks.fixtures.first().and_then(|f| f.shut_cells.first()).map_or(marks.hut, |c| voxel_center(c.0));
            let away = (front - marks.hut).with_y(0.0).normalize_or(Vec3::X);
            s.stand(front + away * 8.0 + up * 1.5, marks.hut + up * 1.5);
            s.tap(KeyCode::Digit5);
            s.press(MouseButton::Left, true);
            s.press(MouseButton::Left, false);
        }
        "carry" => {
            if let Some(b) = s.sim(|s| s.beasts().first().map(|b| b.walker.pos)) {
                s.stand(b + Vec3::X * 2.5, b);
                s.tap(KeyCode::KeyE);
                fingers::look_at(s.studio.world(), marks.hearth + up * 2.0);
            }
        }
        "fire" => {
            let front = marks.fixtures.first().and_then(|f| f.shut_cells.first()).map_or(marks.hut, |c| voxel_center(c.0));
            let away = (front - marks.hut).with_y(0.0).normalize_or(Vec3::X);
            s.stand(front + away * 6.0 + up * 2.0, marks.hut + up * 3.0);
            s.tap(KeyCode::Digit6);
            s.press(MouseButton::Left, true);
            s.press(MouseButton::Left, false);
        }
        "goal" => {
            let stone = marks.stones.first().map_or(marks.hearth, |s| voxel_center((s.min + s.max) / 2));
            let to = (marks.hearth - stone).with_y(0.0).normalize_or(Vec3::X);
            let foot = marks.stones.first().map_or(marks.hearth, |s| voxel_center(s.min));
            s.stand(stone.with_y(foot.y) + to * 9.0 + up * 0.5, stone.with_y(foot.y + 1.5));
            s.tap(KeyCode::Digit2);
        }
        _ => {}
    }
    let mut n = 0;
    let picture = s.studio.draw(&Shot { warm_up: match screen { "blast" => 156, "fire" => 420, _ => shot.warm_up }, ..shot }, |_| n += 1)?;
    picture.save(file)?;
    if picture.report.flat {
        return Err("the picture has one single colour".into());
    }
    Ok(format!("{}, {n} turns", time_words(&picture)))
}
