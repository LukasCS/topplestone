//! Plays the game by keys and mouse, without a window and without a graphics card.

use bevy::input::InputPlugin;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowCloseRequested;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tp_core::{BlockShape, FixtureKind, voxel_center};
use tp_game::hands::{Hands, Tool};
use tp_game::juice::Juice;
use tp_game::places::Places;
use tp_game::settings::Settings;
use tp_game::sounds::Cues;
use tp_game::view::{Eye, View};
use tp_game::{Flow, Game, GamePlugin, Page, fingers};
use tp_render::{Crumbs, VoxelScene};
use tp_sim::{Command, Event, HeartState, Sim, WorldKind, WorldSize};

struct Player {
    app: App,
    events: Vec<Event>,
    fps: f32,
}

impl Player {
    fn new(fps: f32, places: Option<Places>) -> Player {
        Player::in_world(fps, places, WorldKind::Island(WorldSize::Small))
    }

    fn in_world(fps: f32, places: Option<Places>, world: WorldKind) -> Player {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<UiScale>()
            // What `VoxelRenderPlugin` brings, without the part that draws.
            .init_resource::<VoxelScene>()
            .init_resource::<Crumbs>()
            .add_plugins(GamePlugin { seed: Some(1), world: Some(world), places, veil: false })
            .add_systems(Startup, |mut c: Commands| {
                c.spawn(Eye);
            });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(1.0 / fps)));
        app.finish();
        app.cleanup();
        let mut p = Player { app, events: Vec::new(), fps };
        p.turns(5);
        p
    }

    /// Already plays, 10 pictures later.
    fn started(fps: f32) -> Player {
        let mut p = Player::new(fps, None);
        assert_eq!(p.page(), Page::Title);
        fingers::start(p.w());
        p.turns(10);
        assert_eq!(p.page(), Page::Play);
        p
    }

    fn w(&mut self) -> &mut World {
        self.app.world_mut()
    }

    fn turn(&mut self) {
        self.app.update();
        let new = self.app.world().get_resource::<Game>().map(|g| g.events.clone());
        self.events.extend(new.unwrap_or_default());
    }

    fn turns(&mut self, n: u32) {
        (0..n).for_each(|_| self.turn());
    }

    fn wait(&mut self, seconds: f32) {
        self.turns((seconds * self.fps).round() as u32);
    }

    fn wait_for(&mut self, seconds: f32, done: impl Fn(&Sim) -> bool) -> bool {
        for _ in 0..(seconds * self.fps) as u32 {
            if done(self.sim()) {
                return true;
            }
            self.turn();
        }
        done(self.sim())
    }

    fn sim(&self) -> &Sim {
        &self.app.world().resource::<Game>().sim
    }

    fn hands(&mut self) -> Mut<'_, Hands> {
        self.app.world_mut().resource_mut::<Hands>()
    }

    fn page(&self) -> Page {
        self.app.world().resource::<Flow>().page
    }

    fn hold(&mut self, k: KeyCode, down: bool) {
        fingers::key(self.w(), k, down);
    }

    fn tap(&mut self, k: KeyCode) {
        self.hold(k, true);
        self.turn();
        self.hold(k, false);
        self.turn();
    }

    fn mouse(&mut self, b: MouseButton, down: bool) {
        fingers::button(self.w(), b, down);
        self.turn();
    }

    fn click(&mut self, b: MouseButton) {
        self.mouse(b, true);
        self.mouse(b, false);
        self.wait(0.15);
    }

    fn look(&mut self, p: Vec3) {
        fingers::look_at(self.w(), p);
        self.turn();
    }

    /// Travel is not what these tests are about: the player jumps there and then flies.
    fn stand(&mut self, feet: Vec3, look: Vec3) {
        self.hands().flying = true;
        self.w().resource_mut::<Game>().send(Command::Teleport { feet });
        self.turns(8);
        self.look(look);
        self.turns(2);
    }

    /// Flies beside the empty place in the Hearth and looks at its ground.
    fn at_the_hearth(&mut self) -> Vec3 {
        let floor = self.sim().landmarks().hearth;
        self.stand(floor + Vec3::new(-4.0, 1.0, 0.0), floor + Vec3::new(0.3, 0.0, 0.3));
        floor
    }

    fn saw(&self, what: impl Fn(&Event) -> bool) -> usize {
        self.events.iter().filter(|e| what(e)).count()
    }

    fn solid(&self) -> usize {
        self.sim().world().filled().filter(|v| self.sim().mats().is_solid(v.1)).count()
    }
}

