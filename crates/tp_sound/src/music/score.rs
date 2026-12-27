//! Reads a song from its text file. The form is explained in `songs/README.md`.
//!
//! A song file may come from a mod, so nothing here may panic: every mistake gives a message
//! with the number of the line.

pub use super::voices::Instrument;

/// When a part is heard.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Always.
    Base,
    /// Always, but it steps back when something large falls.
    Tune,
    /// Decoration. Some rounds of the song leave it out.
    Glow,
    /// Only while something large falls, or after it.
    Drums,
    /// The same, but later and only for the largest falls.
    Power,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    /// One of these is chosen each time the song starts.
    pub instruments: Vec<Instrument>,
    pub loud: f32,
    /// -1 left, 1 right.
    pub side: f32,
    /// How much of the hall is heard.
    pub room: f32,
    pub layer: Layer,
    /// The part joins when so many Hearts are raised.
    pub hearts: u8,
    /// Lowest note for chords and patterns.
    pub from: f32,
    /// Everything sounds so many octaves higher than written.
    pub octave: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Note {
    pub beat: f32,
    pub long: f32,
    /// 60 is the middle C, 69 the A of a tuning fork.
    pub pitch: f32,
    pub loud: f32,
    pub part: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    pub beat: f32,
    /// 0 is C, 11 is B.
    pub root: u8,
    /// Steps above the root, the first is always 0.
    pub tones: Vec<u8>,
    pub bass: u8,
}

#[derive(Clone, Debug)]
pub struct Song {
    pub title: String,
    /// The song fits when all words of one of these lists are true.
    pub when: Vec<Vec<String>>,
    /// Beats per minute.
    pub tempo: f32,
    pub beats_in_bar: f32,
    /// Louder or quieter than written, in decibels.
    pub trim: f32,
    pub slow_end: bool,
    pub parts: Vec<Part>,
    /// Sorted by time.
    pub notes: Vec<Note>,
    pub chords: Vec<Chord>,
    /// Length in beats.
    pub length: f32,
}

struct Section {
    name: String,
    chords: Vec<Vec<(f32, Chord)>>,
    lines: Vec<Line>,
}

struct Line {
    part: usize,
    row: usize,
    bars: Vec<Vec<Token>>,
}

#[derive(Clone)]
struct Token {
    what: What,
    long: f32,
    loud: f32,
}

#[derive(Clone)]
enum What {
    Rest,
    /// The note before goes on.
    Hold,
    Notes(Vec<f32>),
    /// Tones of the chord, counted upwards from 1.
    Tones(Vec<usize>),
    Bass,
    Whole,
    Hit,
}

type Res<T> = Result<T, String>;

/// The longest song of the game has about 1,100.
const MOST_NOTES: usize = 20_000;

const LETTERS: [(char, u8); 7] = [('C', 0), ('D', 2), ('E', 4), ('F', 5), ('G', 7), ('A', 9), ('B', 11)];

/// Reads `F#` or `Bb` at the start of a word. Gives the number and the rest of the word.
fn letter(word: &str) -> Option<(i32, &str)> {
    let first = word.chars().next()?;
    let base = LETTERS.iter().find(|l| l.0 == first)?.1 as i32;
    let rest = &word[1..];
    if let Some(r) = rest.strip_prefix('#') {
        Some((base + 1, r))
    } else if let Some(r) = rest.strip_prefix('b') {
        Some((base - 1, r))
    } else {
        Some((base, rest))
    }
}

/// `G4` gives 67.
pub fn pitch(word: &str) -> Option<f32> {
    let (step, rest) = letter(word)?;
    let octave: i32 = rest.parse().ok()?;
    (0..=8).contains(&octave).then_some(((octave + 1) * 12 + step) as f32)
}

pub fn chord(word: &str) -> Option<Chord> {
    let (root, rest) = letter(word)?;
    let (kind, bass) = match rest.split_once('/') {
        Some((kind, bass)) => {
            let (b, more) = letter(bass)?;
            if !more.is_empty() {
                return None;
            }
            (kind, b)
        }
        None => (rest, root),
    };
    let tones: &[u8] = match kind {
        "" => &[0, 4, 7],
        "m" => &[0, 3, 7],
        "5" => &[0, 7],
        "6" => &[0, 4, 7, 9],
        "m6" => &[0, 3, 7, 9],
        "7" => &[0, 4, 7, 10],
        "maj7" => &[0, 4, 7, 11],
        "m7" => &[0, 3, 7, 10],
        "sus4" => &[0, 5, 7],
        "sus2" => &[0, 2, 7],
        "7sus4" => &[0, 5, 7, 10],
        "add9" => &[0, 4, 7, 14],
        "madd9" => &[0, 3, 7, 14],
        "maj9" => &[0, 4, 11, 14],
        "m9" => &[0, 3, 10, 14],
        "dim" => &[0, 3, 6],
        "m7b5" => &[0, 3, 6, 10],
        "maj7#11" => &[0, 4, 11, 18],
        _ => return None,
    };
    let round = |v: i32| v.rem_euclid(12) as u8;
    Some(Chord { beat: 0.0, root: round(root), tones: tones.to_vec(), bass: round(bass) })
}

