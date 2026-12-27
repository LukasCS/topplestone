//! The music. It knows some songs, picks the one that fits to the place and the hour, leaves
//! silence between them, gets louder when something large falls, and is silent before the bell.
//!
//! Every note is made while it is played. The songs are text files in `songs/`, and mods can add
//! their own with [`Music::add_song`].

pub mod score;
pub(crate) mod voices;

use crate::RATE;
use crate::dsp::Rand;
use score::{Chord, Layer, Song};
use std::sync::Arc;
use voices::{BLOCK, Hall, Instrument, Voice};

/// What is under the feet of the player.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Place {
    #[default]
    Meadow,
    Forest,
    Desert,
    Snow,
    Swamp,
    /// Hot ground and ash.
    Ember,
    Coast,
}

impl Place {
    pub const ALL: [Place; 7] = [
        Place::Meadow,
        Place::Forest,
        Place::Desert,
        Place::Snow,
        Place::Swamp,
        Place::Ember,
        Place::Coast,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Place::Meadow => "meadow",
            Place::Forest => "forest",
            Place::Desert => "desert",
            Place::Snow => "snow",
            Place::Swamp => "swamp",
            Place::Ember => "ember",
            Place::Coast => "coast",
        }
    }

    pub fn from_name(name: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// How things are now. Tell the music whenever something of it changes, or every picture.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Scene {
    /// The title screen is open.
    pub title: bool,
    pub place: Place,
    /// 0 at midnight, 1 at noon.
    pub day: f32,
    /// 0 is peace, 1 is a fight for life.
    pub danger: f32,
    /// 0 under the open sky, 1 deep in a cave.
    pub deep: f32,
    /// 0 on the ground, 1 far above it.
    pub high: f32,
    pub under_water: bool,
    /// The Heart is high enough and the bell has not been rung: everything holds its breath.
    pub hush: bool,
    /// Raised Hearts, 0 to 6. Each one adds voices to the music.
    pub hearts: u8,
    /// The game is paused: the music goes on, but softer.
    pub paused: bool,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            title: false,
            place: Place::Meadow,
            day: 1.0,
            danger: 0.0,
            deep: 0.0,
            high: 0.0,
            under_water: false,
            hush: false,
            hearts: 0,
            paused: false,
        }
    }
}

/// Something happens now.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Cue {
    /// Something falls. 0.1 is a tree, 1 is a Topplestone. See [`fall_size`].
    Fall { size: f32 },
    /// The bell was rung: 20 seconds of music for the quake start in this moment.
    Bell,
    QuakeEnd { held: bool },
    /// Play a song that has this word in its `when` line, whatever is going on.
    Song(&'static str),
    /// Fade out what is playing now.
    Stop,
}

/// How large a fall is for the music, from the number of voxels that came loose and how far away
/// they are in metres. A Topplestone has about 25,000 voxels, a tree about 400.
pub fn fall_size(voxels: u32, metres: f32) -> f32 {
    let size = (voxels as f32 / 24_000.0).powf(0.55);
    (size / (1.0 + (metres / 60.0).powi(2))).clamp(0.0, 1.0)
}

/// The word that decides what is played. The songs name it in their `when` line.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Mood {
    Title,
    Danger,
    Cave,
    High,
    Night,
    Day,
}

impl Mood {
    fn word(self) -> &'static str {
        match self {
            Mood::Title => "title",
            Mood::Danger => "danger",
            Mood::Cave => "cave",
            Mood::High => "high",
            Mood::Night => "night",
            Mood::Day => "day",
        }
    }
}

/// What the music is busy with.
#[derive(Copy, Clone, Debug, PartialEq)]
enum State {
    /// Songs that fit to the mood, with rests between them.
    Free,
    /// Silent until the bell.
    Hush,
    Quake,
    /// The short piece after the quake, or one that was asked for.
    Special,
}

struct Playing {
    song: Arc<Song>,
    /// Now, in beats.
    beat: f64,
    next: usize,
    voices: Vec<Voice>,
    parts: Vec<Seat>,
    fade: f32,
    fade_to: f32,
    /// Change for each block.
    fade_step: f32,
    trim: f32,
}