fn placed(e: &Event) -> bool {
    matches!(e, Event::Placed { .. })
}

#[test]
fn game_walks_and_runs_at_every_speed_of_pictures() {
    for fps in [30.0, 60.0, 144.0] {
        for (run, want) in [(false, 4.5), (true, 7.0)] {
            let mut p = Player::started(fps);
            // The Hearth is flat.
            let floor = p.sim().landmarks().hearth;
            p.stand(floor + Vec3::new(-6.0, 0.2, 0.0), floor + Vec3::new(20.0, 1.8, 0.0));
            p.hands().flying = false;
            p.wait(0.5);
            p.hold(KeyCode::KeyW, true);
            p.hold(KeyCode::ShiftLeft, run);
            p.wait(0.4);
            let from = p.sim().player().pos;
            p.wait(1.0);
            let far = p.sim().player().pos.distance(from);
            assert!((far - want).abs() < 0.35, "{fps} pictures, run {run}: {far} m");
            p.hold(KeyCode::KeyW, false);
            p.wait(0.5);
            assert!(p.sim().player().vel.length() < 0.1);
        }
    }
}

#[test]
fn game_double_space_flies_and_space_jumps() {
    let mut p = Player::started(60.0);
    p.wait(1.0);
    let y = p.sim().player().pos.y;
    p.tap(KeyCode::Space);
    p.wait(0.25);
    let high = p.sim().player().pos.y - y;
    assert!(high > 0.7, "jumped {high} m");
    p.wait(1.5);
    assert!((p.sim().player().pos.y - y).abs() < 0.6);
    p.tap(KeyCode::Space);
    p.turns(3);
    p.tap(KeyCode::Space);
    p.hold(KeyCode::Space, true);
    p.wait(1.0);
    p.hold(KeyCode::Space, false);
    p.wait(0.5);
    let up = p.sim().player().pos.y;
    assert!(p.sim().player().flying && up > y + 3.0);
    p.wait(1.0);
    assert!((p.sim().player().pos.y - up).abs() < 0.3, "stays in the air");
}

#[test]
fn game_mouse_turns_the_head() {
    let mut p = Player::started(60.0);
    let right = {
        let l = p.sim().look();
        l.cross(Vec3::Y).normalize()
    };
    fingers::mouse(p.w(), Vec2::new(200.0, 0.0));
    p.turns(2);
    let look = p.sim().look();
    assert!(look.dot(right) > 0.3, "right is right: {look}");
    fingers::mouse(p.w(), Vec2::new(0.0, -200.0));
    p.turns(2);
    assert!(p.sim().look().y > look.y + 0.3, "up is up");
    // Never over the top.
    fingers::mouse(p.w(), Vec2::new(0.0, -90_000.0));
    p.turns(2);
    assert!(p.sim().look().is_finite() && p.sim().look().y > 0.99);
}

/// The most important promise: the block is there in the picture of the click.
#[test]
fn game_block_is_there_in_the_same_picture() {
    for fps in [30.0, 60.0, 90.0, 144.0, 240.0] {
        let mut p = Player::started(fps);
        p.at_the_hearth();
        p.tap(KeyCode::Digit3);
        p.wait(0.3);
        // A click can come at any time between two steps.
        for wait in 0..5 {
            p.turns(20 + wait);
            let v = p.hands().free.expect("looks at the ground").0;
            assert!(p.sim().world().get(v).is_air());
            fingers::button(p.w(), MouseButton::Right, true);
            p.turn();
            let there = !p.sim().world().get(v).is_air();
            if !there {
                p.turn();
            }
            assert!(!p.sim().world().get(v).is_air(), "{fps} pictures per second, click {wait}");
            assert!(there || fps > 60.0, "{fps}: only fast screens may need the next picture");
            p.mouse(MouseButton::Right, false);
            p.turns(3);
            p.hold(KeyCode::ControlLeft, true);
            p.tap(KeyCode::KeyZ);
            p.hold(KeyCode::ControlLeft, false);
            p.turns(10);
            assert!(p.sim().world().get(v).is_air(), "undo takes it away");
        }
    }
}

#[test]
fn game_holding_the_button_repeats_eight_times_per_second() {
    for fps in [30.0, 60.0, 144.0] {
        let mut p = Player::started(fps);
        let floor = p.at_the_hearth();
        p.look(floor + Vec3::new(-1.0, 0.0, 0.0));
        p.tap(KeyCode::Digit3);
        p.wait(0.3);
        p.events.clear();
        p.mouse(MouseButton::Left, true);
        p.wait(0.95);
        p.mouse(MouseButton::Left, false);
        let n = p.saw(|e| matches!(e, Event::Broke { .. }));
        assert!((7..=9).contains(&n), "{n} blocks at {fps} pictures per second");
    }
}

