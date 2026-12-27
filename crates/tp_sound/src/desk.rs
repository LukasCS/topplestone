//! The mixing desk: everything the player hears comes out of one stream.
//!
//! [`open`] gives two halves. The [`Desk`] stays with the game: it takes wishes ("play this
//! here") and never waits. The [`Stream`] goes to the sound card: it is an endless row of
//! samples, left and right in turns, at [`RATE`]. Nothing the game asks for can make the stream
//! louder than [`CEILING`]: many blasts at once are pressed down together.

use crate::dsp::{R, Rand};
use crate::loudness::{Ear, lufs};
use crate::music::score::Song;
use crate::music::voices::{BLOCK, Hall};
use crate::music::{Cue, Music, Place, Scene};
use crate::{Kind, RATE, Sound};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};

/// No sample is ever higher than this.
pub const CEILING: f32 = 0.84;
/// Above this loudness (LUFS, over 0.4 seconds) more sound gives hardly more loudness.
pub const LOUD: f32 = -13.0;
/// Single sounds at the same time.
const AT_ONCE: usize = 40;
/// Quieter than this is not played.
const TOO_QUIET: f32 = 0.008;
const LOOPS: usize = 24;

/// A finished sound, small enough to keep many of them.
type Clip = Arc<[i16]>;

/// The volume switches of the player, each from 0 to 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Volumes {
    pub all: f32,
    pub music: f32,
    pub effects: f32,
    /// Wind, birds, waves.
    pub air: f32,
}

impl Default for Volumes {
    fn default() -> Volumes {
        Volumes { all: 0.8, music: 0.7, effects: 1.0, air: 0.8 }
    }
}

enum Wish {
    Play(One),
    Cue(Cue),
    Song(Box<Song>),
}

struct One {
    clip: Clip,
    at: f64,
    gain: [f32; 2],
    speed: f32,
    /// 1 is clear, near 0 is dull.
    clear: f32,
    /// Frames until it is heard: sound needs time to travel.
    wait: u32,
}

#[derive(Clone)]
struct Run {
    sound: Sound,
    clip: Clip,
    gain: [f32; 2],
}

/// What both halves know. The game writes it once per picture.
struct Shared {
    now: f64,
    volumes: Volumes,
    scene: Scene,
    runs: Vec<Run>,
    news: bool,
}

/// Sounds that are still to be made, the next one first.
type Todo = VecDeque<(Sound, u32)>;
type Done = Arc<Mutex<Vec<(Sound, u32, Clip)>>>;

/// The half that stays with the game.
pub struct Desk {
    wishes: SyncSender<Wish>,
    shared: Arc<Mutex<Shared>>,
    clips: HashMap<Sound, Vec<Clip>>,
    todo: Arc<Mutex<Todo>>,
    /// Finished sounds from the helper.
    done: Done,
    helping: Arc<AtomicBool>,
    ear: [f32; 3],
    right: [f32; 3],
    now: f64,
    runs: Vec<(Sound, [f32; 2])>,
    recent: HashMap<Sound, (f64, u32)>,
    /// Loops that were put in the row already.
    asked_for: HashSet<Sound>,
    this_picture: usize,
    rand: Rand,
    pub volumes: Volumes,
    pub scene: Scene,
    /// Everything asked for since the start, for tests.
    pub asked: u64,
}

