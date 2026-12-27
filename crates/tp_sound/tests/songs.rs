//! The songs as written: they can be read, they sound together, and they fit to the game.

use tp_sound::music::score::{Layer, Song, chord, pitch};
use tp_sound::music::{Music, SONGS};
use tp_sound::{Place, loudness};

fn songs() -> Vec<(&'static str, Song)> {
    SONGS
        .iter()
        .map(|(name, text)| (*name, Song::parse(text).unwrap_or_else(|e| panic!("{name}.song: {e}"))))
        .collect()
}

#[test]
fn every_song_can_be_read_and_has_a_name_of_its_own() {
    let all = songs();
    let mut titles: Vec<&str> = all.iter().map(|s| s.1.title.as_str()).collect();
    titles.sort();
    titles.dedup();
    assert_eq!(titles.len(), SONGS.len());
    for (name, s) in &all {
        assert!(!s.notes.is_empty() && !s.when.is_empty(), "{name}");
        for p in &s.parts {
            assert!(p.loud > 0.0, "{name}: {}", p.name);
        }
        for (i, p) in s.parts.iter().enumerate() {
            assert!(s.notes.iter().any(|n| n.part == i), "{name}: the part {} never plays", p.name);
        }
    }
    assert_eq!(Music::new(1).titles().len(), SONGS.len());
}

#[test]
fn there_is_a_song_for_every_place_and_every_moment() {
    let all = songs();
    for place in Place::ALL {
        let n = all.iter().filter(|s| s.1.fits(&["day", place.name()]).is_some()).count();
        assert!(n > 0, "no song for {}", place.name());
    }
    for word in ["title", "night", "cave", "high", "danger", "fall", "quake", "raised", "failed", "dawn", "dusk"] {
        assert!(all.iter().any(|s| s.1.fits(&[word, word]).is_some()), "no song for {word}");
    }
    // Calm songs have parts that wait for a fall.
    for (name, s) in all.iter().filter(|s| s.1.fits(&["night"]).is_some() || s.1.when[0][0] == "day") {
        for layer in [Layer::Drums, Layer::Power] {
            assert!(s.parts.iter().any(|p| p.layer == layer), "{name} has no {layer:?}");
        }
    }
}

#[test]
fn the_quake_song_is_as_long_as_the_quake() {
    let quake = songs().into_iter().find(|s| s.0 == "quake").unwrap().1;
    assert!((quake.seconds() - 20.0).abs() < 1e-3, "{}", quake.seconds());
}

