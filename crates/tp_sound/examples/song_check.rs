//! For people who write songs: reads song files and says how loud every part is.
//!
//! `cargo run --release -p tp_sound --example song_check -- crates/tp_sound/songs/title.song`
//! With no file it checks all songs of the game. Nothing is played.

use tp_sound::loudness;
use tp_sound::music::score::{Instrument, Song};
use tp_sound::music::{Music, SONGS};

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.first().is_some_and(|f| f == "instruments") {
        return instruments();
    }
    if files.is_empty() {
        SONGS.iter().for_each(|(name, text)| check(name, text));
    }
    for f in files {
        match std::fs::read_to_string(&f) {
            Ok(text) => check(&f, &text),
            Err(e) => eprintln!("{f}: {e}"),
        }
    }
}

fn check(name: &str, text: &str) {
    let song = match Song::parse(text) {
        Ok(s) => s,
        Err(e) => return println!("{name}: {e}"),
    };
    let calm = Music::render_song(&song, 0, 0.0, 3);
    let large = Music::render_song(&song, 6, 1.0, 3);
    println!(
        "{name}: \"{}\", {:.0} s, {} notes. Calm {:.1} LUFS, peak {:.2}. All parts {:.1} LUFS, peak {:.2}",
        song.title,
        song.seconds(),
        song.notes.len(),
        loudness::whole(&calm, 2),
        loudness::true_peak(&calm, 2),
        loudness::whole(&large, 2),
        loudness::true_peak(&large, 2),
    );
    for i in 0..song.parts.len() {
        for what in &song.parts[i].instruments {
            let mut alone = song.clone();
            alone.parts.iter_mut().enumerate().filter(|p| p.0 != i).for_each(|p| p.1.loud = 0.0);
            alone.parts[i].instruments = vec![*what];
            let s = Music::render_song(&alone, 6, 1.0, 3);
            let p = &song.parts[i];
            println!("    {:<9} {:<9} {:<6} {:>6.1} LUFS", p.name, what.name(), format!("{:?}", p.layer), loudness::whole(&s, 2));
        }
    }
}

/// How loud the instruments are when the same line is written for all of them.
fn instruments() {
    for i in Instrument::ALL {
        for from in [48, 60, 72] {
            let line = |k: i32| format!("{}{}", ["C", "D", "E", "G"][k as usize % 4], from / 12 - 1);
            let text = format!(
                "song x\nwhen x\ntempo 80\npart a = {}, loud 0.5, room 0\nsection A\nchords | C | C |\na | {} {} {} {} | {}:4 |\nplay A\n",
                i.name(),
                line(0),
                line(1),
                line(2),
                line(3),
                line(0)
            );
            if let Ok(song) = Song::parse(&text) {
                let s = Music::render_song(&song, 0, 0.0, 3);
                print!("{:<9} C{} {:>6.1} LUFS peak {:.2}   ", i.name(), from / 12 - 1, loudness::whole(&s, 2), loudness::true_peak(&s, 2));
            }
        }
        println!();
    }
}
