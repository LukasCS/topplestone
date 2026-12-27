//! The instruments. Struck and plucked ones are rows of ringing tones, blown and bowed ones are
//! waves from a table that get brighter when they get louder, drums are sliding tones and noise.
//! Everything is made while it is played, so a note may have any height, length and loudness.

use crate::dsp::{Filter, Pass, R, Rand};
use crate::synth_world::note as hertz;
use std::f32::consts::TAU;
use std::sync::OnceLock;

/// Samples that are made together. Loudness and slides change once per block.
pub(crate) const BLOCK: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Instrument {
    Flute,
    Ocarina,
    Horn,
    Strings,
    Choir,
    Cello,
    Bass,
    Harp,
    Lute,
    Piano,
    Kalimba,
    /// Tuned stone plates, the instrument of this game.
    Stones,
    Glass,
    Bell,
    /// Short and dark, for a heart beat of low notes.
    Pulse,
    /// A very large drum.
    Drum,
    /// A frame drum, played with the hand.
    Frame,
    Shaker,
    /// Two stones knocked together.
    Clack,
}

impl Instrument {
    pub const ALL: [Instrument; 19] = [
        Instrument::Flute,
        Instrument::Ocarina,
        Instrument::Horn,
        Instrument::Strings,
        Instrument::Choir,
        Instrument::Cello,
        Instrument::Bass,
        Instrument::Harp,
        Instrument::Lute,
        Instrument::Piano,
        Instrument::Kalimba,
        Instrument::Stones,
        Instrument::Glass,
        Instrument::Bell,
        Instrument::Pulse,
        Instrument::Drum,
        Instrument::Frame,
        Instrument::Shaker,
        Instrument::Clack,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Instrument::Flute => "flute",
            Instrument::Ocarina => "ocarina",
            Instrument::Horn => "horn",
            Instrument::Strings => "strings",
            Instrument::Choir => "choir",
            Instrument::Cello => "cello",
            Instrument::Bass => "bass",
            Instrument::Harp => "harp",
            Instrument::Lute => "lute",
            Instrument::Piano => "piano",
            Instrument::Kalimba => "kalimba",
            Instrument::Stones => "stones",
            Instrument::Glass => "glass",
            Instrument::Bell => "bell",
            Instrument::Pulse => "pulse",
            Instrument::Drum => "drum",
            Instrument::Frame => "frame",
            Instrument::Shaker => "shaker",
            Instrument::Clack => "clack",
        }
    }

    pub fn from_name(name: &str) -> Option<Instrument> {
        Instrument::ALL.into_iter().find(|i| i.name() == name)
    }

    /// The lowest note of chords and patterns if the song does not say one.
    pub fn home(self) -> f32 {
        match self {
            Instrument::Bass | Instrument::Pulse => 40.0,
            Instrument::Cello => 43.0,
            Instrument::Strings | Instrument::Choir | Instrument::Horn => 55.0,
            Instrument::Drum => 36.0,
            Instrument::Frame => 48.0,
            _ => 60.0,
        }
    }

    /// Makes all instruments about equally loud, so that `loud 0.5` in a song means the same for
    /// each. Measured with `song_check -- instruments`; drums are meant to be a little softer.
    fn even(self) -> f32 {
        let decibels: f32 = match self {
            Instrument::Flute | Instrument::Ocarina => 0.5,
            Instrument::Horn => 2.4,
            Instrument::Strings => 3.4,
            Instrument::Choir => 3.6,
            Instrument::Cello => 2.8,
            Instrument::Bass => 0.3,
            Instrument::Harp => -1.8,
            Instrument::Lute => 3.5,
            Instrument::Piano => -3.0,
            Instrument::Kalimba => 1.9,
            Instrument::Stones => 2.9,
            Instrument::Glass => -1.0,
            Instrument::Bell => -1.6,
            Instrument::Pulse => 5.0,
            Instrument::Drum => 0.0,
            Instrument::Frame => 3.0,
            Instrument::Shaker => 13.0,
            Instrument::Clack => 9.0,
        };
        10f32.powf(decibels / 20.0)
    }

    pub fn is_drum(self) -> bool {
        matches!(self, Instrument::Drum | Instrument::Frame | Instrument::Shaker | Instrument::Clack)
    }
}

