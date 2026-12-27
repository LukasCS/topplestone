//! Keys and mouse: walking, looking, the eight tools. Everything becomes a `Command`.
//!
//! In the adventure the first seven places of the bag stand where the first seven tools are in
//! free building. What a click does then follows from the thing in the hand, see [`use_thing`].

use crate::flow::{Flow, Page};
use crate::juice::Juice;
use crate::plan::{self, Stroke};
use crate::play::Game;
use crate::settings::Settings;
use crate::sounds::Cues;
use crate::work::{self, Work};
use crate::{Part, feed::Feed};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use tp_core::{BlockShape, FixtureKind, Hit, Mat, NEVER_BREAKS, sides_of};
use tp_sim::tp_adventure::{Slot, level};
use tp_sim::{
    Aim, Command, DigTool, Event, LifeCommand, MachineCommand, Mode, Power, REACH_M, Sim, Target,
};
use tp_sound::Sound;

/// Radians per count of the mouse at speed 1.
const MOUSE: f32 = 0.0021;
const DOUBLE_TAP: f32 = 0.3;
/// The hand does not reach as far as the tools.
const BELL_M: f32 = 6.0;
/// Places of the bag that have a number key.
pub const BELT: usize = 7;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tool {
    #[default]
    Hand,
    Pick,
    Builder,
    Chisel,
    Jar,
    Torch,
    Bucket,
    /// Hinges, wheels, ropes, whole buildings.
    Machines,
    /// Adventure only: a thing of the bag that is not a material.
    Thing,
}

impl Tool {
    /// The tools of free building, in the order of the number keys.
    pub const ALL: [Tool; 8] = [
        Tool::Hand,
        Tool::Pick,
        Tool::Builder,
        Tool::Chisel,
        Tool::Jar,
        Tool::Torch,
        Tool::Bucket,
        Tool::Machines,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Hand => "Hand",
            Tool::Pick => "Pick",
            Tool::Builder => "Builder",
            Tool::Chisel => "Chisel",
            Tool::Jar => "Jar",
            Tool::Torch => "Torch",
            Tool::Bucket => "Bucket",
            Tool::Machines => "Machines",
            Tool::Thing => "Thing",
        }
    }

    pub fn builds(self) -> bool {
        matches!(self, Tool::Builder | Tool::Chisel)
    }
}

/// Everything about the player that the simulation does not need to know.
#[derive(Resource)]
pub struct Hands {
    pub tool: Tool,
    /// Materials can get other numbers in another world, so the name is kept.
    pub mat: String,
    pub shape: BlockShape,
    pub quarter: u8,
    pub tip: u8,
    /// Which of the jars in `jars`.
    pub jar: usize,
    /// The way that `yaw` 0 looks: along the ground. On the planet it is carried along with the
    /// player and only bent to the ground of each place, so the view never turns by itself.
    pub north: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub flying: bool,
    pub stroke: Option<Stroke>,
    /// What the crosshair points at.
    pub aim: Option<Aim>,
    /// The free voxel in front of it, and the side.
    pub free: Option<(IVec3, IVec3)>,
    /// What E would do.
    pub prompt: Option<String>,
    /// What the tool for machines builds, see [`Work::word`].
    pub work: String,
    /// The first of two clicks (rope, wire, copier), with the side that was clicked.
    pub first_end: Option<(Target, IVec3)>,
    /// The part of a machine in view, and the seconds since it was asked.
    pub part: Option<(Target, work::Look, f32)>,
    /// Adventure: materials are placed as single voxels.
    pub fine: bool,
    /// Which of the powers of the Hearts G uses: a place in `Power::ALL`.
    pub power: usize,
    /// The arrow keys drive a cart now.
    pub drives: bool,
    /// Colours of safety, while the key is held.
    pub safety_view: bool,
    /// 1 right after a blow, then down to 0. For the picture of the tool.
    pub swing: f32,
    pub walked: f32,
    space_at: f32,
    cool: f32,
    /// False until the buttons of the menu click are up again.
    armed: bool,
    wheel: f32,
    shown: Option<Mat>,
}