/// Who plays a part this time.
struct Seat {
    what: Instrument,
    here: bool,
    gain: f32,
    /// Left and right.
    ears: [f32; 2],
    room: f32,
}

impl Playing {
    fn new(song: Arc<Song>, scene: &Scene, r: &mut Rand) -> Playing {
        // Each round of a song is played by other instruments, and sometimes by fewer.
        let glows = song.parts.iter().filter(|p| p.layer == Layer::Glow).count();
        let leave_out = (glows > 1).then(|| r.below(glows + 1));
        let mut glow = 0;
        let parts = song
            .parts
            .iter()
            .map(|p| {
                let mut here = scene.hearts >= p.hearts && p.loud > 0.0;
                if p.layer == Layer::Glow {
                    here &= leave_out != Some(glow);
                    glow += 1;
                }
                let turn = (p.side + 1.0) * 0.25 * std::f32::consts::PI;
                Seat {
                    what: p.instruments[r.below(p.instruments.len())],
                    here,
                    gain: if matches!(p.layer, Layer::Drums | Layer::Power) { 0.0 } else { 1.0 },
                    ears: [turn.cos() * p.loud * 1.414, turn.sin() * p.loud * 1.414],
                    room: p.room,
                }
            })
            .collect();
        let trim = 10f32.powf(song.trim / 20.0);
        Playing {
            song,
            beat: 0.0,
            next: 0,
            voices: Vec::with_capacity(64),
            parts,
            fade: 1.0,
            fade_to: 1.0,
            fade_step: 0.0,
            trim,
        }
    }

    fn fade_out(&mut self, seconds: f32) {
        let step = BLOCK as f32 / (seconds.max(0.01) * RATE as f32);
        // Never slower than a fade that is already on its way.
        self.fade_step = self.fade_step.max(step);
        self.fade_to = 0.0;
    }

    fn written(&self) -> bool {
        self.beat < self.song.length as f64
    }

    fn over(&self) -> bool {
        (self.fade <= 0.0 && self.fade_to <= 0.0) || (!self.written() && self.voices.is_empty())
    }

    fn block(
        &mut self,
        dry: &mut [[f32; 2]; BLOCK],
        wet: &mut [[f32; 2]; BLOCK],
        force: f32,
        r: &mut Rand,
    ) {
        let song = &self.song;
        let bar = song.beats_in_bar as f64;
        let mut tempo = song.tempo as f64;
        if song.slow_end {
            // The last two bars slow down, as people do.
            let left = (song.length as f64 - self.beat) / (2.0 * bar);
            tempo *= 1.0 - 0.22 * (1.0 - left).clamp(0.0, 1.0);
        }
        let per_block = tempo / 60.0 * BLOCK as f64 / RATE as f64;
        let end = self.beat + per_block;
        while let Some(n) = song.notes.get(self.next) {
            if n.beat as f64 >= end {
                break;
            }
            self.next += 1;
            let seat = &self.parts[n.part];
            let quiet = seat.gain < 0.01 && !matches!(song.parts[n.part].layer, Layer::Drums | Layer::Power);
            if !seat.here || quiet || self.voices.len() >= 72 {
                continue;
            }
            // The first beat of a bar is a little louder, notes between the beats softer.
            let in_bar = n.beat as f64 % bar;
            let weight = if in_bar < 0.02 {
                1.08
            } else if (n.beat.fract() - 0.0).abs() < 0.02 {
                1.0
            } else {
                0.9
            };
            let drum = seat.what.is_drum();
            // Nobody plays like a clock.
            let (late, wander) = if drum { (3.0, 0.05) } else { (9.0, 0.08) };
            let loud = n.loud * weight * (1.0 + wander * r.noise());
            let wait = r.range(0.0, late * 0.001 * RATE as f32 / BLOCK as f32) as u32;
            let mut long = n.long * 60.0 / tempo as f32 * 0.97;
            // Singers and strings hold a long chord until the next one is there.
            if n.long >= 2.0 && matches!(seat.what, Instrument::Strings | Instrument::Choir) {
                long += 0.16;
            }
            self.voices.push(Voice::new(seat.what, n.pitch, long, loud, wait, n.part, r));
        }
        self.beat = end;

        for (seat, p) in self.parts.iter_mut().zip(&song.parts) {
            let want = match p.layer {
                Layer::Drums => ((force - 0.12) * 2.2).clamp(0.0, 1.0),
                Layer::Power => ((force - 0.4) * 1.8).clamp(0.0, 1.0),
                Layer::Tune => 1.0 - 0.25 * force,
                _ => 1.0,
            };
            // Comes in within a fifth of a second, goes within two.
            let rate = if want > seat.gain { 0.008 } else { 0.0008 };
            seat.gain += (want - seat.gain) * rate;
        }
        let before = self.fade;
        self.fade = (self.fade - self.fade_step).max(self.fade_to);
        let slope = (self.fade - before) / BLOCK as f32;

        let mut one = [[0f32; 2]; BLOCK];
        let (parts, trim) = (&self.parts, self.trim);
        self.voices.retain_mut(|v| {
            let more = v.block(&mut one);
            let seat = &parts[v.part];
            let gain = seat.gain * trim * v.gain;
            if gain > 1e-4 {
                let (l, r) = (seat.ears[0] * gain, seat.ears[1] * gain);
                for (i, o) in one.iter().enumerate() {
                    let fade = before + slope * i as f32;
                    let (a, b) = (o[0] * l * fade, o[1] * r * fade);
                    dry[i][0] += a;
                    dry[i][1] += b;
                    wet[i][0] += a * seat.room;
                    wet[i][1] += b * seat.room;
                }
            }
            more
        });
    }
}