/// A note that is being played.
pub(crate) struct Voice {
    kind: Kind,
    /// Blocks until it starts.
    wait: u32,
    pub part: usize,
    /// Brings all instruments to the same loudness.
    pub gain: f32,
}

enum Kind {
    Struck(Box<Struck>),
    Blown(Box<Blown>),
    Drum(Box<DrumHit>),
}

impl Voice {
    /// `long` is in seconds, `loud` about 0 to 1.3.
    pub fn new(what: Instrument, pitch: f32, long: f32, loud: f32, wait: u32, part: usize, r: &mut Rand) -> Voice {
        let f = hertz(pitch);
        let kind = match what {
            Instrument::Drum | Instrument::Frame | Instrument::Shaker => {
                Kind::Drum(Box::new(DrumHit::new(what, f, loud, r)))
            }
            Instrument::Flute
            | Instrument::Ocarina
            | Instrument::Horn
            | Instrument::Strings
            | Instrument::Choir
            | Instrument::Cello
            | Instrument::Bass => Kind::Blown(Box::new(Blown::new(what, f, long, loud, r))),
            _ => Kind::Struck(Box::new(Struck::new(what, f, long, loud, r))),
        };
        Voice { kind, wait, part, gain: what.even() }
    }

    /// Writes one block. Gives false when the note is over.
    pub fn block(&mut self, out: &mut [[f32; 2]; BLOCK]) -> bool {
        if self.wait > 0 {
            self.wait -= 1;
            *out = [[0.0; 2]; BLOCK];
            return true;
        }
        match &mut self.kind {
            Kind::Struck(v) => v.block(out),
            Kind::Blown(v) => v.block(out),
            Kind::Drum(v) => v.block(out),
        }
    }

    /// Ends a long note soon, for example when the music has to be silent.
    pub fn let_go(&mut self) {
        match &mut self.kind {
            Kind::Struck(v) => v.hold = 0,
            Kind::Blown(v) => v.hold = 0,
            Kind::Drum(_) => {}
        }
    }
}

// ---------------------------------------------------------------- struck and plucked

const LANES: usize = 12;

/// Tones that ring and die. Each is a pointer that turns and shrinks.
struct Struck {
    re: [f32; LANES],
    im: [f32; LANES],
    cr: [f32; LANES],
    ci: [f32; LANES],
    /// The mallet or the finger.
    tick: Filter,
    tick_loud: f32,
    tick_fall: f32,
    rise: f32,
    up: f32,
    /// Blocks until the note is stopped, and how fast it then dies.
    hold: u32,
    damp: f32,
    left: f32,
    rand: Rand,
}