/// The lowest note not under `from` that has this name (0 to 11).
fn above(from: f32, name: u8) -> f32 {
    let from = from.round() as i32;
    (from + (name as i32 - from).rem_euclid(12)) as f32
}

impl Chord {
    /// The `n`th tone (from 1) of root, third and fifth, counted upwards over all octaves.
    fn tone(&self, from: f32, n: usize) -> f32 {
        let three = self.tones.len().min(3);
        let i = n.max(1) - 1;
        above(from, self.root) + self.tones[i % three] as f32 + 12.0 * (i / three) as f32
    }

    /// The whole chord close together, as near as possible to the last one, as a pianist would.
    fn voiced(&self, from: f32, last: &[f32]) -> Vec<f32> {
        let mut best: (f32, Vec<f32>) = (f32::MAX, Vec::new());
        for turn in 0..self.tones.len() {
            for up in [0.0, 12.0] {
                let mut notes: Vec<f32> = Vec::new();
                let mut low = from + up;
                for k in 0..self.tones.len() {
                    let name = (self.root + self.tones[(turn + k) % self.tones.len()]) % 12;
                    let p = above(low, name);
                    notes.push(p);
                    low = p + 1.0;
                }
                let (Some(first), Some(top)) = (notes.first(), notes.last()) else { continue };
                // Two notes a half step apart sound muddy when they are low.
                let rub = notes.windows(2).filter(|w| w[1] - w[0] < 1.5).count() as f32;
                let far: f32 = match last {
                    [] => (first - from).abs(),
                    _ => notes
                        .iter()
                        .map(|n| last.iter().map(|l| (l - n).abs()).fold(f32::MAX, f32::min))
                        .sum(),
                };
                let cost = far + rub * 14.0 + (top - from - 17.0).max(0.0) * 2.0;
                if cost < best.0 {
                    best = (cost, notes);
                }
            }
        }
        best.1
    }
}

fn number(word: &str, what: &str) -> Res<f32> {
    word.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what}: \"{word}\" is not a number"))
}

fn token(word: &str, usual: f32) -> Res<Token> {
    // The mark for loud or soft may stand before or after the length: x!:0.5 or x:0.5!
    let mark = |w: &str| if w.ends_with('!') { 1.25 } else if w.ends_with('?') { 0.65 } else { 1.0 };
    let (what, long, loud) = match word.split_once(':') {
        Some((w, l)) => (w, number(l.trim_end_matches(['!', '?']), "length")?, mark(w) * mark(l)),
        None => (word, usual, mark(word)),
    };
    let what = what.trim_end_matches(['!', '?']);
    if !(0.01..=64.0).contains(&long) {
        return Err(format!("\"{word}\": the length must be between 0.01 and 64 beats"));
    }
    let what = match what {
        "." => What::Rest,
        "_" => What::Hold,
        "*" => What::Whole,
        "b" => What::Bass,
        "x" => What::Hit,
        _ => {
            let words: Vec<&str> = what.split('+').collect();
            if let Some(n) = words.iter().map(|w| w.parse().ok().filter(|n| (1..=15).contains(n))).collect() {
                What::Tones(n)
            } else if let Some(p) = words.iter().map(|w| pitch(w)).collect() {
                What::Notes(p)
            } else {
                return Err(format!("\"{what}\" is not a note. Examples: D4, F#5, Bb3, D4+G4, 1, b, *, x, . and _"));
            }
        }
    };
    Ok(Token { what, long, loud })
}

/// Splits `| a b | c |` into bars.
fn bars(text: &str) -> Res<Vec<Vec<&str>>> {
    let text = text.trim();
    let inside = text
        .strip_prefix('|')
        .and_then(|t| t.strip_suffix('|'))
        .ok_or("a line of music starts and ends with |")?;
    Ok(inside.split('|').map(|b| b.split_whitespace().collect()).collect())
}