#[test]
fn game_drags_a_wall_and_takes_it_back() {
    let mut p = Player::started(60.0);
    let floor = p.at_the_hearth();
    p.tap(KeyCode::Digit3);
    p.wait(0.2);
    let before = p.solid();
    p.hold(KeyCode::ShiftLeft, true);
    p.mouse(MouseButton::Right, true);
    let start = p.hands().stroke.expect("a stroke began");
    assert!(start.is_floor(tp_core::Down::NegY));
    // From the ground to the wall across the view.
    p.tap(KeyCode::KeyR);
    p.tap(KeyCode::KeyR);
    p.look(floor + Vec3::new(0.5, 3.5, 5.5));
    p.turns(2);
    let s = p.hands().stroke.expect("still going");
    // The ground of the Hearth does not lie on a full metre.
    assert!(s.size().x == 1 && s.size().z == 6 && (4..=5).contains(&s.size().y), "{s:?}");
    assert_eq!(p.solid(), before, "nothing is built before the button is up");
    p.hold(KeyCode::ShiftLeft, false);
    p.mouse(MouseButton::Right, false);
    p.turns(2);
    let built = p.solid() - before;
    // The lowest row may stand in the ground by a voxel or two.
    assert!((20 * 64..=30 * 64).contains(&built), "{built} voxels");
    p.wait(1.0);
    assert_eq!(p.solid(), before + built, "a wall on the ground stands");
    p.hold(KeyCode::ControlLeft, true);
    p.tap(KeyCode::KeyZ);
    p.turns(3);
    assert_eq!(p.solid(), before);
    p.tap(KeyCode::KeyY);
    p.turns(3);
    assert_eq!(p.solid(), before + built);
    p.hold(KeyCode::ControlLeft, false);
}

#[test]
fn game_shows_the_preview_and_warns() {
    let mut p = Player::started(60.0);
    let floor = p.at_the_hearth();
    assert!(!p.w().resource::<View>().shows_preview());
    p.tap(KeyCode::Digit3);
    p.turns(2);
    assert!(p.w().resource::<View>().shows_preview());
    assert_eq!(p.w().resource::<View>().would_fall, (0, 1));
    // Shapes and turns.
    let turn = p.hands().quarter;
    p.tap(KeyCode::KeyR);
    assert_eq!(p.hands().quarter, turn + 1);
    p.tap(KeyCode::KeyF);
    assert_eq!(p.hands().shape, BlockShape::ALL[1]);
    // A stroke high in the air from the top of a post: far blocks would fall.
    p.hands().shape = BlockShape::Cube;
    p.tap(KeyCode::Digit1);
    p.turns(2);
    assert!(!p.w().resource::<View>().shows_preview());
    let _ = floor;
}

#[test]
fn game_takes_the_material_and_picks_tools() {
    let mut p = Player::started(60.0);
    let floor = p.at_the_hearth();
    let bell = p.sim().landmarks().bell;
    let _ = floor;
    p.look(bell);
    for (k, tool) in [(KeyCode::Digit2, Tool::Pick), (KeyCode::Digit7, Tool::Bucket), (KeyCode::Digit1, Tool::Hand)] {
        p.tap(k);
        assert_eq!(p.hands().tool, tool);
    }
    fingers::wheel(p.w(), -1.0);
    p.turns(2);
    assert_eq!(p.hands().tool, Tool::Pick);
    fingers::wheel(p.w(), 2.0);
    p.turns(2);
    assert_eq!(p.hands().tool, Tool::Machines, "goes around");
    // Grass can be built with, so it can be taken from the ground.
    let floor = p.at_the_hearth();
    p.look(floor + Vec3::new(3.0, 0.0, 0.0));
    let aim = p.hands().aim.expect("the ground");
    let key = p.sim().mats().get(aim.hit.mat).key.clone();
    p.hold(KeyCode::AltLeft, true);
    p.click(MouseButton::Left);
    p.hold(KeyCode::AltLeft, false);
    assert_eq!(p.hands().mat, key);
    assert_eq!(p.hands().tool, Tool::Builder);
    assert_eq!(p.saw(|e| matches!(e, Event::Broke { .. })), 0, "nothing was broken by it");
}