/// Opens a desk. `seed` decides about the music. Give the [`Stream`] to the sound card.
pub fn open(seed: u64) -> (Desk, Stream) {
    let (wishes, inbox) = sync_channel(256);
    let volumes = Volumes::default();
    let shared = Arc::new(Mutex::new(Shared {
        now: 0.0,
        volumes,
        scene: Scene::default(),
        runs: Vec::new(),
        news: true,
    }));
    // The most common sounds come first. Loops are made when somebody needs them.
    let mut todo = Todo::new();
    for take in 0..3 {
        for s in Sound::all() {
            if take < takes(s) && !s.loops() {
                todo.push_back((s, take));
            }
        }
    }
    let desk = Desk {
        wishes,
        shared: shared.clone(),
        clips: HashMap::new(),
        todo: Arc::new(Mutex::new(todo)),
        done: Done::default(),
        helping: Arc::new(AtomicBool::new(false)),
        ear: [0.0; 3],
        right: [1.0, 0.0, 0.0],
        now: 0.0,
        runs: Vec::new(),
        recent: HashMap::new(),
        asked_for: HashSet::new(),
        this_picture: 0,
        rand: Rand::new(seed ^ 0x6465_736b),
        volumes,
        scene: Scene::default(),
        asked: 0,
    };
    let stream = Stream {
        inbox,
        shared,
        now: 0.0,
        volumes,
        scene: Scene::default(),
        ones: Vec::with_capacity(AT_ONCE),
        loops: Vec::with_capacity(LOOPS),
        music: Music::new(seed),
        hall: Hall::new(0.62, 1.1, 0.35),
        room: 0.0,
        wet: [[0.0; 2]; 2],
        ears: [Ear::default(), Ear::default()],
        power: 0.0,
        press: 1.0,
        duck: 1.0,
        ready: [[0.0; 2]; BLOCK],
        gain: 1.0,
        need: 1.0,
        master: volumes.all,
        out: [[0.0; 2]; BLOCK],
        at: BLOCK * 2,
        mix: volumes,
    };
    (desk, stream)
}

/// How many different takes of a sound are kept, so that it does not sound like a machine.
fn takes(s: Sound) -> u32 {
    match s {
        _ if s.loops() || s.facts().tuned => 1,
        Sound::Hit(_) | Sound::Step(_) | Sound::Place(_) => 3,
        Sound::Thud(_) | Sound::Crack(_) => 2,
        Sound::Strike | Sound::Swing | Sound::CraftWork | Sound::BirdCall | Sound::BeastGrunt => 2,
        _ => 1,
    }
}