/// A long note that lies a half step above a note of the chord hurts. So do two long notes of
/// different parts a half step apart. Checked for every song, because nobody hears this test.
#[test]
fn long_notes_fit_to_the_chord_and_to_each_other() {
    let mut bad = Vec::new();
    for (name, s) in &songs() {
        let beats = s.beats_in_bar;
        let place = |beat: f32| format!("{name} bar {} beat {}", (beat / beats) as u32 + 1, beat % beats + 1.0);
        // A short note that only passes by may rub. A long one may not.
        let long = 1.01f32.min(s.tempo / 60.0 * 1.15);
        let tonal: Vec<_> = s
            .notes
            .iter()
            .filter(|n| !s.parts[n.part].instruments[0].is_drum() && n.long >= long)
            .collect();
        for n in &tonal {
            let c = s.chord_at(n.beat).unwrap();
            let step = (n.pitch as i32 - c.root as i32).rem_euclid(12);
            if c.tones.iter().any(|t| (*t as i32 + 1) % 12 == step) && !c.tones.iter().any(|t| *t as i32 % 12 == step) {
                bad.push(format!("{}: {} has {} over the chord", place(n.beat), s.parts[n.part].name, n.pitch));
            }
        }
        for (i, a) in tonal.iter().enumerate() {
            for b in &tonal[i + 1..] {
                if b.beat > a.beat + a.long {
                    break;
                }
                let both = (a.beat + a.long).min(b.beat + b.long) - a.beat.max(b.beat);
                let apart = (a.pitch - b.pitch).abs() as i32;
                // The seventh of a chord is wanted. A half step or an octave and a half step is not.
                if a.part != b.part && both >= long && (apart == 1 || apart == 13) {
                    bad.push(format!(
                        "{}: {} {} against {} {}",
                        place(b.beat.max(a.beat)),
                        s.parts[a.part].name,
                        a.pitch,
                        s.parts[b.part].name,
                        b.pitch
                    ));
                }
            }
        }
    }
    bad.dedup();
    assert!(bad.is_empty(), "{} hard places:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_note_can_be_played_and_heard() {
    for (name, s) in &songs() {
        for n in &s.notes {
            assert!((24.0..=100.0).contains(&n.pitch), "{name}: {} plays {}", s.parts[n.part].name, n.pitch);
            assert!(n.long > 0.0 && n.beat >= 0.0 && n.beat < s.length);
        }
        // The tune does not jump more than an octave.
        for (i, p) in s.parts.iter().enumerate().filter(|p| p.1.layer == Layer::Tune) {
            let tune: Vec<f32> = s.notes.iter().filter(|n| n.part == i).map(|n| n.pitch).collect();
            for w in tune.windows(2) {
                assert!((w[0] - w[1]).abs() <= 12.0, "{name}: {} jumps from {} to {}", p.name, w[0], w[1]);
            }
        }
    }
}

#[test]
fn songs_of_one_kind_are_equally_loud_and_a_fall_makes_them_louder() {
    for (name, song) in &songs() {
        let calm = Music::render_song(song, 0, 0.0, 3);
        let whole = loudness::whole(&calm, 2);
        let (lo, hi) = match *name {
            "title" | "danger" | "fall" | "quake" | "raised" | "core" => (-22.0, -14.0),
            _ => (-28.0, -19.0),
        };
        assert!((lo..=hi).contains(&whole), "{name} is {whole:.1} LUFS loud");
        let most = loudness::loudest(&calm, 2, 0.4);
        assert!(most < whole + 11.0 && most < -12.0, "{name}: loudest moment {most:.1}, whole {whole:.1}");
        assert!(loudness::true_peak(&calm, 2) < 0.8, "{name}");
        let left: f32 = calm.iter().step_by(2).map(|v| v * v).sum();
        let right: f32 = calm.iter().skip(1).step_by(2).map(|v| v * v).sum();
        assert!((left / right).log10().abs() < 0.2, "{name} leans to one side: {left} {right}");
        // It ends in silence.
        assert!(calm[calm.len() - 2000..].iter().all(|v| v.abs() < 0.003), "{name} does not end");
        if song.parts.iter().any(|p| p.layer == Layer::Power) && *name != "danger" {
            let fall = loudness::whole(&Music::render_song(song, 0, 1.0, 3), 2);
            assert!(fall > whole + 2.5, "{name}: {fall:.1} with a fall, {whole:.1} without");
        }
    }
}

#[test]
fn a_song_with_mistakes_says_where() {
    let ok = "song A\nwhen day\npart a = harp\nsection X\nchords | G | C |\na | D4 G4 B4:2 | 1:4 |\nplay X\n";
    assert!(Song::parse(ok).is_ok(), "{:?}", Song::parse(ok).err());
    let cases = [
        (ok.replace("harp", "trumpet"), "line 3", "no instrument"),
        (ok.replace("| G | C |", "| G | H |"), "line 5", "not a chord"),
        (ok.replace("B4:2", "B4"), "line 6", "3 beats"),
        (ok.replace("B4:2", "Q4:2"), "line 6", "not a note"),
        (ok.replace("a | D4 G4", "b | D4 G4"), "line 6", "no part"),
        (ok.replace("play X", "play Y"), "line 7", "no section"),
        (ok.replace("| 1:4 |", "| 1:4 | 1:4 |"), "line 6", "fit"),
        (ok.replace("play X\n", ""), "", "nothing is played"),
        (ok.replace("song A\n", ""), "", "no name"),
        (ok.replace("when day", "tempo 0"), "line 2", "tempo"),
        (ok.replace("when day", "beats NaN"), "line 2", "number"),
        (ok.replace("harp", "harp, loud"), "line 3", "value"),
    ];
    for (text, line, why) in cases {
        let e = Song::parse(&text).err().unwrap_or_else(|| panic!("no mistake found in:\n{text}"));
        assert!(e.contains(line) && e.contains(why), "\"{e}\" should name {line} and {why}");
    }
}

#[test]
fn chords_and_notes_are_named_as_usual() {
    assert_eq!(pitch("A4"), Some(69.0));
    assert_eq!(pitch("C4"), Some(60.0));
    assert_eq!(pitch("F#5"), Some(78.0));
    assert_eq!(pitch("Bb3"), Some(58.0));
    assert_eq!(pitch("C"), None);
    assert_eq!(pitch("Ü4"), None);
    let c = chord("D/F#").unwrap();
    assert_eq!((c.root, c.bass, c.tones), (2, 6, vec![0, 4, 7]));
    assert_eq!(chord("Bm7b5").unwrap().tones, vec![0, 3, 6, 10]);
    assert!(chord("G/").is_none() && chord("Gx").is_none() && chord("").is_none());
}

/// The song in the guide for modders is a real song.
#[test]
fn the_example_of_the_guide_works() {
    let guide = include_str!("../songs/README.md");
    let text = guide.split("```").find(|b| b.trim_start().starts_with("song ")).unwrap();
    let song = Song::parse(text).unwrap();
    assert_eq!((song.title.as_str(), song.length), ("Two Bars", 16.0));
    assert!(song.fits(&["day", "coast"]).is_some() && song.fits(&["night", "coast"]).is_none());
    for i in tp_sound::music::score::Instrument::ALL {
        assert!(guide.contains(i.name()), "the guide does not name {}", i.name());
    }
}

/// A small file that asks for a hundred million notes is refused quickly.
#[test]
fn a_song_that_wants_too_much_is_refused() {
    let bars = "| G ".repeat(20_000);
    let bar = "1+2+3+4+5+6+7+8:0.01 ".repeat(400);
    let mut text = String::from("song Flood\nwhen day\n");
    (0..24).for_each(|p| text += &format!("part p{p} = bell\n"));
    text += &format!("section X\nchords {bars}|\n");
    (0..24).for_each(|p| text += &format!("p{p} | {bar}|\n"));
    text += "play X X X X X X X X\n";
    let start = std::time::Instant::now();
    let e = Song::parse(&text).err().expect("it must be refused");
    assert!(e.contains("notes"), "{e}");
    assert!(start.elapsed().as_secs() < 3);
}

proptest::proptest! {
    /// Mods bring their own songs. Whatever is in the file, the game goes on.
    #[test]
    fn no_text_can_crash_the_reader(text in "(song|when|tempo|beats|part a = harp|section X|chords|a|play X| |\\||\n|/0.5|G|D4|1|:|2|\\*|_|\\.|b|x|!|#|é){0,60}") {
        let _ = Song::parse(&text);
    }
}