/// Tones of an instrument for the note `f`: (times f, loudness, seconds).
fn tones(what: Instrument, f: f32, loud: f32) -> Vec<(f32, f32, f32)> {
    // High notes die sooner on every instrument.
    let high = (220.0 / f).powf(0.45).clamp(0.3, 1.8);
    let bright = loud.clamp(0.2, 1.3);
    match what {
        Instrument::Kalimba => vec![
            (1.0, 0.8, 1.5 * high),
            (1.003, 0.2, 1.3 * high),
            (2.0, 0.09, 0.5 * high),
            (5.42, 0.12 * bright, 0.16),
            (6.27, 0.05 * bright, 0.09),
        ],
        Instrument::Stones => vec![
            (1.0, 0.75, 1.15 * high),
            (1.004, 0.18, 1.0 * high),
            (2.99, 0.14 * bright, 0.32 * high),
            (4.0, 0.13 * bright, 0.2 * high),
            (6.9, 0.07 * bright, 0.07),
            (9.4, 0.05 * bright, 0.04),
        ],
        Instrument::Glass => vec![
            (1.0, 0.62, 3.6 * high),
            (1.0018, 0.4, 3.4 * high),
            (2.0, 0.13, 2.2 * high),
            (3.01, 0.11 * bright, 1.3 * high),
            (4.98, 0.05 * bright, 0.6 * high),
            (6.8, 0.025 * bright, 0.25),
        ],
        Instrument::Bell => vec![
            (0.5, 0.3, 5.5 * high),
            (1.0, 0.55, 4.6 * high),
            (1.0016, 0.35, 4.4 * high),
            (1.5, 0.1, 2.4 * high),
            (2.0, 0.34, 2.8 * high),
            (2.997, 0.14 * bright, 1.6 * high),
            (4.01, 0.1 * bright, 0.9 * high),
            (5.4, 0.05 * bright, 0.4),
        ],
        Instrument::Pulse => {
            (1..=6).map(|n| (n as f32, 0.9 / (n as f32).powf(1.7), 0.5 / (n as f32).powf(0.6))).collect()
        }
        Instrument::Clack => vec![
            (1.0, 0.5, 0.05),
            (1.53, 0.42, 0.045),
            (2.11, 0.32, 0.035),
            (2.94, 0.2, 0.025),
            (3.77, 0.12, 0.018),
        ],
        Instrument::Piano => {
            // Soft hammers with felt. Two strings that are not quite the same.
            let mut list = Vec::new();
            for n in 1..=8 {
                let k = n as f32;
                let a = 0.75 * (-0.52 * (k - 1.0) / bright).exp() * if n == 7 { 0.3 } else { 1.0 };
                let sharp = k * (1.0 + 0.00025 * k * k);
                list.push((sharp, a, 3.4 * high / k.powf(0.75)));
                if n <= 4 {
                    list.push((sharp * 1.0011, a * 0.45, 4.6 * high / k.powf(0.7)));
                }
            }
            list
        }
        // Strings: which tones are weak depends on where the finger plucks.
        _ => {
            let (place, soft, long): (f32, f32, f32) =
                if what == Instrument::Harp { (0.42, 0.34, 2.9) } else { (0.19, 0.17, 1.5) };
            (1..=LANES)
                .map(|n| {
                    let k = n as f32;
                    let a = (std::f32::consts::PI * k * place).sin().abs().max(0.05) / k;
                    let a = a * 1.15 * (-soft * (k - 1.0) / bright).exp();
                    (k * (1.0 + 0.00012 * k * k), a, long * high / k.powf(0.8))
                })
                .collect()
        }
    }
}

impl Struck {
    fn new(what: Instrument, f: f32, long: f32, loud: f32, r: &mut Rand) -> Struck {
        let mut s = Struck {
            re: [0.0; LANES],
            im: [0.0; LANES],
            cr: [0.0; LANES],
            ci: [0.0; LANES],
            tick: Filter::new(Pass::Band, (f * 4.0).clamp(900.0, 5000.0), 0.8),
            tick_loud: 0.0,
            tick_fall: (-6.9f32 / (0.018 * R)).exp(),
            rise: 0.0,
            up: 0.0,
            hold: (long * R / BLOCK as f32) as u32,
            damp: 1.0,
            left: 1.0,
            rand: r.clone(),
        };
        // Change the numbers for the next note.
        r.unit();
        for (i, (times, a, ring)) in tones(what, f, loud).into_iter().take(LANES).enumerate() {
            let hz = f * times;
            if hz > R * 0.4 {
                continue;
            }
            // Loudness wanders a little from note to note, as with a real hand.
            let a = a * loud * r.range(0.88, 1.1);
            let shrink = (-6.9 / (ring * R)).exp();
            let (sin, cos) = (TAU * hz / R).sin_cos();
            (s.cr[i], s.ci[i]) = (cos * shrink, sin * shrink);
            let (sin, cos) = r.range(0.0, 0.5).sin_cos();
            (s.im[i], s.re[i]) = (sin * a, cos * a);
        }
        let (tick, up, damp) = match what {
            Instrument::Harp => (0.1, 0.0015, 0.0),
            Instrument::Lute => (0.2, 0.0008, 0.22),
            Instrument::Piano => (0.05, 0.004, 0.35),
            Instrument::Kalimba => (0.12, 0.001, 0.0),
            Instrument::Stones => (0.22, 0.0006, 0.0),
            Instrument::Glass => (0.02, 0.009, 0.0),
            Instrument::Bell => (0.06, 0.002, 0.0),
            Instrument::Pulse => (0.04, 0.004, 0.12),
            _ => (0.3, 0.0004, 0.0),
        };
        s.tick_loud = tick * loud * 1.6;
        s.up = 1.0 / (up * R);
        // How long it still sounds after the hand has gone. 0 means it rings on.
        if damp > 0.0 {
            s.damp = (-6.9f32 / (damp * R)).exp();
        }
        s
    }