fn clip(sound: Sound, take: u32) -> Clip {
    crate::samples(sound, take).iter().map(|v| (v.clamp(-1.0, 1.0) * 32_767.0) as i16).collect()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Desk {
    fn todo(&self) -> MutexGuard<'_, Todo> {
        self.todo.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn keep(&mut self, sound: Sound, take: u32, clip: Clip) {
        let list = self.clips.entry(sound).or_default();
        if list.len() == take as usize {
            list.push(clip);
        }
    }

    /// Takes over what the helper has finished.
    fn fetch(&mut self) {
        let new = std::mem::take(&mut *self.done.lock().unwrap_or_else(|e| e.into_inner()));
        for (sound, take, clip) in new {
            self.keep(sound, take, clip);
        }
    }

    /// Makes the sounds that are still missing. Call it once per picture. Gives false when all
    /// are ready.
    ///
    /// On a computer a helper thread does the work, about one second in all. A browser has no
    /// threads here: there one sound is made per call, which takes 1 to 10 milliseconds, and
    /// much longer for the air of a place. Use [`Desk::prepare_place`] behind the loading page.
    pub fn prepare(&mut self) -> bool {
        self.fetch();
        if self.todo().is_empty() {
            return self.helping.load(Ordering::Acquire);
        }
        if cfg!(target_arch = "wasm32") {
            let next = self.todo().pop_front();
            if let Some((sound, take)) = next {
                self.keep(sound, take, clip(sound, take));
            }
        } else if !self.helping.swap(true, Ordering::AcqRel) {
            let (todo, done, busy) = (self.todo.clone(), self.done.clone(), self.helping.clone());
            let work = move || {
                loop {
                    let next = todo.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some((sound, take)) = next else { break };
                    let new = (sound, take, clip(sound, take));
                    done.lock().unwrap_or_else(|e| e.into_inner()).push(new);
                    // The game has closed the desk.
                    if Arc::strong_count(&done) == 1 {
                        break;
                    }
                }
                busy.store(false, Ordering::Release);
            };
            if std::thread::Builder::new().name("sounds".into()).spawn(work).is_err() {
                self.helping.store(false, Ordering::Release);
            }
        }
        true
    }

    /// Makes everything now and waits for it: all single sounds, and the air of these places.
    pub fn prepare_all(&mut self, places: &[Place]) {
        for place in places {
            self.prepare_place(*place);
        }
        loop {
            let next = self.todo().pop_front();
            let Some((sound, take)) = next else { break };
            self.keep(sound, take, clip(sound, take));
        }
        while self.helping.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.fetch();
    }

    /// Makes the air of a place now, by day, by night and in its caves.
    pub fn prepare_place(&mut self, place: Place) {
        for day in [0.0, 1.0] {
            for (sound, _) in air(&Scene { place, day, ..Scene::default() }) {
                if !self.clips.contains_key(&sound) {
                    self.keep(sound, 0, clip(sound, 0));
                }
            }
        }
    }

    /// Puts a sound first in the row of those that are still to be made.
    fn hurry(&self, sound: Sound) {
        let mut todo = self.todo();
        // One that is neither ready nor in the row is a loop, or the helper has it in his hands.
        if todo.contains(&(sound, 0)) || sound.loops() {
            todo.retain(|t| *t != (sound, 0));
            todo.push_front((sound, 0));
        }
    }

    /// Where the head is and where it looks. `up` may be any direction, as on a round world.
    pub fn listen(&mut self, ear: [f32; 3], forward: [f32; 3], up: [f32; 3]) {
        self.ear = ear;
        let right = cross(forward, up);
        let long = dot(right, right).sqrt();
        if long > 1e-4 && long.is_finite() {
            self.right = right.map(|v| v / long);
        }
    }

    /// A sound in the head of the player.
    pub fn play(&mut self, sound: Sound, gain: f32) {
        self.send(sound, [gain; 2], 1.0, 0.0);
    }

    /// A sound in the world. How far it carries is known for each sound.
    pub fn play_at(&mut self, sound: Sound, gain: f32, at: [f32; 3]) {
        self.play_far(sound, gain, at, sound.facts().carry);
    }

    /// The same, but `carry` says at how many metres it is half as loud.
    pub fn play_far(&mut self, sound: Sound, gain: f32, at: [f32; 3], carry: f32) {
        let (ears, far) = self.ears(at, carry);
        // Air swallows the high tones first.
        let clear = 1.0 / (1.0 + (far / 45.0).powi(2));
        self.send(sound, ears.map(|e| e * gain), clear, far);
    }

    /// By its name, for mods. An unknown name is silent and gives false.
    pub fn play_name(&mut self, name: &str, gain: f32, at: Option<[f32; 3]>) -> bool {
        let Some(sound) = Sound::from_id(name) else { return false };
        match at {
            Some(at) => self.play_at(sound, gain.clamp(0.0, 1.0), at),
            None => self.play(sound, gain.clamp(0.0, 1.0)),
        }
        true
    }

    /// Loudness at both ears, and the distance.
    fn ears(&self, at: [f32; 3], carry: f32) -> ([f32; 2], f32) {
        let way = sub(at, self.ear);
        let far = dot(way, way).sqrt();
        if !far.is_finite() {
            return ([0.0; 2], 0.0);
        }
        let near = 1.0 / (1.0 + far / carry.max(0.1));
        // What is close is heard with both ears.
        let side = dot(way, self.right) / far.max(1.5) * 0.85;
        let turn = (side + 1.0) * std::f32::consts::FRAC_PI_4;
        ([turn.cos() * near * 1.414, turn.sin() * near * 1.414], far)
    }

    fn send(&mut self, sound: Sound, gain: [f32; 2], clear: f32, far: f32) {
        self.asked += 1;
        let loud = gain[0].max(gain[1]);
        if !loud.is_finite() || loud < TOO_QUIET || (self.this_picture >= 14 && loud < 0.5) {
            return;
        }
        // The same sound many times in one moment is only louder and ugly.
        let again = self.recent.entry(sound).or_insert((self.now, 0));
        if self.now - again.0 > 0.045 {
            *again = (self.now, 0);
        }
        again.1 += 1;
        if again.1 > 3 {
            return;
        }
        let Some(list) = self.clips.get(&sound).filter(|l| !l.is_empty()) else {
            // Not ready yet: make it next, so that it is there the second time.
            self.hurry(sound);
            return;
        };
        let clip = list[self.rand.below(list.len())].clone();
        let speed = if sound.facts().tuned { 1.0 } else { self.rand.range(0.94, 1.06) };
        self.this_picture += 1;
        let wait = (far / 340.0).min(1.5) * R;
        let one = One { clip, at: self.now, gain, speed, clear, wait: wait as u32 };
        // A full box means that nobody listens. Then the sound is simply not heard.
        let _ = self.wishes.try_send(Wish::Play(one));
    }

    /// Keeps a loop running in this picture, for example a fire. Say it again in every picture;
    /// when nobody says it any more, the loop fades out.
    pub fn hold(&mut self, sound: Sound, gain: f32) {
        self.run(sound, [gain; 2]);
    }

    pub fn hold_at(&mut self, sound: Sound, gain: f32, at: [f32; 3]) {
        let (ears, far) = self.ears(at, sound.facts().carry);
        // Loops in the world fade faster than single sounds, or everything would hum.
        let less = 1.0 / (1.0 + (far / (sound.facts().carry * 3.0)).powi(2));
        self.run(sound, ears.map(|e| e * gain * less));
    }

    fn run(&mut self, sound: Sound, gain: [f32; 2]) {
        if !sound.loops() || !(gain[0] + gain[1]).is_finite() {
            return;
        }
        match self.runs.iter_mut().find(|r| r.0 == sound) {
            // Ten fires are not ten times as loud as one.
            Some(r) => (0..2).for_each(|c| r.1[c] = (r.1[c].powi(2) + gain[c].powi(2)).sqrt()),
            None => self.runs.push((sound, gain)),
        }
    }

    pub fn cue(&mut self, cue: Cue) {
        let _ = self.wishes.try_send(Wish::Cue(cue));
    }

    /// Adds a song, for example from a mod. A mistake gives a message with the line number.
    pub fn add_song(&mut self, text: &str) -> Result<(), String> {
        let song = Song::parse(text)?;
        self.wishes.try_send(Wish::Song(Box::new(song))).map_err(|_| "too many wishes at once".into())
    }

    /// Call it once per picture, after all wishes of that picture. `dt` is in seconds.
    pub fn update(&mut self, dt: f32) {
        self.now += dt.clamp(0.0, 0.25) as f64;
        self.this_picture = 0;
        for (sound, gain) in air(&self.scene) {
            self.run(sound, [gain; 2]);
        }
        let mut runs = Vec::with_capacity(self.runs.len());
        for (sound, gain) in std::mem::take(&mut self.runs) {
            if gain[0].max(gain[1]) < 0.004 || runs.len() >= LOOPS {
                continue;
            }
            match self.clips.get(&sound).and_then(|l| l.first()) {
                Some(clip) => runs.push(Run { sound, clip: clip.clone(), gain }),
                None if self.asked_for.insert(sound) => self.hurry(sound),
                None => {}
            }
        }
        // The other half holds this lock only for a copy. After a panic there the game goes on.
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        (s.now, s.volumes, s.scene, s.runs, s.news) = (self.now, self.volumes, self.scene, runs, true);
    }

    /// Bytes of all finished sounds.
    pub fn memory(&self) -> usize {
        self.clips.values().flatten().map(|c| c.len() * 2).sum()
    }
}

/// Which air is heard in a scene, and how loud.
pub fn air(s: &Scene) -> Vec<(Sound, f32)> {
    let open = (1.0 - s.deep.clamp(0.0, 1.0)) * (1.0 - 0.85 * s.high.clamp(0.0, 1.0));
    let light = ((s.day - 0.3) / 0.3).clamp(0.0, 1.0);
    let mut all = 1.0;
    if s.hush {
        // The birds are silent too.
        all *= 0.3;
    }
    if s.paused {
        all *= 0.35;
    }
    if s.title {
        all *= 0.6;
    }
    if s.under_water {
        return vec![(Sound::UnderWater, all)];
    }
    // Birds sleep at night, wind and waves do not.
    let (place, at_night, crickets) = match s.place {
        Place::Meadow => (Sound::AirMeadow, 0.12, 1.0),
        Place::Forest => (Sound::AirForest, 0.15, 0.9),
        Place::Desert => (Sound::AirDesert, 0.8, 0.35),
        Place::Snow => (Sound::AirSnow, 1.0, 0.0),
        Place::Swamp => (Sound::AirSwamp, 1.0, 0.7),
        Place::Ember => (Sound::AirEmber, 1.0, 0.0),
        Place::Coast => (Sound::AirCoast, 0.9, 0.4),
    };
    vec![
        (place, all * open * (at_night + (1.0 - at_night) * light)),
        (Sound::AirNight, all * open * crickets * (1.0 - light)),
        (Sound::AirCave, all * s.deep.clamp(0.0, 1.0)),
        (Sound::AirHigh, all * s.high.clamp(0.0, 1.0) * (1.0 - s.deep.clamp(0.0, 1.0))),
    ]
}

struct Voice {
    clip: Clip,
    pos: f64,
    speed: f32,
    gain: [f32; 2],
    clear: f32,
    dull: f32,
    wait: u32,
}

struct Loop {
    sound: Sound,
    clip: Clip,
    pos: usize,
    now: [f32; 2],
    want: [f32; 2],
}

/// The half that goes to the sound card: an endless iterator over samples.
pub struct Stream {
    inbox: Receiver<Wish>,
    shared: Arc<Mutex<Shared>>,
    now: f64,
    volumes: Volumes,
    /// The volumes as they are heard: they follow the switches without a click.
    mix: Volumes,
    scene: Scene,
    ones: Vec<Voice>,
    loops: Vec<Loop>,
    music: Music,
    /// The answer of a cave.
    hall: Hall,
    room: f32,
    /// Under water everything is dull.
    wet: [[f32; 2]; 2],
    ears: [Ear; 2],
    power: f64,
    press: f32,
    duck: f32,
    /// The block that is played next, one block late, so that the limit can look ahead.
    ready: [[f32; 2]; BLOCK],
    gain: f32,
    need: f32,
    master: f32,
    out: [[f32; 2]; BLOCK],
    at: usize,
}

impl Stream {
    pub fn channels(&self) -> u16 {
        2
    }

    pub fn sample_rate(&self) -> u32 {
        RATE
    }

    /// The song that is heard now.
    pub fn playing(&self) -> Option<&str> {
        self.music.playing()
    }

    fn read(&mut self) {
        // Never wait for the game: if it is writing just now, look again in a millisecond.
        if let Ok(mut s) = self.shared.try_lock()
            && s.news
        {
            s.news = false;
            (self.now, self.volumes, self.scene) = (s.now, s.volumes, s.scene);
            self.music.scene(s.scene);
            self.loops.iter_mut().for_each(|l| l.want = [0.0; 2]);
            for r in s.runs.drain(..) {
                match self.loops.iter_mut().find(|l| l.sound == r.sound) {
                    Some(l) => l.want = r.gain,
                    None => {
                        // Two loops that start together must not start with the same wave.
                        let pos = (self.loops.len() * 7919) % r.clip.len().max(1);
                        self.loops.push(Loop { sound: r.sound, clip: r.clip, pos, now: [0.0; 2], want: r.gain });
                    }
                }
            }
        }
        while let Ok(w) = self.inbox.try_recv() {
            match w {
                // Wishes from before a long pause are not caught up.
                Wish::Play(o) if self.now - o.at < 0.35 => self.start(o),
                Wish::Play(_) => {}
                Wish::Cue(c) => self.music.cue(c),
                Wish::Song(s) => self.music.add_parsed(*s),
            }
        }
    }

    fn start(&mut self, o: One) {
        if self.ones.len() >= AT_ONCE {
            // The quietest one makes room.
            let loud = |g: [f32; 2]| g[0].max(g[1]);
            let Some((i, v)) =
                self.ones.iter().enumerate().min_by(|a, b| loud(a.1.gain).total_cmp(&loud(b.1.gain)))
            else {
                return;
            };
            if loud(v.gain) >= loud(o.gain) {
                return;
            }
            self.ones.swap_remove(i);
        }
        let One { clip, gain, speed, clear, wait, .. } = o;
        self.ones.push(Voice { clip, pos: 0.0, speed, gain, clear, dull: 0.0, wait });
    }

    fn effects(&mut self) -> [[f32; 2]; BLOCK] {
        let mut out = [[0f32; 2]; BLOCK];
        self.ones.retain_mut(|v| {
            if v.wait as usize >= BLOCK {
                v.wait -= BLOCK as u32;
                return true;
            }
            let from = v.wait as usize;
            v.wait = 0;
            for o in &mut out[from..] {
                let i = v.pos as usize;
                if i + 1 >= v.clip.len() {
                    return false;
                }
                let part = (v.pos - i as f64) as f32;
                let (a, b) = (v.clip[i] as f32, v.clip[i + 1] as f32);
                let x = (a + (b - a) * part) / 32_768.0;
                v.dull += (x - v.dull) * v.clear;
                o[0] += v.dull * v.gain[0];
                o[1] += v.dull * v.gain[1];
                v.pos += v.speed as f64;
            }
            true
        });
        out
    }

    fn block(&mut self) {
        self.read();
        let mut fx = self.effects();
        let mut air = [[0f32; 2]; BLOCK];
        self.loops.retain_mut(|l| {
            let to = if l.sound.facts().kind == Kind::Air { &mut air } else { &mut fx };
            // The air of a place changes slowly, a fire faster.
            let rate = if l.sound.facts().kind == Kind::Air { 0.00003 } else { 0.0003 };
            for o in to.iter_mut() {
                let x = l.clip[l.pos] as f32 / 32_768.0;
                l.pos = if l.pos + 1 >= l.clip.len() { 0 } else { l.pos + 1 };
                for c in 0..2 {
                    l.now[c] += (l.want[c] - l.now[c]) * rate;
                    o[c] += x * l.now[c];
                }
            }
            l.want[0] + l.want[1] > 0.0 || l.now[0].max(l.now[1]) > 0.001
        });

        // Caves answer. In the open there is only a trace.
        let room = if self.scene.title { 0.0 } else { 0.05 + 0.4 * self.scene.deep.clamp(0.0, 1.0) };
        self.room += (room - self.room) * 0.004;
        let dry = fx;
        self.hall.block(&dry, &mut fx, self.room);

        // Loud effects are pressed together, so that ten blasts are not ten times as loud.
        for f in &fx {
            let p = self.ears[0].hear(f[0]).powi(2) + self.ears[1].hear(f[1]).powi(2);
            // Goes up within 60 milliseconds and down within 400.
            self.power += (p - self.power) * if p > self.power { 0.0004 } else { 0.00006 };
        }
        let over = (lufs(self.power) - LOUD).max(0.0);
        let press = 10f32.powf(-over * 0.8 / 20.0);
        let duck = 10f32.powf(-((lufs(self.power) + 24.0).clamp(0.0, 16.0) * 0.4) / 20.0);
        let (press_from, duck_from) = (self.press, self.duck);
        self.press += (press - self.press) * 0.2;
        self.duck += (duck - self.duck) * if duck < self.duck { 0.05 } else { 0.003 };

        let mut song = [[0f32; 2]; BLOCK];
        self.music.block(&mut song);

        let mut mixed = [[0f32; 2]; BLOCK];
        let deep_water = self.scene.under_water;
        for i in 0..BLOCK {
            let t = i as f32 / BLOCK as f32;
            let press = press_from + (self.press - press_from) * t;
            let duck = duck_from + (self.duck - duck_from) * t;
            let (m, v) = (&mut self.mix, &self.volumes);
            m.music += (v.music - m.music) * 0.001;
            m.effects += (v.effects - m.effects) * 0.001;
            m.air += (v.air - m.air) * 0.001;
            for c in 0..2 {
                let mut x = fx[i][c] * press * m.effects + air[i][c] * m.air * duck + song[i][c] * m.music * duck;
                // The filter always runs, so that going under water makes no click.
                let k = if deep_water { 0.07 } else { 1.0 };
                self.wet[0][c] += (x - self.wet[0][c]) * k;
                self.wet[1][c] += (self.wet[0][c] - self.wet[1][c]) * k;
                x = self.wet[1][c];
                mixed[i][c] = if x.is_finite() { x } else { 0.0 };
            }
        }

        // The limit. It knows the next block already, so it is down before the loud point comes.
        let top = mixed.iter().flatten().fold(0f32, |m, v| m.max(v.abs()));
        let need = (CEILING / top.max(1e-6)).min(1.0);
        let from = self.gain;
        // Back up by 20 dB in a second.
        let to = (from * 1.0034).min(1.0).min(self.need).min(need);
        for (i, o) in self.out.iter_mut().enumerate() {
            let g = from + (to - from) * i as f32 / BLOCK as f32;
            self.master += (self.volumes.all.clamp(0.0, 1.0) - self.master) * 0.001;
            for c in 0..2 {
                o[c] = (self.ready[i][c] * g).clamp(-CEILING, CEILING) * self.master;
            }
        }
        (self.ready, self.gain, self.need) = (mixed, to, need);
        self.at = 0;
    }
}

impl Iterator for Stream {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.at >= BLOCK * 2 {
            self.block();
        }
        let v = self.out[self.at / 2][self.at & 1];
        self.at += 1;
        Some(v)
    }
}
