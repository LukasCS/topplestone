//! The recipes for things that are hit, broken, dropped and used. A hard thing is a row of ringing
//! tones (its modes) plus a short burst of noise for the contact and some crumbs; a soft thing is
//! mostly filtered noise. No recorded sound is used. The world, the creatures and the adventure
//! are in `synth_world`.

use crate::dsp::{Filter, Pass, R, Rand, Tape};
use crate::{Sound, Stuff};
use std::f32::consts::TAU;

/// What a knock on a material is made of.
struct Body {
    /// Ringing tones: frequency, loudness, seconds.
    modes: &'static [(f32, f32, f32)],
    /// The noise of the contact: filter, frequency, sharpness, loudness, seconds.
    noise: (Pass, f32, f32, f32, f32),
    /// Crumbs that jump off: how many, lowest and highest tone, loudness, seconds.
    crumbs: (usize, f32, f32, f32, f32),
}

fn body(stuff: Stuff) -> Body {
    match stuff {
        Stuff::Stone => Body {
            modes: &[
                (232.0, 0.55, 0.05),
                (655.0, 0.45, 0.055),
                (1130.0, 0.42, 0.045),
                (1790.0, 0.34, 0.038),
                (2570.0, 0.28, 0.03),
                (3480.0, 0.18, 0.022),
                (4900.0, 0.1, 0.014),
            ],
            noise: (Pass::Band, 2300.0, 0.7, 1.3, 0.035),
            crumbs: (9, 1500.0, 6200.0, 0.2, 0.07),
        },
        Stuff::Wood => Body {
            // A bar of wood over a hollow.
            modes: &[
                (118.0, 0.35, 0.09),
                (196.0, 0.85, 0.15),
                (541.0, 0.45, 0.1),
                (1058.0, 0.2, 0.06),
                (1752.0, 0.08, 0.03),
            ],
            noise: (Pass::Band, 1200.0, 1.0, 0.55, 0.022),
            crumbs: (0, 1500.0, 4000.0, 0.1, 0.08),
        },
        Stuff::Soft => Body {
            modes: &[(88.0, 0.5, 0.08), (141.0, 0.22, 0.05)],
            noise: (Pass::Low, 620.0, 0.7, 1.2, 0.1),
            crumbs: (16, 500.0, 2400.0, 0.12, 0.09),
        },
        Stuff::Glass => Body {
            modes: &[
                (1890.0, 0.5, 0.42),
                (2093.0, 0.55, 0.36),
                (3470.0, 0.42, 0.26),
                (5230.0, 0.28, 0.17),
                (7110.0, 0.14, 0.1),
            ],
            noise: (Pass::High, 4200.0, 0.7, 0.35, 0.02),
            crumbs: (4, 3500.0, 9000.0, 0.14, 0.12),
        },
        Stuff::Metal => Body {
            modes: &[
                (311.0, 0.3, 0.5),
                (523.0, 0.5, 0.85),
                (525.4, 0.3, 0.8),
                (1187.0, 0.36, 0.65),
                (1391.0, 0.38, 0.6),
                (2311.0, 0.28, 0.45),
                (3163.0, 0.18, 0.32),
                (4480.0, 0.12, 0.2),
            ],
            noise: (Pass::Band, 3200.0, 1.0, 0.5, 0.012),
            crumbs: (0, 3000.0, 6000.0, 0.1, 0.05),
        },
    }
}

/// Seconds of the longest mode or noise of a material.
fn longest(stuff: Stuff) -> f32 {
    let b = body(stuff);
    b.modes.iter().fold(b.noise.4, |m, v| m.max(v.2))
}

/// One knock: `pitch` scales the frequencies, `ring` the lengths.
pub(crate) fn knock(tape: &mut Tape, stuff: Stuff, start: f32, pitch: f32, ring: f32, amp: f32) {
    let b = body(stuff);
    for &(f, a, d) in b.modes {
        // Every knock meets the thing at another place, so the tones mix differently.
        let f = f * pitch * tape.rand.range(0.975, 1.025);
        let a = a * tape.rand.range(0.65, 1.3);
        tape.mode(start, f, a * amp, d * ring);
    }
    let (pass, f, q, a, d) = b.noise;
    tape.burst(start, d * ring.max(0.7), pass, f * pitch, q, a * amp, 0.0004);
}