impl Default for Hands {
    fn default() -> Self {
        Hands {
            tool: Tool::Hand,
            mat: "core:planks".into(),
            shape: BlockShape::Cube,
            quarter: 0,
            tip: 0,
            jar: 0,
            north: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            flying: false,
            stroke: None,
            aim: None,
            free: None,
            prompt: None,
            work: "contraptions:hinge".into(),
            first_end: None,
            part: None,
            fine: false,
            power: 0,
            drives: false,
            safety_view: false,
            swing: 0.0,
            walked: 0.0,
            space_at: -1.0,
            cool: 0.0,
            armed: false,
            wheel: 0.0,
            shown: None,
        }
    }
}

/// Can the player build with it? Not with the ground of the world, Hearts and water.
pub fn can_build(sim: &Sim, m: Mat) -> bool {
    sim.mats().is_solid(m) && sim.mats().toughness(m) != NEVER_BREAKS && m != Mat::HEART
}

/// The blast jar, and what chests gave.
pub fn jars(sim: &Sim) -> Vec<String> {
    let mut all = vec!["core:blast_jar".to_string()];
    all.extend(sim.got().iter().filter(|i| *i != "core:blast_jar").cloned());
    all.retain(|i| sim.packs().item(i).is_some());
    all
}

impl Hands {
    pub fn material(&self, sim: &Sim) -> Mat {
        sim.mats()
            .find(&self.mat)
            .filter(|m| can_build(sim, *m))
            .or_else(|| sim.mats().iter().map(|m| m.0).find(|m| can_build(sim, *m)))
            .unwrap_or(Mat::RUBBLE)
    }

    pub fn jar_name(&self, sim: &Sim) -> Option<String> {
        let all = jars(sim);
        all.get(self.jar % all.len().max(1)).cloned()
    }

    /// The player starts anew in this world, or came back from a save.
    pub fn enter(&mut self, sim: &Sim) {
        *self = Hands {
            tool: self.tool,
            mat: std::mem::take(&mut self.mat),
            work: std::mem::take(&mut self.work),
            shape: self.shape,
            power: self.power,
            flying: sim.player().flying,
            ..Hands::default()
        };
        self.face(sim, sim.look());
    }

    /// Two directions along the ground (ahead at yaw 0, and to its right), and up.
    fn ground(&self, sim: &Sim) -> (Vec3, Vec3, Vec3) {
        let up = sim.player().up;
        let a = level(self.north, up).normalize_or(sides_of(up)[0]);
        (a, a.cross(up), up)
    }

    pub fn face(&mut self, sim: &Sim, dir: Vec3) {
        let (a, b, up) = self.ground(sim);
        self.north = a;
        self.yaw = dir.dot(b).atan2(dir.dot(a));
        self.pitch = dir.dot(up).clamp(-1.0, 1.0).asin();
    }

    pub fn look(&self, sim: &Sim) -> Vec3 {
        let (a, b, up) = self.ground(sim);
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        ((a * cy + b * sy) * cp + up * sp).normalize()
    }

    /// The turn of the block that would be placed now.
    pub fn turn(&self, sim: &Sim, eye: Vec3, look: Vec3) -> u8 {
        if let Some(s) = &self.stroke {
            return s.turn;
        }
        let Some(aim) = &self.aim else { return self.tip * 4 + self.quarter };
        let point = eye + look * aim.hit.distance;
        let (v, normal) = self.free.unwrap_or((aim.hit.voxel, aim.hit.normal));
        let (look, point) = plan::along(sim.world().info(), v, look, point);
        let hit = Hit { voxel: v, normal, ..aim.hit };
        plan::turn_for(self.shape, look, &hit, point, sim.world().down_at(v), self.quarter, self.tip)
    }

    /// In the adventure the thing in the hand is the tool.
    fn fit_tool(&mut self, sim: &Sim) {
        if sim.mode() == Mode::Free {
            if self.tool == Tool::Thing {
                self.tool = Tool::Hand;
            }
            return;
        }
        if self.tool == Tool::Machines {
            return;
        }
        let mat = sim.adventure().held().and_then(|s| sim.mats().find(&s.key)).filter(|m| can_build(sim, *m));
        let tool = match mat {
            Some(_) if self.fine => Tool::Chisel,
            Some(_) => Tool::Builder,
            None => Tool::Thing,
        };
        if let Some(m) = mat {
            self.mat = sim.mats().get(m).key.clone();
        }
        if self.tool != tool {
            self.stroke = None;
        }
        self.tool = tool;
    }

