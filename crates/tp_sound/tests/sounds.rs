use tp_sound::{RATE, Sound, Stuff, loudness, samples, to_wav, wav};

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
    assert!(all.len() > 100, "{}", all.len());
    for &sound in &all {
        for variant in 0..4 {
            let s = samples(sound, variant);
            assert!(s.iter().all(|v| v.is_finite()), "{sound:?}");
            let p = peak(&s);
            assert!((0.05..=0.98).contains(&p), "{sound:?} has a peak of {p}");
            assert!(rms(&s) > 0.005, "{sound:?} is almost silent: {}", rms(&s));
            assert!((0.02..6.0).contains(&seconds(&s)) || sound.loops(), "{sound:?} lasts {} s", seconds(&s));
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
    assert!(loops.starts_with(&[Sound::Fire, Sound::HeartHum, Sound::Quake]) && loops.len() > 15);
    for sound in loops {
        for variant in 0..3 {
            let s = samples(sound, variant);
            let jump = (s[0] - s[s.len() - 1]).abs();
            // The step over the seam is an ordinary step of the wave.
            let inside = s.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
            assert!(jump <= inside * 1.05, "{sound:?}: seam {jump}, inside {inside}");
            assert!((1.0..13.0).contains(&seconds(&s)), "{sound:?}");
            // Nor is there a dip in loudness around the seam.
            let n = RATE as usize / 4;
            let seam: Vec<f32> = s[s.len() - n..].iter().chain(&s[..n]).copied().collect();
            // Loops made of single events (steps, heart beats, waves) are uneven anyway.
            let even = matches!(sound, Sound::Fire | Sound::HeartHum | Sound::Quake | Sound::SandFlow | Sound::WaterFlow);
            let (lo, hi) = if even { (0.5, 2.0) } else { (0.02, 3.5) };
            assert!(rms(&seam) > rms(&s) * lo && rms(&seam) < rms(&s) * hi, "{sound:?}");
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

/// All sounds of one kind are equally loud, whatever they are made of, and every sound is as loud
/// as the list says.
#[test]
fn loudness_is_as_written() {
    for sound in Sound::all() {
        let facts = sound.facts();
        for variant in 0..2 {
            let s = samples(sound, variant);
            let now = if facts.loops { loudness::whole(&s, 1) } else { loudness::loudest(&s, 1, 0.1) };
            // Short hard sounds may be a little softer: the limit for the peak comes first.
            assert!((facts.loud - 3.0..=facts.loud + 0.3).contains(&now), "{sound:?}: {now:.1}, wanted {}", facts.loud);
            assert!(loudness::true_peak(&s, 1) < 1.0, "{sound:?}: {}", loudness::true_peak(&s, 1));
        }
        assert!((-36.0..=-4.0).contains(&facts.loud) && facts.carry > 0.0);
    }
}

/// The meter itself: a pure tone of 997 per second at full height on one side is -3.0 by the rule.
#[test]
fn the_meter_measures_right() {
    let tone = |a: f32| -> Vec<f32> {
        (0..RATE * 3)
            .flat_map(|i| {
                let v = a * (std::f64::consts::TAU * 997.0 * i as f64 / RATE as f64).sin() as f32;
                [v, 0.0]
            })
            .collect()
    };
    assert!((loudness::whole(&tone(1.0), 2) + 3.01).abs() < 0.1, "{}", loudness::whole(&tone(1.0), 2));
    assert!((loudness::loudest(&tone(0.1), 2, 0.4) + 23.01).abs() < 0.1);
    // A wave whose highest points lie exactly between the samples.
    let hidden: Vec<f32> = (0..400).map(|i| (std::f32::consts::FRAC_PI_2 * i as f32 + 0.785_398).sin()).collect();
    let real = loudness::true_peak(&hidden[100..300], 1);
    assert!(peak(&hidden) < 0.72 && (0.97..1.1).contains(&real), "{real}");
}

#[test]
fn every_sound_has_a_name_that_leads_back_to_it() {
    let all = Sound::all();
    let mut names: Vec<String> = all.iter().map(|s| s.id()).collect();
    for (s, n) in all.iter().zip(&names) {
        assert_eq!(Sound::from_id(n), Some(*s), "{n}");
        assert!(!n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{n}");
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all.len());
    // The names that `tp_adventure` sends, and the form that mod scripts use.
    for name in [
        "ambleknoll_step", "ambleknoll_wake", "ambleknoll_sulk", "ambleknoll_rest", "crownwing_alarm",
        "crownwing_song", "gloamer_near", "gloamer_come", "gloamer_wind", "gloamer_blow", "gloamer_stone",
        "gloamer_wake", "gloamer_dig", "beast_hurt", "beast_beaten", "shell_hit", "shot_hit", "sling",
        "throw", "made",
    ] {
        assert!(Sound::from_id(name).is_some_and(|s| !s.loops()), "{name}");
    }
    assert_eq!(Sound::from_id("core:bell"), Some(Sound::Bell));
    for wrong in ["core:", "other:bell", "", "hit", "hit_", "hit_cheese", "HIT_STONE", "heart_song_7", "\u{e9}_stone"] {
        assert_eq!(Sound::from_id(wrong), None, "{wrong}");
    }
}

/// Every sound is in the list of the README, with the right mark for loops, and nothing else is.
#[test]
fn the_readme_lists_every_sound() {
    let readme = include_str!("../README.md");
    let list = readme.split("## Sounds by id").nth(1).unwrap().split("## Loudness").next().unwrap();
    let words: Vec<&str> = list
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '\u{b0}'))
        .collect();
    for s in Sound::all() {
        let id = s.id();
        let stuff = matches!(s, Sound::Hit(_) | Sound::Place(_) | Sound::Crack(_) | Sound::Thud(_) | Sound::Step(_));
        if stuff || matches!(s, Sound::HeartSong(_)) {
            continue;
        }
        let word = if s.loops() { format!("{id}\u{b0}") } else { id };
        assert!(words.contains(&word.as_str()), "{word} is missing in README.md");
    }
    for w in words.iter().filter(|w| w.contains('_') && w.len() > 3) {
        let known = ["hold_at", "play_name", "tp_adventure", "gloamer_come"];
        let id = w.trim_end_matches('\u{b0}');
        assert!(known.contains(w) || Sound::from_id(id).is_some(), "README.md names {w}, which is no sound");
    }
}
