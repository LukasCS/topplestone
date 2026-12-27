//! The parts a contraption is made of, read from `machines/parts.machine` of a pack.
//!
//! The file is TOML. It does not end in `.toml`, because the pack reader of the game would
//! report a file name that it does not know.

use serde::Deserialize;
use tp_core::{Mat, MatTable};

/// A mistake in a file. The entry is left out and the game goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub file: String,
    /// First line = 1. 0 = the whole file.
    pub line: u32,
    pub reason: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.reason)
    }
}

/// What a part does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// What is in front swings around an axis beside it: gates, trapdoors, drawbridges.
    Hinge,
    /// What is in front turns around the line through both: windmills, turntables, cranes.
    Axle,
    /// Like an axle, and what is in front rolls on the ground.
    Wheel,
    /// Holds what is in front, and lets it go or grabs again.
    Clamp,
    /// A drum. Ropes that are tied to it can be made longer and shorter.
    Winch,
    /// One metre of rail. Rails find their neighbours by themselves.
    Rail,
    /// Runs on rails and carries what is on top of it.
    Bogie,
    /// Switches the parts it is wired to.
    Switch,
}

impl Kind {
    /// Joins what is behind it to what is in front of it.
    pub fn joins(self) -> bool {
        matches!(self, Kind::Hinge | Kind::Axle | Kind::Wheel | Kind::Clamp)
    }
}

/// A part as a pack describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct PartDef {
    /// "pack:name", for example "contraptions:hinge".
    pub key: String,
    pub name: String,
    pub text: String,
    pub kind: Kind,
    /// Voxels: away from the surface it is put on, along its axis (or up), and across.
    pub size: [i32; 3],
    /// Materials, one for each layer away from the surface. The last one is used again for
    /// further layers. A rail: the two rails and the sleepers.
    pub mats: Vec<Mat>,
    /// Newton. With more than this the part lets go.
    pub strength: f32,
    /// Radians. How far a hinge opens to both sides.
    pub swing: [f32; 2],
    /// Radians per second, or metres per second.
    pub speed: f32,
    /// The most it can do: newton metres, or newton.
    pub power: f32,
    /// Newton metres of friction while nothing drives it.
    pub friction: f32,
    /// Wool, thatch and leaves on what is in front of it catch the wind.
    pub wind: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    part: Vec<toml::Spanned<toml::Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    key: String,
    name: String,
    #[serde(default)]
    text: String,
    kind: Kind,
    size: [i32; 3],
    mats: Vec<String>,
    #[serde(default = "strong")]
    strength: f32,
    /// Degrees.
    #[serde(default)]
    swing: [f32; 2],
    #[serde(default)]
    speed: f32,
    #[serde(default)]
    power: f32,
    #[serde(default)]
    friction: f32,
    #[serde(default)]
    wind: bool,
}

fn strong() -> f32 {
    100_000.0
}

pub(crate) fn line_of(text: &str, at: usize) -> u32 {
    1 + text.as_bytes().iter().take(at).filter(|&&b| b == b'\n').count() as u32
}

/// `name` of the pack `pack`, unless it names its pack itself.
pub(crate) fn full_name(pack: &str, name: &str) -> String {
    if name.contains(':') { name.to_string() } else { format!("{pack}:{name}") }
}

pub(crate) fn simple_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Every part that can be placed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub all: Vec<PartDef>,
}

impl Parts {
    pub fn get(&self, key: &str) -> Option<&PartDef> {
        self.all.iter().find(|d| d.key == key)
    }

    /// Reads one file and adds its parts. A part with a known key replaces the old one, so a
    /// pack can change the parts of another pack.
    pub fn read(&mut self, pack: &str, file: &str, text: &str, t: &MatTable) -> Vec<Problem> {
        let bad = |line, reason: String| Problem { file: file.to_string(), line, reason };
        let raw: RawFile = match toml::from_str(text) {
            Ok(r) => r,
            Err(e) => {
                let line = e.span().map_or(0, |s| line_of(text, s.start));
                return vec![bad(line, e.message().to_string())];
            }
        };
        let mut out = Vec::new();
        for entry in raw.part {
            let line = line_of(text, entry.span().start);
            match entry.into_inner().try_into::<RawPart>() {
                Err(e) => out.push(bad(line, e.message().to_string())),
                Ok(r) => match check(r, pack, t) {
                    Err(reason) => out.push(bad(line, reason)),
                    Ok(def) => match self.all.iter_mut().find(|d| d.key == def.key) {
                        Some(old) => *old = def,
                        None => self.all.push(def),
                    },
                },
            }
        }
        out
    }
}

fn check(r: RawPart, pack: &str, t: &MatTable) -> Result<PartDef, String> {
    let short = r.key.rsplit(':').next().unwrap_or("");
    if !simple_name(short) {
        return Err(format!("key \"{}\" must use small letters, digits and _", r.key));
    }
    if r.size.iter().any(|s| !(1..=8).contains(s)) {
        return Err("size: each number must be from 1 to 8".into());
    }
    let mut mats = Vec::new();
    for m in &r.mats {
        let name = full_name("core", m);
        let id = t.find(&name).ok_or_else(|| format!("mats: there is no material \"{name}\""))?;
        if t.kind(id) != tp_core::MatKind::Solid {
            return Err(format!("mats: \"{name}\" is not solid"));
        }
        mats.push(id);
    }
    if mats.is_empty() {
        return Err("mats needs at least one material".into());
    }
    for (name, v, lo, hi) in [
        ("strength", r.strength, 100.0, 1e9),
        ("speed", r.speed, 0.0, 60.0),
        ("power", r.power, 0.0, 1e8),
        ("friction", r.friction, 0.0, 1e7),
        ("swing", r.swing[0], -175.0, 0.0),
        ("swing", r.swing[1], 0.0, 175.0),
    ] {
        if !(lo..=hi).contains(&v) {
            return Err(format!("{name}: {v} is not between {lo} and {hi}"));
        }
    }
    Ok(PartDef {
        key: full_name(pack, &r.key),
        name: r.name,
        text: r.text,
        kind: r.kind,
        size: r.size,
        mats,
        strength: r.strength,
        swing: r.swing.map(f32::to_radians),
        speed: r.speed,
        power: r.power,
        friction: r.friction,
        wind: r.wind,
    })
}
