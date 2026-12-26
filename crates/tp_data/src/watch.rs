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
    for (path, full) in crate::files::list(dir, &mut Vec::new()) {
        path.hash(&mut h);
        if let Ok(m) = std::fs::metadata(full) {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    h.finish()
}