    /// The power that G uses, of those that the raised Hearts gave.
    pub fn chosen_power(&self, sim: &Sim) -> Option<Power> {
        let all = sim.powers();
        let mine = Power::ALL[self.power % 6];
        if all.contains(&mine) { Some(mine) } else { all.first().copied() }
    }

    fn take_tool(&mut self, tool: Tool, game: &mut Game, cues: &mut Cues) {
        if self.tool == tool {
            return;
        }
        if game.sim.held().is_some() || game.sim.held_beast().is_some() {
            game.send(Command::Drop);
        }
        self.tool = tool;
        self.stroke = None;
        self.first_end = None;
        self.swing = 0.0;
        self.cool = self.cool.max(0.1);
        cues.play(Sound::Click, 0.25);
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Hands>();
    app.add_systems(Update, (look_and_walk, use_tools).chain().in_set(Part::Hands));
}

fn look_and_walk(
    time: Res<Time>,
    flow: Res<Flow>,
    settings: Res<Settings>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<AccumulatedMouseMotion>,
    game: Option<ResMut<Game>>,
    mut hands: ResMut<Hands>,
) {
    let (Some(mut game), h) = (game, &mut *hands) else { return };
    // Carry the view along with the ground.
    h.north = h.ground(&game.sim).0;
    if game.events.iter().any(|e| matches!(e, Event::Jumped)) && game.started {
        let dir = game.sim.look();
        h.face(&game.sim, dir);
    }
    if flow.page != Page::Play {
        if game.started {
            game.walk(Vec3::ZERO, false, false, h.flying);
            if std::mem::take(&mut h.drives) {
                game.send(Command::Machine(MachineCommand::Drive { forward: 0.0, steer: 0.0 }));
            }
        }
        h.armed = false;
        h.stroke = None;
        h.safety_view = false;
        return;
    }

    let speed = MOUSE * settings.mouse_speed;
    h.yaw = (h.yaw + mouse.delta.x * speed).rem_euclid(std::f32::consts::TAU);
    let side = if settings.mouse_upside_down { 1.0 } else { -1.0 };
    h.pitch = (h.pitch + mouse.delta.y * speed * side).clamp(-1.55, 1.55);
    let look = h.look(&game.sim);
    game.look(look);

    let one = |a: KeyCode| keys.pressed(a) as i32 as f32;
    let arrows = Vec2::new(
        one(KeyCode::ArrowRight) - one(KeyCode::ArrowLeft),
        one(KeyCode::ArrowUp) - one(KeyCode::ArrowDown),
    );
    // Beside or on a cart the arrow keys drive it, elsewhere they walk.
    let drives = (arrows != Vec2::ZERO || h.drives) && work::cart_near(&game.sim);
    if drives && (arrows != Vec2::ZERO || h.drives) {
        game.send(Command::Machine(MachineCommand::Drive { forward: arrows.y, steer: arrows.x }));
    }
    h.drives = drives && arrows != Vec2::ZERO;
    let steps = if drives { Vec2::ZERO } else { arrows };
    let (a, b, up) = h.ground(&game.sim);
    let (sy, cy) = h.yaw.sin_cos();
    let ahead = a * cy + b * sy;
    let right = b * cy - a * sy;
    let on = |a: f32, b: f32| (a + b).clamp(-1.0, 1.0);
    let mut dir = ahead * on(one(KeyCode::KeyW) - one(KeyCode::KeyS), steps.y)
        + right * on(one(KeyCode::KeyD) - one(KeyCode::KeyA), steps.x);
    dir = dir.normalize_or_zero();

    let space = keys.pressed(KeyCode::Space);
    if keys.just_pressed(KeyCode::Space) {
        let now = time.elapsed_secs();
        if settings.tap_to_fly && now - h.space_at < DOUBLE_TAP {
            h.flying ^= true;
            h.space_at = -1.0;
        } else {
            h.space_at = now;
        }
    }
    let p = game.sim.player();
    if h.flying || p.wet > 0.0 {
        dir += up * (space as i32 as f32 - keys.pressed(KeyCode::KeyC) as i32 as f32);
    }
    let jump = keys.just_pressed(KeyCode::Space) || space && p.on_ground;
    // With a tool that builds, Shift starts a stroke while the right button is down.
    let run = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let flying = h.flying;
    game.walk(dir.clamp_length_max(1.0), run, jump && !flying, flying);
}

/// The letter of a key as it is printed on it. Undo is on another place on German keyboards.
fn letter(e: &KeyboardInput) -> Option<char> {
    if let Key::Character(s) = &e.logical_key
        && let Some(c) = s.chars().next().filter(|c| c.is_ascii_alphabetic())
    {
        return Some(c.to_ascii_lowercase());
    }
    // With Ctrl held some systems report a control sign instead of the letter.
    match e.key_code {
        KeyCode::KeyZ => Some('z'),
        KeyCode::KeyY => Some('y'),
        _ => None,
    }
}

/// The right button with a thing of the bag in the hand. Returns the pause after it, or `None`
/// if the thing does nothing by itself.
fn use_thing(game: &mut Game, h: &Hands, eye: Vec3, look: Vec3) -> Option<f32> {
    let sim = &game.sim;
    let (slot, rules) = (sim.adventure().hand, sim.rules());
    let thing: Slot = sim.adventure().held()?.clone();
    let point = h.aim.as_ref().map(|a| work::point_of(eye, look, a));
    if let Some(tool) = rules.tools.get(&thing.key) {
        tool.shot.as_ref()?;
        game.send(Command::Life(LifeCommand::Shoot));
        return Some(0.5);
    }
    if rules.stations.contains_key(&thing.key) {
        game.send(Command::Life(LifeCommand::SetUp { station: thing.key, at: point? }));
        return Some(0.4);
    }
    let item = rules.items.get(&thing.key);
    let jar = item.and_then(|i| i.places.clone()).unwrap_or_else(|| thing.key.clone());
    if sim.packs().item(&jar).is_some() {
        let at = h.free.map(|f| sim.world().info().center(f.0));
        game.send(Command::UseItem { item: jar, at });
        return Some(0.5);
    }
    let item = item?;
    let c = if let Some(Aim { target: Target::Beast(beast), .. }) = h.aim {
        LifeCommand::Feed { beast, slot }
    } else if item.plant.is_some() {
        LifeCommand::Plant { seed: thing.key, at: point? }
    } else if item.food.is_some() {
        LifeCommand::Eat { slot }
    } else if item.light.is_some() {
        LifeCommand::Torch
    } else if item.guard.is_some() {
        LifeCommand::Shield { slot: Some(slot) }
    } else if item.places.is_some() {
        LifeCommand::SetUp { station: thing.key, at: point? }
    } else {
        return None;
    };
    game.send(Command::Life(c));
    Some(0.4)
}

#[allow(clippy::too_many_arguments)]
fn use_tools(
    time: Res<Time>,
    mut flow: ResMut<Flow>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    buttons: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    feed: Res<Feed>,
    game: Option<ResMut<Game>>,
    mut hands: ResMut<Hands>,
    mut juice: ResMut<Juice>,
    mut cues: ResMut<Cues>,
) {
    let typed: Vec<KeyboardInput> = typed.read().cloned().collect();
    let Some(mut game) = game else { return };
    if flow.page != Page::Play {
        return;
    }
    let h = &mut *hands;
    let dt = time.delta_secs();
    h.swing = (h.swing - dt * 4.0).max(0.0);
    h.cool = (h.cool - dt).max(-0.05);
    if !h.armed {
        h.armed = !buttons.any_pressed([MouseButton::Left, MouseButton::Right]);
    }
    let adventure = game.sim.mode() == Mode::Adventure;
    h.fit_tool(&game.sim);

    // ---- choosing ----
    let numbers = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
    ];
    // The place in the row at the bottom: a tool, or in the adventure a place of the bag.
    let choose = |i: usize, h: &mut Hands, game: &mut Game, cues: &mut Cues| {
        if adventure && i < BELT {
            game.send(Command::Life(LifeCommand::Hand { slot: i }));
            h.take_tool(Tool::Thing, game, cues);
            h.stroke = None;
            h.cool = h.cool.max(0.1);
        } else {
            h.take_tool(Tool::ALL[i], game, cues);
        }
    };
    if let Some(i) = numbers.into_iter().position(|k| keys.just_pressed(k)) {
        choose(i, h, &mut game, &mut cues);
    }
    let line = if scroll.unit == MouseScrollUnit::Line { 1.0 } else { 80.0 };
    h.wheel += scroll.delta.y / line;
    let notches = h.wheel.trunc();
    h.wheel -= notches;
    let holds = game.sim.held().is_some() || game.sim.held_beast().is_some();
    if notches != 0.0 {
        if holds {
            game.send(Command::AdjustHeld { nearer: notches * 0.35, turn: Quat::IDENTITY });
        } else {
            let i = match Tool::ALL.iter().position(|t| *t == h.tool) {
                Some(i) if !adventure || h.tool == Tool::Machines => i,
                _ => game.sim.adventure().hand.min(BELT - 1),
            };
            choose((i as i32 - notches as i32).rem_euclid(8) as usize, h, &mut game, &mut cues);
        }
    }

