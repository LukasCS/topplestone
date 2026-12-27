//! Reads the adventure files of all packs.
//!
//! The files are TOML and end in `.adv`. The older pack reader (`tp_data`) reads only `.toml`
//! and does not know these entries, so today's game is not disturbed by them. Any pack may
//! carry `.adv` files, and it does not matter which entry stands in which file.
//!
//! A mistake never stops the game: the entry is skipped and reported with file, line and
//! reason. `[[patch]]` with `target` changes fields of an entry of any pack.

use crate::defs::{Kind, Rules};
use std::collections::BTreeMap;
use std::path::Path;
use toml::de::{DeTable, DeValue, ValueDeserializer};
use toml::{Table, Value};

/// One file. `path` starts with the folder of the pack: "adventure/tools.adv".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackText {
    pub path: String,
    pub text: String,
}

/// A mistake in a file. First line = 1; 0 = the whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub file: String,
    pub line: u32,
    pub reason: String,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.reason)
    }
}

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$((concat!("adventure/", $name), include_str!(concat!("../../../packs/adventure/", $name)))),*]
    };
}

/// The base pack, compiled in for the browser and the tests.
const BUILTIN: &[(&str, &str)] = files![
    "pack.adv",
    "beasts.adv",
    "items.adv",
    "recipes.adv",
    "rules.adv",
    "tools.adv",
    "bodies/ambleknoll.adv",
    "bodies/crownwing.adv",
    "bodies/gloamer.adv",
    "bodies/cart.adv",
];

pub fn builtin_files() -> Vec<PackText> {
    BUILTIN.iter().map(|&(p, t)| PackText { path: p.into(), text: t.into() }).collect()
}

const MAX_BYTES: u64 = 1 << 20;
const MAX_FILES: usize = 1000;

/// Every `.adv` file of every pack folder below `packs`. Compare two results to notice that
/// a file has changed.
pub fn read_dir(packs: &Path) -> (Vec<PackText>, Vec<Trouble>) {
    let mut out = Vec::new();
    let mut troubles = Vec::new();
    walk(packs, "", 0, &mut out, &mut troubles);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    (out, troubles)
}

fn walk(dir: &Path, prefix: &str, depth: u32, out: &mut Vec<PackText>, troubles: &mut Vec<Trouble>) {
    let mut trouble = |file: &str, reason: String| {
        troubles.push(Trouble { file: file.into(), line: 0, reason });
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return trouble(prefix, format!("cannot read the folder: {e}")),
    };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let full = entry.path();
        if full.is_dir() {
            if depth < 3 && !name.starts_with('.') {
                folders.push((full, path));
            }
        } else if name.ends_with(".adv") && depth > 0 {
            if out.len() >= MAX_FILES {
                return trouble(&path, "too many files; the rest is not read".into());
            }
            if std::fs::metadata(&full).is_ok_and(|m| m.len() > MAX_BYTES) {
                trouble(&path, "the file is larger than 1 MB".into());
                continue;
            }
            match std::fs::read_to_string(&full) {
                Ok(text) => out.push(PackText { path, text }),
                Err(e) => trouble(&path, format!("cannot read the file: {e}")),
            }
        }
    }
    for (full, path) in folders {
        walk(&full, &path, depth + 1, out, troubles);
    }
}

/// One entry as it stands in the file, with all names written in full.
#[derive(Clone, Debug)]
pub(crate) struct Raw {
    pub kind: Kind,
    pub key: String,
    pub file: String,
    pub line: u32,
    /// File and line of each field. A patch brings its own.
    pub lines: BTreeMap<String, (String, u32)>,
    pub table: Table,
}

impl Raw {
    /// The place of the field that a message talks about, or of the entry.
    pub fn place_of(&self, reason: &str) -> (String, u32) {
        // The first name in the message is the wrong one; others may be suggestions.
        let named = self.lines.iter().filter_map(|(k, p)| Some((reason.find(&format!("`{k}`"))?, p)));
        named.min_by_key(|n| n.0).map_or_else(|| (self.file.clone(), self.line), |(_, p)| p.clone())
    }
}

fn line_of(text: &str, at: usize) -> u32 {
    1 + text.as_bytes()[..at.min(text.len())].iter().filter(|&&b| b == b'\n').count() as u32
}