fn part(text: &str) -> Res<Part> {
    let (name, rest) = text.split_once('=').ok_or("write: part name = instrument, loud 0.5, ...")?;
    let mut words = rest.split(',').map(str::trim);
    let instruments: Vec<Instrument> = words
        .next()
        .unwrap_or("")
        .split('/')
        .map(|w| {
            Instrument::from_name(w.trim()).ok_or_else(|| {
                let all: Vec<&str> = Instrument::ALL.iter().map(|i| i.name()).collect();
                format!("there is no instrument \"{}\". There are: {}", w.trim(), all.join(", "))
            })
        })
        .collect::<Res<_>>()?;
    let mut p = Part {
        name: name.trim().into(),
        from: instruments.first().map_or(55.0, |i| i.home()),
        instruments,
        loud: 0.5,
        side: 0.0,
        room: 0.35,
        layer: Layer::Base,
        hearts: 0,
        octave: 0.0,
    };
    for w in words {
        let (key, value) = w.split_once(' ').ok_or_else(|| format!("\"{w}\": write a word and a value"))?;
        let value = value.trim();
        match key {
            "loud" => p.loud = number(value, key)?.clamp(0.0, 2.0),
            "side" => p.side = number(value, key)?.clamp(-1.0, 1.0),
            "room" => p.room = number(value, key)?.clamp(0.0, 1.0),
            "octave" => p.octave = number(value, key)?.round().clamp(-3.0, 3.0),
            "hearts" => p.hearts = number(value, key)?.clamp(0.0, 6.0) as u8,
            "from" => p.from = pitch(value).ok_or_else(|| format!("\"{value}\" is not a note"))?,
            "layer" => {
                p.layer = match value {
                    "base" => Layer::Base,
                    "tune" => Layer::Tune,
                    "glow" => Layer::Glow,
                    "drums" => Layer::Drums,
                    "power" => Layer::Power,
                    _ => return Err(format!("layer \"{value}\": there are base, tune, glow, drums and power")),
                }
            }
            _ => return Err(format!("\"{key}\": there are loud, side, room, from, octave, layer and hearts")),
        }
    }
    Ok(p)
}

