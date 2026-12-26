//! Makes all sounds from numbers. Every function returns the bytes of a WAV file:
//! 44,100 samples per second, 16 bit, one channel. Nothing is played here.
//!
//! Loudness is already balanced between the sounds, so they can be played at one volume.
//! Sounds for which [`Sound::loops`] is true have no start and no end: play them on repeat.
//! The same call gives the same bytes. To make one sound at a distance quieter, or its pitch
//! differ a little more, change the playback volume or speed.

mod synth;

pub const RATE: u32 = 44_100;

/// The `sound` value of a material.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stuff {
    Stone,
    Wood,
    Soft,
    Glass,
    Metal,
}

impl Stuff {
    pub const ALL: [Stuff; 5] = [Stuff::Stone, Stuff::Wood, Stuff::Soft, Stuff::Glass, Stuff::Metal];

    /// Unknown names sound like stone.
    pub fn from_name(name: &str) -> Stuff {
        match name {
            "wood" => Stuff::Wood,
            "soft" => Stuff::Soft,
            "glass" => Stuff::Glass,
            "metal" => Stuff::Metal,
            _ => Stuff::Stone,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    Hit(Stuff),
    Place(Stuff),
    /// Something large comes loose.
    Crack(Stuff),
    /// Something large lands.
    Thud(Stuff),
    Step(Stuff),
    Blast,
    /// Loops without a click.
    Fire,
    Splash,
    Bell,
    /// The bell chord when a Heart is raised.
    Chord,
    /// Loops without a click.
    HeartHum,
    /// A Heart was hit and reacts.
    HeartPing,
    /// Loops without a click.
    Quake,
    /// Somebody was knocked over.
    Bonk,
    Click,
    /// Doors, levers and chests.
    Creak,
}

impl Sound {
    /// Meant to be played on repeat: its end joins its start without a click.
    pub fn loops(self) -> bool {
        matches!(self, Sound::Fire | Sound::HeartHum | Sound::Quake)
    }

    /// Every sound of the game, for making them all at the start.
    pub fn all() -> Vec<Sound> {
        let per_stuff: [fn(Stuff) -> Sound; 5] =
            [Sound::Hit, Sound::Place, Sound::Crack, Sound::Thud, Sound::Step];
        let mut out: Vec<Sound> =
            per_stuff.iter().flat_map(|f| Stuff::ALL.map(|s| f(s))).collect();
        out.extend([
            Sound::Blast,
            Sound::Fire,
            Sound::Splash,
            Sound::Bell,
            Sound::Chord,
            Sound::HeartHum,
            Sound::HeartPing,
            Sound::Quake,
            Sound::Bonk,
            Sound::Click,
            Sound::Creak,
        ]);
        out
    }
}

/// The samples of a sound, from -1 to 1.
pub fn samples(sound: Sound, variant: u32) -> Vec<f32> {
    synth::make(sound, variant)
}

/// The WAV bytes of a sound. Different `variant` numbers give slightly different takes.
pub fn wav(sound: Sound, variant: u32) -> Vec<u8> {
    to_wav(&samples(sound, variant))
}

/// Packs samples from -1 to 1 into a WAV file.
pub fn to_wav(samples: &[f32]) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // plain samples
    out.extend_from_slice(&1u16.to_le_bytes()); // one channel
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    out
}
