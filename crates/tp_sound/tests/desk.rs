//! The music follows the game, and nothing the game does can make it too loud.

use tp_sound::desk::{self, CEILING, Desk, LOUD, Stream, air};
use tp_sound::music::{Music, fall_size};
use tp_sound::{Cue, Place, RATE, Scene, Sound, Stuff, Volumes, loudness, samples};

const DT: f32 = 1.0 / 60.0;

/// Runs the game side and the sound card side together, as in a real game.
struct Rig {
    desk: Desk,
    stream: Stream,
    frames: usize,
}

impl Rig {
    fn new(seed: u64) -> Rig {
        let (mut desk, stream) = desk::open(seed);
        desk.prepare_all(&[]);
        desk.volumes = Volumes { all: 1.0, music: 1.0, effects: 1.0, air: 1.0 };
        Rig { desk, stream, frames: 0 }
    }

    /// `each` is called once per picture with the time since the start of this run.
    fn run(&mut self, seconds: f32, mut each: impl FnMut(&mut Desk, f32)) -> Vec<f32> {
        let mut out = Vec::new();
        for k in 0..(seconds / DT) as usize {
            each(&mut self.desk, k as f32 * DT);
            self.desk.update(DT);
            self.frames += 1;
            out.extend(self.stream.by_ref().take(RATE as usize / 60 * 2));
        }
        out
    }
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|v| (v * v) as f64).sum::<f64>() / s.len().max(1) as f64).sqrt() as f32
}

fn ear(s: &[f32], c: usize) -> Vec<f32> {
    s.iter().skip(c).step_by(2).copied().collect()
}

/// The game keeps the desk where all its threads can reach it; the stream goes to another thread.
#[test]
fn both_halves_can_be_handed_to_threads() {
    fn shared<T: Send + Sync + 'static>(_: &T) {}
    fn sent<T: Send + 'static>(_: &T) {}
    let (desk, stream) = desk::open(1);
    shared(&desk);
    sent(&stream);
    // Dropping the desk early stops the helper, and the stream goes on in silence.
    let (mut desk, mut stream) = desk::open(1);
    desk.prepare();
    drop(desk);
    assert!(stream.by_ref().take(1000).all(f32::is_finite));
}

#[test]
fn nothing_can_break_the_limit() {
    let mut rig = Rig::new(3);
    // Everything at once, for five seconds, as loud as the game can ask, with the loudest music.
    rig.desk.cue(Cue::Song("raised"));
    let s = rig.run(5.0, |d, t| {
        for _ in 0..4 {
            d.play(Sound::Blast, 1.0);
            d.play(Sound::Thud(Stuff::Metal), 1.0);
            d.play(Sound::Crack(Stuff::Stone), 1.0);
            d.play(Sound::Bell, 1.0);
        }
        d.hold(Sound::Quake, 1.0);
        d.hold(Sound::Fire, 1.0);
        if (t * 2.0).fract() < DT {
            d.cue(Cue::Fall { size: 1.0 });
        }
    });
    assert!(s.iter().all(|v| v.is_finite()));
    assert!(peak(&s) <= CEILING + 1e-4, "{}", peak(&s));
    assert!(loudness::true_peak(&s, 2) < 1.0, "{}", loudness::true_peak(&s, 2));
    let long = loudness::whole(&s[RATE as usize * 2..], 2);
    let moment = loudness::loudest(&s, 2, 0.4);
    println!("the worst noise: {long:.1} LUFS, loudest moment {moment:.1}");
    assert!(long < LOUD + 3.5, "the noise is {long:.1} LUFS loud");
    assert!(moment < -6.0, "the first moment is {moment:.1}");

    // Broken numbers are not played.
    let s = rig.run(0.5, |d, _| {
        d.play(Sound::Blast, f32::NAN);
        d.play_at(Sound::Blast, 1.0, [f32::NAN; 3]);
        d.play_at(Sound::Blast, f32::INFINITY, [0.0; 3]);
        d.hold(Sound::Fire, f32::NAN);
        d.listen([f32::NAN; 3], [0.0; 3], [0.0; 3]);
    });
    assert!(s.iter().all(|v| v.is_finite()) && peak(&s) <= CEILING + 1e-4);
}

