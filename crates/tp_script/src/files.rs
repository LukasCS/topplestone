//! Finds `script.wasm` in the pack folders and loads it again when it changes. Desktop only:
//! the browser has no files, there the game calls [`ScriptHost::add`] with built-in bytes.

use crate::ScriptHost;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file name of a script inside of its pack folder.
pub const SCRIPT: &str = "script.wasm";

/// A pack that has a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFile {
    pub pack: String,
    pub name: String,
    pub path: PathBuf,
}

/// The two fields of `pack.toml` that are needed here. The pack reader checks the rest.
#[derive(Deserialize)]
pub struct Meta {
    pub id: String,
    pub name: Option<String>,
}

/// Reads `pack.toml` of one pack folder.
pub fn meta(folder: &Path) -> Option<Meta> {
    let text = std::fs::read_to_string(folder.join("pack.toml")).ok()?;
    toml::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
}

/// All packs with a script below `packs`, by name of the pack.
pub fn find(packs: &Path) -> Vec<ScriptFile> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(packs).into_iter().flatten().flatten() {
        let path = entry.path().join(SCRIPT);
        if path.is_file()
            && let Some(m) = meta(&entry.path())
        {
            out.push(ScriptFile { name: m.name.unwrap_or_else(|| m.id.clone()), pack: m.id, path });
        }
    }
    out.sort_by(|a, b| a.pack.cmp(&b.pack));
    out
}

type Stamp = (u64, Option<SystemTime>);

/// Keeps a [`ScriptHost`] equal to the files on the disk.
#[derive(Clone, Debug)]
pub struct Watcher {
    dir: PathBuf,
    seen: BTreeMap<String, Stamp>,
}

impl Watcher {
    pub fn new(packs: &Path) -> Watcher {
        Watcher { dir: packs.to_path_buf(), seen: BTreeMap::new() }
    }

    /// Loads new and changed scripts and removes the ones that are gone. Gives the packs whose
    /// script was loaded. Call it at the start and then about twice per second.
    ///
    /// `order`: ids of the loaded packs in load order. Other packs are left out.
    pub fn update(&mut self, order: &[String], host: &mut ScriptHost) -> Vec<String> {
        let mut loaded = Vec::new();
        let mut now = BTreeMap::new();
        let found = find(&self.dir);
        for id in order {
            let Some(f) = found.iter().find(|f| f.pack == *id) else { continue };
            let Ok(info) = std::fs::metadata(&f.path) else { continue };
            let stamp = (info.len(), info.modified().ok());
            if self.seen.get(id) != Some(&stamp) {
                // A file that is much too large is not read to its end. The host says why.
                let max = host.limits().file_bytes as u64 + 1;
                // If it cannot be read, perhaps the compiler still writes it: next time.
                let Ok(wasm) = read_up_to(&f.path, max) else { continue };
                host.add(id, &f.name, &wasm);
                loaded.push(id.clone());
            }
            now.insert(id.clone(), stamp);
        }
        for id in self.seen.keys() {
            if !order.contains(id) || !found.iter().any(|f| f.pack == *id) {
                host.remove(id);
            }
        }
        self.seen = now;
        loaded
    }
}

fn read_up_to(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    std::fs::File::open(path)?.take(max).read_to_end(&mut out)?;
    Ok(out)
}
