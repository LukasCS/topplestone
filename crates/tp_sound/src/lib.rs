//! Sounds and music, made from numbers. No recorded sound is used and nothing is played here.
//!
//! Three ways to use it, from simple to complete:
//!
//! * [`wav`] gives the bytes of one sound as a WAV file: 44,100 samples per second, 16 bit, one
//!   channel. Loudness is balanced between the sounds, so they can be played at one volume.
//! * [`music::Music`] composes and plays the music. Tell it what happens in the game with a
//!   [`Scene`] and [`Cue`]s and ask it for samples.
//! * [`desk::open`] gives a whole mixer: sounds in space, the air of the place, music, and a
//!   limit that nothing can break. `README.md` shows how it is joined to Bevy.

mod dsp;
mod list;
mod synth;
mod synth_world;

pub mod desk;
pub mod loudness;
pub mod music;

pub use desk::{Desk, Stream, Volumes};
pub use list::{Facts, Kind, Sound, Stuff};
pub use music::{Cue, Place, Scene};

pub const RATE: u32 = 44_100;

/// No sound file goes higher than this. Room is left because the real wave between two samples
/// can be a little higher than both.
const TOP: f32 = 0.9;

/// The samples of a sound, from -1 to 1. Different `variant` numbers give slightly different
/// takes. The same call gives the same samples.
pub fn samples(sound: Sound, variant: u32) -> Vec<f32> {
    let mut s = synth::make(sound, variant);
    let facts = sound.facts();
    let now = if facts.loops { loudness::whole(&s, 1) } else { loudness::loudest(&s, 1, 0.1) };
    let gain = 10f32.powf((facts.loud - now) / 20.0);
    s.iter_mut().for_each(|v| *v = soft(*v * gain));
    // Very short hard sounds can swing higher between two samples than on them.
    if s.iter().any(|v| v.abs() > 0.5) {
        let top = loudness::true_peak(&s, 1);
        if top > 0.97 {
            s.iter_mut().for_each(|v| *v *= 0.97 / top);
        }
    }
    s
}

/// Leaves quiet parts as they are and bends high points down, so that they never pass [`TOP`].
fn soft(v: f32) -> f32 {
    const KNEE: f32 = 0.55;
    let over = v.abs() - KNEE;
    if over <= 0.0 {
        return v;
    }
    v.signum() * (KNEE + (TOP - KNEE) * (over / (TOP - KNEE)).tanh())
}

/// The WAV bytes of a sound.
pub fn wav(sound: Sound, variant: u32) -> Vec<u8> {
    to_wav(&samples(sound, variant))
}

/// Packs samples from -1 to 1 into a WAV file with one channel.
pub fn to_wav(samples: &[f32]) -> Vec<u8> {
    to_wav_with(samples, 1)
}

/// Packs samples from -1 to 1 into a WAV file. With two channels: left, right, left, right.
pub fn to_wav_with(samples: &[f32], channels: u16) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // plain samples
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2 * channels as u32).to_le_bytes());
    out.extend_from_slice(&(2 * channels).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    out
}