fn crumble(tape: &mut Tape, stuff: Stuff, start: f32, many: f32, long: f32, amp: f32) {
    let (n, lo, hi, a, d) = body(stuff).crumbs;
    tape.grains(start, d * long, (n as f32 * many) as usize, lo, hi, a * amp, 1.5);
}

/// Dry wood or stone that sticks and slips: a row of tiny ticks through a resonance,
/// going from `rate0` to `rate1` ticks per second.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stick_slip(
    tape: &mut Tape,
    start: f32,
    dur: f32,
    rate0: f32,
    rate1: f32,
    tone: f32,
    amp: f32,
) {
    let mut a = Filter::new(Pass::Band, tone, 9.0);
    let mut b = Filter::new(Pass::Band, tone * 2.7, 7.0);
    let mut c = Filter::new(Pass::Band, tone * 5.1, 6.0);
    let mut until_tick = 0.0;
    // A sharp filter passes very little of one tick. This brings a tick back to about 1.
    let gain = 9.0 / (TAU * tone / R);
    tape.add(start, dur, move |t, r| {
        let mut x = 0.0;
        until_tick -= 1.0 / R;
        if until_tick <= 0.0 {
            x = r.range(0.4, 1.0);
            until_tick = r.range(0.7, 1.3) / (rate0 + (rate1 - rate0) * t / dur);
        }
        let envelope = (t * 25.0).min(1.0) * ((dur - t) * 12.0).clamp(0.0, 1.0);
        (a.run(x) + b.run(x) * 0.4 + c.run(x) * 0.12) * gain * envelope * amp
    });
}

/// A cast bell: its partials relative to the note one hears.
pub(crate) fn bell(tape: &mut Tape, start: f32, note: f32, amp: f32, ring: f32) {
    // Hum, prime, minor third, fifth, nominal and the higher ones.
    for (ratio, a, long) in [
        (0.5, 0.4, 4.6),
        (1.0, 0.62, 3.7),
        (1.19, 0.34, 2.8),
        (1.5, 0.24, 2.3),
        (2.0, 0.52, 2.0),
        (2.51, 0.2, 1.3),
        (2.66, 0.14, 1.1),
        (3.01, 0.18, 1.0),
        (4.17, 0.12, 0.7),
        (5.43, 0.07, 0.45),
        (6.79, 0.04, 0.3),
    ] {
        // Two tones almost on top of each other give the slow waver of a real bell.
        tape.mode(start, note * ratio, a * amp, long * ring);
        tape.mode(start, note * ratio * 1.0028, a * amp * 0.4, long * ring * 0.85);
    }
    // The tongue of the bell.
    tape.burst(start, 0.03, Pass::Band, note * 6.0, 0.8, amp * 0.8, 0.0002);
    tape.mode(start, note * 0.74, amp * 0.3, 0.08);
}

/// Air and dust that rush away from something heavy.
fn whump(tape: &mut Tape, start: f32, from: f32, to: f32, amp: f32) {
    tape.glide(start, 0.5, from, to, amp);
    tape.burst(start, 0.26, Pass::Low, 240.0, 0.7, amp * 1.5, 0.002);
    // Heard also on small loudspeakers, which cannot play the deep part.
    tape.burst(start, 0.12, Pass::Band, 480.0, 0.8, amp * 0.9, 0.001);
}