/// Composes and plays. Ask [`Music::block`] or [`Music::fill`] for samples, at [`RATE`].
pub struct Music {
    songs: Vec<Arc<Song>>,
    scene: Scene,
    state: State,
    mood: Mood,
    now: Vec<Playing>,
    /// Seconds until the next song may start.
    rest: f32,
    last: Option<String>,
    /// 0 is calm, 1 is a tower that falls. Opens the drums and the power parts.
    force: f32,
    hold: f32,
    since_fall: f32,
    /// Voices of single chords that belong to no song.
    signs: Vec<(Voice, f32)>,
    hall: Hall,
    /// The songs of the quiet game have rests of about this many seconds between them.
    pub silence: f32,
    day_before: Option<bool>,
    /// The whole music goes softly down and up with this.
    level: f32,
    /// Seconds since the quake piece ended and nobody said how it went.
    over: f32,
    rand: Rand,
}

/// The songs that come with the game.
pub const SONGS: [(&str, &str); 21] = [
    ("title", include_str!("../../songs/title.song")),
    ("meadow_1", include_str!("../../songs/meadow_1.song")),
    ("meadow_2", include_str!("../../songs/meadow_2.song")),
    ("forest", include_str!("../../songs/forest.song")),
    ("desert", include_str!("../../songs/desert.song")),
    ("snow", include_str!("../../songs/snow.song")),
    ("swamp", include_str!("../../songs/swamp.song")),
    ("ember", include_str!("../../songs/ember.song")),
    ("coast", include_str!("../../songs/coast.song")),
    ("cave", include_str!("../../songs/cave.song")),
    ("high", include_str!("../../songs/high.song")),
    ("night_1", include_str!("../../songs/night_1.song")),
    ("night_2", include_str!("../../songs/night_2.song")),
    ("dawn", include_str!("../../songs/dawn.song")),
    ("dusk", include_str!("../../songs/dusk.song")),
    ("danger", include_str!("../../songs/danger.song")),
    ("fall", include_str!("../../songs/fall.song")),
    ("quake", include_str!("../../songs/quake.song")),
    ("raised", include_str!("../../songs/raised.song")),
    ("core", include_str!("../../songs/core.song")),
    ("failed", include_str!("../../songs/failed.song")),
];