    fn block(&mut self, out: &mut [[f32; 2]; BLOCK]) -> bool {
        let damp = if self.hold == 0 { self.damp } else { 1.0 };
        self.hold = self.hold.saturating_sub(1);
        for o in out.iter_mut() {
            let mut sum = [0f32; 4];
            for g in 0..LANES / 4 {
                for (l, s) in sum.iter_mut().enumerate() {
                    let i = g * 4 + l;
                    let (re, im) = (self.re[i], self.im[i]);
                    *s += im;
                    self.re[i] = re * self.cr[i] - im * self.ci[i];
                    self.im[i] = re * self.ci[i] + im * self.cr[i];
                }
            }
            let mut v = sum[0] + sum[1] + sum[2] + sum[3];
            if self.tick_loud > 1e-4 {
                v += self.tick.run(self.rand.noise()) * self.tick_loud;
                self.tick_loud *= self.tick_fall;
            }
            self.rise = (self.rise + self.up).min(1.0);
            self.left *= damp;
            v *= self.rise * self.left;
            *o = [v, v];
        }
        let rest: f32 = self.re.iter().zip(&self.im).map(|(a, b)| a.abs() + b.abs()).sum();
        rest * self.left > 6e-5
    }
}

// ---------------------------------------------------------------- blown and bowed

const TABLE: usize = 1024;
type Table = [f32; TABLE + 1];

/// One turn of the wave, three times: soft, middle and loud.
struct Shape {
    tables: [Table; 3],
}

fn shape(what: Instrument) -> &'static Shape {
    static ALL: OnceLock<Vec<Shape>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        // Loudness of the tones 1, 2, 3, ... for soft (b = 0) to loud (b = 1).
        let recipes: [fn(f32, f32) -> f32; 7] = [
            // Flute: almost only the first two.
            |k, b| [1.0, 0.22 + 0.2 * b, 0.1 + 0.14 * b, 0.03 + 0.05 * b, 0.02 * b].get(k as usize - 1).copied().unwrap_or(0.0),
            // Ocarina: rounder still.
            |k, b| [1.0, 0.04 + 0.05 * b, 0.05 + 0.06 * b, 0.01].get(k as usize - 1).copied().unwrap_or(0.0),
            // Horn: a hill of tones that moves up when it is blown harder.
            |k, b| (-(k - 1.0) / (1.3 + 3.2 * b)).exp() * if k < 2.0 { 0.8 } else { 1.0 },
            // Strings: all tones, falling evenly.
            |k, b| (1.0 / k) * (-(k - 1.0) / (3.0 + 8.0 * b)).exp(),
            // Choir, "ooh".
            |k, b| [1.0, 0.5, 0.2 + 0.1 * b, 0.05 + 0.08 * b, 0.03, 0.03 * b, 0.02 * b].get(k as usize - 1).copied().unwrap_or(0.0),
            // Cello: the body makes the tones 2 to 5 strong.
            |k, b| (1.0 / k) * if (2.0..6.0).contains(&k) { 1.35 } else { 1.0 } * (-(k - 1.0) / (4.0 + 8.0 * b)).exp(),
            // Bass: round, with enough of tone 2 and 3 for small loudspeakers.
            |k, b| [1.0, 0.45, 0.26 + 0.1 * b, 0.1 + 0.1 * b, 0.04 + 0.06 * b, 0.03 * b].get(k as usize - 1).copied().unwrap_or(0.0),
        ];
        recipes
            .iter()
            .enumerate()
            .map(|(n, recipe)| {
                let mut tables = [[0f32; TABLE + 1]; 3];
                for (step, table) in tables.iter_mut().enumerate() {
                    let b = step as f32 / 2.0;
                    let mut power = 0.0;
                    for k in 1..=16 {
                        let a = recipe(k as f32, b);
                        power += a * a;
                        // Tones that do not all start together give a rounder wave.
                        let turn = (k * k * (n + 3)) as f32 * 0.7;
                        for (i, t) in table.iter_mut().enumerate() {
                            *t += a * (TAU * (k * i) as f32 / TABLE as f32 + turn).sin();
                        }
                    }
                    let k = 1.0 / power.max(1e-6).sqrt();
                    table.iter_mut().for_each(|t| *t *= k);
                }
                Shape { tables }
            })
            .collect()
    });
    let at = match what {
        Instrument::Flute => 0,
        Instrument::Ocarina => 1,
        Instrument::Horn => 2,
        Instrument::Strings => 3,
        Instrument::Choir => 4,
        Instrument::Cello => 5,
        _ => 6,
    };
    &all[at]
}