    let (eye, look) = (feed.eye(game.between()), h.look(&game.sim));
    let up = game.sim.player().up;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if keys.just_pressed(KeyCode::KeyR) {
        if let Some(s) = &mut h.stroke {
            s.other_plane();
        } else if holds {
            let axis = if shift { look.cross(up).normalize_or(Vec3::X) } else { up };
            let turn = Quat::from_axis_angle(axis, std::f32::consts::FRAC_PI_4);
            game.send(Command::AdjustHeld { nearer: 0.0, turn });
        } else if matches!(h.tool, Tool::Builder | Tool::Machines) {
            if shift {
                h.tip = (h.tip + 1) % 6;
            } else {
                h.quarter = (h.quarter + 1) % 4;
            }
        }
        cues.play(Sound::Click, 0.2);
    }
    if keys.just_pressed(KeyCode::KeyF) {
        match h.tool {
            Tool::Builder | Tool::Chisel if adventure || h.tool == Tool::Builder => {
                // In the adventure the single voxel is one more shape: there is no chisel.
                let n = BlockShape::ALL.len();
                let all = n + adventure as usize;
                let i = if h.fine { n } else { BlockShape::ALL.iter().position(|s| *s == h.shape).unwrap_or(0) };
                let next = (i + if shift { all - 1 } else { 1 }) % all;
                h.fine = next == n;
                h.shape = BlockShape::ALL[next.min(n - 1)];
                (h.quarter, h.tip) = (0, 0);
                cues.play(Sound::Click, 0.2);
            }
            Tool::Machines => {
                let all = Work::all(&game.sim);
                let i = all.iter().position(|w| w.word() == h.work).unwrap_or(0);
                h.work = all[(i + if shift { all.len() - 1 } else { 1 }) % all.len()].word();
                (h.quarter, h.tip, h.first_end) = (0, 0, None);
                cues.play(Sound::Click, 0.2);
            }
            Tool::Jar => {
                let n = jars(&game.sim).len();
                h.jar = (h.jar + 1) % n.max(1);
                if n < 2 {
                    juice.say("Chests on the island hold other jars.");
                }
                cues.play(Sound::Click, 0.2);
            }
            _ => {}
        }
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if ctrl {
        for e in typed.iter().filter(|e| e.state == ButtonState::Pressed) {
            match letter(e) {
                Some('z') if shift => game.send(Command::Redo),
                Some('z') => game.send(Command::Undo),
                Some('y') => game.send(Command::Redo),
                _ => {}
            }
        }
    }
    h.safety_view = keys.pressed(KeyCode::KeyV);
    if keys.just_pressed(KeyCode::KeyG) {
        let all = game.sim.powers();
        match h.chosen_power(&game.sim) {
            Some(p) if !shift => game.send(Command::Power { power: p }),
            Some(p) => {
                let i = all.iter().position(|o| *o == p).unwrap_or(0);
                let next = all[(i + 1) % all.len()];
                h.power = next as usize;
                cues.play(Sound::Click, 0.2);
            }
            None if game.sim.hearts().len() > 1 => juice.say("Each Heart that you raise gives you a power."),
            None => {}
        }
    }
    if adventure {
        if keys.just_pressed(KeyCode::KeyT) {
            game.send(Command::Life(LifeCommand::Torch));
        }
        if keys.just_pressed(KeyCode::KeyQ) {
            let slot = game.sim.adventure().hand;
            game.send(Command::Life(LifeCommand::PutAway { slot, all: shift }));
        }
    }

    // ---- aiming ----
    h.aim = game.sim.aim_from(eye, look, REACH_M - 0.3);
    h.free = h.aim.as_ref().and_then(|a| plan::free_voxel(&game.sim, a, eye, look));
    h.prompt = None;
    look_at_part(&game.sim, h, dt);
    let mut used = keys.just_pressed(KeyCode::KeyE);
    let mut hit_the_bell = false;
    if !holds {
        let fixture = h.aim.as_ref().and_then(|a| match a.target {
            Target::World(at) => game.sim.fixtures().iter().find(|f| f.owns(game.sim.world(), at)).map(|f| (at, f)),
            _ => None,
        });
        let marks = game.sim.landmarks();
        let bell = marks.hearth_radius > 0.0
            && marks.bell.distance(eye) < BELL_M
            && plan::looks_at(eye, look, marks.bell, 1.0);
        let station = h.aim.as_ref().filter(|a| a.hit.distance < BELL_M).and_then(|a| match a.target {
            Target::World(at) => game.sim.station_at(at),
            _ => None,
        });
        if game.sim.lies_in_bed() {
            h.prompt = Some("E  Get up".into());
            if used {
                game.send(Command::Life(LifeCommand::Sleep { on: false }));
                used = false;
            }
        } else if let Some((at, f)) = fixture {
            let words = match (f.kind, f.open) {
                (FixtureKind::Door, false) => "E  Open the door",
                (FixtureKind::Door, true) => "E  Shut the door",
                (FixtureKind::Lever, _) => "E  Pull the lever",
                (FixtureKind::Chest, false) => "E  Open the chest",
                (FixtureKind::Chest, true) => "E  Shut the chest",
            };
            h.prompt = Some(words.into());
            if used {
                game.send(Command::Use { at });
                used = false;
            }
        } else if let Some(i) = station {
            let key = game.sim.adventure().stations[i].key.clone();
            let def = game.sim.rules().stations.get(&key);
            let name = game.sim.rules().name(&key).to_string();
            if def.is_some_and(|d| d.bed) {
                h.prompt = Some("E  Sleep until morning".into());
                if used {
                    game.send(Command::Life(LifeCommand::Sleep { on: true }));
                }
            } else {
                h.prompt = Some(format!("E  {name}"));
                if used {
                    cues.play_name("bag_open", 1.0, eye);
                    flow.go(Page::Bag);
                }
            }
            used = false;
        } else if let Some((target, part, _)) = &h.part {
            h.prompt = Some(part.words.clone());
            if used {
                game.send(Command::Machine(MachineCommand::Use { target: *target }));
                (used, h.part) = (false, None);
            }
        } else if bell {
            hit_the_bell = true;
            h.prompt = game.sim.goal().quake_left.is_none().then(|| "E  Ring the bell".into());
            if used {
                game.send(Command::RingBell);
                used = false;
            }
        } else if let Some(a) = &h.aim
            && a.hit.distance < BELL_M
        {
            let light = |id| game.sim.bodies().mass(id) <= tp_sim::MAX_CARRY;
            let friend = |n| game.sim.adventure().tames.iter().any(|t| t.beast == n && t.is_tame());
            let words = match a.target {
                Target::Beast(n) if friend(n) => Some("E  Pick it up    Shift + E  Follow, wait, go"),
                Target::Beast(_) => Some("E  Pick it up"),
                Target::Body(id, _) if light(id) => Some("E  Pick it up"),
                _ => None,
            };
            h.prompt = words.map(String::from);
            if let Target::Beast(beast) = a.target
                && used
                && shift
                && friend(beast)
            {
                game.send(Command::Life(LifeCommand::Order { beast }));
                used = false;
            }
        }
    }
    if used {
        // Mods can listen for this: their blocks may do something.
        if let Some(Aim { target: Target::World(at), .. }) = h.aim {
            game.send(Command::Use { at });
        }
        // The simulation answers, also when it is too heavy or nothing is there.
        game.send(Command::Grab);
    }

    // The creatures look at what the player shows.
    let shows = h.tool.builds().then(|| h.material(&game.sim));
    if shows != h.shown {
        h.shown = shows;
        game.send(Command::Show { mat: shows });
    }

    let picks = buttons.just_pressed(MouseButton::Middle)
        || buttons.just_pressed(MouseButton::Left)
            && (keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight));
    if picks {
        if let Some(a) = &h.aim
            && !matches!(a.target, Target::Beast(_) | Target::Critter(_))
            && can_build(&game.sim, a.hit.mat)
        {
            let key = game.sim.mats().get(a.hit.mat).key.clone();
            if adventure {
                let bag = &game.sim.adventure().bag;
                match bag.find(&key) {
                    Some(slot) if slot < BELT => choose(slot, h, &mut game, &mut cues),
                    Some(from) => {
                        let to = game.sim.adventure().hand;
                        game.send(Command::Life(LifeCommand::Swap { from, to }));
                        h.take_tool(Tool::Thing, &mut game, &mut cues);
                    }
                    None => juice.say(format!("You have no {}.", game.sim.rules().name(&key))),
                }
            } else {
                h.mat = key;
                if !h.tool.builds() {
                    h.take_tool(Tool::Builder, &mut game, &mut cues);
                }
            }
            cues.play(Sound::Click, 0.35);
        }
        h.armed = false;
        return;
    }
    if !h.armed {
        return;
    }