#[test]
fn game_opens_the_door_and_the_chest() {
    let mut p = Player::started(60.0);
    let doors: Vec<(FixtureKind, Vec3)> = p
        .sim()
        .fixtures()
        .iter()
        .filter_map(|f| f.shut_cells.first().map(|c| (f.kind, voxel_center(c.0))))
        .collect();
    let hut = p.sim().landmarks().hut;
    let door = doors[0].1;
    let out = (door - hut).with_y(0.0).normalize();
    p.stand(door + out * 3.0 - Vec3::Y, door);
    p.turns(3);
    assert_eq!(p.hands().prompt.as_deref(), Some("E  Open the door"));
    p.tap(KeyCode::KeyE);
    p.turns(3);
    assert!(p.sim().fixtures()[0].open);
    // Through the open door to the chest.
    assert_eq!(doors[1].0, FixtureKind::Chest);
    let chest = doors[1].1;
    p.stand(chest + Vec3::Y * 1.0 + (hut - chest).with_y(0.0).normalize() * 1.2 - Vec3::Y * 0.9, chest);
    p.turns(3);
    if p.hands().prompt.as_deref() == Some("E  Open the chest") {
        p.tap(KeyCode::KeyE);
        p.turns(3);
        assert!(p.sim().fixtures()[1].open);
        assert_eq!(p.saw(|e| matches!(e, Event::Got { .. })), 1);
        assert!(p.w().resource::<Juice>().said.iter().any(|s| s.0.starts_with("You found")));
    } else {
        panic!("the chest cannot be seen: {:?}", p.hands().aim);
    }
}

#[test]
fn game_throws_jars_lights_fire_and_fills_the_bucket() {
    let mut p = Player::started(60.0);
    let marks = p.sim().landmarks().clone();
    // Jar.
    p.at_the_hearth();
    p.look(marks.hearth + Vec3::new(8.0, 1.0, 0.0));
    p.tap(KeyCode::Digit5);
    p.wait(0.2);
    p.click(MouseButton::Left);
    assert_eq!(p.sim().items().len(), 1);
    p.wait(4.0);
    assert_eq!(p.saw(|e| matches!(e, Event::Blast { .. })), 1);
    // Bucket: takes water out of the pond and pours it on the ground.
    p.stand(marks.pond + Vec3::Y * 3.0, marks.pond);
    p.tap(KeyCode::Digit7);
    p.wait(0.2);
    p.click(MouseButton::Right);
    let said: Vec<String> = p.w().resource::<Juice>().said.iter().map(|s| s.0.clone()).collect();
    assert!(!said.iter().any(|s| s.starts_with("Point the bucket")), "{said:?}");
    // Torch: the roof of the hut burns, and the player hears it.
    let hut = marks.hut;
    p.stand(hut + Vec3::new(0.0, 8.0, 3.0), hut + Vec3::Y * 3.0);
    p.tap(KeyCode::Digit6);
    p.wait(0.2);
    p.click(MouseButton::Left);
    assert!(p.wait_for(3.0, |s| !s.burning().is_empty()));
    let ear = p.sim().player().eye();
    let [fire, _, quake] = tp_game::sounds::loop_gains(p.sim(), ear);
    assert!(fire.1 > 0.05 && quake.1 == 0.0);
    // One lamp voxel.
    p.at_the_hearth();
    let lamps = p.w().resource::<tp_game::feed::Feed>().lamps().count();
    p.click(MouseButton::Right);
    assert_eq!(p.w().resource::<tp_game::feed::Feed>().lamps().count(), lamps + 1);
    assert!(p.w().resource::<Cues>().asked > 5);
}