struct Blown {
    shape: &'static Shape,
    /// Players: where in the turn, and how far for each sample.
    phase: [f32; 3],
    step: [f32; 3],
    players: usize,
    loud: f32,
    /// How far the note is open, 0 to 1.
    open: f32,
    attack: f32,
    release: f32,
    hold: u32,
    age: f32,
    /// Trembling of the note: speed, depth, seconds until it begins.
    tremble: (f32, f32, f32),
    turn: f32,
    air: Filter,
    air_loud: f32,
    bright: f32,
    rand: Rand,
}

impl Blown {
    fn new(what: Instrument, f: f32, long: f32, loud: f32, r: &mut Rand) -> Blown {
        // players, cents apart, attack, release, tremble speed, depth, begin, air, bright
        let (players, apart, attack, release, speed, depth, begin, air, bright) = match what {
            Instrument::Flute => (1, 0.0, 0.045, 0.09, 5.1, 0.0045, 0.35, 0.16, 0.3),
            Instrument::Ocarina => (1, 0.0, 0.03, 0.07, 5.4, 0.0035, 0.3, 0.1, 0.4),
            Instrument::Horn => (2, 4.0, 0.075, 0.16, 4.6, 0.0012, 0.6, 0.0, 0.42),
            Instrument::Strings => (3, 9.0, 0.32, 0.55, 5.3, 0.0022, 0.2, 0.012, 0.32),
            Instrument::Choir => (3, 11.0, 0.42, 0.7, 4.7, 0.0035, 0.3, 0.05, 0.4),
            Instrument::Cello => (2, 4.0, 0.11, 0.25, 5.2, 0.0035, 0.35, 0.02, 0.4),
            _ => (1, 0.0, 0.03, 0.12, 4.0, 0.0, 1.0, 0.0, 0.3),
        };
        // Short notes must open faster, or they are never heard.
        let attack = f32::min(attack, long * 0.35).max(0.008);
        let spread = [0.0, -apart, apart];
        let mut phase = [0.0; 3];
        let mut step = [0.0; 3];
        for i in 0..3 {
            phase[i] = r.unit();
            let cents: f32 = if players == 2 { apart * (i as f32 - 0.5) } else { spread[i] };
            step[i] = f * 2f32.powf((cents + r.range(-1.0, 1.0)) / 1200.0) / R;
        }
        Blown {
            shape: shape(what),
            phase,
            step,
            players,
            loud: loud * 0.42 / (players as f32).sqrt(),
            open: 0.0,
            // Time until it is open by 95 %.
            attack: 1.0 - (-3.0 / (attack * R)).exp(),
            release: 1.0 - (-3.0 / (release * R)).exp(),
            hold: (long * R / BLOCK as f32) as u32,
            age: 0.0,
            tremble: (speed * r.range(0.94, 1.06), depth, begin),
            turn: r.unit(),
            air: Filter::new(Pass::Band, (f * 2.0).clamp(500.0, 6000.0), 1.4),
            air_loud: air * loud,
            bright: bright + 0.4 * (loud - 0.6),
            rand: r.clone(),
        }
    }

