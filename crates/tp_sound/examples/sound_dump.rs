//! Writes every sound and every song as a WAV file into a folder, with a list of how loud and how
//! long they are. Nothing is played.
//!
//! `cargo run --release -p tp_sound --example sound_dump -- some_folder`
//! Add `sounds` or `songs` to make only these, or a part of a name such as `night`.

use std::time::Instant;
use tp_sound::music::score::Song;
use tp_sound::music::{Music, SONGS};
use tp_sound::{RATE, Sound, loudness, samples, to_wav, to_wav_with};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "sounds".into()));
    let only = args.next().unwrap_or_default();
    let write = |sub: &str, name: &str, data: Vec<u8>| {
        let dir = dir.join(sub);
        let done = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(format!("{name}.wav")), data));
        if let Err(e) = done {
            eprintln!("{name}: {e}");
        }
    };

    if only != "songs" {
        let (mut bytes, mut ms, mut slowest) = (0, 0.0, (0.0, String::new()));
        for sound in Sound::all() {
            let name = sound.id();
            if only != "sounds" && !name.contains(&only) {
                continue;
            }
            let start = Instant::now();
            let s = samples(sound, 0);
            let took = start.elapsed().as_secs_f64() * 1e3;
            ms += took;
            if took > slowest.0 {
                slowest = (took, name.clone());
            }
            bytes += s.len() * 2;
            println!(
                "{name:<16} {:>5.2} s  loudest {:>6.1}  whole {:>6.1}  peak {:.2}",
                s.len() as f32 / RATE as f32,
                loudness::loudest(&s, 1, 0.1),
                loudness::whole(&s, 1),
                loudness::true_peak(&s, 1),
            );
            write("sounds", &name, to_wav(&s));
        }
        println!("sounds: {} KB, made in {ms:.0} ms, slowest {} with {:.1} ms", bytes / 1024, slowest.1, slowest.0);
    }

    if only != "sounds" {
        for (name, text) in SONGS {
            if only != "songs" && !name.contains(&only) {
                continue;
            }
            let song = match Song::parse(text) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{name}: {e}");
                    continue;
                }
            };
            let start = Instant::now();
            let s = Music::render_song(&song, 0, 0.0, 7);
            let took = start.elapsed().as_secs_f32();
            let long = s.len() as f32 / 2.0 / RATE as f32;
            let all = Music::render_song(&song, 6, 1.0, 7);
            println!(
                "{name:<10} {:<24} {long:>5.1} s  whole {:>6.1}  loudest {:>6.1}  peak {:.2} | six Hearts and a fall: whole {:>6.1}  peak {:.2} | {:.1} % of real time",
                song.title,
                loudness::whole(&s, 2),
                loudness::loudest(&s, 2, 0.4),
                loudness::true_peak(&s, 2),
                loudness::whole(&all, 2),
                loudness::true_peak(&all, 2),
                took / long * 100.0
            );
            write("songs", name, to_wav_with(&s, 2));
            write("songs_full", name, to_wav_with(&all, 2));
        }
    }
}