/// Something large comes loose.
fn crack(t: &mut Tape, s: Stuff, pitch: f32) {
    match s {
        // Glass does not bend first. It is simply in pieces.
        Stuff::Glass => {
            knock(t, s, 0.0, pitch * 0.7, 0.5, 1.0);
            t.burst(0.0, 0.09, Pass::High, 3200.0, 0.7, 1.5, 0.0002);
            for _ in 0..34 {
                let part = t.rand.unit();
                let at = 0.02 + 0.8 * part * part;
                let p = pitch * t.rand.range(0.8, 2.6);
                let ring = t.rand.range(0.2, 0.6);
                knock(t, s, at, p, ring, 0.32 * (1.0 - part * 0.8));
            }
            t.grains(0.0, 0.7, 70, 3000.0, 11_000.0, 0.22, 2.0);
        }
        // Earth has nothing that could snap: roots and lumps tear.
        Stuff::Soft => {
            t.sweep(
                0.0,
                0.85,
                Pass::Low,
                &[(0.0, 300.0), (0.6, 900.0), (1.0, 260.0)],
                0.8,
                &[(0.0, 0.0), (0.15, 0.35), (0.65, 1.0), (1.0, 0.0)],
                1.2,
            );
            t.grains(0.05, 0.85, 90, 300.0, 2600.0, 0.32, 0.8);
            whump(t, 0.72, 84.0, 40.0, 0.7);
        }
        _ => {
            // A groan, then snaps that come faster and louder, then it lets go.
            let slow = if s == Stuff::Metal { 0.6 } else { 0.45 };
            let mut at = 0.0;
            let mut gap = 0.17;
            while at < 0.8 {
                let amp = 0.3 + 0.7 * at / 0.8;
                let p = pitch * t.rand.range(0.65, 1.3);
                knock(t, s, at, p, slow, amp);
                t.burst(at, 0.012, Pass::High, 2000.0, 0.7, amp * 0.8, 0.0002);
                at += gap * t.rand.range(0.6, 1.4);
                gap = (gap * 0.82f32).max(0.03);
            }
            let tone = match s {
                Stuff::Metal => 340.0,
                Stuff::Wood => 250.0,
                _ => 160.0,
            };
            stick_slip(t, 0.0, 0.85, 20.0, 75.0, tone * pitch, 0.5);
            if s == Stuff::Stone {
                // Stone grinds on stone.
                t.sweep(
                    0.0,
                    0.9,
                    Pass::Band,
                    &[(0.0, 500.0), (1.0, 1100.0)],
                    0.7,
                    &[(0.0, 0.1), (0.8, 0.9), (1.0, 0.0)],
                    0.7,
                );
            }
            whump(t, 0.8, 110.0, 45.0, 0.9);
            knock(t, s, 0.82, pitch * 0.55, 0.9, 1.1);
            t.grains(0.8, 0.5, 26, 900.0, 5000.0, 0.22, 1.5);
        }
    }
}

/// Something large lands: a deep blow, then its pieces settle.
fn thud(t: &mut Tape, s: Stuff, pitch: f32) {
    let deep = match s {
        Stuff::Glass => 0.5,
        Stuff::Soft => 1.3,
        _ => 1.0,
    };
    whump(t, 0.0, 96.0 * pitch, 36.0, deep);
    knock(t, s, 0.0, pitch * 0.45, 1.3, 0.8);
    knock(t, s, 0.012, pitch * 0.7, 1.0, 0.6);
    let n = if s == Stuff::Glass { 26 } else { 15 };
    for i in 0..n {
        // Pieces bounce: fewer and quieter knocks as time goes on.
        let part = (i as f32 + t.rand.unit()) / n as f32;
        let at = 0.05 + 0.85 * part.powf(1.3);
        let p = pitch * t.rand.range(0.75, 1.6);
        knock(t, s, at, p, 0.35, 0.42 * (1.0 - part).powf(1.4));
    }
    match s {
        Stuff::Stone => t.grains(0.03, 1.0, 60, 700.0, 4200.0, 0.2, 1.8),
        // The crown of the tree comes down after the trunk.
        Stuff::Wood => t.grains(0.02, 0.9, 80, 1800.0, 6500.0, 0.09, 1.4),
        Stuff::Soft => t.grains(0.01, 0.6, 60, 350.0, 2200.0, 0.2, 1.8),
        Stuff::Glass => t.grains(0.01, 0.9, 80, 3000.0, 11_000.0, 0.2, 1.8),
        Stuff::Metal => {}
    }
}