/// Fields whose texts are names of things, and fields whose keys are.
const NAMES: [&str; 14] = [
    "makes", "station", "any", "good_on", "ammo", "places", "prefab", "ground", "from", "gives",
    "likes", "nest", "gift", "soft",
];
const COUNTS: [&str; 4] = ["needs", "repair", "improve", "drops"];

/// "stone" in pack "core" is "core:stone". A group keeps its "#" in front.
pub(crate) fn full_name(pack: &str, name: &str) -> String {
    match name.strip_prefix('#') {
        _ if name.contains(':') || name.is_empty() => name.into(),
        Some(group) => format!("#{pack}:{group}"),
        None => format!("{pack}:{name}"),
    }
}

fn write_out(pack: &str, table: &mut Table) {
    for (key, value) in table.iter_mut() {
        if COUNTS.contains(&key.as_str()) {
            if let Value::Table(t) = value {
                *t = std::mem::take(t).into_iter().map(|(k, v)| (full_name(pack, &k), v)).collect();
            }
        } else if NAMES.contains(&key.as_str()) {
            let rename = |v: &mut Value| {
                if let Value::String(s) = v {
                    *s = full_name(pack, s);
                }
            };
            match value {
                Value::Array(a) => a.iter_mut().for_each(rename),
                other => rename(other),
            }
        } else if let Value::Table(t) = value {
            write_out(pack, t);
        }
    }
}

fn simple(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

struct Pack<'a> {
    id: String,
    needs: Vec<String>,
    files: Vec<(&'a PackText, DeTable<'a>)>,
}

/// Reads all files. Never fails: see `Rules::troubles`.
pub fn load(files: &[PackText]) -> Rules {
    let mut troubles = Vec::new();
    let packs = order(open(files, &mut troubles), &mut troubles);
    let mut raws: Vec<Raw> = Vec::new();
    let mut patches: Vec<(String, Raw)> = Vec::new();
    let mut numbers: BTreeMap<String, (Table, String, u32)> = BTreeMap::new();
    for pack in &packs {
        for (file, top) in &pack.files {
            // The bodies are shapes; `tp_data` reads them.
            if file.path.contains("/bodies/") || file.path.ends_with("/pack.adv") {
                continue;
            }
            for (key, value) in top.iter() {
                let line = line_of(&file.text, key.span().start);
                let name: &str = key.get_ref();
                let mut say = |line, reason: String| {
                    troubles.push(Trouble { file: file.path.clone(), line, reason });
                };
                match value.get_ref() {
                    DeValue::Table(_) => {
                        if !Rules::SECTIONS.contains(&name) {
                            say(line, format!("unknown section [{name}]"));
                            continue;
                        }
                        let Ok(mut table) = to_table(value) else { continue };
                        write_out(&pack.id, &mut table);
                        let slot = numbers.entry(name.into()).or_default();
                        slot.0.extend(table);
                        (slot.1, slot.2) = (file.path.clone(), line);
                    }
                    DeValue::Array(entries) => {
                        let kind = Kind::from_name(name);
                        if kind.is_none() && name != "patch" {
                            say(line, format!("unknown entry [[{name}]]"));
                            continue;
                        }
                        for entry in entries.iter() {
                            let line = line_of(&file.text, entry.span().start);
                            let (DeValue::Table(t), Ok(mut table)) = (entry.get_ref(), to_table(entry))
                            else {
                                say(line, format!("must be written as [[{name}]]"));
                                continue;
                            };
                            let lines = t
                                .iter()
                                .map(|(k, _)| {
                                    let at = line_of(&file.text, k.span().start);
                                    (k.get_ref().to_string(), (file.path.clone(), at))
                                })
                                .collect();
                            write_out(&pack.id, &mut table);
                            let field = if kind.is_some() { "key" } else { "target" };
                            let Some(Value::String(key)) = table.remove(field) else {
                                say(line, format!("{field} is missing"));
                                continue;
                            };
                            let mut raw = Raw {
                                kind: kind.unwrap_or(Kind::Item),
                                key: full_name(&pack.id, &key),
                                file: file.path.clone(),
                                line,
                                lines,
                                table,
                            };
                            if kind.is_none() {
                                raw.table.remove("key");
                                patches.push((raw.key.clone(), raw));
                                continue;
                            }
                            let short = raw.key.strip_prefix(&format!("{}:", pack.id));
                            if !short.is_some_and(simple) {
                                say(line, format!("key: \"{key}\" is not a name of this pack (small letters, digits and _)"));
                                continue;
                            }
                            if raws.iter().any(|r| r.key == raw.key && r.kind.same_names(raw.kind)) {
                                say(line, format!("key: {} is defined twice", raw.key));
                                continue;
                            }
                            raws.push(raw);
                        }
                    }
                    _ => say(line, format!("\"{name}\" must stand inside of an entry")),
                }
            }
        }
    }
    for (target, patch) in patches {
        // A recipe often has the name of the thing it makes. Without `what` the thing is meant.
        let kind = patch.table.get("what").and_then(Value::as_str).and_then(Kind::from_name);
        let fits = |r: &&mut Raw| r.key == target && kind.is_none_or(|k| k == r.kind);
        let found = raws.iter_mut().filter(fits).min_by_key(|r| !r.kind.same_names(Kind::Item));
        let Some(raw) = found else {
            let reason = format!("patch: there is no entry \"{target}\"");
            troubles.push(Trouble { file: patch.file, line: patch.line, reason });
            continue;
        };
        let mut new = raw.clone();
        for (k, v) in patch.table {
            if k == "what" {
                continue;
            }
            if let Some(place) = patch.lines.get(&k) {
                new.lines.insert(k.clone(), place.clone());
            }
            match (new.table.get_mut(&k), v) {
                // Tables inside of an entry (food, shot) are merged field by field; lists of
                // costs are replaced as a whole.
                (Some(Value::Table(old)), Value::Table(more)) if !COUNTS.contains(&k.as_str()) => {
                    old.extend(more);
                }
                (_, v) => {
                    new.table.insert(k, v);
                }
            }
        }
        // A wrong patch changes nothing: the entry stays as it was.
        match Rules::check(&new) {
            Ok(()) => *raw = new,
            Err(reason) => {
                let (file, line) = new.place_of(&reason);
                troubles.push(Trouble { file, line, reason });
            }
        }
    }
    let ids = packs.iter().map(|p| p.id.clone()).collect();
    Rules::build(ids, raws, numbers, troubles)
}

