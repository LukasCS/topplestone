//! Writes every sound as a WAV file into a folder, and says how long making them took.
//! Nothing is played. `cargo run -p tp_sound --example sound_dump -- some_folder`

use std::time::Instant;
use tp_sound::{Sound, wav};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "sounds".into()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return eprintln!("{}: {e}", dir.display());
    }
    let start = Instant::now();
    let all: Vec<(Sound, Vec<u8>)> = Sound::all().into_iter().map(|s| (s, wav(s, 0))).collect();
    let took = start.elapsed();
    let mut bytes = 0;
    for (sound, data) in &all {
        let name: String = format!("{sound:?}").replace('(', "_").replace(')', "");
        bytes += data.len();
        if let Err(e) = std::fs::write(dir.join(format!("{name}.wav")), data) {
            return eprintln!("{name}: {e}");
        }
    }
    println!("{} sounds, {} KB, made in {:.0} ms", all.len(), bytes / 1024, took.as_secs_f64() * 1e3);
}