impl Music {
    /// `seed` decides which song comes first and how it is played.
    pub fn new(seed: u64) -> Music {
        let songs = SONGS.iter().filter_map(|(_, text)| Song::parse(text).ok()).map(Arc::new).collect();
        Music {
            songs,
            scene: Scene::default(),
            state: State::Free,
            mood: Mood::Day,
            now: Vec::new(),
            rest: 5.0,
            last: None,
            force: 0.0,
            hold: 0.0,
            since_fall: 99.0,
            signs: Vec::new(),
            hall: Hall::new(1.0, 2.6, 0.32),
            silence: 32.0,
            day_before: None,
            level: 1.0,
            over: 0.0,
            rand: Rand::new(seed ^ 0x6d75_7369_63),
        }
    }

    /// Adds a song from the text of a file, for example from a mod. A song with the title of an
    /// old one takes its place. A mistake gives a message with the line number.
    pub fn add_song(&mut self, text: &str) -> Result<(), String> {
        self.add_parsed(Song::parse(text)?);
        Ok(())
    }

    pub(crate) fn add_parsed(&mut self, song: Song) {
        self.songs.retain(|s| s.title != song.title);
        self.songs.push(Arc::new(song));
    }

    /// The names of all songs.
    pub fn titles(&self) -> Vec<&str> {
        self.songs.iter().map(|s| s.title.as_str()).collect()
    }

    /// The song that is heard now.
    pub fn playing(&self) -> Option<&str> {
        self.now.iter().rev().find(|p| p.fade_to > 0.0 && p.written()).map(|p| p.song.title.as_str())
    }

    /// 0 is calm, 1 is a tower that falls.
    pub fn force(&self) -> f32 {
        self.force
    }

    pub fn scene(&mut self, scene: Scene) {
        self.scene = scene;
    }

    fn fade_all(&mut self, seconds: f32) {
        self.now.iter_mut().for_each(|p| p.fade_out(seconds));
    }

    /// Starts the song that fits best to these words. Not the same one twice, if there is a choice.
    fn start(&mut self, words: &[&str]) -> bool {
        let fits: Vec<(usize, Arc<Song>)> =
            self.songs.iter().filter_map(|s| Some((s.fits(words)?, s.clone()))).collect();
        let best = fits.iter().map(|f| f.0).max().unwrap_or(0);
        let mut list: Vec<Arc<Song>> = fits.into_iter().filter(|f| f.0 == best).map(|f| f.1).collect();
        if list.len() > 1 {
            list.retain(|s| Some(&s.title) != self.last.as_ref());
        }
        if list.is_empty() {
            return false;
        }
        let song = list[self.rand.below(list.len())].clone();
        self.last = Some(song.title.clone());
        self.now.push(Playing::new(song, &self.scene, &mut self.rand));
        true
    }

    fn special(&mut self, words: &[&str], fade: f32) {
        self.fade_all(fade);
        self.signs.clear();
        self.state = if self.start(words) { State::Special } else { State::Free };
        (self.force, self.hold, self.over) = (0.0, 0.0, 0.0);
    }

    pub fn cue(&mut self, cue: Cue) {
        match cue {
            Cue::Fall { size } => self.fall(size.clamp(0.0, 1.0)),
            Cue::Bell => {
                self.special(&["quake"], 0.15);
                if self.state == State::Special {
                    self.state = State::Quake;
                }
            }
            Cue::QuakeEnd { held } => {
                let core = if self.scene.hearts >= 6 { "core" } else { "raised" };
                self.special(&if held { ["raised", core] } else { ["failed", "failed"] }, 0.5);
            }
            Cue::Song(word) => self.special(&[word], 1.5),
            Cue::Stop => {
                self.fade_all(2.0);
                self.state = State::Free;
                self.rest = self.rest.max(8.0);
            }
        }
    }

