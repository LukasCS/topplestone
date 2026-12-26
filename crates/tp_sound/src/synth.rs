//! The recipes. A hard thing is a few ringing tones (its modes) plus a short burst of noise
//! for the contact; a soft thing is mostly filtered noise. No recorded sound is used.

use crate::{RATE, Sound, Stuff};
use std::f32::consts::TAU;

const R: f32 = RATE as f32;

fn samples_of(seconds: f32) -> usize {
    (seconds * R) as usize
}

/// Random numbers that are the same every time for one sound and variant.
struct Rand(u64);

impl Rand {
    fn new(seed: u64) -> Rand {
        let mut r = Rand(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        r.next();
        r
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// From 0 to 1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u32 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// From -1 to 1.
    fn noise(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// A two pole filter (the well known "audio EQ cookbook" forms).
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

#[derive(Copy, Clone)]
enum Pass {
    Low,
    Band,
    High,
}

impl Filter {
    fn new(pass: Pass, freq: f32, q: f32) -> Filter {
        let mut f = Filter { b: [0.0; 3], a: [0.0; 2], x: [0.0; 2], y: [0.0; 2] };
        f.tune(pass, freq, q);
        f
    }

    fn tune(&mut self, pass: Pass, freq: f32, q: f32) {
        let w = TAU * freq.clamp(10.0, R * 0.45) / R;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b = match pass {
            Pass::Low => [(1.0 - cos) * 0.5, 1.0 - cos, (1.0 - cos) * 0.5],
            Pass::Band => [alpha, 0.0, -alpha],
            Pass::High => [(1.0 + cos) * 0.5, -(1.0 + cos), (1.0 + cos) * 0.5],
        };
        self.b = b.map(|v| v / a0);
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The sound being built.
struct Tape {
    s: Vec<f32>,
    rand: Rand,
}

impl Tape {
    fn new(seconds: f32, rand: Rand) -> Tape {
        Tape { s: vec![0.0; samples_of(seconds)], rand }
    }

    /// Adds `f(seconds since start)` from `start` for `dur` seconds.
    fn add(&mut self, start: f32, dur: f32, mut f: impl FnMut(f32, &mut Rand) -> f32) {
        let from = samples_of(start).min(self.s.len());
        let to = (from + samples_of(dur)).min(self.s.len());
        for (i, s) in self.s[from..to].iter_mut().enumerate() {
            *s += f(i as f32 / R, &mut self.rand);
        }
    }

    /// A ringing tone that falls by 60 dB in `ring` seconds.
    fn mode(&mut self, start: f32, freq: f32, amp: f32, ring: f32) {
        let phase = self.rand.range(0.0, 0.6);
        let fall = 6.9 / ring;
        self.add(start, ring, move |t, _| {
            amp * (-fall * t).exp() * (TAU * freq * t + phase).sin() * (t * 2000.0).min(1.0)
        });
    }

    /// Filtered noise with a soft or hard start, falling by 60 dB over `dur`.
    fn burst(&mut self, start: f32, dur: f32, pass: Pass, freq: f32, q: f32, amp: f32, attack: f32) {
        let mut filter = Filter::new(pass, freq, q);
        let fall = 6.9 / dur;
        self.add(start, dur, move |t, r| {
            let envelope = (t / attack.max(1e-4)).min(1.0) * (-fall * t).exp();
            amp * envelope * filter.run(r.noise())
        });
    }

    /// A tone that glides from `f0` to `f1`.
    fn glide(&mut self, start: f32, dur: f32, f0: f32, f1: f32, amp: f32) {
        let fall = 6.9 / dur;
        let mut phase = 0.0;
        self.add(start, dur, move |t, _| {
            let freq = f0 * (f1 / f0).powf(t / dur);
            phase += TAU * freq / R;
            amp * (-fall * t).exp() * (t * 500.0).min(1.0) * phase.sin()
        });
    }

    /// Scales so that the loudest sample is `peak`.
    fn level(&mut self, peak: f32) {
        let top = self.s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if top > 1e-6 {
            let k = peak / top;
            self.s.iter_mut().for_each(|v| *v *= k);
        }
    }

    /// Short fades, so that no sound starts or ends with a click.
    fn finish(mut self, peak: f32) -> Vec<f32> {
        self.level(peak);
        let n = self.s.len();
        let (head, tail) = (samples_of(0.001), samples_of(0.012).min(n));
        for i in 0..head.min(n) {
            self.s[i] *= i as f32 / head as f32;
        }
        for i in 0..tail {
            self.s[n - 1 - i] *= i as f32 / tail as f32;
        }
        self.s
    }

    /// Cross-fades the last `overlap` seconds into the first ones. The result is shorter by
    /// that much and repeats without a seam.
    fn finish_loop(mut self, peak: f32, overlap: f32) -> Vec<f32> {
        let x = samples_of(overlap);
        let len = self.s.len() - x;
        for i in 0..x {
            // Equal power, right for noise.
            let w = (i as f32 / x as f32 * TAU * 0.25).sin_cos();
            self.s[i] = self.s[i] * w.0 + self.s[len + i] * w.1;
        }
        self.s.truncate(len);
        self.level(peak);
        self.s
    }
}

fn code(sound: Sound) -> u64 {
    let (kind, stuff) = match sound {
        Sound::Hit(s) => (1, s as u64),
        Sound::Place(s) => (2, s as u64),
        Sound::Crack(s) => (3, s as u64),
        Sound::Thud(s) => (4, s as u64),
        Sound::Step(s) => (5, s as u64),
        Sound::Blast => (6, 0),
        Sound::Fire => (7, 0),
        Sound::Splash => (8, 0),
        Sound::Bell => (9, 0),
        Sound::Chord => (10, 0),
        Sound::HeartHum => (11, 0),
        Sound::HeartPing => (12, 0),
        Sound::Quake => (13, 0),
        Sound::Bonk => (14, 0),
        Sound::Click => (15, 0),
        Sound::Creak => (16, 0),
    };
    kind * 16 + stuff
}

/// What a knock on a material is made of.
struct Body {
    /// Ringing tones: frequency, loudness, seconds.
    modes: &'static [(f32, f32, f32)],
    /// The noise of the contact: filter, frequency, sharpness, loudness, seconds.
    noise: (Pass, f32, f32, f32, f32),
}

fn body(stuff: Stuff) -> Body {
    match stuff {
        Stuff::Stone => Body {
            modes: &[(420.0, 0.5, 0.06), (1130.0, 0.35, 0.045), (2350.0, 0.25, 0.03)],
            noise: (Pass::Band, 2100.0, 0.8, 1.6, 0.07),
        },
        Stuff::Wood => Body {
            modes: &[(188.0, 0.8, 0.16), (472.0, 0.55, 0.11), (915.0, 0.3, 0.07)],
            noise: (Pass::Band, 1300.0, 1.2, 0.7, 0.035),
        },
        Stuff::Soft => Body {
            modes: &[(96.0, 0.35, 0.08)],
            noise: (Pass::Low, 750.0, 0.7, 1.2, 0.13),
        },
        Stuff::Glass => Body {
            modes: &[(2090.0, 0.6, 0.35), (3470.0, 0.45, 0.25), (5230.0, 0.3, 0.16)],
            noise: (Pass::High, 4000.0, 0.7, 0.35, 0.025),
        },
        Stuff::Metal => Body {
            modes: &[(523.0, 0.55, 0.7), (1384.0, 0.45, 0.55), (2311.0, 0.3, 0.4), (3905.0, 0.2, 0.25)],
            noise: (Pass::Band, 3200.0, 1.0, 0.5, 0.02),
        },
    }
}

/// One knock: `pitch` scales the frequencies, `ring` the lengths.
fn knock(tape: &mut Tape, stuff: Stuff, start: f32, pitch: f32, ring: f32, amp: f32) {
    let b = body(stuff);
    for &(f, a, d) in b.modes {
        let f = f * pitch * tape.rand.range(0.97, 1.03);
        tape.mode(start, f, a * amp, d * ring);
    }
    let (pass, f, q, a, d) = b.noise;
    tape.burst(start, d * ring.max(0.7), pass, f * pitch, q, a * amp, 0.0005);
}

pub(crate) fn make(sound: Sound, variant: u32) -> Vec<f32> {
    let mut rand = Rand::new(code(sound) << 32 | variant as u64);
    // Every variant sits a little higher or lower.
    let pitch = if variant == 0 { 1.0 } else { rand.range(0.93, 1.07) };
    match sound {
        Sound::Hit(s) => {
            let ring = if s == Stuff::Metal { 0.75 } else { 1.0 };
            let mut t = Tape::new(longest(s) * ring + 0.02, rand);
            knock(&mut t, s, 0.0, pitch, ring, 1.0);
            t.finish(0.6)
        }
        Sound::Place(s) => {
            // Lower, rounder and shorter than a hit, with a small "plop" under it.
            let mut t = Tape::new(longest(s) * 0.6 + 0.07, rand);
            t.glide(0.0, 0.07, 260.0 * pitch, 130.0 * pitch, 0.9);
            knock(&mut t, s, 0.012, pitch * 0.8, 0.55, 0.55);
            t.finish(0.45)
        }
        Sound::Step(s) => {
            let mut t = Tape::new(0.14, rand);
            t.burst(0.0, 0.09, Pass::Low, 520.0 * pitch, 0.7, 0.8, 0.006);
            knock(&mut t, s, 0.004, pitch * 0.85, 0.3, 0.35);
            t.finish(0.2)
        }
        Sound::Crack(s) => {
            // Splitting: a groan, then snaps that come faster and louder.
            let mut t = Tape::new(1.15, rand);
            let mut at = 0.0;
            let mut gap = 0.17;
            while at < 0.8 {
                let amp = 0.35 + 0.65 * at / 0.8;
                let p = pitch * t.rand.range(0.7, 1.25);
                knock(&mut t, s, at, p, 0.45, amp);
                t.burst(at, 0.018, Pass::High, 1800.0, 0.7, amp * 0.9, 0.0002);
                at += gap * t.rand.range(0.6, 1.4);
                gap *= 0.82;
                gap = gap.max(0.025);
            }
            stick_slip(&mut t, 0.0, 0.85, 22.0, 75.0, 230.0 * pitch, 0.55);
            knock(&mut t, s, 0.82, pitch * 0.6, 0.8, 1.0);
            t.finish(0.7)
        }
        Sound::Thud(s) => {
            // Something heavy lands: a deep boom, then its bits.
            let mut t = Tape::new(1.0, rand);
            t.glide(0.0, 0.55, 92.0 * pitch, 38.0, 1.6);
            t.burst(0.0, 0.3, Pass::Low, 260.0, 0.7, 2.2, 0.002);
            knock(&mut t, s, 0.0, pitch * 0.5, 1.0, 0.8);
            for i in 0..14 {
                let at = 0.04 + i as f32 * 0.035 + t.rand.range(0.0, 0.03);
                let p = pitch * t.rand.range(0.8, 1.5);
                knock(&mut t, s, at, p, 0.3, 0.35 * (1.0 - i as f32 / 15.0));
            }
            t.finish(0.85)
        }
        Sound::Blast => {
            let mut t = Tape::new(2.2, rand);
            let mut low = Filter::new(Pass::Low, 6000.0, 0.7);
            let mut i = 0u32;
            // The roar: bright at first, then only the low part stays.
            t.add(0.0, 2.2, move |s, r| {
                if i.is_multiple_of(64) {
                    low.tune(Pass::Low, 140.0 + 5500.0 * (-9.0 * s).exp(), 0.7);
                }
                i += 1;
                let envelope = (s * 400.0).min(1.0) * ((-3.2 * s).exp() + 0.25 * (-1.4 * s).exp());
                low.run(r.noise()) * envelope * 1.6
            });
            t.glide(0.0, 1.2, 75.0 * pitch, 26.0, 1.4);
            // Pebbles that rain down.
            for _ in 0..70 {
                let at = 0.15 + 1.7 * t.rand.unit() * t.rand.unit();
                let f = t.rand.range(900.0, 3800.0);
                let a = t.rand.range(0.03, 0.14) * (1.0 - at / 2.2);
                t.burst(at, 0.02, Pass::Band, f, 2.0, a * 3.0, 0.0002);
            }
            // A soft limit gives the hard front without clipping.
            t.level(2.2);
            t.s.iter_mut().for_each(|v| *v = v.tanh());
            t.finish(0.97)
        }
        Sound::Fire => {
            let mut t = Tape::new(4.0, rand);
            let mut rumble = Filter::new(Pass::Low, 320.0, 0.7);
            let mut hiss = Filter::new(Pass::Band, 2600.0, 0.5);
            t.add(0.0, 4.0, move |s, r| {
                let breathe = 0.8 + 0.2 * (TAU * 0.8 * s).sin() * (TAU * 1.9 * s).sin();
                (rumble.run(r.noise()) * 1.1 + hiss.run(r.noise()) * 0.16) * breathe
            });
            // Crackles and now and then a snap.
            for _ in 0..90 {
                let at = t.rand.range(0.0, 3.9);
                let f = t.rand.range(1200.0, 5200.0);
                let a = t.rand.unit().powi(3) * 2.6 + 0.2;
                let d = t.rand.range(0.004, 0.02);
                t.burst(at, d, Pass::Band, f, 1.5, a, 0.0001);
            }
            t.finish_loop(0.5, 0.5)
        }
        Sound::Splash => {
            let mut t = Tape::new(1.0, rand);
            let mut band = Filter::new(Pass::Band, 900.0, 0.8);
            let mut i = 0u32;
            t.add(0.0, 0.7, move |s, r| {
                if i.is_multiple_of(64) {
                    band.tune(Pass::Band, 500.0 + 2600.0 * (s * 7.0).min(1.0) * (-3.0 * s).exp(), 0.8);
                }
                i += 1;
                band.run(r.noise()) * (s * 60.0).min(1.0) * (-7.0 * s).exp() * 2.0
            });
            // Bubbles: short tones that rise.
            for _ in 0..22 {
                let at = t.rand.range(0.05, 0.75);
                let f = t.rand.range(350.0, 1300.0) * pitch;
                let d = t.rand.range(0.03, 0.09);
                let a = 0.3 * (1.0 - at);
                t.glide(at, d, f, f * 1.9, a);
            }
            t.finish(0.6)
        }
        Sound::Bell => {
            let mut t = Tape::new(4.5, rand);
            bell(&mut t, 0.0, 330.0 * pitch, 1.0);
            t.finish(0.8)
        }
        Sound::Chord => {
            // Three notes of a major chord one after another, then the octave.
            let mut t = Tape::new(5.5, rand);
            let root = 392.0 * pitch;
            for (i, ratio) in [1.0, 1.26, 1.5, 2.0].iter().enumerate() {
                bell(&mut t, i as f32 * 0.22, root * ratio, 0.8);
            }
            t.finish(0.85)
        }
        Sound::HeartHum => {
            // Every tone makes a whole number of turns in 4 seconds, so no cross-fade is
            // needed. Pairs a quarter turn apart beat slowly, like breathing.
            let len = 4.0;
            let mut t = Tape::new(len, rand);
            let tones = [
                (110.0, 0.5),
                (110.5, 0.4),
                (165.0, 0.3),
                (220.25, 0.22),
                (330.0, 0.1),
                (440.5, 0.07),
                (880.25, 0.035),
                (1320.0, 0.015),
            ];
            for (f, a) in tones {
                t.add(0.0, len, move |s, _| a * (TAU * f * s).sin());
            }
            t.s.iter_mut().enumerate().for_each(|(i, v)| {
                *v *= 0.82 + 0.18 * (TAU * 0.75 * i as f32 / R).sin();
            });
            t.level(0.4);
            t.s
        }
        Sound::HeartPing => {
            // Glassy and warm: it noticed you.
            let mut t = Tape::new(1.6, rand);
            for (f, a, d) in [
                (880.0, 0.7, 1.4),
                (884.5, 0.5, 1.4),
                (1320.0, 0.45, 1.0),
                (2217.0, 0.25, 0.6),
                (3520.0, 0.12, 0.35),
            ] {
                t.mode(0.0, f * pitch, a, d);
            }
            t.glide(0.0, 0.3, 220.0 * pitch, 440.0 * pitch, 0.35);
            t.finish(0.55)
        }
        Sound::Quake => {
            let mut t = Tape::new(5.0, rand);
            let mut low = Filter::new(Pass::Low, 75.0, 1.2);
            let mut mid = Filter::new(Pass::Low, 380.0, 0.7);
            t.add(0.0, 5.0, move |s, r| {
                let shake = 0.75 + 0.25 * (TAU * 6.5 * s).sin() * (TAU * 1.3 * s).sin();
                (low.run(r.noise()) * 7.0 + mid.run(r.noise()) * 0.5) * shake
            });
            // Stones grinding and knocking.
            for _ in 0..40 {
                let at = t.rand.range(0.0, 4.9);
                let p = t.rand.range(0.25, 0.7);
                let a = t.rand.range(0.08, 0.35);
                knock(&mut t, Stuff::Stone, at, p, 1.4, a);
            }
            t.finish_loop(0.75, 0.8)
        }
        Sound::Bonk => {
            let mut t = Tape::new(0.35, rand);
            t.glide(0.0, 0.3, 420.0 * pitch, 150.0 * pitch, 1.0);
            t.glide(0.0, 0.18, 840.0 * pitch, 300.0 * pitch, 0.35);
            t.burst(0.0, 0.02, Pass::Band, 1100.0, 1.0, 0.8, 0.0002);
            t.finish(0.7)
        }
        Sound::Click => {
            let mut t = Tape::new(0.035, rand);
            t.mode(0.0, 1850.0 * pitch, 0.8, 0.025);
            t.burst(0.0, 0.006, Pass::High, 3000.0, 0.7, 0.4, 0.0001);
            t.finish(0.3)
        }
        Sound::Creak => {
            let mut t = Tape::new(0.7, rand);
            stick_slip(&mut t, 0.0, 0.55, 35.0, 90.0, 520.0 * pitch, 1.0);
            // The latch at the end.
            knock(&mut t, Stuff::Wood, 0.56, pitch * 1.1, 0.5, 0.35);
            t.finish(0.5)
        }
    }
}

/// Seconds of the longest mode or noise of a material.
fn longest(stuff: Stuff) -> f32 {
    let b = body(stuff);
    b.modes.iter().fold(b.noise.4, |m, v| m.max(v.2))
}

/// Dry wood or stone that sticks and slips: a row of tiny ticks through a resonance,
/// going from `rate0` to `rate1` ticks per second.
#[allow(clippy::too_many_arguments)]
fn stick_slip(tape: &mut Tape, start: f32, dur: f32, rate0: f32, rate1: f32, tone: f32, amp: f32) {
    let mut a = Filter::new(Pass::Band, tone, 9.0);
    let mut b = Filter::new(Pass::Band, tone * 2.7, 7.0);
    let mut until_tick = 0.0;
    // A sharp filter passes very little of one tick. This brings a tick back to about 1.
    let gain = 9.0 / (TAU * tone / R);
    tape.add(start, dur, move |t, r| {
        let mut x = 0.0;
        until_tick -= 1.0 / R;
        if until_tick <= 0.0 {
            x = r.range(0.5, 1.0);
            until_tick = r.range(0.7, 1.3) / (rate0 + (rate1 - rate0) * t / dur);
        }
        let envelope = (t * 25.0).min(1.0) * ((dur - t) * 12.0).clamp(0.0, 1.0);
        (a.run(x) + b.run(x) * 0.4) * gain * envelope * amp
    });
}

/// A church bell: the partials of a cast bell relative to the note one hears.
fn bell(tape: &mut Tape, start: f32, note: f32, amp: f32) {
    // Hum, prime, minor third, fifth, nominal and three higher ones.
    for (ratio, a, ring) in [
        (0.5, 0.35, 4.5),
        (1.0, 0.6, 3.6),
        (1.19, 0.5, 3.0),
        (1.5, 0.25, 2.4),
        (2.0, 0.55, 2.0),
        (2.51, 0.22, 1.3),
        (3.01, 0.18, 1.0),
        (4.17, 0.12, 0.7),
    ] {
        // Two tones almost on top of each other give the slow waver of a real bell.
        tape.mode(start, note * ratio, a * amp, ring);
        tape.mode(start, note * ratio * 1.003, a * amp * 0.4, ring * 0.85);
    }
    tape.burst(start, 0.05, Pass::Band, note * 7.0, 1.0, amp * 0.7, 0.0002);
}