fn blast(t: &mut Tape, pitch: f32) {
    // The front of the wave: one hard step, heard before everything else.
    t.burst(0.0, 0.035, Pass::High, 900.0, 0.7, 2.6, 0.0001);
    // The body: bright at first, then only the low part stays.
    t.sweep(
        0.0,
        2.6,
        Pass::Low,
        &[(0.0, 7000.0), (0.03, 3200.0), (0.12, 900.0), (0.4, 260.0), (1.0, 120.0)],
        0.7,
        &[(0.0, 1.0), (0.02, 1.0), (0.1, 0.5), (0.3, 0.2), (1.0, 0.0)],
        2.2,
    );
    t.glide(0.0, 0.9, 118.0 * pitch, 30.0, 1.9);
    t.glide(0.01, 0.35, 210.0 * pitch, 62.0, 0.9);
    // What it tore out rains down.
    t.grains(0.25, 1.9, 90, 700.0, 4600.0, 0.2, 1.6);
    for _ in 0..9 {
        let at = 0.35 + 1.5 * t.rand.unit() * t.rand.unit();
        let p = pitch * t.rand.range(0.4, 0.9);
        knock(t, Stuff::Stone, at, p, 0.8, 0.22);
    }
    // A soft limit gives the hard front without clipping.
    t.press(2.4);
    // The hills answer.
    t.echoes(&[(0.21, 0.2, 900.0), (0.37, 0.14, 650.0), (0.62, 0.09, 420.0)]);
}

fn fire(t: &mut Tape) {
    let mut rumble = Filter::new(Pass::Low, 210.0, 0.7);
    let mut roar = Filter::new(Pass::Band, 520.0, 0.6);
    let mut hiss = Filter::new(Pass::Band, 3400.0, 0.4);
    // The flames lick: the loudness wanders, never in step with anything.
    let (mut lick, mut want, mut next) = (0.6f32, 0.6f32, 0.0f32);
    t.add(0.0, 6.5, move |s, r| {
        if s >= next {
            want = r.range(0.35, 1.0);
            next = s + r.range(0.05, 0.28);
        }
        lick += (want - lick) * 0.0004;
        rumble.run(r.noise()) * (0.5 + 0.7 * lick)
            + roar.run(r.noise()) * 0.75 * lick * lick
            + hiss.run(r.noise()) * 0.1 * lick
    });
    // Crackles in small families, and now and then a snap.
    for _ in 0..30 {
        let at = t.rand.range(0.0, 6.2);
        let n = 2 + t.rand.below(6);
        t.grains(at, 0.22, n, 1300.0, 6500.0, 0.42, 1.0);
    }
    for _ in 0..6 {
        let at = t.rand.range(0.0, 6.0);
        let p = t.rand.range(1.6, 2.6);
        knock(t, Stuff::Wood, at, p, 0.3, 0.75);
        t.burst(at, 0.006, Pass::High, 3000.0, 0.7, 1.1, 0.0001);
    }
}

fn splash(t: &mut Tape, pitch: f32) {
    // The slap, then the crown of water, then what falls back.
    t.burst(0.0, 0.07, Pass::Low, 420.0, 0.7, 1.5, 0.002);
    t.sweep(
        0.0,
        0.55,
        Pass::Band,
        &[(0.0, 700.0), (0.15, 2600.0), (1.0, 1300.0)],
        0.6,
        &[(0.0, 0.2), (0.08, 1.0), (0.4, 0.35), (1.0, 0.0)],
        1.5,
    );
    t.sweep(
        0.28,
        0.75,
        Pass::Band,
        &[(0.0, 2100.0), (1.0, 3400.0)],
        0.6,
        &[(0.0, 0.0), (0.2, 0.5), (1.0, 0.0)],
        0.6,
    );
    // Bubbles: short tones that rise.
    for _ in 0..34 {
        let part = t.rand.unit();
        let f = t.rand.range(300.0, 1500.0) * pitch;
        let d = t.rand.range(0.02, 0.09);
        t.glide(0.05 + 0.85 * part, d, f, f * 1.8, 0.26 * (1.0 - part * 0.7));
    }
}