    fn block(&mut self, out: &mut [[f32; 2]; BLOCK]) -> bool {
        let dt = BLOCK as f32 / R;
        self.age += dt;
        self.turn = (self.turn + self.tremble.0 * dt).fract();
        let deep = ((self.age - self.tremble.2) * 2.5).clamp(0.0, 1.0) * self.tremble.1;
        let bend = 1.0 + deep * (TAU * self.turn).sin();
        let (want, rate) = if self.hold > 0 { (1.0, self.attack) } else { (0.0, self.release) };
        self.hold = self.hold.saturating_sub(1);
        // A held note breathes: it grows a little and gets brighter with it.
        let swell = 0.9 + 0.14 * (self.age * 0.9).min(1.0) + 0.05 * (TAU * self.turn).sin() * deep * 200.0;
        let light = (self.bright * self.open * swell).clamp(0.0, 0.999) * 2.0;
        let (low, mix) = (light as usize, light.fract());
        let (a, b) = (&self.shape.tables[low], &self.shape.tables[(low + 1).min(2)]);
        // The players sit side by side.
        const SEATS: [[f32; 2]; 3] = [[0.72, 0.72], [1.0, 0.3], [0.3, 1.0]];
        const PAIR: [[f32; 2]; 3] = [[0.92, 0.5], [0.5, 0.92], [0.0, 0.0]];
        const ONE: [[f32; 2]; 3] = [[1.0, 1.0], [0.0, 0.0], [0.0, 0.0]];
        let seats = match self.players {
            1 => &ONE,
            2 => &PAIR,
            _ => &SEATS,
        };
        *out = [[0.0; 2]; BLOCK];
        for p in 0..self.players {
            let step = self.step[p] * bend * TABLE as f32;
            let mut at = self.phase[p] * TABLE as f32;
            let [l, r] = seats[p];
            for o in out.iter_mut() {
                let i = (at as usize).min(TABLE - 1);
                let part = at - i as f32;
                let va = a[i] + (a[i + 1] - a[i]) * part;
                let vb = b[i] + (b[i + 1] - b[i]) * part;
                let v = va + (vb - va) * mix;
                o[0] += v * l;
                o[1] += v * r;
                at += step;
                if at >= TABLE as f32 {
                    at -= TABLE as f32;
                }
            }
            self.phase[p] = at / TABLE as f32;
        }
        let loud = self.loud * swell;
        for o in out.iter_mut() {
            self.open += (want - self.open) * rate;
            let mut k = self.open * loud;
            if self.air_loud > 0.0 {
                // A little more air at the start of the note.
                let air = self.air.run(self.rand.noise()) * self.air_loud * (1.6 - self.open);
                o[0] += air;
                o[1] += air;
            }
            // Open slowly at first: no edge.
            k *= self.open;
            o[0] *= k;
            o[1] *= k;
        }
        self.hold > 0 || self.open > 0.004
    }
}

// ---------------------------------------------------------------- drums

struct DrumHit {
    what: Instrument,
    phase: [f32; 2],
    f: f32,
    age: f32,
    loud: f32,
    noise: Filter,
    side: f32,
    rand: Rand,
}

impl DrumHit {
    fn new(what: Instrument, f: f32, loud: f32, r: &mut Rand) -> DrumHit {
        let noise = match what {
            Instrument::Shaker => Filter::new(Pass::Band, 6500.0, 0.9),
            Instrument::Frame => Filter::new(Pass::Band, 1400.0, 0.7),
            _ => Filter::new(Pass::Low, 420.0, 0.7),
        };
        let mut rand = r.clone();
        r.unit();
        DrumHit {
            what,
            phase: [0.0; 2],
            f: f * rand.range(0.985, 1.015),
            age: 0.0,
            loud: loud * rand.range(0.88, 1.08),
            noise,
            side: rand.range(-0.15, 0.15),
            rand,
        }
    }

    fn block(&mut self, out: &mut [[f32; 2]; BLOCK]) -> bool {
        // slide of the skin, its speed, ring, second tone, noise, ring of the noise, longest life
        let (slide, speed, ring, second, noise, short, life) = match self.what {
            Instrument::Shaker => (0.0, 1.0, 0.001, 0.0, 1.1, 0.055, 0.09),
            Instrument::Frame => (0.35, 45.0, 0.3, 0.35, 0.55, 0.05, 0.5),
            _ => (0.75, 28.0, 0.85, 0.3, 0.9, 0.07, 1.4),
        };
        let mut wave = [0f32; BLOCK];
        let tone = if self.what == Instrument::Shaker { 0.0 } else { 0.85 };
        for w in wave.iter_mut() {
            let t = self.age;
            let f = self.f * (1.0 + slide * (-speed * t).exp());
            self.phase[0] = (self.phase[0] + f / R).fract();
            self.phase[1] = (self.phase[1] + f * 1.59 / R).fract();
            let skin = (TAU * self.phase[0]).sin() * (-6.9 * t / ring).exp()
                + second * (TAU * self.phase[1]).sin() * (-6.9 * t / (ring * 0.45)).exp();
            let stick = self.noise.run(self.rand.noise()) * noise * (-6.9 * t / short).exp();
            // A shaker starts softly: the seeds have to fly first.
            let rise = if tone == 0.0 { (t * 90.0).min(1.0) } else { (t * 900.0).min(1.0) };
            *w = (skin * tone + stick) * rise * self.loud;
            self.age += 1.0 / R;
        }
        let (l, r) = (1.0 - self.side, 1.0 + self.side);
        for (o, w) in out.iter_mut().zip(wave) {
            *o = [w * l, w * r];
        }
        self.age < life
    }
}