/// A fire place lights the ground around it, wherever its voxels lie in the bricks of the world
/// and wherever its logs and stones stand. The same rule as in the shader: what is nearer than
/// 0.7 voxels to the lamp, or shines itself, throws no shadow.
#[test]
fn game_fire_place_lights_the_ground() {
    use tp_sim::{LifeCommand, Mode, PlanetSize};
    for world in [WorldKind::Island(WorldSize::Small), WorldKind::Planet(PlanetSize::Test)] {
        let mut p = Player::in_world(60.0, None, world);
        fingers::start(p.w());
        p.turns(10);
        p.w().resource_mut::<Game>().send(Command::SetMode { mode: Mode::Adventure });
        p.turns(3);
        p.w().resource_mut::<Game>().sim.put_into_bag("adventure:campfire", 24);
        let hearth = p.sim().landmarks().hearth;
        let up = p.sim().world().info().up_at(hearth);
        let [a, b] = tp_core::sides_of(up);
        let mut fires = 0;
        for n in 0..24 {
            let turn = n as f32 * 0.55;
            let at = hearth + (a * turn.cos() + b * turn.sin()) * (4.0 + (n % 3) as f32 * 1.4);
            p.w().resource_mut::<Game>().send(Command::Teleport { feet: at + up * 1.5 });
            p.turns(2);
            let before: Vec<Vec3> = p.w().resource::<tp_game::feed::Feed>().lamps().map(|l| l.at).collect();
            p.w().resource_mut::<Game>().send(Command::Life(LifeCommand::SetUp { station: "adventure:campfire".into(), at }));
            p.turns(3);
            let new: Vec<Vec3> = p.w().resource::<tp_game::feed::Feed>().lamps().map(|l| l.at).filter(|l| !before.contains(l)).collect();
            if new.is_empty() {
                continue;
            }
            fires += 1;
            let sim = p.sim();
            let (w, t) = (sim.world(), sim.mats());
            let mut lit = 0;
            for k in 0..64 {
                let turn = k as f32 * std::f32::consts::TAU / 16.0;
                let q = at + (a * turn.cos() + b * turn.sin()) * (1.2 + (k / 16) as f32 * 0.6) + up * 2.0;
                let ground = q - up * (w.raycast(t, q, -up, 5.0).unwrap().distance - 0.02);
                let sees = |l: &Vec3| {
                    let to = *l - ground;
                    let far = to.length() - 0.7 * tp_core::VOXEL_M;
                    w.raycast(t, ground, to.normalize(), far).is_none_or(|h| h.distance >= far || t.get(h.mat).glow > 0.0)
                };
                lit += new.iter().any(sees) as u32;
            }
            println!("fire {n}: {} lamps, {lit} of 64 places are lit", new.len());
            assert!(lit >= 40, "fire {n}: {lit} of 64, lamps {new:?}");
        }
        assert!(fires >= 6, "{fires}");
    }
}

#[test]
fn game_carries_and_throws_a_creature() {
    let mut p = Player::started(60.0);
    let b = p.sim().beasts().first().expect("the island has creatures").walker.pos;
    p.stand(b + Vec3::new(2.2, 0.3, 0.0), b + Vec3::Y * 0.5);
    p.tap(KeyCode::KeyE);
    p.turns(3);
    assert!(p.sim().held_beast().is_some(), "{:?}", p.hands().aim.map(|a| a.target));
    fingers::wheel(p.w(), 2.0);
    p.turns(2);
    assert_eq!(p.hands().tool, Tool::Hand, "the wheel moves the thing, not the tools");
    p.click(MouseButton::Left);
    assert!(p.sim().held_beast().is_none());
}

#[test]
fn game_pause_stops_the_world() {
    let mut p = Player::started(60.0);
    p.tap(KeyCode::Escape);
    assert_eq!(p.page(), Page::Pause);
    let steps = p.sim().steps();
    p.wait(1.0);
    assert_eq!(p.sim().steps(), steps);
    p.tap(KeyCode::Escape);
    assert_eq!(p.page(), Page::Play);
    p.wait(1.0);
    assert!(p.sim().steps() >= steps + 58);
    // While choosing a material the world goes on.
    p.tap(KeyCode::Tab);
    assert_eq!(p.page(), Page::Pick);
    let steps = p.sim().steps();
    p.wait(0.5);
    assert!(p.sim().steps() > steps + 25);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(e.file_name());
        if e.path().is_dir() { copy_dir(&e.path(), &to) } else { std::fs::copy(e.path(), to).map(|_| ()).unwrap() }
    }
}

/// A folder of its own for one test, with the packs of the game.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("topplestone_{name}_{}", std::process::id()));
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs"), &dir.join("packs"));
    dir
}

