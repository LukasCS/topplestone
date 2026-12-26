//! Keys and mouse: walking, looking, the seven tools. Everything becomes a `Command`.

use crate::flow::{Flow, Page};
use crate::juice::Juice;
use crate::plan::{self, Stroke};
use crate::play::Game;
use crate::settings::Settings;
use crate::sounds::Cues;
use crate::{Part, feed::Feed};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use tp_core::{BlockShape, FixtureKind, Mat, NEVER_BREAKS, voxel_center};
use tp_sim::{Aim, Command, DigTool, Event, REACH_M, Sim, Target};
use tp_sound::Sound;

/// Radians per count of the mouse at speed 1.
const MOUSE: f32 = 0.0021;
const DOUBLE_TAP: f32 = 0.3;
/// The hand does not reach as far as the tools.
const BELL_M: f32 = 6.0;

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
}

impl Tool {
    pub const ALL: [Tool; 7] =
        [Tool::Hand, Tool::Pick, Tool::Builder, Tool::Chisel, Tool::Jar, Tool::Torch, Tool::Bucket];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Hand => "Hand",
            Tool::Pick => "Pick",
            Tool::Builder => "Builder",
            Tool::Chisel => "Chisel",
            Tool::Jar => "Jar",
            Tool::Torch => "Torch",
            Tool::Bucket => "Bucket",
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
    pub yaw: f32,
    pub pitch: f32,
    pub flying: bool,
    pub stroke: Option<Stroke>,
    /// What the crosshair points at.
    pub aim: Option<Aim>,
    /// The free voxel in front of it, and the side.
    pub free: Option<(IVec3, IVec3)>,
    /// What E would do.
    pub prompt: Option<&'static str>,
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
            yaw: 0.0,
            pitch: 0.0,
            flying: false,
            stroke: None,
            aim: None,
            free: None,
            prompt: None,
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
            shape: self.shape,
            flying: sim.player().flying,
            ..Hands::default()
        };
        self.face(sim, sim.look());
    }

    /// Two directions along the ground: ahead at yaw 0, and to its right.
    fn ground(sim: &Sim) -> (Vec3, Vec3, Vec3) {
        let down = sim.player().down;
        let (up, a) = (down.up(), down.sides()[0].as_vec3());
        (a, a.cross(up), up)
    }

    pub fn face(&mut self, sim: &Sim, dir: Vec3) {
        let (a, b, up) = Hands::ground(sim);
        self.yaw = dir.dot(b).atan2(dir.dot(a));
        self.pitch = dir.dot(up).clamp(-1.0, 1.0).asin();
    }

    pub fn look(&self, sim: &Sim) -> Vec3 {
        let (a, b, up) = Hands::ground(sim);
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
        plan::turn_for(self.shape, look, &aim.hit, point, sim.player().down, self.quarter, self.tip)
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
    if game.events.iter().any(|e| matches!(e, Event::Jumped)) && game.started {
        let dir = game.sim.look();
        h.face(&game.sim, dir);
    }
    if flow.page != Page::Play {
        if game.started {
            game.walk(Vec3::ZERO, false, false, h.flying);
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

    let down = |a: KeyCode, b: KeyCode| (keys.pressed(a) || keys.pressed(b)) as i32 as f32;
    let (a, b, up) = Hands::ground(&game.sim);
    let (sy, cy) = h.yaw.sin_cos();
    let ahead = a * cy + b * sy;
    let right = b * cy - a * sy;
    let mut dir = ahead * (down(KeyCode::KeyW, KeyCode::ArrowUp) - down(KeyCode::KeyS, KeyCode::ArrowDown))
        + right * (down(KeyCode::KeyD, KeyCode::ArrowRight) - down(KeyCode::KeyA, KeyCode::ArrowLeft));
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

#[allow(clippy::too_many_arguments)]
fn use_tools(
    time: Res<Time>,
    flow: Res<Flow>,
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

    // ---- choosing ----
    let numbers = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
    ];
    for (k, tool) in numbers.into_iter().zip(Tool::ALL) {
        if keys.just_pressed(k) {
            h.take_tool(tool, &mut game, &mut cues);
        }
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
            let i = Tool::ALL.iter().position(|t| *t == h.tool).unwrap_or(0) as i32;
            let next = Tool::ALL[(i - notches as i32).rem_euclid(7) as usize];
            h.take_tool(next, &mut game, &mut cues);
        }
    }

    let (eye, look) = (feed.eye(game.between()), h.look(&game.sim));
    let up = game.sim.player().down.up();
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if keys.just_pressed(KeyCode::KeyR) {
        if let Some(s) = &mut h.stroke {
            s.other_plane();
        } else if holds {
            let axis = if shift { look.cross(up).normalize_or(Vec3::X) } else { up };
            let turn = Quat::from_axis_angle(axis, std::f32::consts::FRAC_PI_4);
            game.send(Command::AdjustHeld { nearer: 0.0, turn });
        } else if h.tool == Tool::Builder {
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
            Tool::Builder => {
                let i = BlockShape::ALL.iter().position(|s| *s == h.shape).unwrap_or(0);
                let n = BlockShape::ALL.len();
                h.shape = BlockShape::ALL[(i + if shift { n - 1 } else { 1 }) % n];
                (h.quarter, h.tip) = (0, 0);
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

    // ---- aiming ----
    h.aim = game.sim.aim_from(eye, look, REACH_M - 0.3);
    h.free = h.aim.as_ref().and_then(|a| plan::free_voxel(&game.sim, a, eye, look));
    h.prompt = None;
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
        if let Some((at, f)) = fixture {
            h.prompt = Some(match (f.kind, f.open) {
                (FixtureKind::Door, false) => "E  Open the door",
                (FixtureKind::Door, true) => "E  Shut the door",
                (FixtureKind::Lever, _) => "E  Pull the lever",
                (FixtureKind::Chest, false) => "E  Open the chest",
                (FixtureKind::Chest, true) => "E  Shut the chest",
            });
            if used {
                game.send(Command::Use { at });
                used = false;
            }
        } else if bell {
            hit_the_bell = true;
            h.prompt = game.sim.goal().quake_left.is_none().then_some("E  Ring the bell");
            if used {
                game.send(Command::RingBell);
                used = false;
            }
        } else if let Some(a) = &h.aim
            && a.hit.distance < BELL_M
        {
            let light = |id| game.sim.bodies().mass(id) <= tp_sim::MAX_CARRY;
            h.prompt = match a.target {
                Target::Beast(_) => Some("E  Pick it up"),
                Target::Body(id, _) if light(id) => Some("E  Pick it up"),
                _ => None,
            };
        }
    }
    if used {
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
            && !matches!(a.target, Target::Beast(_))
            && can_build(&game.sim, a.hit.mat)
        {
            h.mat = game.sim.mats().get(a.hit.mat).key.clone();
            if !h.tool.builds() {
                h.take_tool(Tool::Builder, &mut game, &mut cues);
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
    match h.tool {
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
                s.follow(eye, look);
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
                game.send(Command::UseItem { item, at: Some(plan::middle(v)) });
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
                    Some(hit) if voxel_center(hit.voxel).distance(game.sim.player().eye()) < REACH_M => {
                        game.send(Command::Scoop { at: hit.voxel });
                    }
                    _ => juice.say("Point the bucket at water."),
                }
            }
        }
    }
}
