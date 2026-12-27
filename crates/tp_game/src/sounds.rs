//! Joins the mixing desk of `tp_sound` to the game: one endless stream with sounds, air and
//! music. Without the audio part of Bevy (tests, pictures) the wishes are only counted.

use crate::play::Game;
use crate::settings::Settings;
use crate::{Flow, Part};
use bevy::audio::{AddAudioSource, AudioPlugin, ChannelCount, Decodable, SampleRate, Source};
use bevy::prelude::*;
use std::sync::Mutex;
use std::time::Duration;
use tp_core::Mat;
use tp_render::VoxelCamera;
use tp_sim::tp_adventure::beasts::{Mind, NightState};
use tp_sim::tp_worldgen::{Climate, climate_at};
use tp_sim::{Event, HeartState, Mode, WorldKind};
use tp_sound::music::fall_size;
use tp_sound::{Cue, Desk, Place, Scene, Sound, Stream, Stuff};

/// What only other parts of the game know. They write it here whenever it changes.
#[derive(Clone, Copy, Debug)]
pub struct Told {
    /// 0 at midnight, 1 at noon.
    pub day: f32,
    /// 0 is peace, 1 is a fight for life.
    pub danger: f32,
    /// Raised Hearts.
    pub hearts: u8,
    /// The climate at the feet of the player. `None`: the ground below him decides.
    pub climate: Option<Place>,
    pub under_water: bool,
}

/// Takes all wishes for sounds.
#[derive(Resource)]
pub struct Cues {
    pub desk: Desk,
    pub told: Told,
    /// Set by the events of the simulation; the listener follows the camera.
    pub ear: Vec3,
    /// Everything asked for since the start, for tests.
    pub asked: u64,
}

impl Cues {
    /// A sound in the head of the player.
    pub fn play(&mut self, sound: Sound, gain: f32) {
        self.asked += 1;
        self.desk.play(sound, gain);
    }

    /// A sound in the world. `carry` = metres at which it is half as loud.
    pub fn play_at(&mut self, sound: Sound, gain: f32, at: Vec3, carry: f32) {
        self.asked += 1;
        self.desk.play_far(sound, gain, at.to_array(), carry);
    }

    /// By its name: for the events of `tp_adventure` and for `play_sound` of mod scripts.
    pub fn play_name(&mut self, name: &str, gain: f32, at: Vec3) -> bool {
        self.asked += 1;
        self.desk.play_name(name, gain, Some(at.to_array()))
    }
}

pub fn stuff(sim: &tp_sim::Sim, m: Mat) -> Stuff {
    Stuff::from_name(&sim.mats().get(m).sound)
}

/// The stream waits in here until Bevy starts it.
#[derive(Asset, TypePath)]
struct Mix(Mutex<Option<Stream>>);

/// The stream while it is played. A second player of the same stream would be silent.
struct Playing(Option<Stream>);

impl Iterator for Playing {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        self.0.as_mut()?.next()
    }
}