// ---------------------------------------------------------------- the hall

/// Echoes that run through each other until they are a hall. Eight paths of different length;
/// at the end of each, the sound is spread over all of them again, a little quieter and duller.
pub(crate) struct Hall {
    lines: [Vec<f32>; 8],
    at: [usize; 8],
    dull: [f32; 8],
    keep: [f32; 8],
    damp: f32,
    /// Two short paths per ear that smear the start.
    smear: [[Vec<f32>; 2]; 2],
    smear_at: [[usize; 2]; 2],
    cut: [f32; 2],
}

impl Hall {
    /// `size` 1 is a large hall, `seconds` how long it rings, `damp` 0 is bright, 1 is dull.
    pub fn new(size: f32, seconds: f32, damp: f32) -> Hall {
        const LENGTHS: [f32; 8] = [1423.0, 1637.0, 1931.0, 2203.0, 2459.0, 2791.0, 3109.0, 3457.0];
        let len = |l: f32| ((l * size) as usize | 1).max(16);
        let mut hall = Hall {
            lines: LENGTHS.map(|l| vec![0.0; len(l)]),
            at: [0; 8],
            dull: [0.0; 8],
            keep: [0.0; 8],
            damp: 0.0,
            smear: [[vec![0.0; 241], vec![0.0; 557]], [vec![0.0; 263], vec![0.0; 523]]],
            smear_at: [[0; 2]; 2],
            cut: [0.0; 2],
        };
        hall.ring(seconds, damp);
        hall
    }

    pub fn ring(&mut self, seconds: f32, damp: f32) {
        for (k, l) in self.keep.iter_mut().zip(&self.lines) {
            *k = 10f32.powf(-3.0 * l.len() as f32 / (seconds.max(0.1) * R));
        }
        self.damp = damp.clamp(0.0, 0.95);
    }

    /// Adds the hall of `input` to `out`.
    pub fn block(&mut self, input: &[[f32; 2]; BLOCK], out: &mut [[f32; 2]; BLOCK], loud: f32) {
        for (i, o) in input.iter().zip(out.iter_mut()) {
            let mut x = *i;
            for (c, x) in x.iter_mut().enumerate() {
                // The hall does not answer very low tones, or it would boom.
                self.cut[c] += (*x - self.cut[c]) * 0.018;
                *x -= self.cut[c];
                for k in 0..2 {
                    let line = &mut self.smear[c][k];
                    let at = &mut self.smear_at[c][k];
                    let old = line[*at];
                    let new = *x + old * 0.6;
                    line[*at] = new;
                    *x = old - new * 0.6;
                    *at = if *at + 1 >= line.len() { 0 } else { *at + 1 };
                }
            }
            let mut v = [0f32; 8];
            for k in 0..8 {
                let old = self.lines[k][self.at[k]];
                self.dull[k] += (old - self.dull[k]) * (1.0 - self.damp);
                v[k] = self.dull[k];
            }
            o[0] += (v[0] - v[2] + v[4] - v[6]) * 0.5 * loud;
            o[1] += (v[1] - v[3] + v[5] - v[7]) * 0.5 * loud;
            // Everybody hears everybody: each path loses a quarter of the sum of all.
            let sum = v.iter().sum::<f32>() * 0.25;
            for k in 0..8 {
                // The tiny number keeps the processor out of its slow mode for almost zero.
                let new = (v[k] - sum) * self.keep[k] + x[k & 1] * if k & 2 == 0 { 0.5 } else { -0.5 } + 1e-18;
                self.lines[k][self.at[k]] = new;
                self.at[k] = if self.at[k] + 1 >= self.lines[k].len() { 0 } else { self.at[k] + 1 };
            }
        }
    }
}