    fn fall(&mut self, size: f32) {
        // Silence before the bell means silence. The quake has its own drums.
        if self.state == State::Hush || size < 0.04 {
            return;
        }
        self.force = (self.force + size * (1.0 - 0.5 * self.force)).min(1.0);
        self.hold = self.hold.max(1.5 + 5.0 * size);
        if size < 0.22 || self.since_fall < 2.5 || self.state != State::Free {
            return;
        }
        self.since_fall = 0.0;
        // Nothing is playing: a large fall brings its own music. Otherwise one great chord in the
        // harmony of the song joins it.
        if self.playing().is_none() && size > 0.45 && self.start(&["fall"]) {
            self.rest = self.silence;
            return;
        }
        let home = Chord { beat: 0.0, root: 4, tones: vec![0, 7], bass: 4 };
        let chord = self
            .now
            .iter()
            .rev()
            .find(|p| p.fade_to > 0.0)
            .and_then(|p| p.song.chord_at(p.beat as f32).cloned())
            .unwrap_or(home);
        let low = 36.0 + (chord.bass as f32 - 36.0).rem_euclid(12.0);
        let fifth = chord.tones.iter().copied().find(|t| (6..=8).contains(t)).unwrap_or(7) as f32;
        let root = 48.0 + (chord.root as f32 - 48.0).rem_euclid(12.0);
        let loud = 0.35 + 0.65 * size;
        // The chord must stand out of the song it joins.
        let over = 1.9 * loud;
        let r = &mut self.rand;
        let mut add = |what, pitch, long, a: f32, wait| {
            self.signs.push((Voice::new(what, pitch, long, loud.max(0.5), wait, 0, r), a * over));
        };
        add(Instrument::Drum, 34.0, 1.0, 1.1, 0);
        add(Instrument::Drum, 41.0, 1.0, 0.7, 5);
        add(Instrument::Bass, low, 2.6, 0.6, 0);
        add(Instrument::Cello, low + 12.0, 3.0, 0.45, 8);
        add(Instrument::Horn, root, 2.4, 0.4, 20);
        add(Instrument::Horn, root + fifth, 2.4, 0.34, 26);
        add(Instrument::Strings, root + 12.0, 3.4, 0.3, 0);
        add(Instrument::Strings, root + 12.0 + fifth, 3.4, 0.24, 0);
    }

    fn mood_of(&self) -> Mood {
        let s = &self.scene;
        // Each border is wider on the way back, so that nothing flutters.
        let over = |v: f32, on: f32, off: f32, was: Mood| v > if self.mood == was { off } else { on };
        if s.title {
            Mood::Title
        } else if over(s.danger, 0.35, 0.12, Mood::Danger) {
            Mood::Danger
        } else if over(s.deep, 0.6, 0.35, Mood::Cave) {
            Mood::Cave
        } else if over(s.high, 0.7, 0.5, Mood::High) {
            Mood::High
        } else if s.day < if self.mood == Mood::Night { 0.45 } else { 0.35 } {
            Mood::Night
        } else {
            Mood::Day
        }
    }

    /// Decides what is played. Called once per block.
    fn direct(&mut self, dt: f32) {
        self.since_fall += dt;
        if self.hold > 0.0 {
            self.hold -= dt;
        } else {
            self.force *= 1.0 - (dt / 3.5).min(1.0);
        }
        self.now.retain(|p| !p.over());

        if self.scene.hush {
            if matches!(self.state, State::Free | State::Special) {
                self.fade_all(1.4);
                self.signs.iter_mut().for_each(|s| s.0.let_go());
                self.state = State::Hush;
                (self.force, self.hold) = (0.0, 0.0);
            }
        } else if self.state == State::Hush {
            // The Heart fell down again, or the player went away.
            self.state = State::Free;
            self.rest = 6.0;
        }

        let mood = self.mood_of();
        let changed = mood != self.mood;
        let old = std::mem::replace(&mut self.mood, mood);
        // The sun rises or sets.
        let light = self.scene.day > 0.5;
        let turned = self.day_before.replace(light).is_some_and(|b| b != light);
        match self.state {
            State::Hush => return,
            State::Quake | State::Special => {
                if self.playing().is_some() {
                    return;
                }
                self.over += dt;
                if self.state == State::Quake && self.over < 8.0 && !self.scene.title {
                    // The game has not told the end yet.
                    return;
                }
                self.state = State::Free;
                self.rest = self.silence * self.rand.range(0.5, 0.9);
            }
            State::Free => {}
        }
        if changed {
            let (fade, rest) = match (old, mood) {
                (_, Mood::Danger) => (1.0, 0.3),
                (Mood::Danger, _) => (4.0, 14.0),
                (Mood::Title, _) => (3.0, 6.0),
                (_, Mood::Title) => (2.0, 1.5),
                (_, Mood::Cave) => (5.0, 5.0),
                (Mood::Cave, _) => (5.0, 8.0),
                // Day and night: the song may end by itself.
                _ => (0.0, 6.0),
            };
            if fade > 0.0 {
                self.fade_all(fade);
                self.rest = rest;
            } else {
                self.rest = self.rest.min(rest);
            }
        }
        if turned && matches!(mood, Mood::Day | Mood::Night) && self.playing().is_none() {
            self.rest = self.silence * 0.5;
            self.start(&[if light { "dawn" } else { "dusk" }]);
            return;
        }
        if self.playing().is_none() {
            self.rest -= dt;
            if self.rest <= 0.0 {
                let words: &[&str] = &match mood {
                    Mood::Day | Mood::Night => [mood.word(), self.scene.place.name()],
                    _ => [mood.word(), mood.word()],
                };
                self.start(words);
                self.rest = match mood {
                    Mood::Title => 5.0,
                    Mood::Danger => 0.0,
                    _ => self.silence * self.rand.range(0.7, 1.4),
                };
            }
        }
    }