pub(crate) fn make(sound: Sound, variant: u32) -> Vec<f32> {
    let mut rand = Rand::new((sound.number() as u64) << 32 | variant as u64);
    // Every variant sits a little higher or lower.
    let pitch = if variant == 0 { 1.0 } else { rand.range(0.94, 1.06) };
    match sound {
        Sound::Hit(s) => {
            let ring = if s == Stuff::Metal { 0.75 } else { 1.0 };
            let long = body(s).crumbs.4;
            let mut t = Tape::new((longest(s) * ring).max(long) + 0.03, rand);
            knock(&mut t, s, 0.0, pitch, ring, 1.0);
            crumble(&mut t, s, 0.008, 1.0, 0.9, 1.0);
            t.finish()
        }
        Sound::Place(s) => {
            // Lower, rounder and shorter than a hit, with a small "plop" under it: it sits.
            let mut t = Tape::new(longest(s) * 0.6 + 0.09, rand);
            t.glide(0.0, 0.08, 270.0 * pitch, 128.0 * pitch, 0.9);
            knock(&mut t, s, 0.01, pitch * 0.78, 0.55, 0.55);
            // A second, smaller contact: it settles.
            knock(&mut t, s, 0.045, pitch * 0.92, 0.3, 0.14);
            t.finish()
        }
        Sound::Step(s) => {
            // Heel, then toe.
            let mut t = Tape::new(0.2, rand);
            let low = if s == Stuff::Soft { 380.0 } else { 520.0 };
            t.burst(0.0, 0.07, Pass::Low, low * pitch, 0.7, 0.8, 0.005);
            knock(&mut t, s, 0.003, pitch * 0.8, 0.28, 0.3);
            t.burst(0.055, 0.08, Pass::Low, low * 1.7 * pitch, 0.7, 0.42, 0.008);
            knock(&mut t, s, 0.06, pitch * 1.05, 0.2, 0.11);
            crumble(&mut t, s, 0.02, 1.2, 1.3, 0.7);
            t.finish()
        }
        Sound::Crack(s) => {
            let mut t = Tape::new(1.45, rand);
            crack(&mut t, s, pitch);
            t.finish()
        }
        Sound::Thud(s) => {
            let mut t = Tape::new(1.25, rand);
            thud(&mut t, s, pitch);
            t.finish()
        }
        Sound::Blast => {
            let mut t = Tape::new(2.9, rand);
            blast(&mut t, pitch);
            t.finish()
        }
        Sound::Fire => {
            let mut t = Tape::new(6.5, rand);
            fire(&mut t);
            t.finish_loop(0.5)
        }
        Sound::Splash => {
            let mut t = Tape::new(1.1, rand);
            splash(&mut t, pitch);
            t.finish()
        }
        Sound::Bell => {
            let mut t = Tape::new(4.8, rand);
            // E, a note that every piece of the music can live with. A bell has only one note.
            bell(&mut t, 0.0, 329.63, 1.0, 1.0);
            t.finish()
        }
        Sound::Chord => {
            // The notes of G major one after another, then the octave.
            let mut t = Tape::new(5.6, rand);
            for (i, note) in [196.0, 392.0, 493.88, 587.33, 783.99].iter().enumerate() {
                let amp = if i == 0 { 0.5 } else { 0.7 };
                bell(&mut t, i as f32 * 0.16, *note, amp, 1.0);
            }
            t.finish()
        }
        Sound::HeartHum => heart_hum(rand),
        Sound::HeartPing => {
            // Glassy and warm: it noticed you.
            let mut t = Tape::new(1.7, rand);
            for (f, a, d) in [
                (440.0, 0.35, 1.6),
                (880.0, 0.7, 1.5),
                (884.0, 0.5, 1.4),
                (1318.5, 0.42, 1.1),
                (1760.0, 0.16, 0.8),
                (2637.0, 0.2, 0.6),
                (3520.0, 0.1, 0.35),
            ] {
                t.mode(0.0, f * pitch, a, d);
            }
            t.glide(0.0, 0.3, 220.0 * pitch, 440.0 * pitch, 0.35);
            // One soft heartbeat under it.
            t.glide(0.0, 0.2, 90.0, 55.0, 0.8);
            t.glide(0.24, 0.2, 80.0, 50.0, 0.5);
            t.finish()
        }
        Sound::Quake => {
            let mut t = Tape::new(7.8, rand);
            let mut low = Filter::new(Pass::Low, 80.0, 1.2);
            let mut mid = Filter::new(Pass::Low, 380.0, 0.7);
            t.add(0.0, 7.8, move |s, r| {
                let shake = 0.72 + 0.28 * (TAU * 6.5 * s).sin() * (TAU * 1.3 * s).sin();
                (low.run(r.noise()) * 6.0 + mid.run(r.noise()) * 0.8) * shake
            });
            // Stones grinding and knocking.
            for _ in 0..60 {
                let at = t.rand.range(0.0, 7.4);
                let p = t.rand.range(0.25, 0.8);
                let a = t.rand.range(0.1, 0.45);
                knock(&mut t, Stuff::Stone, at, p, 1.4, a);
            }
            for _ in 0..5 {
                let at = t.rand.range(0.0, 6.6);
                let tone = t.rand.range(70.0, 130.0);
                stick_slip(&mut t, at, 1.0, 18.0, 40.0, tone, 0.35);
            }
            t.finish_loop(0.8)
        }
        Sound::Bonk => {
            // Like a coconut.
            let mut t = Tape::new(0.4, rand);
            t.glide(0.0, 0.3, 430.0 * pitch, 170.0 * pitch, 1.0);
            t.glide(0.0, 0.18, 860.0 * pitch, 330.0 * pitch, 0.35);
            t.mode(0.0, 1290.0 * pitch, 0.25, 0.06);
            t.burst(0.0, 0.02, Pass::Band, 1100.0, 1.0, 0.8, 0.0002);
            t.finish()
        }
        Sound::Click => {
            let mut t = Tape::new(0.045, rand);
            t.mode(0.0, 1250.0 * pitch, 0.7, 0.03);
            t.mode(0.0, 2480.0 * pitch, 0.4, 0.018);
            t.burst(0.0, 0.004, Pass::High, 3000.0, 0.7, 0.3, 0.0001);
            t.finish()
        }
        Sound::Creak => {
            let mut t = Tape::new(0.8, rand);
            stick_slip(&mut t, 0.0, 0.58, 32.0, 95.0, 480.0 * pitch, 1.0);
            // The latch at the end.
            knock(&mut t, Stuff::Wood, 0.6, pitch * 1.1, 0.6, 0.45);
            t.mode(0.6, 1750.0 * pitch, 0.12, 0.07);
            t.finish()
        }
        other => crate::synth_world::make(other, rand, pitch),
    }
}

/// Every tone makes a whole number of turns in the loop, so no cross-fade is needed. Pairs that
/// are almost the same beat slowly, like breathing.
fn heart_hum(rand: Rand) -> Vec<f32> {
    let len = 8.0;
    let mut t = Tape::new(len, rand);
    for (f, a) in [
        (110.0, 0.5),
        (110.25, 0.4),
        (165.0, 0.3),
        (165.125, 0.12),
        (220.125, 0.24),
        (330.0, 0.12),
        (440.25, 0.09),
        (660.125, 0.04),
        (880.25, 0.035),
        (1320.0, 0.015),
    ] {
        t.add(0.0, len, move |s, _| a * (TAU * f * s).sin());
    }
    t.s.iter_mut().enumerate().for_each(|(i, v)| {
        *v *= 0.8 + 0.2 * (TAU * 0.75 * i as f32 / R).sin();
    });
    t.level(1.0);
    t.s
}