fn to_table(value: &toml::Spanned<DeValue<'_>>) -> Result<Table, toml::de::Error> {
    serde::Deserialize::deserialize(ValueDeserializer::from(value.clone()))
}

/// Parses the files and sorts them by pack folder.
fn open<'a>(files: &'a [PackText], troubles: &mut Vec<Trouble>) -> Vec<Pack<'a>> {
    let mut folders: BTreeMap<&str, Vec<&PackText>> = BTreeMap::new();
    for f in files {
        folders.entry(f.path.split('/').next().unwrap_or_default()).or_default().push(f);
    }
    let mut out: Vec<Pack> = Vec::new();
    for (folder, mut files) in folders {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut pack = Pack { id: folder.into(), needs: Vec::new(), files: Vec::new() };
        for f in files {
            match DeTable::parse(&f.text) {
                Ok(top) => {
                    let top = top.into_inner();
                    if f.path.ends_with("/pack.adv") {
                        if let Some(DeValue::String(id)) = top.get("id").map(|v| v.get_ref()) {
                            pack.id = id.to_string();
                        }
                        if let Some(DeValue::Array(a)) = top.get("needs").map(|v| v.get_ref()) {
                            pack.needs = a
                                .iter()
                                .filter_map(|v| match v.get_ref() {
                                    DeValue::String(s) => Some(s.to_string()),
                                    _ => None,
                                })
                                .collect();
                        }
                    }
                    pack.files.push((f, top));
                }
                Err(e) => {
                    let line = e.span().map_or(0, |s| line_of(&f.text, s.start));
                    let reason = format!("not valid TOML: {}", e.message());
                    troubles.push(Trouble { file: f.path.clone(), line, reason });
                }
            }
        }
        out.push(pack);
    }
    out
}

/// Packs after the packs they need, then by name. "core" is always there.
fn order<'a>(mut packs: Vec<Pack<'a>>, troubles: &mut Vec<Trouble>) -> Vec<Pack<'a>> {
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let mut out: Vec<Pack> = Vec::new();
    loop {
        let ready = packs.iter().position(|p| {
            p.needs.iter().all(|n| n == "core" || out.iter().any(|o| o.id == *n))
        });
        let Some(i) = ready else { break };
        out.push(packs.remove(i));
    }
    for p in packs {
        let reason = format!("needs {}, which is missing; the pack is not loaded", p.needs.join(", "));
        troubles.push(Trouble { file: format!("{}/pack.adv", p.id), line: 0, reason });
    }
    out
}