impl Song {
    pub fn parse(text: &str) -> Result<Song, String> {
        let mut song = Song {
            title: String::new(),
            when: Vec::new(),
            tempo: 80.0,
            beats_in_bar: 4.0,
            trim: 0.0,
            slow_end: false,
            parts: Vec::new(),
            notes: Vec::new(),
            chords: Vec::new(),
            length: 0.0,
        };
        let mut sections: Vec<Section> = Vec::new();
        let mut order: Vec<usize> = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.split("--").next().unwrap_or("").trim();
            if !line.is_empty() {
                song.line(line, i + 1, &mut sections, &mut order).map_err(|e| format!("line {}: {e}", i + 1))?;
            }
        }
        if song.title.is_empty() {
            return Err("the song has no name: write \"song My Song\"".into());
        }
        if order.is_empty() {
            return Err("nothing is played: write \"play A B A\" at the end".into());
        }
        for s in order {
            song.append(&sections[s])?;
        }
        song.notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        Ok(song)
    }

    fn line(&mut self, line: &str, row: usize, sections: &mut Vec<Section>, order: &mut Vec<usize>) -> Res<()> {
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match word {
            "song" => self.title = rest.into(),
            "when" => {
                self.when =
                    rest.split(',').map(|w| w.split_whitespace().map(String::from).collect()).collect();
            }
            "tempo" => {
                self.tempo = number(rest, word)?;
                if !(20.0..=300.0).contains(&self.tempo) {
                    return Err("the tempo must be between 20 and 300 beats per minute".into());
                }
            }
            "beats" => {
                self.beats_in_bar = number(rest, word)?;
                if !(1.0..=16.0).contains(&self.beats_in_bar) {
                    return Err("a bar has 1 to 16 beats".into());
                }
            }
            "trim" => self.trim = number(rest, word)?.clamp(-24.0, 12.0),
            "end" => self.slow_end = rest == "slow",
            "part" => {
                let p = part(rest)?;
                if self.parts.iter().any(|o| o.name == p.name) || p.name == "chords" {
                    return Err(format!("the part name \"{}\" is taken", p.name));
                }
                if self.parts.len() >= 24 {
                    return Err("a song has at most 24 parts".into());
                }
                self.parts.push(p);
            }
            "section" => sections.push(Section { name: rest.into(), chords: Vec::new(), lines: Vec::new() }),
            "play" => {
                for name in rest.split_whitespace() {
                    let at = sections.iter().position(|s| s.name == name);
                    order.push(at.ok_or_else(|| format!("there is no section \"{name}\""))?);
                }
                if order.len() > 64 {
                    return Err("a song plays at most 64 sections".into());
                }
            }
            "chords" => {
                let beats = self.beats_in_bar;
                let s = sections.last_mut().ok_or("chords stand inside a section")?;
                let mut last: Option<Chord> = None;
                for bar in bars(rest)? {
                    let mut now = Vec::new();
                    for (k, w) in bar.iter().enumerate() {
                        let c = if *w == "%" { last.clone() } else { chord(w) };
                        let c = c.ok_or_else(|| format!("\"{w}\" is not a chord. Examples: G, Em, D/F#, Cmaj7"))?;
                        now.push((k as f32 * beats / bar.len() as f32, c.clone()));
                        last = Some(c);
                    }
                    if now.is_empty() {
                        return Err("a bar has no chord. Use % for the same chord again".into());
                    }
                    s.chords.push(now);
                }
            }
            name => {
                let at = self.parts.iter().position(|p| p.name == name);
                let part = at.ok_or_else(|| format!("there is no part \"{name}\". Write a line \"part {name} = ...\""))?;
                let (usual, rest) = match rest.strip_prefix('/') {
                    Some(r) => {
                        let (n, r) = r.split_once(char::is_whitespace).ok_or("after /0.5 comes the music")?;
                        (number(n, "usual length")?, r)
                    }
                    None => (1.0, rest),
                };
                let mut list = Vec::new();
                for (k, bar) in bars(rest)?.into_iter().enumerate() {
                    let tokens: Vec<Token> = bar.iter().map(|w| token(w, usual)).collect::<Res<_>>()?;
                    let sum: f32 = tokens.iter().map(|t| t.long).sum();
                    if !tokens.is_empty() && (sum - self.beats_in_bar).abs() > 0.02 {
                        return Err(format!("bar {} has {sum} beats, not {}", k + 1, self.beats_in_bar));
                    }
                    list.push(tokens);
                }
                let s = sections.last_mut().ok_or("music stands inside a section")?;
                match s.lines.iter_mut().find(|l| l.part == part) {
                    Some(l) => l.bars.extend(list),
                    None => s.lines.push(Line { part, row, bars: list }),
                }
            }
        }
        Ok(())
    }

    fn append(&mut self, s: &Section) -> Res<()> {
        let (start, beats) = (self.length, self.beats_in_bar);
        if s.chords.is_empty() {
            return Err(format!("section {} has no chords", s.name));
        }
        let first_chord = self.chords.len();
        for (k, bar) in s.chords.iter().enumerate() {
            for (at, c) in bar {
                self.chords.push(Chord { beat: start + k as f32 * beats + at, ..c.clone() });
            }
        }
        if self.chords.len() > MOST_NOTES {
            return Err("the song is too long".into());
        }
        let chords = &self.chords[first_chord..];
        for line in &s.lines {
            if line.bars.is_empty() || s.chords.len() % line.bars.len() != 0 {
                return Err(format!(
                    "line {}: section {} has {} bars, this part has {}. Fewer bars are repeated, but they must fit",
                    line.row,
                    s.name,
                    s.chords.len(),
                    line.bars.len()
                ));
            }
            let from = self.parts[line.part].from;
            let up = 12.0 * self.parts[line.part].octave;
            let mut last: Vec<f32> = Vec::new();
            let mut held: Vec<usize> = Vec::new();
            for k in 0..s.chords.len() {
                let mut at = start + k as f32 * beats;
                for t in &line.bars[k % line.bars.len()] {
                    let now = chords.iter().rev().find(|c| c.beat <= at + 0.01).unwrap_or(&chords[0]);
                    let pitches: Vec<f32> = match &t.what {
                        What::Rest => Vec::new(),
                        What::Hold => {
                            for &n in &held {
                                self.notes[n].long += t.long;
                            }
                            at += t.long;
                            continue;
                        }
                        What::Notes(p) => p.clone(),
                        What::Tones(n) => n.iter().map(|n| now.tone(from, *n)).collect(),
                        What::Bass => vec![above(from, now.bass)],
                        What::Whole => {
                            last = now.voiced(from, &last);
                            last.clone()
                        }
                        What::Hit => vec![from],
                    };
                    held.clear();
                    // Checked while they are made: a short file can ask for millions of notes.
                    if self.notes.len() + pitches.len() > MOST_NOTES {
                        return Err(format!("line {}: the song has more than {MOST_NOTES} notes", line.row));
                    }
                    for p in pitches {
                        held.push(self.notes.len());
                        self.notes.push(Note { beat: at, long: t.long, pitch: p + up, loud: t.loud, part: line.part });
                    }
                    at += t.long;
                }
            }
        }
        self.length += s.chords.len() as f32 * beats;
        Ok(())
    }

    /// The chord at a moment, in beats since the start.
    pub fn chord_at(&self, beat: f32) -> Option<&Chord> {
        let i = self.chords.partition_point(|c| c.beat <= beat + 0.01);
        self.chords.get(i.saturating_sub(1))
    }

    pub fn seconds(&self) -> f32 {
        self.length * 60.0 / self.tempo
    }

    /// How well the song fits: the number of words that are true, or nothing.
    pub fn fits(&self, words: &[&str]) -> Option<usize> {
        let all = |list: &Vec<String>| list.iter().all(|w| words.contains(&w.as_str()));
        self.when.iter().filter(|l| !l.is_empty() && all(l)).map(Vec::len).max()
    }
}
