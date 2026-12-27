//! Hot reload: looks at file times. There is no file system in the browser, so there it
//! never reports a change.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// Watches the pack folder by file times. Desktop only.
#[derive(Clone, Debug)]
pub struct Watcher {
    dir: PathBuf,
    seen: u64,
}

impl Watcher {
    pub fn new(dir: &Path) -> Watcher {
        Watcher { dir: dir.to_path_buf(), seen: stamp(dir) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// True once after any file changed. The caller asks about twice per second.
    pub fn changed(&mut self) -> bool {
        let now = stamp(&self.dir);
        std::mem::replace(&mut self.seen, now) != now
    }
}

/// One number for names, sizes and times of all pack files.
fn stamp(dir: &Path) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    walk(dir, 0, &mut h);
    h.finish()
}

/// All kinds of files that a pack can have: also the rules, the machines and the scripts, which
/// this crate does not read itself.
fn walk(dir: &Path, depth: u32, h: &mut impl Hasher) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() && depth < 5 && !name.starts_with('.') {
            name.hash(h);
            walk(&e.path(), depth + 1, h);
        } else if [".toml", ".adv", ".machine", ".wasm"].iter().any(|k| name.ends_with(k)) {
            name.hash(h);
            m.len().hash(h);
            m.modified().ok().hash(h);
        }
    }
}