#[test]
fn one_blast_is_much_louder_than_a_step_and_the_music_steps_back() {
    let mut rig = Rig::new(4);
    rig.desk.scene.hush = true;
    rig.run(1.0, |_, _| {});
    let step = rig.run(0.6, |d, t| if t == 0.0 { d.play(Sound::Step(Stuff::Wood), 1.0) });
    let blast = rig.run(2.0, |d, t| if t == 0.0 { d.play(Sound::Blast, 1.0) });
    let (a, b) = (loudness::loudest(&step, 2, 0.1), loudness::loudest(&blast, 2, 0.1));
    assert!(b > a + 18.0, "step {a:.1}, blast {b:.1}");
}

#[test]
fn sounds_come_from_the_right_side_and_get_quieter_and_later_with_distance() {
    let mut rig = Rig::new(5);
    rig.desk.scene.hush = true;
    rig.desk.volumes.air = 0.0;
    rig.desk.listen([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
    rig.run(3.0, |_, _| {});
    let mut at = |p: [f32; 3]| rig.run(1.5, |d, t| if t == 0.0 { d.play_at(Sound::Thud(Stuff::Wood), 0.5, p) });
    let right = at([5.0, 0.0, 0.0]);
    assert!(rms(&ear(&right, 1)) > 2.0 * rms(&ear(&right, 0)), "right");
    let left = at([-5.0, 0.0, 0.0]);
    assert!(rms(&ear(&left, 0)) > 2.0 * rms(&ear(&left, 1)), "left");
    let front = at([0.0, 0.0, -5.0]);
    let (l, r) = (rms(&ear(&front, 0)), rms(&ear(&front, 1)));
    assert!((l / r - 1.0).abs() < 0.1, "front {l} {r}");
    let far = at([0.0, 0.0, -80.0]);
    assert!(rms(&far) < rms(&front) * 0.5);
    let first = |s: &[f32]| s.iter().position(|v| v.abs() > 0.002).unwrap_or(0) as f32 / 2.0 / RATE as f32;
    let late = first(&far) - first(&front);
    assert!((0.15..0.3).contains(&late), "75 m more take {late} s");

    // On the other side of a round world up is down. Right stays right.
    rig.desk.listen([0.0; 3], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]);
    let s = rig.run(1.5, |d, t| if t == 0.0 { d.play_at(Sound::Thud(Stuff::Wood), 0.5, [5.0, 0.0, 0.0]) });
    assert!(rms(&ear(&s, 0)) > 2.0 * rms(&ear(&s, 1)));
}

#[test]
fn loops_start_change_and_stop_without_a_click() {
    let mut rig = Rig::new(6);
    rig.desk.scene.hush = true;
    rig.desk.volumes.air = 0.0;
    // Loops are made when they are first asked for.
    rig.desk.hold(Sound::HeartHum, 0.5);
    rig.desk.update(DT);
    rig.desk.prepare_all(&[]);
    let on = rig.run(2.0, |d, _| d.hold(Sound::HeartHum, 0.5));
    assert!(rms(&on[on.len() / 2..]) > 0.01);
    let off = rig.run(2.0, |_, _| {});
    assert!(rms(&off[off.len() * 3 / 4..]) < 1e-3, "{}", rms(&off[off.len() * 3 / 4..]));
    let jump = on.chunks(2).chain(off.chunks(2)).map(|f| f[0]).collect::<Vec<_>>();
    let jump = jump.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(jump < 0.02, "a step of {jump}");
}

#[test]
fn nobody_listening_does_no_harm() {
    // A computer without a sound card: the stream is never read.
    let (mut desk, stream) = desk::open(1);
    for k in 0..5000 {
        desk.play(Sound::Click, 1.0);
        desk.play_name("hit_stone", 1.0, Some([1.0, 0.0, 0.0]));
        desk.cue(Cue::Fall { size: 0.3 });
        if k < 50 {
            desk.prepare();
        }
        desk.update(DT);
    }
    drop(stream);
    desk.play(Sound::Click, 1.0);
    desk.update(DT);
    assert!(!desk.play_name("no_such_sound", 1.0, None));
    assert!(desk.add_song("song X\nplay A").is_err());

    // The sound card stood still for a while: old sounds are not caught up.
    let mut rig = Rig::new(1);
    rig.desk.scene.hush = true;
    rig.desk.volumes.air = 0.0;
    for _ in 0..200 {
        rig.desk.play(Sound::Blast, 1.0);
        rig.desk.update(DT);
    }
    for _ in 0..60 {
        rig.desk.update(DT);
    }
    let s: Vec<f32> = rig.stream.by_ref().take(RATE as usize).collect();
    assert!(peak(&s) < 0.01, "{}", peak(&s));
}

#[test]
fn a_helper_makes_the_sounds_while_the_game_runs() {
    let (mut desk, _stream) = desk::open(1);
    let mut slowest = 0f32;
    for _ in 0..12_000 {
        let t = std::time::Instant::now();
        let more = desk.prepare();
        slowest = slowest.max(t.elapsed().as_secs_f32());
        if !more {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(!desk.prepare(), "not ready after 24 seconds");
    // Loops are made when they are needed.
    assert!((1_000_000..16_000_000).contains(&desk.memory()), "{} bytes", desk.memory());
    println!("longest wait of the game: {:.2} ms, memory {} KB", slowest * 1e3, desk.memory() / 1024);
}

#[test]
fn the_air_fits_to_the_place() {
    let of = |s: Scene, what: Sound| air(&s).into_iter().find(|a| a.0 == what).map_or(0.0, |a| a.1);
    let day = Scene::default();
    let night = Scene { day: 0.0, ..day };
    assert!(of(day, Sound::AirMeadow) > 0.9 && of(day, Sound::AirNight) < 0.01);
    assert!(of(night, Sound::AirMeadow) < 0.2 && of(night, Sound::AirNight) > 0.9);
    let cave = Scene { deep: 1.0, ..day };
    assert!(of(cave, Sound::AirCave) > 0.9 && of(cave, Sound::AirMeadow) < 0.01);
    let hush = Scene { hush: true, ..day };
    assert!(of(hush, Sound::AirMeadow) < 0.4);
    let mut seen: Vec<Sound> = Place::ALL.iter().map(|p| air(&Scene { place: *p, ..day })[0].0).collect();
    seen.dedup();
    assert_eq!(seen.len(), Place::ALL.len());
    assert_eq!(air(&Scene { under_water: true, ..day }), [(Sound::UnderWater, 1.0)]);
}

// ---------------------------------------------------------------- the music alone

fn level(s: &[f32]) -> f32 {
    loudness::loudest(s, 2, 0.4)
}

/// Lets the music run until a song has played for some seconds.
fn wait_for_song(m: &mut Music, seconds: f32) {
    for _ in 0..200 {
        if m.playing().is_some() {
            break;
        }
        m.render(1.0);
    }
    assert!(m.playing().is_some(), "no song starts");
    m.render(seconds);
}

fn title_of(m: &Music) -> String {
    m.playing().unwrap_or("nothing").to_string()
}

#[test]
fn day_and_night_and_places_have_their_own_songs_with_rests_between() {
    let mut m = Music::new(11);
    let (mut songs, mut silent, mut all) = (Vec::new(), 0.0, 0.0);
    // Eight minutes of a quiet day.
    for _ in 0..480 {
        let s = m.render(1.0);
        all += 1.0;
        match m.playing() {
            Some(t) if songs.last().map(String::as_str) != Some(t) => songs.push(t.into()),
            Some(_) => {}
            None if rms(&s) < 1e-3 => silent += 1.0,
            None => {}
        }
    }
    assert!(songs.len() >= 3, "{songs:?}");
    assert!(songs.windows(2).all(|w| w[0] != w[1]));
    assert!(songs.iter().all(|s| s == "Morning Grass" || s == "The Long Way Round"), "{songs:?}");
    let part = silent / all;
    assert!((0.1..0.5).contains(&part), "{:.0} % silence", part * 100.0);

    let song_in = |scene: Scene| {
        let mut m = Music::new(5);
        m.scene(scene);
        m.render(0.1);
        wait_for_song(&mut m, 0.5);
        title_of(&m)
    };
    let day = Scene::default();
    assert_eq!(song_in(Scene { place: Place::Snow, ..day }), "Frost Bells");
    assert_eq!(song_in(Scene { place: Place::Ember, ..day }), "Slow Fire");
    assert_eq!(song_in(Scene { deep: 1.0, ..day }), "Below");
    assert_eq!(song_in(Scene { high: 1.0, ..day }), "Thin Air");
    assert_eq!(song_in(Scene { title: true, ..day }), "Stack and Topple");
    let night = song_in(Scene { day: 0.0, place: Place::Snow, ..day });
    assert!(["Little Lamps", "The Other Side"].contains(&night.as_str()), "{night}");
}

#[test]
fn a_large_fall_makes_the_music_louder_at_once_and_then_it_calms_down() {
    for seed in 0..4 {
        let mut m = Music::new(seed);
        wait_for_song(&mut m, 20.0);
        let title = title_of(&m);
        let before = m.render(4.0);
        m.cue(Cue::Fall { size: fall_size(24_000, 25.0) });
        let start = m.render(0.6);
        let after = m.render(4.0);
        assert!(level(&start) > level(&before) + 3.0, "{title}: {:.1} then {:.1}", level(&before), level(&start));
        assert!(level(&after) > level(&before) + 2.0, "{title}: {:.1} then {:.1}", level(&before), level(&after));
        assert!(m.force() > 0.6);
        m.render(25.0);
        assert!(m.force() < 0.05, "{}", m.force());
        // A tree is only a small thing.
        m.cue(Cue::Fall { size: fall_size(400, 15.0) });
        assert!(m.force() < 0.2, "{}", m.force());
    }
    // In a rest a tower brings its own song.
    let mut m = Music::new(1);
    m.render(1.0);
    m.cue(Cue::Fall { size: 1.0 });
    m.render(0.5);
    assert_eq!(title_of(&m), "It Comes Down");
}

#[test]
fn it_is_silent_before_the_bell_and_the_quake_ends_with_the_tune() {
    for (held, song, hearts) in
        [(true, "The Land Wakes", 0), (false, "Not Yet", 2), (true, "Six Hearts", 6)]
    {
        let mut m = Music::new(2);
        wait_for_song(&mut m, 10.0);
        m.scene(Scene { hush: true, hearts, ..Scene::default() });
        m.render(4.0);
        // A tree falls somewhere. Still silent.
        m.cue(Cue::Fall { size: 0.5 });
        let hush = m.render(60.0);
        assert!(peak(&hush) < 0.003, "the hush has a peak of {}", peak(&hush));
        m.cue(Cue::Bell);
        m.scene(Scene { hearts, ..Scene::default() });
        let first = m.render(1.0);
        assert!(peak(&first) > 0.01, "the quake has no music");
        assert_eq!(title_of(&m), "Twenty Seconds");
        m.render(3.0);
        let early = m.render(4.0);
        m.render(7.0);
        let late = m.render(4.0);
        assert!(level(&late) > level(&early) + 4.0, "{:.1} then {:.1}", level(&early), level(&late));
        // It waits for the word of the game, not for a clock.
        m.render(2.0);
        assert_eq!(m.playing(), None);
        m.cue(Cue::QuakeEnd { held });
        m.render(1.0);
        assert_eq!(title_of(&m), song);
        m.render(80.0);
        assert_ne!(title_of(&m), song);
    }
    // The Heart rolled down again: the hush ends and the music comes back.
    let mut m = Music::new(2);
    m.scene(Scene { hush: true, ..Scene::default() });
    m.render(20.0);
    m.scene(Scene::default());
    wait_for_song(&mut m, 1.0);
}

#[test]
fn a_fight_starts_the_fight_song_quickly_and_does_not_flutter() {
    let mut m = Music::new(9);
    wait_for_song(&mut m, 8.0);
    let calm = Scene::default();
    m.scene(Scene { danger: 0.9, ..calm });
    m.render(1.5);
    assert_eq!(title_of(&m), "Teeth in the Dark");
    // The danger wavers around the border. The song stays.
    for k in 0..20 {
        m.scene(Scene { danger: if k % 2 == 0 { 0.2 } else { 0.4 }, ..calm });
        m.render(0.5);
        assert_eq!(title_of(&m), "Teeth in the Dark");
    }
    m.scene(calm);
    m.render(6.0);
    assert_eq!(m.playing(), None);
}

#[test]
fn sunrise_and_sunset_have_a_short_piece() {
    let mut m = Music::new(3);
    m.silence = 400.0;
    m.scene(Scene { day: 0.4, ..Scene::default() });
    m.render(1.0);
    m.scene(Scene { day: 0.6, ..Scene::default() });
    m.render(1.0);
    assert_eq!(title_of(&m), "First Light");
    m.render(40.0);
    m.scene(Scene { day: 0.4, ..Scene::default() });
    m.render(1.0);
    assert_eq!(title_of(&m), "Last Light");
}

#[test]
fn a_song_of_a_mod_is_played() {
    let mut m = Music::new(3);
    let song = "song Mine\nwhen day meadow extra, day snow\npart a = harp\nsection X\nchords | G |\na | *:4 |\nplay X X X\n";
    m.add_song(song).unwrap();
    m.add_song(song).unwrap();
    assert_eq!(m.titles().iter().filter(|t| **t == "Mine").count(), 1);
    m.cue(Cue::Song("extra"));
    m.render(1.0);
    // "extra" alone is not enough: all words must be true.
    assert_ne!(m.playing(), Some("Mine"));
    m.scene(Scene { place: Place::Snow, ..Scene::default() });
    let mut heard = false;
    for _ in 0..600 {
        m.render(1.0);
        heard |= m.playing() == Some("Mine");
    }
    assert!(heard);
}

/// An hour of play in some seconds: everything changes all the time.
#[test]
fn a_wild_hour_stays_clean() {
    let mut m = Music::new(77);
    let mut x = 12345u32;
    let mut next = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1u32 << 24) as f32
    };
    let (mut top, mut heard) = (0f32, 0);
    for _ in 0..400 {
        m.scene(Scene {
            title: next() < 0.03,
            place: Place::ALL[(next() * 6.99) as usize],
            day: next(),
            danger: if next() < 0.2 { 1.0 } else { 0.0 },
            deep: if next() < 0.2 { 1.0 } else { 0.0 },
            high: if next() < 0.1 { 1.0 } else { 0.0 },
            under_water: next() < 0.1,
            hush: next() < 0.1,
            hearts: (next() * 6.99) as u8,
            paused: next() < 0.1,
        });
        match (next() * 12.0) as u32 {
            0 => m.cue(Cue::Bell),
            1 => m.cue(Cue::QuakeEnd { held: next() < 0.5 }),
            2..=5 => m.cue(Cue::Fall { size: next() }),
            6 => m.cue(Cue::Stop),
            _ => {}
        }
        let s = m.render(0.5 + 6.0 * next());
        assert!(s.iter().all(|v| v.is_finite()));
        top = top.max(peak(&s));
        heard += (rms(&s) > 0.002) as u32;
    }
    assert!(top < 1.2, "the music alone reaches {top}");
    assert!(heard > 150, "only {heard} of 400 pieces have music");
}

#[test]
fn a_fall_is_measured_by_size_and_distance() {
    assert!(fall_size(25_000, 10.0) > 0.9);
    assert!(fall_size(400, 10.0) < 0.15);
    assert!(fall_size(25_000, 200.0) < 0.15);
    assert_eq!(fall_size(0, 0.0), 0.0);
}

#[test]
fn a_song_of_a_heart_is_a_part_of_the_main_tune() {
    let text = tp_sound::music::SONGS.iter().find(|s| s.0 == "title").unwrap().1;
    let song = tp_sound::music::score::Song::parse(text).unwrap();
    let tune = song.parts.iter().position(|p| p.name == "tune").unwrap();
    let notes: Vec<f32> = song.notes.iter().filter(|n| n.part == tune).map(|n| n.pitch).collect();
    for n in 0..6 {
        let start = desk_heart_song(n);
        assert!(notes.windows(3).any(|w| w == start), "Heart {n} starts with {start:?}");
        assert!(!samples(Sound::HeartSong(n), 0).is_empty());
    }
}

/// The first three notes of each phrase, as written in `synth_world`.
fn desk_heart_song(n: u8) -> [f32; 3] {
    [
        [62.0, 67.0, 71.0],
        [64.0, 67.0, 71.0],
        [74.0, 71.0, 67.0],
        [71.0, 69.0, 67.0],
        [67.0, 71.0, 76.0],
        [74.0, 71.0, 72.0],
    ][n as usize]
}
