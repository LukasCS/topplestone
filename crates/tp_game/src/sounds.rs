//! Plays the sounds that `tp_sound` computes. Without the audio part of Bevy (tests, pictures)
//! the wishes are only counted.

use crate::play::Game;
use crate::settings::Settings;
use crate::{Flow, Page, Part};
use bevy::audio::{AudioPlugin, AudioSinkPlayback, Volume};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use std::collections::VecDeque;
use tp_core::{Mat, hash01};
use tp_render::VoxelCamera;
use tp_sim::HeartState;
use tp_sound::{Sound, Stuff};

/// New sounds in one picture, and sounds at the same time.
const PER_PICTURE: usize = 8;
const AT_ONCE: usize = 28;
/// Quieter than this is not played.
const TOO_QUIET: f32 = 0.012;

struct Cue {
    sound: Sound,
    gain: f32,
    speed: f32,
}

/// Sounds that should start now.
#[derive(Resource, Default)]
pub struct Cues {
    list: Vec<Cue>,
    pub ear: Vec3,
    made: i32,
    /// Everything asked for since the start, for tests.
    pub asked: u64,
}

impl Cues {
    /// A sound in the head of the player.
    pub fn play(&mut self, sound: Sound, gain: f32) {
        self.asked += 1;
        self.made = self.made.wrapping_add(1);
        // No two hits sound the same.
        let speed = match sound {
            Sound::Bell | Sound::Chord | Sound::HeartPing => 1.0,
            _ => 0.92 + 0.16 * hash01(5, 0, IVec3::new(self.made, 0, 0), 77),
        };
        self.list.push(Cue { sound, gain, speed });
    }

    /// A sound in the world. `carry` = metres at which it is half as loud.
    pub fn play_at(&mut self, sound: Sound, gain: f32, at: Vec3, carry: f32) {
        let gain = gain / (1.0 + at.distance(self.ear) / carry.max(0.1));
        if gain > TOO_QUIET {
            self.play(sound, gain);
        }
    }
}

pub fn stuff(sim: &tp_sim::Sim, m: Mat) -> Stuff {
    Stuff::from_name(&sim.mats().get(m).sound)
}

#[derive(Resource, Default)]
struct Library {
    ready: HashMap<Sound, Handle<AudioSource>>,
    /// Still to be made, a few per picture.
    todo: VecDeque<Sound>,
}

/// Marks a sound that runs all the time and only gets louder and quieter.
#[derive(Component)]
struct Loop {
    sound: Sound,
    now: f32,
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Cues>();
    if app.is_plugin_added::<AudioPlugin>() {
        app.insert_resource(Library { todo: Sound::all().into(), ..default() })
            .add_systems(Update, (make, start, run_loops).chain().after(Part::Screen));
    } else {
        app.add_systems(Update, (|mut cues: ResMut<Cues>| cues.list.clear()).after(Part::Screen));
    }
}

fn make(mut lib: ResMut<Library>, mut files: ResMut<Assets<AudioSource>>, mut commands: Commands) {
    // Two per picture: the whole set needs about a tenth of a second.
    for _ in 0..2 {
        let Some(sound) = lib.todo.pop_front() else { return };
        let source = files.add(AudioSource { bytes: tp_sound::wav(sound, 0).into() });
        if sound.loops() {
            let quiet = PlaybackSettings { volume: Volume::Linear(0.0), paused: true, ..PlaybackSettings::LOOP };
            commands.spawn((AudioPlayer(source.clone()), quiet, Loop { sound, now: 0.0 }));
        }
        lib.ready.insert(sound, source);
    }
}

fn start(
    lib: Res<Library>,
    settings: Res<Settings>,
    mut cues: ResMut<Cues>,
    live: Query<(), (With<AudioPlayer>, Without<Loop>)>,
    mut commands: Commands,
) {
    let mut list = std::mem::take(&mut cues.list);
    list.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    let room = AT_ONCE.saturating_sub(live.iter().count()).min(PER_PICTURE);
    // A blast or the bell is heard also when the list is full.
    let loud = list.iter().take_while(|c| c.gain > 0.5).count().min(PER_PICTURE);
    for c in list.into_iter().take(room.max(loud)) {
        let Some(source) = lib.ready.get(&c.sound) else { continue };
        let volume = Volume::Linear(c.gain * settings.volume);
        commands.spawn((
            AudioPlayer(source.clone()),
            PlaybackSettings { volume, speed: c.speed, ..PlaybackSettings::DESPAWN },
        ));
    }
}

/// How loud the fire, the Heart and the quake are now.
pub fn loop_gains(sim: &tp_sim::Sim, ear: Vec3) -> [(Sound, f32); 3] {
    let near = |at: Vec3, carry: f32| 1.0 / (1.0 + (at.distance(ear) / carry).powi(2));
    let fire: f32 = sim
        .burning()
        .iter()
        .step_by(1 + sim.burning().len() / 64)
        .map(|v| near(tp_core::voxel_center(*v), 5.0))
        .fold(0.0, f32::max);
    let marks = sim.landmarks();
    let heart = match (sim.goal().heart, sim.heart_place()) {
        (HeartState::Awake { .. }, Some(at)) => {
            // It is glad to be home.
            let home = 0.35 + 0.65 * (1.0 - at.distance(marks.hearth) / 50.0).clamp(0.0, 1.0);
            near(at, 6.0) * home
        }
        (HeartState::Asleep { .. }, Some(at)) => near(at, 3.0) * 0.3,
        _ => 0.0,
    };
    let quake = match sim.goal().quake_left {
        // It swells and fades.
        Some(left) => (left * 0.7).min((tp_sim::QUAKE_SECONDS - left) * 1.5).clamp(0.0, 1.0),
        None => 0.0,
    };
    let fire = fire * (0.4 + sim.burning().len() as f32 / 300.0).min(1.0);
    [(Sound::Fire, fire), (Sound::HeartHum, heart * 0.7), (Sound::Quake, quake)]
}

fn run_loops(
    time: Res<Time>,
    flow: Res<Flow>,
    settings: Res<Settings>,
    game: Option<Res<Game>>,
    eye: Query<&Transform, With<VoxelCamera>>,
    mut loops: Query<(&mut Loop, &mut AudioSink)>,
) {
    let Some(game) = game else { return };
    let ear = eye.iter().next().map_or(Vec3::ZERO, |t| t.translation);
    let gains = loop_gains(&game.sim, ear);
    let quiet = flow.page != Page::Play && flow.page != Page::Pick;
    for (mut l, mut sink) in &mut loops {
        let want = gains.iter().find(|g| g.0 == l.sound).map_or(0.0, |g| g.1);
        let want = if quiet { 0.0 } else { want };
        l.now += (want - l.now) * (time.delta_secs() * 6.0).min(1.0);
        if l.now < 0.004 {
            if !sink.is_paused() {
                sink.pause();
            }
        } else {
            sink.set_volume(Volume::Linear(l.now * settings.volume));
            if sink.is_paused() {
                sink.play();
            }
        }
    }
}