impl Source for Playing {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        const { ChannelCount::new(2).unwrap() }
    }

    fn sample_rate(&self) -> SampleRate {
        const { SampleRate::new(tp_sound::RATE).unwrap() }
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for Mix {
    type Decoder = Playing;

    fn decoder(&self) -> Playing {
        Playing(self.0.lock().unwrap_or_else(|e| e.into_inner()).take())
    }
}

pub(crate) fn build(app: &mut App) {
    // Every start of the game begins with another song.
    let (desk, stream) = tp_sound::desk::open(crate::web::fresh_number());
    let told = Told { day: 1.0, danger: 0.0, hearts: 0, climate: None, under_water: false };
    app.insert_resource(Cues { desk, told, ear: Vec3::ZERO, asked: 0 });
    if app.is_plugin_added::<AudioPlugin>() {
        app.add_audio_source::<Mix>();
        let mix = app.world_mut().resource_mut::<Assets<Mix>>().add(Mix(Mutex::new(Some(stream))));
        app.world_mut().spawn((AudioPlayer(mix), PlaybackSettings::ONCE));
        app.add_systems(Update, run.after(Part::Screen));
    }
}

/// What is looked at only a few times per second.
#[derive(Default)]
struct Look {
    wait: f32,
    deep: f32,
    place: Place,
    /// Seconds that the ground has been of another kind.
    other: f32,
}

fn run(
    time: Res<Time>,
    flow: Res<Flow>,
    settings: Res<Settings>,
    game: Option<Res<Game>>,
    eye: Query<&Transform, With<VoxelCamera>>,
    mut cues: ResMut<Cues>,
    mut look: Local<Look>,
) {
    let dt = time.delta_secs();
    let cues = &mut *cues;
    cues.desk.prepare();
    cues.desk.volumes = tp_sound::Volumes {
        all: settings.volume,
        music: settings.music,
        effects: settings.effects,
        air: settings.air,
    };
    if let Some(game) = &game {
        tell(&game.sim, &mut cues.told);
    }

    let title = game.as_ref().is_none_or(|g| !g.started);
    let mut scene = Scene {
        title,
        day: cues.told.day,
        danger: cues.told.danger,
        hearts: cues.told.hearts,
        under_water: cues.told.under_water && !title,
        paused: !title && !flow.page.runs(),
        ..Scene::default()
    };
    if let (Some(game), Some(eye)) = (&game, eye.iter().next()) {
        let sim = &game.sim;
        let ear = eye.translation;
        cues.desk.listen(ear.to_array(), eye.forward().to_array(), eye.up().to_array());
        if !title {
            let up = sim.player().up;
            look.wait -= dt;
            if look.wait <= 0.0 {
                look.wait = 0.25;
                look.deep = covered(sim, ear, up);
                let place = cues.told.climate.unwrap_or_else(|| place_of(sim, up, look.place));
                look.other = if place == look.place { 0.0 } else { look.other + 0.25 };
                // One step on a sandy path is not a desert.
                if look.other > 4.0 {
                    look.place = place;
                }
            }
            let goal = sim.goal();
            scene.deep = look.deep;
            scene.place = look.place;
            scene.high = (((ear - sim.landmarks().hearth).dot(up) - 35.0) / 30.0).clamp(0.0, 1.0);
            scene.hearts = scene.hearts.max(goal.raised as u8);
            // Everything holds its breath: the Heart lies high enough, and nobody has rung the bell.
            scene.hush = matches!(goal.heart, HeartState::Awake { .. })
                && goal.in_ring
                && goal.heart_height >= tp_sim::RAISE_HEIGHT - 0.12
                && goal.quake_left.is_none()
                && !goal.raised;

            let mut fallen = (0u32, f32::MAX);
            for e in &game.events {
                match e {
                    Event::Loose { at, voxels, .. } => {
                        fallen = (fallen.0.saturating_add(*voxels), fallen.1.min(at.distance(ear)));
                    }
                    Event::QuakeStart => cues.desk.cue(Cue::Bell),
                    Event::QuakeEnd { held } => cues.desk.cue(Cue::QuakeEnd { held: *held }),
                    _ => {}
                }
            }
            if fallen.0 > 200 {
                cues.desk.cue(Cue::Fall { size: fall_size(fallen.0, fallen.1) });
            }
        }
        if title || !scene.paused {
            for (sound, gain) in loop_gains(sim, ear) {
                cues.desk.hold(sound, if title { gain * 0.4 } else { gain });
            }
        }
    }
    cues.desk.scene = scene;
    cues.desk.update(dt);
}

/// What the music and the air have to know of the world.
fn tell(sim: &tp_sim::Sim, told: &mut Told) {
    let p = sim.player();
    let adventure = sim.mode() == Mode::Adventure;
    let planet = sim.world().info().is_planet();
    told.day = if planet || adventure { sim.daylight() } else { 1.0 };
    told.hearts = sim.hearts().iter().filter(|h| h.raised).count() as u8;
    told.climate = match sim.config().world {
        WorldKind::Planet(size) => Some(match climate_at(sim.config().seed, size, p.pos) {
            Climate::Meadow => Place::Meadow,
            Climate::Jungle => Place::Forest,
            Climate::Dunes => Place::Desert,
            Climate::Frost => Place::Snow,
            Climate::Lagoon => Place::Coast,
            Climate::Ashland => Place::Ember,
        }),
        WorldKind::Island(_) => None,
    };
    let info = sim.world().info();
    let head = sim.world().get(info.voxel_at(p.eye()));
    told.under_water = sim.mats().is_liquid(head);
    told.danger = 0.0;
    if adventure {
        // A Gloamer that is close, or little health.
        let near = sim.adventure().critters.iter().filter(|c| match &c.mind {
            Mind::Night { state, .. } => !matches!(state, NightState::Stone),
            _ => false,
        });
        let far = near.map(|c| c.motion.pos.distance(p.pos)).fold(99.0, f32::min);
        let full = sim.rules().numbers.health.max.max(1.0);
        let weak = 1.0 - sim.adventure().vitals.health / full;
        told.danger = (1.0 - (far - 6.0) / 24.0).clamp(0.0, 1.0).max((weak - 0.6) * 1.5).clamp(0.0, 1.0);
    }
}

/// How much rock is above: 0 under the open sky and in a house, 1 in a cave.
fn covered(sim: &tp_sim::Sim, eye: Vec3, up: Vec3) -> f32 {
    let side = up.any_orthonormal_vector();
    let other = up.cross(side);
    let ways = [up, up + side * 0.8, up - side * 0.8, up + other * 0.8, up - other * 0.8];
    let rock = |way: Vec3| {
        let way = way.normalize();
        // Half a metre per step, 24 m far. A roof is thinner than 2.5 m.
        let info = sim.world().info();
        let solid = (1..48).filter(|i| sim.mats().is_solid(sim.world().get(info.voxel_at(eye + way * *i as f32 * 0.5))));
        solid.count() >= 5
    };
    ways.into_iter().filter(|w| rock(*w)).count() as f32 / 5.0
}

/// The kind of place, from the ground under the feet. For worlds that do not know climates.
fn place_of(sim: &tp_sim::Sim, up: Vec3, before: Place) -> Place {
    let feet = sim.player().pos;
    for k in 0..12 {
        let m = sim.world().get(sim.world().info().voxel_at(feet - up * (0.1 + 0.25 * k as f32)));
        if !sim.mats().is_solid(m) {
            continue;
        }
        let key = &sim.mats().get(m).key;
        let has = |words: &[&str]| words.iter().any(|w| key.contains(w));
        return if has(&["snow", "ice"]) {
            Place::Snow
        } else if has(&["sand"]) {
            Place::Coast
        } else if has(&["ash", "ember", "lava", "basalt"]) {
            Place::Ember
        } else if has(&["mud", "peat"]) {
            Place::Swamp
        } else if has(&["grass", "earth", "dirt"]) {
            Place::Meadow
        } else {
            // On a building or on rock it stays what it was.
            before
        };
    }
    before
}

/// How loud the fire, the Heart and the quake are now.
pub fn loop_gains(sim: &tp_sim::Sim, ear: Vec3) -> [(Sound, f32); 3] {
    let near = |at: Vec3, carry: f32| 1.0 / (1.0 + (at.distance(ear) / carry).powi(2));
    let fire: f32 = sim
        .burning()
        .iter()
        .step_by(1 + sim.burning().len() / 64)
        .map(|v| near(sim.world().info().center(*v), 5.0))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The way Bevy takes it, without a sound card.
    #[test]
    fn bevy_gets_the_stream_once() {
        let (mut desk, stream) = tp_sound::desk::open(1);
        desk.prepare_all(&[]);
        let mix = Mix(Mutex::new(Some(stream)));
        let mut first = mix.decoder();
        assert_eq!((first.channels().get(), first.sample_rate().get()), (2, tp_sound::RATE));
        desk.play(Sound::Bell, 1.0);
        desk.update(0.016);
        let heard = first.by_ref().take(44_100).fold(0f32, |m, v| m.max(v.abs()));
        assert!(heard > 0.05, "{heard}");
        assert!(mix.decoder().next().is_none());
    }
}
