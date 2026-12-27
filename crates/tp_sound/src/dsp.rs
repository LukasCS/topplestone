//! Building blocks for sounds: random numbers, filters, ringing tones, noise and voices.

use crate::RATE;
use std::f32::consts::TAU;

pub(crate) const R: f32 = RATE as f32;

pub(crate) fn samples_of(seconds: f32) -> usize {
    (seconds.max(0.0) * R) as usize
}

/// Random numbers that are the same every time for one seed.
#[derive(Clone)]
pub(crate) struct Rand(u64);

impl Rand {
    pub fn new(seed: u64) -> Rand {
        let mut r = Rand(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        for _ in 0..4 {
            r.next();
        }
        r
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// From 0 to 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u32 << 24) as f32
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// From -1 to 1.
    pub fn noise(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    /// A whole number below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

#[derive(Copy, Clone)]
pub(crate) enum Pass {
    Low,
    Band,
    High,
}

/// A two pole filter (the well known "audio EQ cookbook" forms).
#[derive(Clone)]
pub(crate) struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Filter {
    pub fn new(pass: Pass, freq: f32, q: f32) -> Filter {
        let mut f = Filter { b: [0.0; 3], a: [0.0; 2], x: [0.0; 2], y: [0.0; 2] };
        f.tune(pass, freq, q);
        f
    }

    pub fn tune(&mut self, pass: Pass, freq: f32, q: f32) {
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

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// A line through some points (time, value), flat before the first and after the last one.
pub(crate) fn along(points: &[(f32, f32)], t: f32) -> f32 {
    let Some(first) = points.first() else { return 0.0 };
    if t <= first.0 {
        return first.1;
    }
    for p in points.windows(2) {
        if t < p[1].0 {
            return p[0].1 + (p[1].1 - p[0].1) * (t - p[0].0) / (p[1].0 - p[0].0).max(1e-6);
        }
    }
    points[points.len() - 1].1
}

/// What a throat does: how high it sings over time, how loud, and the shape of the mouth.
pub(crate) struct Throat<'a> {
    /// (part of the length 0..1, tones per second)
    pub pitch: &'a [(f32, f32)],
    /// (part of the length 0..1, loudness)
    pub loud: &'a [(f32, f32)],
    /// Mouth: frequency, sharpness, loudness.
    pub mouth: &'a [(f32, f32, f32)],
    /// 0 is a clean tone, 1 is a hoarse one.
    pub rough: f32,
    /// How much air is heard.
    pub breath: f32,
}

/// The sound being built.
pub(crate) struct Tape {
    pub s: Vec<f32>,
    pub rand: Rand,
}

impl Tape {
    pub fn new(seconds: f32, rand: Rand) -> Tape {
        Tape { s: vec![0.0; samples_of(seconds)], rand }
    }

    /// Adds `f(seconds since start)` from `start` for `dur` seconds.
    pub fn add(&mut self, start: f32, dur: f32, mut f: impl FnMut(f32, &mut Rand) -> f32) {
        let from = samples_of(start).min(self.s.len());
        let to = (from + samples_of(dur)).min(self.s.len());
        for (i, s) in self.s[from..to].iter_mut().enumerate() {
            *s += f(i as f32 / R, &mut self.rand);
        }
    }

    /// A ringing tone that falls by 60 dB in `ring` seconds.
    pub fn mode(&mut self, start: f32, freq: f32, amp: f32, ring: f32) {
        if freq > R * 0.42 || ring <= 0.0 {
            return;
        }
        let from = samples_of(start).min(self.s.len());
        let to = (from + samples_of(ring)).min(self.s.len());
        // A pointer that turns and shrinks: no sine for each sample.
        let shrink = (-6.9 / (ring * R)).exp();
        let (sin, cos) = (TAU * freq / R).sin_cos();
        let (cr, ci) = (cos * shrink, sin * shrink);
        let (mut im, mut re) = self.rand.range(0.0, 0.6).sin_cos();
        for (i, s) in self.s[from..to].iter_mut().enumerate() {
            // The first half millisecond comes up softly.
            *s += amp * im * (i as f32 / 22.0).min(1.0);
            (re, im) = (re * cr - im * ci, re * ci + im * cr);
        }
    }

    /// Filtered noise with a soft or hard start, falling by 60 dB over `dur`.
    #[allow(clippy::too_many_arguments)]
    pub fn burst(&mut self, start: f32, dur: f32, pass: Pass, freq: f32, q: f32, amp: f32, attack: f32) {
        let mut filter = Filter::new(pass, freq, q);
        let fall = (-6.9 / (dur * R)).exp();
        let mut left = 1.0;
        let up = 1.0 / attack.max(1e-4);
        self.add(start, dur, move |t, r| {
            left *= fall;
            amp * (t * up).min(1.0) * left * filter.run(r.noise())
        });
    }

    /// Noise through a filter that moves: `freq` and `loud` are lines over the length (0..1).
    #[allow(clippy::too_many_arguments)]
    pub fn sweep(
        &mut self,
        start: f32,
        dur: f32,
        pass: Pass,
        freq: &[(f32, f32)],
        q: f32,
        loud: &[(f32, f32)],
        amp: f32,
    ) {
        let mut filter = Filter::new(pass, along(freq, 0.0), q);
        let mut i = 0u32;
        self.add(start, dur, |t, r| {
            let part = t / dur;
            if i.is_multiple_of(64) {
                filter.tune(pass, along(freq, part), q);
            }
            i += 1;
            filter.run(r.noise()) * along(loud, part) * amp
        });
    }

    /// A tone that glides from `f0` to `f1` and dies away.
    pub fn glide(&mut self, start: f32, dur: f32, f0: f32, f1: f32, amp: f32) {
        let fall = 6.9 / dur;
        let step = (f1 / f0).powf(1.0 / (dur * R));
        let (mut freq, mut phase) = (f0, 0.0f32);
        self.add(start, dur, move |t, _| {
            freq *= step;
            phase = (phase + freq / R).fract();
            amp * (-fall * t).exp() * (t * 500.0).min(1.0) * (TAU * phase).sin()
        });
    }

    /// A whistled tone that follows a line of pitches: birds, wind in a gap.
    pub fn whistle(&mut self, start: f32, dur: f32, pitch: &[(f32, f32)], loud: &[(f32, f32)], amp: f32) {
        let mut phase = 0.0f32;
        self.add(start, dur, |t, _| {
            let part = t / dur;
            phase = (phase + along(pitch, part) / R).fract();
            let x = TAU * phase;
            amp * along(loud, part) * (x.sin() + 0.12 * (2.0 * x).sin())
        });
    }

    /// Many tiny knocks: gravel, twigs, sparks, crumbs. `thin` > 1 puts more of them early.
    #[allow(clippy::too_many_arguments)]
    pub fn grains(&mut self, start: f32, dur: f32, count: usize, lo: f32, hi: f32, amp: f32, thin: f32) {
        for _ in 0..count {
            let part = self.rand.unit().powf(thin);
            let f = lo * (hi / lo).powf(self.rand.unit());
            let a = amp * (1.0 - part * 0.85) * (0.25 + self.rand.unit().powi(2));
            let d = self.rand.range(6.0, 22.0) / f + 0.002;
            self.burst(start + part * dur, d, Pass::Band, f, 1.8, a * 2.2, 0.0002);
        }
    }

    /// A voice: a row of throat pulses, some air, and a mouth that colours both.
    pub fn voice(&mut self, start: f32, dur: f32, throat: &Throat, amp: f32) {
        let mut mouth: Vec<(Filter, f32)> =
            throat.mouth.iter().map(|&(f, q, a)| (Filter::new(Pass::Band, f, q), a)).collect();
        let (mut phase, mut wobble, mut target, mut next) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut round = 0.0f32;
        self.add(start, dur, |t, r| {
            let part = t / dur;
            if t >= next {
                target = r.noise();
                next = t + r.range(0.004, 0.02);
            }
            wobble += (target - wobble) * 0.01;
            let f = along(throat.pitch, part) * (1.0 + wobble * throat.rough * 0.5);
            phase = (phase + f / R).fract();
            // Open slowly, close fast. The one pole filter takes the hiss off the edge.
            let pulse = if phase < 0.7 { phase / 0.7 } else { (1.0 - phase) / 0.3 } - 0.5;
            let growl = 1.0 + throat.rough * wobble * 1.5;
            round += (pulse * growl - round) * 0.5;
            let x = round + r.noise() * throat.breath;
            let y: f32 = mouth.iter_mut().map(|(m, a)| m.run(x) * *a).sum();
            amp * y * along(throat.loud, part) * (t * 200.0).min(1.0)
        });
    }

    /// Answers from the land around: the sound so far, later, quieter and duller.
    pub fn echoes(&mut self, list: &[(f32, f32, f32)]) {
        let dry = self.s.clone();
        for &(delay, gain, dull) in list {
            let from = samples_of(delay);
            let mut low = Filter::new(Pass::Low, dull, 0.6);
            for i in from..self.s.len() {
                self.s[i] += low.run(dry[i - from]) * gain;
            }
        }
    }

    /// Presses loud peaks down softly. `drive` 1 is gentle, 3 is strong.
    pub fn press(&mut self, drive: f32) {
        self.level(drive);
        self.s.iter_mut().for_each(|v| *v = v.tanh());
    }

    /// Scales so that the loudest sample is `peak`.
    pub fn level(&mut self, peak: f32) {
        let top = self.s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if top > 1e-6 {
            let k = peak / top;
            self.s.iter_mut().for_each(|v| *v *= k);
        }
    }

    /// Nothing may push the loudspeaker to one side.
    fn centre(&mut self) {
        let mean = self.s.iter().sum::<f32>() / self.s.len().max(1) as f32;
        self.s.iter_mut().for_each(|v| *v -= mean);
        self.level(1.0);
    }

    /// Short fades, so that no sound starts or ends with a click.
    pub fn finish(mut self) -> Vec<f32> {
        self.centre();
        let n = self.s.len();
        let (head, tail) = (samples_of(0.001).min(n), samples_of(0.03).min(n / 4));
        for i in 0..head {
            self.s[i] *= i as f32 / head as f32;
        }
        for i in 0..tail {
            self.s[n - 1 - i] *= i as f32 / tail as f32;
        }
        self.s
    }

    /// Cross-fades the last `overlap` seconds into the first ones. The result is shorter by
    /// that much and repeats without a seam.
    pub fn finish_loop(mut self, overlap: f32) -> Vec<f32> {
        let x = samples_of(overlap);
        let len = self.s.len() - x;
        for i in 0..x {
            // Equal power, right for noise.
            let w = (i as f32 / x as f32 * TAU * 0.25).sin_cos();
            self.s[i] = self.s[i] * w.0 + self.s[len + i] * w.1;
        }
        self.s.truncate(len);
        self.centre();
        self.s
    }
}
