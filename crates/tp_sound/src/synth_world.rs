//! The recipes for the adventure, the creatures, the air of every place, and contraptions.

use crate::dsp::{Filter, Pass, Rand, Tape, Throat};
use crate::synth::{bell, knock, stick_slip};
use crate::{Sound, Stuff};

/// The number of a note on a keyboard (69 is the A of a tuning fork) as tones per second.
pub(crate) fn note(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A small struck glass or stone plate, tuned. Used for signs that belong to the music.
fn chime(t: &mut Tape, at: f32, midi: f32, amp: f32, ring: f32) {
    let f = note(midi);
    for (ratio, a, d) in [(1.0, 0.7, 1.0), (1.002, 0.3, 0.9), (2.0, 0.22, 0.6), (3.01, 0.12, 0.35), (5.4, 0.05, 0.12)] {
        t.mode(at, f * ratio, a * amp, d * ring);
    }
    t.burst(at, 0.01, Pass::Band, 3200.0, 1.0, amp * 0.25, 0.0002);
}

/// A plucked string.
fn pluck(t: &mut Tape, at: f32, midi: f32, amp: f32, ring: f32) {
    let f = note(midi);
    for n in 1..10 {
        let k = n as f32;
        // Plucked near the end: the third and sixth tone are weak.
        let a = (k * 1.05).sin().abs() / k;
        t.mode(at, f * k * (1.0 + 0.0002 * k * k), a * amp, ring / k.powf(0.7));
    }
    t.burst(at, 0.008, Pass::Band, 2400.0, 0.8, amp * 0.3, 0.0002);
}

/// Cloth, leather, straw.
fn rustle(t: &mut Tape, at: f32, dur: f32, low: f32, amp: f32) {
    t.sweep(
        at,
        dur,
        Pass::Band,
        &[(0.0, low), (0.4, low * 1.9), (1.0, low * 1.2)],
        0.6,
        &[(0.0, 0.0), (0.25, 1.0), (0.55, 0.45), (0.7, 0.7), (1.0, 0.0)],
        amp,
    );
    t.grains(at, dur, 14, low, low * 4.0, amp * 0.18, 1.0);
}

/// Air that moves past something: `freq` is what it whistles at.
fn whoosh(t: &mut Tape, at: f32, dur: f32, freq: (f32, f32, f32), amp: f32) {
    let line = [(0.0, freq.0), (0.5, freq.1), (1.0, freq.2)];
    t.sweep(at, dur, Pass::Band, &line, 1.1, &[(0.0, 0.0), (0.45, 1.0), (1.0, 0.0)], amp);
}

/// A slow, never repeating line between `lo` and `hi`, for wind and other long noises.
struct Wander {
    now: f32,
    want: f32,
    left: f32,
    lo: f32,
    hi: f32,
    pause: f32,
}

impl Wander {
    fn new(lo: f32, hi: f32, pause: f32) -> Wander {
        let mid = (lo + hi) * 0.5;
        Wander { now: mid, want: mid, left: 0.0, lo, hi, pause }
    }

    fn step(&mut self, r: &mut Rand) -> f32 {
        self.left -= 1.0 / crate::dsp::R;
        if self.left <= 0.0 {
            self.want = r.range(self.lo, self.hi);
            self.left = self.pause * r.range(0.5, 1.5);
        }
        self.now += (self.want - self.now) * 2.2 / (self.pause * crate::dsp::R);
        self.now
    }
}

/// Wind: a broad low part and a narrower one that sings, both wandering.
fn wind(t: &mut Tape, dur: f32, low: f32, sing: (f32, f32), q: f32, sing_loud: f32, amp: f32) {
    let mut base = Filter::new(Pass::Low, low, 0.6);
    let mut song = Filter::new(Pass::Band, sing.0, q);
    let mut force = Wander::new(0.35, 1.0, 1.3);
    let mut tone = Wander::new(sing.0, sing.1, 1.7);
    let mut i = 0u32;
    t.add(0.0, dur, move |_, r| {
        let f = force.step(r);
        let hz = tone.step(r);
        if i.is_multiple_of(64) {
            song.tune(Pass::Band, hz * (0.75 + 0.35 * f), q);
        }
        i += 1;
        amp * (base.run(r.noise()) * f + song.run(r.noise()) * f * f * sing_loud)
    });
}

/// One call of a small bird: some short notes that slide.
fn bird(t: &mut Tape, at: f32, high: f32, notes: usize, amp: f32) -> f32 {
    let mut now = at;
    let shape = t.rand.below(4);
    for k in 0..notes {
        let d = t.rand.range(0.05, 0.13);
        let f = high * t.rand.range(0.92, 1.1);
        let line: &[(f32, f32)] = match shape {
            0 => &[(0.0, 1.25), (1.0, 0.85)],
            1 => &[(0.0, 0.85), (0.6, 1.2), (1.0, 1.05)],
            2 => &[(0.0, 1.0), (0.25, 1.2), (0.5, 1.0), (0.75, 1.18), (1.0, 1.0)],
            _ => &[(0.0, 1.0), (0.3, 1.35), (1.0, 0.8)],
        };
        let line: Vec<(f32, f32)> = line.iter().map(|p| (p.0, p.1 * f)).collect();
        let a = amp * (1.0 - 0.3 * k as f32 / notes as f32);
        t.whistle(now, d, &line, &[(0.0, 0.0), (0.2, 1.0), (0.7, 0.7), (1.0, 0.0)], a);
        now += d + t.rand.range(0.02, 0.09);
    }
    now
}

/// A cricket or a cicada: a high tone in quick, even pulses.
fn cricket(t: &mut Tape, at: f32, dur: f32, high: f32, pulses: f32, amp: f32) {
    let mut phase = 0.0f32;
    t.add(at, dur, move |s, _| {
        phase = (phase + high / crate::dsp::R).fract();
        let beat = (s * pulses).fract();
        let open = (beat * 6.0).min(1.0) * (1.0 - beat * 1.7).max(0.0);
        let edge = (s * 20.0).min(1.0) * ((dur - s) * 20.0).clamp(0.0, 1.0);
        amp * open * edge * (std::f32::consts::TAU * phase).sin()
    });
}

/// A frog: a rough, short, low voice.
fn frog(t: &mut Tape, at: f32, pitch: f32, amp: f32) {
    let d = t.rand.range(0.16, 0.3);
    let line = [(0.0, pitch), (0.3, pitch * 1.15), (1.0, pitch * 0.9)];
    let throat = Throat {
        pitch: &line,
        loud: &[(0.0, 0.0), (0.15, 1.0), (0.7, 0.8), (1.0, 0.0)],
        mouth: &[(480.0, 4.0, 1.0), (1150.0, 5.0, 0.6), (2100.0, 5.0, 0.2)],
        rough: 0.5,
        breath: 0.02,
    };
    t.voice(at, d, &throat, amp * 3.0);
}

/// A drop that falls into still water somewhere in a hall.
fn drip(t: &mut Tape, at: f32, f: f32, amp: f32) {
    t.glide(at, 0.09, f, f * 1.7, amp);
    t.glide(at + 0.035, 0.12, f * 1.35, f * 2.1, amp * 0.6);
    t.burst(at, 0.006, Pass::High, 3000.0, 0.7, amp * 0.5, 0.0002);
}

/// Bubbles that rise through something wet or thick.
fn bubbles(t: &mut Tape, start: f32, dur: f32, count: usize, lo: f32, hi: f32, amp: f32) {
    for _ in 0..count {
        let at = start + dur * t.rand.unit();
        let f = t.rand.range(lo, hi);
        let d = t.rand.range(18.0, 40.0) / f;
        let a = amp * t.rand.range(0.3, 1.0);
        t.glide(at, d, f, f * 1.6, a);
    }
}

/// The six phrases of the main tune, one for each Heart: (note, start, length) in beats.
/// Together they are the first and the last part of `songs/title.song`.
pub(crate) const HEART_SONGS: [&[(f32, f32, f32)]; 6] = [
    &[(62.0, 0.0, 1.0), (67.0, 1.0, 1.0), (71.0, 2.0, 2.0), (69.0, 4.0, 4.0)],
    &[(64.0, 0.0, 1.0), (67.0, 1.0, 1.0), (71.0, 2.0, 1.0), (74.0, 3.0, 1.0), (76.0, 4.0, 4.0)],
    &[(74.0, 0.0, 1.0), (71.0, 1.0, 1.0), (67.0, 2.0, 2.0), (69.0, 4.0, 1.0), (71.0, 5.0, 1.0), (72.0, 6.0, 2.0)],
    &[(71.0, 0.0, 1.0), (69.0, 1.0, 1.0), (67.0, 2.0, 1.0), (64.0, 3.0, 1.0), (69.0, 4.0, 4.0)],
    &[(67.0, 0.0, 1.0), (71.0, 1.0, 1.0), (76.0, 2.0, 2.0), (79.0, 4.0, 3.0), (76.0, 7.0, 1.0)],
    &[(74.0, 0.0, 2.0), (71.0, 2.0, 2.0), (72.0, 4.0, 1.0), (69.0, 5.0, 1.0), (66.0, 6.0, 1.0), (67.0, 7.0, 4.0)],
];

pub(crate) fn make(sound: Sound, rand: Rand, pitch: f32) -> Vec<f32> {
    let tape = |seconds: f32| Tape::new(seconds, rand.clone());
    match sound {
        // ---- bag, workbench and tools ----
        Sound::PickUp => {
            // A soft pop that rises: more is better.
            let mut t = tape(0.2);
            t.glide(0.0, 0.13, 420.0 * pitch, 900.0 * pitch, 0.9);
            t.mode(0.045, 1318.5 * pitch, 0.25, 0.12);
            t.burst(0.0, 0.03, Pass::Low, 900.0, 0.7, 0.4, 0.002);
            t.finish()
        }
        Sound::BagOpen => {
            let mut t = tape(0.42);
            rustle(&mut t, 0.0, 0.3, 700.0, 1.2);
            knock(&mut t, Stuff::Metal, 0.05, 2.6, 0.12, 0.12);
            t.glide(0.02, 0.16, 150.0, 230.0, 0.25);
            t.finish()
        }
        Sound::BagClose => {
            let mut t = tape(0.4);
            rustle(&mut t, 0.0, 0.22, 850.0, 0.9);
            t.burst(0.2, 0.1, Pass::Low, 420.0, 0.7, 1.4, 0.002);
            knock(&mut t, Stuff::Metal, 0.21, 2.2, 0.14, 0.14);
            t.finish()
        }
        Sound::CraftWork => {
            // One stroke of work: a hammer on wood, and it answers.
            let mut t = tape(0.42);
            knock(&mut t, Stuff::Wood, 0.0, pitch * 1.25, 0.8, 1.0);
            knock(&mut t, Stuff::Metal, 0.0, pitch * 1.9, 0.12, 0.2);
            knock(&mut t, Stuff::Wood, 0.13, pitch * 1.6, 0.4, 0.3);
            t.grains(0.02, 0.2, 10, 1500.0, 5000.0, 0.14, 1.3);
            t.finish()
        }
        Sound::CraftDone => {
            let mut t = tape(1.5);
            knock(&mut t, Stuff::Wood, 0.0, 0.95, 0.9, 0.7);
            for (i, m) in [67.0, 71.0, 74.0, 79.0].iter().enumerate() {
                pluck(&mut t, 0.08 + i as f32 * 0.075, *m, 0.55, 1.1);
            }
            t.finish()
        }
        Sound::ToolBetter => {
            // A blade is drawn over a stone, then it rings.
            let mut t = tape(1.7);
            whoosh(&mut t, 0.0, 0.34, (1800.0, 3600.0, 6200.0), 1.2);
            for (i, m) in [74.0, 79.0, 83.0].iter().enumerate() {
                chime(&mut t, 0.3 + i as f32 * 0.09, *m, 0.6, 1.2);
            }
            knock(&mut t, Stuff::Metal, 0.3, 1.5, 0.8, 0.3);
            t.finish()
        }
        Sound::ToolWorn => {
            // It gives a little: be careful.
            let mut t = tape(0.4);
            stick_slip(&mut t, 0.0, 0.2, 60.0, 120.0, 620.0 * pitch, 0.6);
            knock(&mut t, Stuff::Wood, 0.2, pitch * 1.7, 0.4, 0.6);
            t.grains(0.2, 0.12, 8, 1800.0, 5000.0, 0.2, 1.2);
            t.finish()
        }
        Sound::ToolBreaks => {
            let mut t = tape(0.95);
            t.burst(0.0, 0.02, Pass::High, 1800.0, 0.7, 1.6, 0.0001);
            knock(&mut t, Stuff::Wood, 0.0, pitch * 1.35, 0.5, 1.0);
            knock(&mut t, Stuff::Metal, 0.01, pitch * 1.2, 0.6, 0.4);
            for (i, at) in [0.2, 0.33, 0.43, 0.5].iter().enumerate() {
                let p = pitch * (1.5 + i as f32 * 0.2);
                knock(&mut t, Stuff::Metal, *at, p, 0.25, 0.3 / (1.0 + i as f32));
                knock(&mut t, Stuff::Wood, at + 0.03, p, 0.4, 0.3 / (1.0 + i as f32));
            }
            t.finish()
        }
        Sound::LightTorch => {
            // Scratch, catch, burn.
            let mut t = tape(0.95);
            t.grains(0.0, 0.14, 30, 2500.0, 7500.0, 0.35, 0.7);
            t.sweep(
                0.12,
                0.75,
                Pass::Low,
                &[(0.0, 300.0), (0.15, 1500.0), (1.0, 300.0)],
                0.7,
                &[(0.0, 0.0), (0.12, 1.0), (0.4, 0.45), (1.0, 0.0)],
                1.3,
            );
            t.grains(0.3, 0.5, 9, 1500.0, 5000.0, 0.25, 1.0);
            t.finish()
        }

        // ---- the body of the player ----
        Sound::Eat => {
            let mut t = tape(0.75);
            for (i, at) in [0.0, 0.2, 0.42].iter().enumerate() {
                let loud = 1.0 - i as f32 * 0.25;
                t.grains(*at, 0.1, 20, 700.0, 3800.0, 0.5 * loud, 1.0);
                t.burst(*at, 0.07, Pass::Band, 620.0 * pitch, 1.5, 1.1 * loud, 0.004);
            }
            t.finish()
        }
        Sound::Drink => {
            let mut t = tape(0.9);
            for (i, at) in [0.0, 0.27, 0.54].iter().enumerate() {
                let f = pitch * (230.0 + i as f32 * 22.0);
                t.glide(*at, 0.12, f, f * 2.1, 0.9);
                t.glide(at + 0.05, 0.1, f * 1.6, f * 2.9, 0.4);
                t.burst(*at, 0.1, Pass::Band, 900.0, 1.2, 0.35, 0.01);
            }
            t.finish()
        }
        Sound::Hunger => {
            let mut t = tape(1.3);
            let line = [(0.0, 62.0), (0.3, 88.0), (0.5, 66.0), (0.75, 104.0), (1.0, 58.0)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.2, 0.7), (0.45, 0.4), (0.75, 1.0), (1.0, 0.0)],
                mouth: &[(230.0, 3.0, 1.0), (430.0, 4.0, 0.6), (820.0, 5.0, 0.15)],
                rough: 0.9,
                breath: 0.05,
            };
            t.voice(0.0, 1.25, &throat, 3.0);
            bubbles(&mut t, 0.2, 0.9, 12, 160.0, 420.0, 0.35);
            t.finish()
        }
        Sound::Hurt => {
            // A blow on the body and a short breath. No scream.
            let mut t = tape(0.5);
            t.glide(0.0, 0.2, 170.0 * pitch, 70.0, 1.2);
            t.burst(0.0, 0.06, Pass::Low, 900.0, 0.7, 1.2, 0.001);
            let line = [(0.0, 215.0 * pitch), (0.3, 180.0 * pitch), (1.0, 128.0 * pitch)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.12, 1.0), (0.5, 0.45), (1.0, 0.0)],
                mouth: &[(560.0, 5.0, 1.0), (1080.0, 7.0, 0.6), (2500.0, 8.0, 0.25)],
                rough: 0.35,
                breath: 0.12,
            };
            t.voice(0.03, 0.27, &throat, 2.0);
            t.finish()
        }
        Sound::FallHurt => {
            let mut t = tape(0.7);
            t.glide(0.0, 0.32, 130.0, 42.0, 1.5);
            t.burst(0.0, 0.11, Pass::Low, 520.0, 0.7, 1.7, 0.001);
            knock(&mut t, Stuff::Wood, 0.015, pitch * 0.9, 0.5, 0.4);
            rustle(&mut t, 0.04, 0.3, 600.0, 0.5);
            whoosh(&mut t, 0.28, 0.3, (900.0, 700.0, 450.0), 0.35);
            t.finish()
        }
        Sound::LowHealth => {
            // Four heart beats in a loop of four seconds.
            let mut t = tape(4.4);
            for k in 0..5 {
                let at = k as f32;
                t.glide(at + 0.02, 0.26, 88.0, 46.0, 1.0);
                t.burst(at + 0.02, 0.08, Pass::Low, 260.0, 0.7, 0.9, 0.004);
                t.glide(at + 0.3, 0.24, 76.0, 42.0, 0.65);
                t.burst(at + 0.3, 0.07, Pass::Low, 220.0, 0.7, 0.6, 0.004);
            }
            let mut air = Filter::new(Pass::Band, 1100.0, 0.8);
            t.add(0.0, 4.4, move |s, r| {
                air.run(r.noise()) * 0.1 * (1.0 - (std::f32::consts::TAU * 0.5 * s).cos()) * 0.5
            });
            t.finish_loop(0.4)
        }
        Sound::Healed => {
            let mut t = tape(1.8);
            for (i, m) in [64.0, 67.0, 71.0, 76.0].iter().enumerate() {
                chime(&mut t, i as f32 * 0.11, *m, 0.5, 1.3);
            }
            whoosh(&mut t, 0.0, 0.9, (900.0, 2400.0, 3800.0), 0.2);
            t.finish()
        }
        Sound::Faint => {
            // The world slips away: everything slides down and gets dull.
            let mut t = tape(2.4);
            for (f, a) in [(329.6, 0.5), (246.9, 0.4), (196.0, 0.4), (82.4, 0.6)] {
                t.whistle(
                    0.0,
                    2.3,
                    &[(0.0, f), (0.3, f * 0.98), (1.0, f * 0.5)],
                    &[(0.0, 0.0), (0.05, 1.0), (1.0, 0.0)],
                    a,
                );
            }
            t.glide(0.0, 0.5, 110.0, 40.0, 1.2);
            t.glide(0.75, 0.4, 80.0, 38.0, 0.7);
            t.finish()
        }
        Sound::WakeUp => {
            let mut t = tape(2.6);
            for (i, m) in [55.0, 62.0, 67.0, 71.0, 74.0].iter().enumerate() {
                chime(&mut t, 0.1 + i as f32 * 0.19, *m, 0.5, 1.6);
            }
            whoosh(&mut t, 0.0, 1.2, (300.0, 900.0, 1700.0), 0.35);
            t.finish()
        }

        // ---- fights ----
        Sound::Swing => {
            let mut t = tape(0.3);
            whoosh(&mut t, 0.0, 0.26, (420.0 * pitch, 1500.0 * pitch, 650.0 * pitch), 1.4);
            t.finish()
        }
        Sound::Strike => {
            let mut t = tape(0.32);
            t.glide(0.0, 0.16, 210.0 * pitch, 75.0, 1.2);
            t.burst(0.0, 0.035, Pass::Band, 1500.0 * pitch, 0.8, 1.5, 0.0003);
            t.burst(0.0, 0.1, Pass::Low, 600.0, 0.7, 1.0, 0.001);
            t.finish()
        }
        Sound::Guard => {
            let mut t = tape(0.6);
            knock(&mut t, Stuff::Metal, 0.0, pitch * 0.9, 0.5, 0.8);
            knock(&mut t, Stuff::Wood, 0.0, pitch * 0.8, 0.8, 0.9);
            t.finish()
        }

        Sound::ShieldBreaks => {
            // The blow, a dry crack along the grain, and two halves that fall.
            let mut t = tape(1.1);
            t.burst(0.0, 0.03, Pass::High, 1300.0, 0.7, 1.3, 0.0002);
            t.glide(0.0, 0.18, 190.0, 70.0, 1.0);
            stick_slip(&mut t, 0.01, 0.13, 90.0, 260.0, 900.0, 0.8);
            for (at, p, a) in [(0.0, 0.7, 1.0), (0.36, 1.0, 0.45), (0.47, 1.25, 0.35), (0.55, 1.05, 0.2)] {
                knock(&mut t, Stuff::Wood, at, p * pitch, 0.7, a);
            }
            knock(&mut t, Stuff::Metal, 0.4, pitch * 1.4, 0.4, 0.25);
            t.grains(0.05, 0.5, 26, 900.0, 4200.0, 0.25, 1.4);
            t.finish()
        }
        Sound::Sling => {
            // The band goes round twice, faster, and lets go.
            let mut t = tape(0.62);
            whoosh(&mut t, 0.0, 0.2, (300.0, 750.0 * pitch, 400.0), 0.7);
            whoosh(&mut t, 0.17, 0.15, (400.0, 1200.0 * pitch, 600.0), 1.0);
            t.burst(0.31, 0.012, Pass::Band, 2400.0, 0.8, 1.3, 0.0002);
            whoosh(&mut t, 0.31, 0.28, (1900.0 * pitch, 1500.0, 700.0), 0.9);
            t.finish()
        }
        Sound::Throw => {
            let mut t = tape(0.38);
            whoosh(&mut t, 0.0, 0.32, (260.0, 900.0 * pitch, 520.0), 1.2);
            t.burst(0.08, 0.05, Pass::Low, 500.0, 0.7, 0.35, 0.006);
            t.finish()
        }
        Sound::ShotHit => {
            let mut t = tape(0.7);
            knock(&mut t, Stuff::Stone, 0.0, pitch, 0.7, 1.0);
            t.glide(0.0, 0.1, 230.0 * pitch, 95.0, 0.6);
            // It jumps away and rolls to its rest.
            for (at, a) in [(0.19, 0.32), (0.31, 0.2), (0.39, 0.12), (0.44, 0.08)] {
                let p = pitch * t.rand.range(1.3, 1.7);
                knock(&mut t, Stuff::Stone, at, p, 0.4, a);
            }
            t.finish()
        }
        Sound::BeastBeaten => {
            // It sinks down, and what it carried rolls out.
            let mut t = tape(1.5);
            let line = [(0.0, 130.0 * pitch), (0.3, 105.0 * pitch), (1.0, 52.0 * pitch)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.08, 1.0), (0.5, 0.6), (1.0, 0.0)],
                mouth: &[(340.0, 3.5, 1.0), (760.0, 4.0, 0.5), (1700.0, 5.0, 0.12)],
                rough: 0.35,
                breath: 0.12,
            };
            t.voice(0.0, 0.7, &throat, 2.6);
            t.glide(0.55, 0.25, 92.0, 44.0, 1.0);
            t.burst(0.55, 0.12, Pass::Low, 420.0, 0.7, 0.9, 0.003);
            for k in 0..5 {
                let at = 0.72 + 0.09 * k as f32;
                let p = t.rand.range(1.2, 2.0);
                knock(&mut t, Stuff::Wood, at, p, 0.35, 0.28 / (1.0 + 0.4 * k as f32));
            }
            t.finish()
        }
        Sound::TorchOut => {
            // The flame loses its breath, and a last thread of smoke.
            let mut t = tape(0.9);
            let line = [(0.0, 1200.0), (0.3, 500.0), (1.0, 220.0)];
            t.sweep(0.0, 0.3, Pass::Band, &line, 0.7, &[(0.0, 0.3), (0.2, 1.0), (1.0, 0.0)], 1.3);
            t.sweep(0.18, 0.65, Pass::High, &[(0.0, 5200.0), (1.0, 3200.0)], 0.7, &[(0.0, 0.0), (0.1, 1.0), (1.0, 0.0)], 0.35);
            t.grains(0.05, 0.6, 14, 1800.0, 6000.0, 0.3, 1.8);
            t.finish()
        }

        // ---- the Tumbleback: mossy, grumpy, not dangerous for long ----
        Sound::BeastGrunt => {
            let mut t = tape(0.6);
            let line = [(0.0, 82.0 * pitch), (0.25, 96.0 * pitch), (1.0, 64.0 * pitch)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.1, 1.0), (0.35, 0.6), (0.5, 0.8), (1.0, 0.0)],
                mouth: &[(290.0, 3.5, 1.0), (620.0, 4.0, 0.6), (1500.0, 5.0, 0.15)],
                rough: 0.55,
                breath: 0.06,
            };
            t.voice(0.0, 0.5, &throat, 3.0);
            t.finish()
        }
        Sound::BeastAlarm => {
            // A short snort, then the shell closes like a stone lid.
            let mut t = tape(0.85);
            t.sweep(
                0.0,
                0.24,
                Pass::Band,
                &[(0.0, 800.0), (0.3, 1500.0), (1.0, 600.0)],
                1.0,
                &[(0.0, 0.0), (0.2, 1.0), (1.0, 0.0)],
                1.5,
            );
            t.sweep(0.22, 0.24, Pass::Band, &[(0.0, 700.0), (1.0, 1200.0)], 0.8, &[(0.0, 0.2), (1.0, 0.7)], 0.5);
            knock(&mut t, Stuff::Stone, 0.46, pitch * 0.42, 2.2, 1.0);
            t.glide(0.46, 0.2, 130.0, 62.0, 0.8);
            t.finish()
        }
        Sound::BeastCharge => {
            let mut t = tape(1.1);
            let line = [(0.0, 70.0 * pitch), (0.35, 120.0 * pitch), (0.8, 140.0 * pitch), (1.0, 105.0 * pitch)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.3, 0.7), (0.75, 1.0), (1.0, 0.0)],
                mouth: &[(380.0, 3.0, 1.0), (780.0, 3.5, 0.8), (1900.0, 4.0, 0.3)],
                rough: 0.95,
                breath: 0.16,
            };
            t.voice(0.0, 1.0, &throat, 3.0);
            t.grains(0.1, 0.8, 24, 400.0, 2000.0, 0.22, 0.8);
            t.finish()
        }
        Sound::BeastRun => {
            // Heavy feet, a loop of two gallops.
            let mut t = tape(1.4);
            for k in 0..3 {
                for (at, a) in [(0.03, 1.0), (0.14, 0.75), (0.3, 0.9)] {
                    let at = at + k as f32 * 0.6;
                    let f = t.rand.range(105.0, 130.0);
                    t.glide(at, 0.16, f, 52.0, a);
                    t.burst(at, 0.09, Pass::Low, 520.0, 0.7, a, 0.002);
                    t.grains(at, 0.12, 8, 500.0, 2200.0, 0.2 * a, 1.2);
                }
            }
            t.finish_loop(0.2)
        }
        Sound::BeastHappy => {
            // Two rising hums: it likes you.
            let mut t = tape(1.0);
            for (at, f) in [(0.0, 118.0), (0.42, 147.0)] {
                let line = [(0.0, f * pitch), (0.7, f * 1.3 * pitch), (1.0, f * 1.22 * pitch)];
                let throat = Throat {
                    pitch: &line,
                    loud: &[(0.0, 0.0), (0.2, 1.0), (0.7, 0.7), (1.0, 0.0)],
                    mouth: &[(330.0, 4.0, 1.0), (880.0, 5.0, 0.35), (2300.0, 6.0, 0.08)],
                    rough: 0.2,
                    breath: 0.03,
                };
                t.voice(at, 0.42, &throat, 3.0);
            }
            t.finish()
        }

        // ---- the birds that nest on the highest point ----
        Sound::BirdCall => {
            // The bird knows the first three notes of the main tune.
            let mut t = tape(1.0);
            let (d, g, b) = (note(86.0) * pitch, note(91.0) * pitch, note(95.0) * pitch);
            let loud = [(0.0, 0.0), (0.15, 1.0), (0.7, 0.75), (1.0, 0.0)];
            t.whistle(0.0, 0.15, &[(0.0, d * 0.93), (0.3, d), (1.0, d)], &loud, 0.7);
            t.whistle(0.18, 0.15, &[(0.0, g * 0.93), (0.3, g), (1.0, g)], &loud, 0.85);
            t.whistle(0.36, 0.5, &[(0.0, b * 0.95), (0.15, b), (0.6, b * 1.004), (1.0, b * 0.97)], &loud, 1.0);
            t.finish()
        }
        Sound::BirdAlarm => {
            let mut t = tape(0.75);
            for k in 0..5 {
                let f = 2900.0 * pitch * t.rand.range(0.94, 1.06);
                let at = k as f32 * 0.125;
                let line = [(0.0, f * 1.3), (0.4, f), (1.0, f * 0.7)];
                t.whistle(at, 0.075, &line, &[(0.0, 0.0), (0.1, 1.0), (1.0, 0.0)], 1.0);
                t.burst(at, 0.05, Pass::Band, f, 2.0, 0.6, 0.002);
            }
            t.finish()
        }
        Sound::BirdWings => {
            let mut t = tape(0.95);
            let mut at = 0.0;
            for k in 0..8 {
                let a = 1.0 - k as f32 * 0.1;
                whoosh(&mut t, at, 0.085, (500.0 * pitch, 1100.0 * pitch, 600.0 * pitch), a * 1.4);
                t.burst(at + 0.03, 0.03, Pass::Low, 420.0, 0.7, a * 0.7, 0.003);
                at += 0.1 + 0.004 * k as f32;
            }
            t.finish()
        }
        Sound::BirdNest => {
            // Twigs, then the young ones ask for food.
            let mut t = tape(1.7);
            t.grains(0.0, 0.4, 14, 1400.0, 4500.0, 0.3, 1.0);
            for k in 0..9 {
                let at = 0.42 + k as f32 * 0.12;
                let f = 3900.0 * t.rand.range(0.9, 1.15);
                let line = [(0.0, f * 0.85), (0.5, f), (1.0, f * 0.8)];
                t.whistle(at, 0.07, &line, &[(0.0, 0.0), (0.3, 1.0), (1.0, 0.0)], 0.7);
            }
            t.finish()
        }

        // ---- the slow walking hill ----
        Sound::HillStep => {
            let mut t = tape(1.9);
            t.glide(0.0, 0.9, 74.0 * pitch, 26.0, 1.6);
            t.burst(0.0, 0.5, Pass::Low, 170.0, 0.7, 2.4, 0.008);
            t.burst(0.0, 0.2, Pass::Band, 420.0, 0.7, 0.8, 0.004);
            for _ in 0..7 {
                let at = 0.05 + 0.9 * t.rand.unit();
                let p = t.rand.range(0.25, 0.6);
                knock(&mut t, Stuff::Stone, at, p, 1.6, 0.2);
            }
            t.grains(0.05, 1.5, 70, 350.0, 2400.0, 0.24, 1.6);
            t.finish()
        }
        Sound::HillMoan => {
            // Something very old and very large, far below and not angry.
            let mut t = tape(4.6);
            for (f, a, late) in [(1.0, 1.0, 0.0), (1.5, 0.45, 0.25)] {
                let base = 55.0 * f * pitch;
                let line = [
                    (0.0, base * 0.84),
                    (0.25, base),
                    (0.6, base * 1.06),
                    (0.8, base * 0.94),
                    (1.0, base * 0.75),
                ];
                let throat = Throat {
                    pitch: &line,
                    loud: &[(0.0, 0.0), (0.25, 0.8), (0.6, 1.0), (1.0, 0.0)],
                    mouth: &[(210.0, 3.0, 1.0), (440.0, 4.0, 0.6), (900.0, 5.0, 0.16)],
                    rough: 0.14,
                    breath: 0.03,
                };
                t.voice(late, 4.0, &throat, 3.0 * a);
            }
            t.echoes(&[(0.33, 0.25, 500.0), (0.58, 0.16, 380.0)]);
            t.finish()
        }

        Sound::HillSigh => {
            // A long breath out while tonnes of stone settle.
            let mut t = tape(3.8);
            let line = [(0.0, 62.0 * pitch), (0.2, 66.0 * pitch), (1.0, 38.0 * pitch)];
            let throat = Throat {
                pitch: &line,
                loud: &[(0.0, 0.0), (0.15, 1.0), (0.5, 0.6), (1.0, 0.0)],
                mouth: &[(190.0, 2.5, 1.0), (420.0, 3.0, 0.5), (800.0, 4.0, 0.2)],
                rough: 0.1,
                breath: 0.35,
            };
            t.voice(0.0, 2.8, &throat, 3.0);
            t.glide(2.3, 0.6, 60.0, 28.0, 0.9);
            t.burst(2.3, 0.45, Pass::Low, 200.0, 0.7, 1.4, 0.02);
            for _ in 0..8 {
                let at = t.rand.range(2.2, 3.2);
                let p = t.rand.range(0.4, 0.9);
                knock(&mut t, Stuff::Stone, at, p, 1.0, 0.16);
            }
            t.grains(2.2, 1.2, 30, 400.0, 2000.0, 0.2, 1.4);
            t.finish()
        }

        // ---- the night creatures that fear light ----
        Sound::NightWhisper => {
            // Almost words, from nowhere.
            let mut t = tape(1.9);
            let mut at = 0.05;
            for _ in 0..6 {
                let d = t.rand.range(0.12, 0.26);
                let f = t.rand.range(900.0, 2100.0);
                let g = t.rand.range(900.0, 2100.0);
                let loud = [(0.0, 0.0), (0.3, 1.0), (1.0, 0.0)];
                t.sweep(at, d, Pass::Band, &[(0.0, f), (1.0, g)], 4.0, &loud, 1.6);
                t.sweep(at, d, Pass::Band, &[(0.0, f * 2.6), (1.0, g * 2.2)], 3.0, &loud, 0.6);
                at += d + t.rand.range(0.02, 0.1);
            }
            t.finish()
        }
        Sound::NightHiss => {
            // It steps back from the light.
            let mut t = tape(1.0);
            t.sweep(
                0.0,
                0.9,
                Pass::Band,
                &[(0.0, 5200.0), (0.3, 3600.0), (1.0, 2200.0)],
                0.9,
                &[(0.0, 0.0), (0.06, 1.0), (0.4, 0.6), (1.0, 0.0)],
                1.3,
            );
            let throat = Throat {
                pitch: &[(0.0, 96.0), (1.0, 60.0)],
                loud: &[(0.0, 0.0), (0.1, 0.7), (1.0, 0.0)],
                mouth: &[(700.0, 3.0, 1.0), (1700.0, 4.0, 0.6)],
                rough: 1.0,
                breath: 0.1,
            };
            t.voice(0.0, 0.8, &throat, 1.0);
            t.finish()
        }
        Sound::NightShriek => {
            let mut t = tape(1.0);
            for (k, a) in [(1.0, 1.0), (1.41, 0.6)] {
                let f = 520.0 * k * pitch;
                let line = [(0.0, f * 0.7), (0.2, f * 1.35), (0.6, f * 1.15), (1.0, f * 0.6)];
                let throat = Throat {
                    pitch: &line,
                    loud: &[(0.0, 0.0), (0.12, 1.0), (0.6, 0.7), (1.0, 0.0)],
                    mouth: &[(900.0, 3.0, 1.0), (2100.0, 3.5, 0.9), (3300.0, 4.0, 0.5)],
                    rough: 0.7,
                    breath: 0.2,
                };
                t.voice(0.0, 0.85, &throat, 2.0 * a);
            }
            t.finish()
        }
        Sound::NightGone => {
            // Smoke that is blown away, with a small glass sound at the end.
            let mut t = tape(1.6);
            whoosh(&mut t, 0.0, 0.9, (600.0, 1800.0, 4200.0), 1.0);
            for (i, m) in [88.0, 83.0, 79.0, 76.0].iter().enumerate() {
                chime(&mut t, 0.3 + i as f32 * 0.1, *m, 0.26, 0.9);
            }
            t.finish()
        }

        Sound::NightStone => {
            // Its voice stops in the middle, and stone grows over it from the feet up.
            let mut t = tape(1.7);
            let throat = Throat {
                pitch: &[(0.0, 420.0 * pitch), (0.6, 300.0 * pitch), (1.0, 120.0)],
                loud: &[(0.0, 0.0), (0.1, 0.9), (0.85, 0.5), (1.0, 0.0)],
                mouth: &[(800.0, 3.0, 1.0), (1900.0, 4.0, 0.7)],
                rough: 0.8,
                breath: 0.2,
            };
            t.voice(0.0, 0.42, &throat, 1.3);
            for k in 0..12 {
                let part = k as f32 / 12.0;
                let p = 0.7 + 1.5 * part + t.rand.range(-0.1, 0.1);
                knock(&mut t, Stuff::Stone, 0.1 + 0.6 * part.powf(0.8), p, 0.4, 0.3 + 0.3 * part);
            }
            stick_slip(&mut t, 0.1, 0.6, 40.0, 130.0, 1100.0, 0.5);
            // Finished: one dull stone stands there.
            knock(&mut t, Stuff::Stone, 0.78, 0.38, 2.4, 1.3);
            t.glide(0.78, 0.3, 120.0, 52.0, 0.9);
            t.grains(0.8, 0.6, 16, 1200.0, 5000.0, 0.14, 1.8);
            t.finish()
        }
        Sound::NightDig => {
            // Quick claws in loose ground, deeper and deeper.
            let mut t = tape(1.7);
            for k in 0..8 {
                let at = 0.02 + 0.17 * k as f32;
                let part = k as f32 / 8.0;
                let a = 1.0 - 0.75 * part;
                let line = [(0.0, 1900.0 - 1300.0 * part), (1.0, 700.0 - 400.0 * part)];
                t.sweep(at, 0.13, Pass::Band, &line, 0.7, &[(0.0, 0.0), (0.2, 1.0), (1.0, 0.0)], a * 1.2);
                t.burst(at, 0.05, Pass::Low, 380.0, 0.7, a * 0.6, 0.003);
                t.grains(at, 0.18, 6, 500.0, 2600.0, 0.22 * a, 1.2);
            }
            t.finish()
        }

        // ---- carts, wheels and ropes ----
        Sound::CartRoll => {
            let mut t = tape(3.3);
            let mut low = Filter::new(Pass::Low, 260.0, 0.8);
            let mut mid = Filter::new(Pass::Band, 900.0, 0.7);
            t.add(0.0, 3.3, move |s, r| {
                // The wheel is not quite round.
                let turn = 0.75 + 0.25 * (std::f32::consts::TAU * 1.0 * s).sin();
                (low.run(r.noise()) * 2.0 + mid.run(r.noise()) * 0.3) * turn
            });
            for _ in 0..16 {
                let at = t.rand.range(0.0, 3.1);
                let p = t.rand.range(0.7, 1.4);
                let a = t.rand.range(0.1, 0.45);
                knock(&mut t, Stuff::Wood, at, p, 0.5, a);
            }
            for k in 0..3 {
                stick_slip(&mut t, k as f32 + 0.2, 0.3, 50.0, 70.0, 760.0, 0.2);
            }
            t.finish_loop(0.3)
        }
        Sound::WheelTurn => {
            // A large wooden wheel: one groan and some ticks for each turn of two seconds.
            let mut t = tape(4.4);
            for k in 0..3 {
                let at = k as f32 * 2.0;
                stick_slip(&mut t, at, 1.2, 24.0, 38.0, 310.0, 0.8);
                for j in 0..8 {
                    knock(&mut t, Stuff::Wood, at + j as f32 * 0.25, 0.8, 0.5, 0.16);
                }
            }
            let mut low = Filter::new(Pass::Low, 170.0, 0.8);
            t.add(0.0, 4.4, move |_, r| low.run(r.noise()) * 0.9);
            t.finish_loop(0.4)
        }
        Sound::Winch => {
            let mut t = tape(0.3);
            knock(&mut t, Stuff::Metal, 0.0, pitch * 1.7, 0.18, 0.8);
            knock(&mut t, Stuff::Wood, 0.004, pitch * 1.2, 0.5, 0.8);
            stick_slip(&mut t, 0.03, 0.2, 60.0, 40.0, 420.0, 0.35);
            t.finish()
        }
        Sound::RopeSnap => {
            let mut t = tape(0.85);
            stick_slip(&mut t, 0.0, 0.25, 40.0, 160.0, 700.0, 0.5);
            t.burst(0.25, 0.03, Pass::High, 1500.0, 0.7, 1.0, 0.0002);
            t.glide(0.25, 0.28, 420.0, 90.0, 1.4);
            whoosh(&mut t, 0.27, 0.35, (900.0, 2600.0, 700.0), 0.9);
            t.finish()
        }
        Sound::ChainSnap => {
            let mut t = tape(1.4);
            for k in 0..14 {
                let part = k as f32 / 14.0;
                let at = if k == 0 { 0.0 } else { 0.06 + 0.8 * part };
                let p = pitch * t.rand.range(0.9, 1.7);
                knock(&mut t, Stuff::Metal, at, p, 0.3, if k == 0 { 1.2 } else { 0.5 * (1.0 - part) });
            }
            t.burst(0.0, 0.03, Pass::High, 1500.0, 0.7, 1.4, 0.0001);
            t.glide(0.0, 0.3, 150.0, 60.0, 0.8);
            t.finish()
        }
        Sound::GateShut => {
            let mut t = tape(1.5);
            stick_slip(&mut t, 0.0, 0.5, 26.0, 60.0, 240.0, 0.7);
            t.glide(0.5, 0.4, 105.0, 46.0, 1.4);
            knock(&mut t, Stuff::Wood, 0.5, 0.5, 1.6, 1.2);
            knock(&mut t, Stuff::Metal, 0.53, 0.8, 0.5, 0.35);
            knock(&mut t, Stuff::Wood, 0.63, 0.6, 1.0, 0.35);
            t.finish()
        }
        Sound::StampSet => {
            // A whole building appears: blocks fall into place, low to high.
            let mut t = tape(1.0);
            for (i, m) in [55.0, 62.0, 67.0, 71.0, 74.0].iter().enumerate() {
                let at = i as f32 * 0.06;
                knock(&mut t, Stuff::Wood, at, 0.8 + i as f32 * 0.12, 0.5, 0.45);
                pluck(&mut t, at, *m, 0.4, 0.8);
            }
            t.finish()
        }

        // ---- the land ----
        Sound::StoneGroan => {
            // A tall thing is about to fall. A warning one can learn.
            let mut t = tape(2.3);
            stick_slip(&mut t, 0.0, 2.0, 9.0, 26.0, 92.0 * pitch, 1.0);
            stick_slip(&mut t, 0.5, 1.4, 14.0, 40.0, 185.0 * pitch, 0.5);
            for at in [0.9, 1.35, 1.62, 1.8] {
                let p = pitch * t.rand.range(0.5, 0.9);
                knock(&mut t, Stuff::Stone, at, p, 0.8, 0.4);
            }
            t.grains(0.6, 1.4, 34, 700.0, 3800.0, 0.2, 0.7);
            t.finish()
        }
        Sound::FarRumble => {
            let mut t = tape(3.8);
            t.sweep(
                0.0,
                3.7,
                Pass::Low,
                &[(0.0, 120.0), (0.2, 260.0), (1.0, 80.0)],
                0.8,
                &[(0.0, 0.0), (0.08, 1.0), (0.2, 0.6), (0.32, 0.8), (1.0, 0.0)],
                2.0,
            );
            t.glide(0.1, 1.2, 62.0, 30.0, 1.0);
            t.finish()
        }
        Sound::IceCrack => {
            // Ice sings when it breaks: the high tones run ahead.
            let mut t = tape(1.3);
            t.burst(0.0, 0.02, Pass::High, 2500.0, 0.7, 1.6, 0.0001);
            t.glide(0.0, 0.5, 3600.0 * pitch, 480.0, 0.8);
            t.glide(0.06, 0.6, 2700.0 * pitch, 360.0, 0.5);
            knock(&mut t, Stuff::Glass, 0.0, 0.5, 0.6, 0.6);
            t.grains(0.05, 0.6, 30, 2500.0, 8000.0, 0.2, 1.5);
            t.echoes(&[(0.12, 0.35, 2400.0), (0.27, 0.2, 1500.0)]);
            t.finish()
        }
        Sound::Drip => {
            let mut t = tape(0.7);
            drip(&mut t, 0.0, 760.0 * pitch, 1.0);
            t.echoes(&[(0.11, 0.35, 2000.0), (0.2, 0.2, 1500.0), (0.33, 0.12, 1000.0)]);
            t.finish()
        }
        Sound::HeartSet => {
            // It sits on top. The bell is waiting.
            let mut t = tape(2.8);
            knock(&mut t, Stuff::Stone, 0.0, 0.6, 1.4, 0.6);
            t.glide(0.0, 0.3, 120.0, 55.0, 0.9);
            chime(&mut t, 0.1, 57.0, 0.6, 2.4);
            chime(&mut t, 0.16, 64.0, 0.5, 2.2);
            chime(&mut t, 0.22, 69.0, 0.45, 2.0);
            t.finish()
        }
        Sound::HeartSong(n) => {
            let mut t = tape(5.8);
            let beat = 0.42;
            for &(m, at, long) in HEART_SONGS[n as usize % 6] {
                chime(&mut t, at * beat, m, 0.7, 1.0 + long * 0.3);
                chime(&mut t, at * beat + 0.012, m - 12.0, 0.35, 1.2 + long * 0.3);
            }
            t.finish()
        }
        Sound::CoreWakes => {
            // All six Hearts: the ground opens its eye. Low first, then every G there is.
            let mut t = tape(5.9);
            t.glide(0.0, 2.4, 60.0, 98.0, 1.4);
            t.sweep(
                0.0,
                2.4,
                Pass::Low,
                &[(0.0, 90.0), (0.8, 700.0), (1.0, 200.0)],
                0.8,
                &[(0.0, 0.0), (0.7, 1.0), (1.0, 0.0)],
                1.4,
            );
            for (i, m) in [43.0, 50.0, 55.0, 59.0, 62.0, 67.0, 71.0, 74.0, 79.0].iter().enumerate() {
                bell(&mut t, 1.2 + i as f32 * 0.13, note(*m), 0.4, 0.8);
            }
            t.finish()
        }
        Sound::SandFlow => {
            let mut t = tape(4.4);
            let mut a = Filter::new(Pass::Band, 2600.0, 0.5);
            let mut b = Filter::new(Pass::Low, 420.0, 0.7);
            let mut force = Wander::new(0.5, 1.0, 0.5);
            t.add(0.0, 4.4, move |_, r| {
                let f = force.step(r);
                a.run(r.noise()) * 0.8 * f + b.run(r.noise()) * 0.5
            });
            t.grains(0.0, 4.2, 150, 1500.0, 6000.0, 0.16, 1.0);
            t.finish_loop(0.4)
        }
        Sound::WaterFlow => {
            let mut t = tape(6.6);
            let mut a = Filter::new(Pass::Band, 1100.0, 0.5);
            let mut b = Filter::new(Pass::Band, 3000.0, 0.6);
            let mut force = Wander::new(0.6, 1.0, 0.35);
            t.add(0.0, 6.6, move |_, r| {
                let f = force.step(r);
                a.run(r.noise()) * 0.5 * f + b.run(r.noise()) * 0.25
            });
            bubbles(&mut t, 0.0, 6.4, 230, 380.0, 1700.0, 0.3);
            t.finish_loop(0.6)
        }
        Sound::UnderWater => {
            let mut t = tape(6.8);
            let mut low = Filter::new(Pass::Low, 230.0, 0.9);
            let mut force = Wander::new(0.5, 1.0, 0.9);
            t.add(0.0, 6.8, move |_, r| low.run(r.noise()) * 2.2 * force.step(r));
            bubbles(&mut t, 0.3, 5.8, 26, 240.0, 700.0, 0.35);
            t.finish_loop(0.8)
        }

        // ---- the air of every place ----
        Sound::AirMeadow => {
            let mut t = tape(12.8);
            wind(&mut t, 12.8, 420.0, (700.0, 1500.0), 0.6, 0.35, 0.8);
            for (at, high, n) in [
                (0.7, 3300.0, 3),
                (2.6, 4100.0, 5),
                (3.6, 3300.0, 3),
                (5.9, 2700.0, 2),
                (7.7, 4300.0, 6),
                (9.4, 3300.0, 3),
                (10.9, 2700.0, 2),
            ] {
                let a = t.rand.range(0.08, 0.2);
                bird(&mut t, at, high, n, a);
            }
            cricket(&mut t, 4.4, 1.3, 5200.0, 22.0, 0.05);
            cricket(&mut t, 8.6, 1.5, 5500.0, 24.0, 0.04);
            t.finish_loop(0.8)
        }
        Sound::AirForest => {
            let mut t = tape(12.8);
            // Leaves are higher than grass.
            wind(&mut t, 12.8, 300.0, (2300.0, 4200.0), 0.5, 0.8, 0.6);
            for (at, high, n) in
                [(1.2, 2300.0, 4), (3.9, 3600.0, 7), (5.2, 2300.0, 4), (8.1, 1900.0, 2), (9.0, 1900.0, 2), (10.6, 3700.0, 6)]
            {
                let a = t.rand.range(0.1, 0.2);
                bird(&mut t, at, high, n, a);
            }
            // A woodpecker, and now and then a branch.
            for k in 0..9 {
                knock(&mut t, Stuff::Wood, 6.6 + k as f32 * 0.062, 1.7, 0.5, 0.13);
            }
            stick_slip(&mut t, 2.4, 0.9, 12.0, 20.0, 330.0, 0.1);
            t.finish_loop(0.8)
        }
        Sound::AirDesert => {
            let mut t = tape(10.9);
            wind(&mut t, 10.9, 260.0, (420.0, 900.0), 3.0, 1.1, 0.9);
            // Sand runs over sand.
            let mut a = Filter::new(Pass::Band, 5200.0, 0.6);
            let mut force = Wander::new(0.0, 1.0, 1.1);
            t.add(0.0, 10.9, move |_, r| {
                let f = force.step(r);
                a.run(r.noise()) * 0.16 * f * f
            });
            t.finish_loop(0.9)
        }
        Sound::AirSnow => {
            let mut t = tape(10.9);
            wind(&mut t, 10.9, 200.0, (520.0, 1150.0), 5.0, 1.4, 0.8);
            t.grains(0.0, 10.0, 60, 4500.0, 10_000.0, 0.05, 1.0);
            t.finish_loop(0.9)
        }
        Sound::AirSwamp => {
            let mut t = tape(12.8);
            wind(&mut t, 12.8, 220.0, (400.0, 800.0), 0.8, 0.2, 0.5);
            for (at, f, n) in [(0.6, 105.0, 3), (2.7, 160.0, 5), (4.6, 105.0, 3), (6.9, 82.0, 2), (8.4, 165.0, 6), (10.7, 105.0, 3)] {
                for k in 0..n {
                    let gap = if f > 150.0 { 0.24 } else { 0.42 };
                    let a = t.rand.range(0.16, 0.26);
                    frog(&mut t, at + k as f32 * gap, f, a);
                }
            }
            bubbles(&mut t, 0.0, 12.0, 40, 150.0, 520.0, 0.14);
            cricket(&mut t, 0.0, 12.79, 4600.0, 31.0, 0.05);
            t.finish_loop(0.8)
        }
        Sound::AirEmber => {
            // Hot ground: a deep breath, thick bubbles, sparks.
            let mut t = tape(10.9);
            let mut low = Filter::new(Pass::Low, 95.0, 1.0);
            let mut mid = Filter::new(Pass::Low, 420.0, 0.7);
            let mut force = Wander::new(0.4, 1.0, 1.6);
            t.add(0.0, 10.9, move |_, r| {
                let f = force.step(r);
                low.run(r.noise()) * 3.4 * f + mid.run(r.noise()) * 0.4 * f
            });
            bubbles(&mut t, 0.0, 10.0, 34, 70.0, 210.0, 0.55);
            t.grains(0.0, 10.4, 60, 1500.0, 6000.0, 0.13, 1.0);
            t.finish_loop(0.9)
        }
        Sound::AirCoast => {
            // Two waves that are not alike. Each comes, breaks and runs back.
            let mut t = tape(13.0);
            for (at, dur, a) in [(0.0, 7.0, 1.0), (5.6, 7.4, 0.75)] {
                t.sweep(
                    at,
                    dur,
                    Pass::Low,
                    &[(0.0, 250.0), (0.35, 900.0), (0.45, 3200.0), (0.7, 1600.0), (1.0, 500.0)],
                    0.6,
                    &[(0.0, 0.0), (0.3, 0.45), (0.44, 1.0), (0.6, 0.5), (1.0, 0.0)],
                    a,
                );
                t.grains(at + dur * 0.45, dur * 0.4, 90, 2500.0, 8000.0, 0.05 * a, 0.9);
            }
            let mut far = Filter::new(Pass::Low, 380.0, 0.7);
            t.add(0.0, 13.0, move |_, r| far.run(r.noise()) * 0.45);
            t.finish_loop(1.0)
        }
        Sound::AirCave => {
            let mut t = tape(12.8);
            let mut low = Filter::new(Pass::Band, 105.0, 2.5);
            let mut force = Wander::new(0.5, 1.0, 2.0);
            t.add(0.0, 12.8, move |_, r| low.run(r.noise()) * 1.4 * force.step(r));
            for (at, f) in [(0.9, 820.0), (3.4, 690.0), (4.1, 1020.0), (6.7, 820.0), (8.9, 610.0), (10.6, 940.0)] {
                let a = t.rand.range(0.18, 0.34);
                drip(&mut t, at, f, a);
            }
            t.echoes(&[(0.17, 0.4, 1800.0), (0.31, 0.28, 1200.0), (0.53, 0.18, 800.0), (0.8, 0.1, 600.0)]);
            t.finish_loop(0.8)
        }
        Sound::AirNight => {
            let mut t = tape(12.8);
            wind(&mut t, 12.8, 240.0, (450.0, 800.0), 1.2, 0.25, 0.5);
            // Three crickets that do not listen to each other.
            for (every, long, high, a) in [(1.1, 0.55, 4300.0, 0.17), (1.53, 0.7, 4750.0, 0.1), (2.3, 0.5, 3900.0, 0.08)] {
                let mut at = 0.2;
                while at + long < 12.6 {
                    cricket(&mut t, at, long, high, 28.0, a);
                    at += every * t.rand.range(0.93, 1.07);
                }
            }
            // An owl, once.
            for (at, d) in [(6.2, 0.35), (6.75, 0.2), (7.0, 0.55)] {
                let line = [(0.0, 370.0), (0.3, 392.0), (1.0, 350.0)];
                t.whistle(at, d, &line, &[(0.0, 0.0), (0.3, 1.0), (1.0, 0.0)], 0.13);
            }
            t.finish_loop(0.8)
        }
        Sound::AirHigh => {
            // Thin air, far above the ball: almost nothing, and very wide.
            let mut t = tape(10.9);
            wind(&mut t, 10.9, 120.0, (1500.0, 2800.0), 4.0, 0.5, 0.8);
            t.finish_loop(0.9)
        }

        // ---- screens ----
        Sound::Open => {
            let mut t = tape(0.4);
            pluck(&mut t, 0.0, 67.0, 0.6, 0.35);
            pluck(&mut t, 0.05, 74.0, 0.7, 0.35);
            t.finish()
        }
        Sound::Close => {
            let mut t = tape(0.4);
            pluck(&mut t, 0.0, 74.0, 0.6, 0.3);
            pluck(&mut t, 0.05, 67.0, 0.6, 0.35);
            t.finish()
        }
        Sound::Refuse => {
            // Two low wooden knocks: not possible.
            let mut t = tape(0.32);
            knock(&mut t, Stuff::Wood, 0.0, 0.85, 0.6, 0.9);
            knock(&mut t, Stuff::Wood, 0.1, 0.72, 0.6, 0.8);
            t.finish()
        }
        // The first sounds are in `synth`.
        _ => {
            debug_assert!(false, "{sound:?} has no recipe");
            vec![0.0; 64]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::along;

    #[test]
    fn a_line_goes_through_its_points() {
        let line = [(0.0, 1.0), (0.5, 3.0), (1.0, 2.0)];
        assert_eq!(along(&line, -1.0), 1.0);
        assert_eq!(along(&line, 0.25), 2.0);
        assert_eq!(along(&line, 9.0), 2.0);
        assert!((note(69.0) - 440.0).abs() < 1e-3 && (note(57.0) - 220.0).abs() < 1e-3);
    }
}
