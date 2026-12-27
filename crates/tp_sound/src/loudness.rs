//! Measures how loud something sounds to a person, not how large its numbers are.
//!
//! This is the usual broadcast measure (ITU-R BS.1770): low tones count less, high ones a little
//! more. The unit is LUFS: near 0 is the loudest a file can hold, speech in films is about -27.

use crate::RATE;

/// The ear filter for one channel.
#[derive(Clone)]
pub(crate) struct Ear {
    b1: [f64; 3],
    a1: [f64; 2],
    a2: [f64; 2],
    z: [f64; 4],
}

impl Default for Ear {
    fn default() -> Ear {
        let rate = RATE as f64;
        let k = (std::f64::consts::PI * 1_681.974_450_955_533 / rate).tan();
        let q = 0.707_175_236_955_419_6;
        let vh = 10f64.powf(3.999_843_853_973_347 / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let b1 = [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0];
        let a1 = [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0];
        let k = (std::f64::consts::PI * 38.135_470_876_024_44 / rate).tan();
        let q = 0.500_327_037_323_877_3;
        let a0 = 1.0 + k / q + k * k;
        let a2 = [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0];
        Ear { b1, a1, a2, z: [0.0; 4] }
    }
}

impl Ear {
    #[inline]
    pub fn hear(&mut self, x: f32) -> f64 {
        let x = x as f64;
        let y = self.b1[0] * x + self.z[0];
        self.z[0] = self.b1[1] * x - self.a1[0] * y + self.z[1];
        self.z[1] = self.b1[2] * x - self.a1[1] * y;
        let w = y + self.z[2];
        self.z[2] = -2.0 * y - self.a2[0] * w + self.z[3];
        self.z[3] = y - self.a2[1] * w;
        w
    }
}

pub(crate) fn lufs(power: f64) -> f32 {
    (-0.691 + 10.0 * power.max(1e-12).log10()) as f32
}

/// The power of short steps of the sound, all channels added.
fn steps(samples: &[f32], channels: usize, step: usize) -> Vec<f64> {
    let mut ears = vec![Ear::default(); channels];
    // One channel is heard from both loudspeakers.
    let both = if channels == 1 { 2.0 } else { 1.0 };
    samples
        .chunks(step * channels)
        .map(|part| {
            let sum: f64 = part
                .chunks(channels)
                .map(|f| f.iter().zip(&mut ears).map(|(v, e)| e.hear(*v).powi(2)).sum::<f64>())
                .sum();
            sum * both / step as f64
        })
        .collect()
}

/// The loudest moment, in LUFS. `window` is the length of a moment in seconds: 0.4 is the
/// broadcast rule, 0.1 is better for short knocks. `samples` are interleaved.
pub fn loudest(samples: &[f32], channels: usize, window: f32) -> f32 {
    let step = (RATE as f32 * window / 4.0) as usize;
    let list = steps(samples, channels.max(1), step.max(1));
    let top = (0..list.len())
        .map(|i| list[i..list.len().min(i + 4)].iter().sum::<f64>() / 4.0)
        .fold(0.0, f64::max);
    lufs(top)
}

/// The loudness of a whole piece in LUFS. Quiet parts and rests do not count, as in broadcasting.
pub fn whole(samples: &[f32], channels: usize) -> f32 {
    let list = steps(samples, channels.max(1), RATE as usize / 10);
    let blocks: Vec<f64> = list.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let mean = |over: f32| {
        let kept: Vec<f64> = blocks.iter().copied().filter(|p| lufs(*p) > over).collect();
        kept.iter().sum::<f64>() / kept.len().max(1) as f64
    };
    let first = mean(-70.0);
    if first <= 0.0 {
        return -70.0;
    }
    lufs(mean(lufs(first) - 10.0))
}

/// The highest point of the real wave, also between two samples (4 times finer).
pub fn true_peak(samples: &[f32], channels: usize) -> f32 {
    const HALF: isize = 12;
    let channels = channels.max(1);
    let frames = (samples.len() / channels) as isize;
    let mut taps = [[0f32; 2 * HALF as usize]; 3];
    for (q, row) in taps.iter_mut().enumerate() {
        let shift = (q + 1) as f32 / 4.0;
        for (k, tap) in row.iter_mut().enumerate() {
            let x = std::f32::consts::PI * ((k as isize - HALF + 1) as f32 - shift);
            *tap = x.sin() / x * (0.5 + 0.5 * (x / (HALF as f32 + 0.5)).cos());
        }
    }
    let mut top = 0f32;
    for c in 0..channels {
        let at = |j: isize| if j < 0 || j >= frames { 0.0 } else { samples[j as usize * channels + c] };
        for i in 0..frames {
            let near = at(i).abs().max(at(i + 1).abs());
            top = top.max(near);
            // Between two small samples no higher point can hide.
            if near < top * 0.6 {
                continue;
            }
            for row in &taps {
                let v: f32 = row.iter().enumerate().map(|(k, t)| t * at(i + k as isize - HALF + 1)).sum();
                top = top.max(v.abs());
            }
        }
    }
    top
}