#[test]
fn game_saves_loads_and_saves_at_the_end() {
    let dir = folder("saves");
    let places = Places::at(&dir);
    let mut p = Player::new(60.0, Some(places.clone()));
    fingers::start(p.w());
    p.turns(10);
    p.at_the_hearth();
    p.tap(KeyCode::Digit3);
    p.wait(0.2);
    let v = p.hands().free.unwrap().0;
    p.click(MouseButton::Right);
    assert!(!p.sim().world().get(v).is_air());
    p.tap(KeyCode::F5);
    assert_eq!(places.saved().len(), 1);
    // Take it away again and load.
    p.hold(KeyCode::ControlLeft, true);
    p.tap(KeyCode::KeyZ);
    p.hold(KeyCode::ControlLeft, false);
    p.turns(3);
    assert!(p.sim().world().get(v).is_air());
    p.tap(KeyCode::F9);
    p.turns(6);
    assert_eq!(p.page(), Page::Play);
    assert!(!p.sim().world().get(v).is_air(), "the block of the save is back");
    // Closing the window saves too.
    p.at_the_hearth();
    p.look(p.sim().landmarks().hearth + Vec3::new(2.5, 0.0, 2.5));
    p.wait(0.2);
    let v = p.hands().free.unwrap().0;
    p.click(MouseButton::Right);
    assert!(!p.sim().world().get(v).is_air());
    p.w().resource_mut::<Settings>().volume = 0.25;
    p.w().write_message(WindowCloseRequested { window: Entity::PLACEHOLDER });
    p.turns(2);
    let mut q = Player::new(60.0, Some(places.clone()));
    assert_eq!(q.w().resource::<Settings>().volume, 0.25);
    let island = places.saved().remove(0).1;
    q.w().resource_mut::<Flow>().start(tp_game::flow::Job::Load { dir: island });
    q.turns(6);
    assert_eq!(q.page(), Page::Play);
    assert!(!q.sim().world().get(v).is_air(), "the last block is back after a restart");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The round planet by keys and mouse: walking, digging, building, a machine, the adventure
/// with a tool out of the bag, saving and loading.
#[test]
fn game_plays_on_the_planet() {
    use tp_sim::{LifeCommand, Mode, PlanetSize};
    let dir = folder("planet");
    let places = Places::at(&dir);
    let world = WorldKind::Planet(PlanetSize::Test);
    let mut p = Player::in_world(60.0, Some(places.clone()), world);
    fingers::start(p.w());
    p.turns(30);
    assert!(p.sim().world().info().is_planet());

    // Forward along the ground: the way bends, the height stays.
    p.hands().flying = false;
    p.wait(0.5);
    let from = p.sim().player().pos;
    p.hold(KeyCode::KeyW, true);
    p.wait(2.0);
    p.hold(KeyCode::KeyW, false);
    p.wait(0.5);
    let to = p.sim().player().pos;
    assert!(to.distance(from) > 4.0, "{} m", to.distance(from));
    assert!(p.sim().player().on_ground);

    // A block in front of the feet, and away again.
    let (feet, up) = (p.sim().player().pos, p.sim().player().up);
    let ahead = tp_sim::tp_adventure::level(to - from, up).normalize();
    p.look(feet + ahead * 3.0 - up * 0.2);
    p.tap(KeyCode::Digit3);
    p.wait(0.3);
    let solid = p.solid();
    p.click(MouseButton::Right);
    // On uneven ground a part of the block is ground already.
    let put = p.solid() - solid;
    assert!(put >= 16 && put <= 64, "{put} voxels");
    p.tap(KeyCode::Digit2);
    p.wait(0.3);
    p.click(MouseButton::Left);
    assert!(p.solid() < solid + put, "the pick bites");

    // The adventure: what lies in the bag is what the keys choose.
    p.w().resource_mut::<Game>().send(Command::SetMode { mode: Mode::Adventure });
    p.turns(3);
    {
        let sim = &mut p.w().resource_mut::<Game>().sim;
        for (key, n) in [("adventure:stone_pick", 1), ("core:planks", 640), ("adventure:campfire", 1)] {
            sim.put_into_bag(key, n);
        }
    }
    p.turns(3);
    let keys = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5];
    let key_of = |p: &Player, thing: &str| {
        let bag = &p.sim().adventure().bag;
        keys[bag.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == thing)).unwrap()]
    };
    p.tap(key_of(&p, "core:planks"));
    p.wait(0.3);
    let had = p.sim().adventure().bag.count(&p.sim().rules().clone(), "core:planks");
    p.look(feet + ahead * 4.0 - up * 0.2);
    p.wait(0.2);
    let solid = p.solid();
    p.click(MouseButton::Right);
    let put = (p.solid() - solid) as u32;
    assert!(put >= 8, "{put} voxels");
    let has = p.sim().adventure().bag.count(&p.sim().rules().clone(), "core:planks");
    assert_eq!(has + put, had, "a block costs what it is made of");
    p.tap(key_of(&p, "adventure:campfire"));
    let side = ahead.cross(up);
    p.look(feet + ahead * 2.5 + side * 2.0 - up * 0.2);
    p.wait(0.3);
    p.click(MouseButton::Right);
    assert_eq!(p.sim().adventure().stations.len(), 1, "{:?}", p.w().resource::<Juice>().said);
    p.w().resource_mut::<Game>().send(Command::Life(LifeCommand::Torch));

    p.wait(1.0);
    p.tap(KeyCode::F5);
    assert_eq!(places.saved().len(), 1, "{:?}", p.w().resource::<Juice>().said);
    let place = p.sim().player().pos;
    let bag = p.sim().adventure().bag.clone();
    let mut q = Player::new(60.0, Some(places.clone()));
    let world = places.saved().remove(0).1;
    q.w().resource_mut::<Flow>().start(tp_game::flow::Job::Load { dir: world });
    q.turns(6);
    assert_eq!(q.page(), Page::Play);
    assert!(q.sim().world().info().is_planet());
    assert_eq!(q.sim().mode(), Mode::Adventure);
    assert_eq!(q.sim().adventure().bag, bag);
    assert!(q.sim().player().pos.distance(place) < 0.5);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn game_saves_by_itself_and_survives_a_broken_save() {
    let dir = folder("auto");
    let places = Places::at(&dir);
    let mut p = Player::new(20.0, Some(places.clone()));
    p.wait(125.0);
    assert!(places.saved().is_empty(), "the island behind the title is not saved");
    fingers::start(p.w());
    p.wait(125.0);
    let island = places.saved().first().expect("saved after two minutes").1.clone();
    for f in std::fs::read_dir(&island).unwrap().flatten() {
        std::fs::write(f.path(), b"rubbish").unwrap();
    }
    p.tap(KeyCode::F9);
    p.turns(6);
    assert_eq!(p.page(), Page::Pause, "the island is still there");
    let said = &p.w().resource::<Juice>().said;
    assert!(said.iter().any(|s| s.0.starts_with("Loading did not work")), "{said:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn game_reads_changed_packs_while_playing() {
    let dir = folder("packs");
    let mut p = Player::new(60.0, Some(Places::at(&dir)));
    fingers::start(p.w());
    p.wait(1.0);
    let file = dir.join("packs/core/materials.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("#78b24a"));
    std::fs::write(&file, text.replace("#78b24a", "#ff00ff")).unwrap();
    let grass = |s: &Sim| s.mats().find("core:grass").map(|m| s.mats().get(m).color_a);
    assert!(p.wait_for(3.0, |s| grass(s) == Some([255, 0, 255])));
    assert_eq!(p.page(), Page::Play);
    // A mistake is shown and the game goes on.
    std::fs::write(&file, text.replace("reach = 2", "reach = \"far\"")).unwrap();
    p.wait(2.0);
    let said = &p.w().resource::<Juice>().said;
    assert!(said.iter().any(|s| s.0.contains("materials.toml")), "{said:?}");
    p.turns(30);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The whole round by keys and mouse: cut the tower, wake the Heart, carry it, build, ring.
#[test]
fn game_whole_round_by_hand() {
    let mut p = Player::started(60.0);
    let marks = p.sim().landmarks().clone();
    let stone = marks.stones[0];
    let (lo, hi) = (voxel_center(stone.min), voxel_center(stone.max));
    let middle = (lo + hi) * 0.5;
    let to = marks.hearth - middle;
    let side = if to.x.abs() > to.z.abs() { Vec3::X * to.x.signum() } else { Vec3::Z * to.z.signum() };
    let across = Vec3::Y.cross(side);
    p.stand(middle.with_y(lo.y + 0.8) + side * 5.5, middle.with_y(lo.y + 0.6));
    p.tap(KeyCode::Digit2);
    p.wait(0.2);
    p.events.clear();
    // Long flat cuts, left and right and deeper each time.
    p.mouse(MouseButton::Right, true);
    let loose = |e: &Event| matches!(e, Event::Loose { voxels, .. } if *voxels > 8_000);
    'cut: for deep in 0..14 {
        for a in [-2.0f32, -1.0, 0.0, 1.0, 2.0] {
            for y in [0.4, 0.65] {
                let depth = 2.0 - deep as f32 * 0.25;
                p.look(middle.with_y(lo.y + y) + side * depth + across * a);
                p.wait(0.36);
                if p.saw(loose) > 0 {
                    break 'cut;
                }
            }
        }
    }
    p.mouse(MouseButton::Right, false);
    assert!(p.saw(loose) > 0, "the tower came loose");
    p.stand(middle.with_y(lo.y) + across * 16.0 + Vec3::Y * 8.0, middle);
    assert!(p.wait_for(15.0, |s| matches!(s.goal().heart, HeartState::Awake { .. })));
    assert!(p.w().resource::<Juice>().banner.title.contains("awake"));
    p.wait_for(30.0, |s| s.bodies().len() <= 1);

    // The Heart: dig it free with the builder, then pick it up with E.
    p.tap(KeyCode::Digit3);
    let heart = |s: &Sim| s.heart_place().unwrap();
    for _ in 0..40 {
        let at = heart(p.sim());
        p.stand(at + Vec3::new(1.6, 0.6, 0.0), at);
        let HeartState::Awake { body } = p.sim().goal().heart else { panic!("it went to sleep") };
        let aim = p.hands().aim.map(|a| a.target);
        if matches!(aim, Some(tp_sim::Target::Body(id, _)) if id == body) {
            p.tap(KeyCode::KeyE);
            p.turns(3);
            if p.sim().held() == Some(body) {
                break;
            }
        } else {
            p.click(MouseButton::Left);
        }
    }
    assert!(p.sim().held().is_some(), "carries the Heart");
    p.events.clear();
    // It can be put down at the Hearth while the tower is built. Three pushes of a wall are
    // enough: 3 x 3 blocks, 13 high.
    p.stand(marks.hearth + Vec3::new(-9.0, 0.5, -7.0), marks.hearth + Vec3::new(-9.0, 0.5, 0.0));
    p.wait(0.5);
    p.click(MouseButton::Right);
    p.wait(1.5);
    assert!(p.sim().held().is_none());
    p.tap(KeyCode::Digit3);
    p.hands().mat = "core:brick".into();
    // The wall that is furthest away comes first, or it would hide behind the others.
    for z in [1, 0, -1] {
        let foot = marks.hearth + Vec3::new(-1.0, 0.0, z as f32);
        p.stand(foot + Vec3::new(1.0, 5.0, -8.0), foot);
        p.hold(KeyCode::ShiftLeft, true);
        p.look(foot + Vec3::new(0.0, 0.0, 0.0));
        p.mouse(MouseButton::Right, true);
        let h = p.hands();
        assert!(h.stroke.is_some(), "{z}: {:?} {:?} {:?}", h.aim, h.free, h.tool);
        let mut n = 0;
        while p.hands().stroke.is_some_and(|s| s.across != 2) && n < 4 {
            p.tap(KeyCode::KeyR);
            n += 1;
        }
        let from = p.hands().stroke.expect("a wall").from;
        p.look(from.as_vec3() + Vec3::new(2.5, 12.5, 0.5));
        p.turns(2);
        p.hold(KeyCode::ShiftLeft, false);
        p.mouse(MouseButton::Right, false);
        p.wait(0.5);
    }
    let top = {
        let s = p.sim();
        let hit = s.world().raycast(s.mats(), marks.hearth + Vec3::Y * 30.0, Vec3::NEG_Y, 40.0).unwrap();
        voxel_center(hit.voxel).y + 0.125
    };
    assert!(top - marks.hearth.y >= 12.0, "the tower is {} m high", top - marks.hearth.y);
    // Fetch the Heart and put it on top.
    let at = heart(p.sim());
    p.stand(at + Vec3::new(-2.0, 0.5, 0.0), at);
    p.tap(KeyCode::KeyE);
    p.turns(3);
    assert!(p.sim().held().is_some());
    let over = marks.hearth.with_y(top + 0.7);
    p.stand(over + Vec3::new(-3.0, 0.0, 0.0), over + Vec3::Y * 0.6);
    p.wait(1.5);
    p.click(MouseButton::Right);
    p.wait(2.0);
    assert!(p.sim().goal().in_ring && p.sim().goal().heart_height >= 11.9, "{:?}", p.sim().goal());
    // Ring the bell with the hand.
    let away = (marks.hearth - marks.bell).with_y(0.0).normalize();
    p.stand(marks.bell + away * 3.0 - Vec3::Y * 1.6, marks.bell);
    p.tap(KeyCode::Digit1);
    p.wait(0.2);
    p.click(MouseButton::Left);
    assert!(p.sim().goal().quake_left.is_some(), "the ground shakes");
    p.wait(21.0);
    assert!(p.sim().goal().raised, "{:?}", p.sim().goal());
    assert_eq!(p.w().resource::<Juice>().banner.title, "The land wakes");
    // Nothing is locked after the goal: building goes on.
    let n = p.saw(placed);
    p.stand(marks.hearth + Vec3::new(-8.0, 1.0, 6.0), marks.hearth + Vec3::new(-5.0, 0.0, 6.0));
    p.tap(KeyCode::Digit3);
    p.wait(0.2);
    p.click(MouseButton::Right);
    assert!(p.saw(placed) > n);
}
