use tp_sound::{RATE, Sound, Stuff, samples, to_wav, wav};

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

fn seconds(s: &[f32]) -> f32 {
    s.len() as f32 / RATE as f32
}

/// How often the wave crosses zero per second: a rough measure of how high it sounds.
fn crossings(s: &[f32]) -> f32 {
    let n = s.windows(2).filter(|p| (p[0] < 0.0) != (p[1] < 0.0)).count();
    n as f32 / seconds(s)
}

#[test]
fn every_sound_is_heard_and_never_clips() {
    let all = Sound::all();
    assert_eq!(all.len(), 36);
    for &sound in &all {
        for variant in 0..4 {
            let s = samples(sound, variant);
            assert!(s.iter().all(|v| v.is_finite()), "{sound:?}");
            let p = peak(&s);
            assert!((0.15..=0.98).contains(&p), "{sound:?} has a peak of {p}");
            assert!(rms(&s) > 0.01, "{sound:?} is almost silent: {}", rms(&s));
            assert!((0.02..6.0).contains(&seconds(&s)), "{sound:?} lasts {} s", seconds(&s));
            // No constant push on the loudspeaker.
            let mean = s.iter().sum::<f32>() / s.len() as f32;
            assert!(mean.abs() < 0.03, "{sound:?} is off centre by {mean}");
        }
    }
}

#[test]
fn single_sounds_start_and_end_quietly() {
    for sound in Sound::all().into_iter().filter(|s| !s.loops()) {
        let s = samples(sound, 1);
        assert!(s[0].abs() < 0.01 && s[s.len() - 1].abs() < 0.01, "{sound:?} clicks");
        // The last twentieth is much quieter than the sound as a whole: nothing is cut off.
        let tail = &s[s.len() - s.len() / 20..];
        assert!(rms(tail) < rms(&s) * 0.5, "{sound:?} is cut off");
    }
}

#[test]
fn loops_join_without_a_click() {
    let loops: Vec<Sound> = Sound::all().into_iter().filter(|s| s.loops()).collect();
    assert_eq!(loops, [Sound::Fire, Sound::HeartHum, Sound::Quake]);
    for sound in loops {
        for variant in 0..3 {
            let s = samples(sound, variant);
            let jump = (s[0] - s[s.len() - 1]).abs();
            // The step over the seam is an ordinary step of the wave.
            let inside = s.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
            assert!(jump <= inside * 1.05, "{sound:?}: seam {jump}, inside {inside}");
            assert!(seconds(&s) >= 3.0);
            // Nor is there a dip in loudness around the seam.
            let n = RATE as usize / 4;
            let seam: Vec<f32> = s[s.len() - n..].iter().chain(&s[..n]).copied().collect();
            assert!(rms(&seam) > rms(&s) * 0.5 && rms(&seam) < rms(&s) * 2.0, "{sound:?}");
        }
    }
}

#[test]
fn the_same_call_gives_the_same_bytes_and_variants_differ() {
    for sound in [Sound::Hit(Stuff::Wood), Sound::Blast, Sound::Fire, Sound::Bell] {
        assert_eq!(wav(sound, 2), wav(sound, 2));
        assert_ne!(wav(sound, 0), wav(sound, 1), "{sound:?}");
    }
}

#[test]
fn materials_sound_different() {
    // Stone and glass are far higher than wood; dirt has no bright part.
    let high = |s| crossings(&samples(Sound::Hit(s), 0));
    let [glass, stone, wood, soft] =
        [Stuff::Glass, Stuff::Stone, Stuff::Wood, Stuff::Soft].map(high);
    assert!(glass > wood * 4.0 && stone > wood * 4.0 && soft < stone * 0.5, "{glass} {stone} {wood} {soft}");
    let long = |s| samples(Sound::Hit(s), 0).len();
    assert!(long(Stuff::Metal) > long(Stuff::Glass) && long(Stuff::Glass) > long(Stuff::Wood));
    assert!(long(Stuff::Glass) > 3 * long(Stuff::Stone), "glass rings, stone clacks");
    assert_eq!(Stuff::from_name("metal"), Stuff::Metal);
    assert_eq!(Stuff::from_name("cheese"), Stuff::Stone);
}

#[test]
fn the_wav_header_is_right() {
    let bytes = wav(Sound::Click, 0);
    let n = samples(Sound::Click, 0).len();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..16], b"WAVEfmt ");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 44_100);
    assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 16);
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize, n * 2);
    assert_eq!(bytes.len(), 44 + n * 2);
    // Samples outside the range are cut, not wrapped round.
    let loud = to_wav(&[2.0, -2.0]);
    assert_eq!(&loud[44..], [0xff, 0x7f, 0x01, 0x80]);
}