    /// Makes the next [`BLOCK`] samples and adds them to `out`.
    pub fn block(&mut self, out: &mut [[f32; 2]; BLOCK]) {
        let dt = BLOCK as f32 / RATE as f32;
        self.direct(dt);
        let mut dry = [[0f32; 2]; BLOCK];
        let mut wet = [[0f32; 2]; BLOCK];
        for p in &mut self.now {
            p.block(&mut dry, &mut wet, self.force, &mut self.rand);
        }
        let mut one = [[0f32; 2]; BLOCK];
        self.signs.retain_mut(|(v, loud)| {
            let more = v.block(&mut one);
            let loud = *loud * v.gain;
            for ((o, d), w) in one.iter().zip(&mut dry).zip(&mut wet) {
                for c in 0..2 {
                    d[c] += o[c] * loud;
                    w[c] += o[c] * loud * 0.45;
                }
            }
            more
        });
        let mut both = dry;
        self.hall.block(&wet, &mut both, 0.9);
        let want = if self.scene.paused { 0.45 } else { 1.0 };
        for (o, b) in out.iter_mut().zip(both) {
            self.level += (want - self.level) * 0.0001;
            o[0] += b[0] * self.level * OUT;
            o[1] += b[1] * self.level * OUT;
        }
    }

    /// Makes `seconds` of music, left and right in turns. For tests and for writing files.
    pub fn render(&mut self, seconds: f32) -> Vec<f32> {
        let blocks = (seconds * RATE as f32 / BLOCK as f32).ceil() as usize;
        let mut all = Vec::with_capacity(blocks * BLOCK * 2);
        for _ in 0..blocks {
            let mut b = [[0f32; 2]; BLOCK];
            self.block(&mut b);
            all.extend(b.iter().flatten());
        }
        all
    }

    /// Plays one song from its start to its last echo. `force` as if something large fell.
    pub fn render_song(song: &Song, hearts: u8, force: f32, seed: u64) -> Vec<f32> {
        let mut m = Music::new(seed);
        m.state = State::Special;
        let scene = Scene { hearts, ..Scene::default() };
        m.scene = scene;
        m.now.push(Playing::new(Arc::new(song.clone()), &scene, &mut m.rand));
        let mut all = Vec::new();
        while !m.now.is_empty() && all.len() < RATE as usize * 2 * 400 {
            (m.force, m.hold) = (force, 1.0);
            all.extend(m.render(0.25));
        }
        m.rest = 99.0;
        m.state = State::Hush;
        m.scene.hush = true;
        all.extend(m.render(2.5));
        all
    }
}

/// Brings the sum of all parts to the loudness of music that plays behind a game.
const OUT: f32 = 0.25;