    // ---- the two buttons ----
    let fires = |b: MouseButton, cool: f32| buttons.just_pressed(b) || buttons.pressed(b) && cool <= 0.0;
    let left = fires(MouseButton::Left, h.cool);
    let right = fires(MouseButton::Right, h.cool);
    let target = h.aim.as_ref().map(|a| (a.target, a.hit.normal));
    let free = h.free.map(|f| f.0);
    let done = |h: &mut Hands, seconds: f32| {
        // What is left of the last wait counts, so that the pace stays even.
        h.cool = h.cool.min(0.0) + seconds;
        h.swing = 1.0;
    };
    if holds {
        // Full hands: the tool has to wait.
        if buttons.just_pressed(MouseButton::Left) {
            game.send(Command::Throw);
            done(h, 0.4);
        } else if buttons.just_pressed(MouseButton::Right) {
            game.send(Command::Drop);
            done(h, 0.3);
        }
        return;
    }
    if adventure && left && h.stroke.is_none() {
        // One blow with what is in the hand. The rules know its reach, power and pause.
        let pause = game.sim.adventure().blow(game.sim.rules()).pause;
        done(h, pause.max(0.1));
        if hit_the_bell && buttons.just_pressed(MouseButton::Left) {
            game.send(Command::RingBell);
        } else if h.tool == Tool::Machines && h.work == "rope" {
            game.send(Command::Machine(MachineCommand::CutRope));
        } else if let Some((target, normal)) = target {
            game.send(Command::Dig { target, normal, tool: DigTool::Pick });
        }
        return;
    }
    match h.tool {
        Tool::Thing => {
            if right {
                match use_thing(&mut game, h, eye, look) {
                    Some(pause) => done(h, pause),
                    None if buttons.just_pressed(MouseButton::Right) => {
                        game.send(Command::Grab);
                        done(h, 0.3);
                    }
                    None => {}
                }
            }
        }
        Tool::Machines => {
            let work = Work::find(&h.work);
            if left {
                done(h, 0.2);
                if work == Work::Rope {
                    game.send(Command::Machine(MachineCommand::CutRope));
                } else if h.first_end.take().is_none()
                    && let Some((target, normal)) = target
                {
                    game.send(Command::Dig { target, normal, tool: DigTool::Chisel });
                }
            } else if buttons.just_pressed(MouseButton::Right)
                && let Some(aim) = h.aim
            {
                let (quarter, mirror) = (h.quarter, h.tip & 1 == 1);
                done(h, 0.2);
                if let Some(c) = work::click(h, &work, &aim, quarter, mirror) {
                    game.send(c);
                }
                cues.play(Sound::Click, 0.3);
            }
        }
        Tool::Hand => {
            if left {
                done(h, 0.4);
                if hit_the_bell && buttons.just_pressed(MouseButton::Left) {
                    game.send(Command::RingBell);
                } else if let Some((target, normal)) = target {
                    game.send(Command::Dig { target, normal, tool: DigTool::Hand });
                }
            } else if buttons.just_pressed(MouseButton::Right) {
                game.send(Command::Grab);
                done(h, 0.3);
            }
        }
        Tool::Pick => {
            if left || right {
                done(h, if left { 0.25 } else { 0.35 });
                if let Some((target, normal)) = target {
                    let tool = if left { DigTool::Pick } else { DigTool::Notch };
                    game.send(Command::Dig { target, normal, tool });
                }
            }
        }
        Tool::Builder => {
            let mat = h.material(&game.sim);
            if let Some(mut s) = h.stroke {
                s.follow(game.sim.world().info(), eye, look);
                h.stroke = Some(s);
                if buttons.just_pressed(MouseButton::Left) {
                    h.stroke = None;
                    h.armed = false;
                } else if !buttons.pressed(MouseButton::Right) {
                    h.stroke = None;
                    let turn = h.turn(&game.sim, eye, look);
                    game.send(Command::Fill { min: s.lo(), max: s.hi(), shape: h.shape, turn, mat });
                    done(h, 0.2);
                }
            } else if shift && buttons.just_pressed(MouseButton::Right) {
                let turn = h.turn(&game.sim, eye, look);
                h.stroke = h.free.map(|(v, normal)| Stroke::new(v >> 2, normal, turn));
            } else if left {
                done(h, 0.125);
                if let Some((target, normal)) = target {
                    game.send(Command::Dig { target, normal, tool: DigTool::Block });
                }
            } else if right {
                done(h, 0.125);
                if let Some(v) = free {
                    let turn = h.turn(&game.sim, eye, look);
                    game.send(Command::PlaceBlock { leaf: v >> 2, shape: h.shape, turn, mat });
                }
            }
        }
        Tool::Chisel => {
            if left {
                done(h, 0.125);
                if let Some((target, normal)) = target {
                    game.send(Command::Dig { target, normal, tool: DigTool::Chisel });
                }
            } else if right {
                done(h, 0.125);
                if let Some(at) = free {
                    let mat = h.material(&game.sim);
                    game.send(Command::SetVoxel { at, mat });
                }
            }
        }
        Tool::Jar => {
            let Some(item) = h.jar_name(&game.sim) else { return };
            if left {
                done(h, 0.5);
                game.send(Command::UseItem { item, at: None });
            } else if right && let Some(v) = free {
                done(h, 0.5);
                let at = game.sim.world().info().center(v);
                game.send(Command::UseItem { item, at: Some(at) });
            }
        }
        Tool::Torch => {
            if left {
                done(h, 0.25);
                if let Some((target, _)) = target {
                    game.send(Command::Ignite { target });
                }
            } else if right && let (Some(at), Some(mat)) = (free, game.sim.mats().find("core:lamp")) {
                done(h, 0.25);
                game.send(Command::SetVoxel { at, mat });
            }
        }
        Tool::Bucket => {
            if left && let Some(at) = free {
                done(h, 0.3);
                game.send(Command::Pour { at });
            } else if right {
                done(h, 0.3);
                let (w, t) = (game.sim.world(), game.sim.mats());
                let wet = w.raycast_where(eye, look, REACH_M - 0.3, |m| t.is_liquid(m) || t.is_solid(m));
                match wet.filter(|hit| t.is_liquid(hit.mat)) {
                    Some(hit) if w.info().center(hit.voxel).distance(game.sim.player().eye()) < REACH_M => {
                        game.send(Command::Scoop { at: hit.voxel });
                    }
                    _ => juice.say("Point the bucket at water."),
                }
            }
        }
    }
}

/// Asks what the part of a machine in view would do. For a large machine that is slow, so the
/// same part is asked only four times per second.
fn look_at_part(sim: &Sim, h: &mut Hands, dt: f32) {
    let near = h.aim.as_ref().filter(|a| a.hit.distance < BELL_M + 2.0 && !sim.machines().is_empty());
    let Some(target) = near.map(|a| a.target).filter(|t| matches!(t, Target::World(_) | Target::Body(..))) else {
        h.part = None;
        return;
    };
    if let Some((at, _, age)) = &mut h.part
        && work::same_part(sim, *at, target)
    {
        *age += dt;
        if *age < 0.25 {
            *at = target;
            return;
        }
    }
    h.part = work::look_at(sim, target).map(|l| (target, l, 0.0));
}
