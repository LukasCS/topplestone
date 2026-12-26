//! Where the files of the game are: `packs`, `saves` and `settings.toml`, all next to the program.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub root: PathBuf,
}

impl Places {
    pub fn at(root: &Path) -> Places {
        Places { root: root.to_path_buf() }
    }

    /// The folder of the program or one above it that contains `packs`, then the current folder.
    /// Without any `packs` folder the packs inside the program are used. `None` in the browser.
    pub fn find() -> Option<Places> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let program = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let here = std::env::current_dir().ok();
        let above = program.iter().flat_map(|p| p.ancestors().take(5)).chain(here.as_deref());
        let with_packs = above.map(Places::at).find(|p| p.packs().is_some());
        with_packs.or_else(|| program.or(here).map(|root| Places { root }))
    }

    pub fn packs(&self) -> Option<PathBuf> {
        let dir = self.root.join("packs");
        dir.join("core").join("pack.toml").is_file().then_some(dir)
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.toml")
    }

    /// Every island has its own folder, so a new island never pushes out the saves of an old one.
    pub fn island(&self, seed: u64) -> PathBuf {
        self.root.join("saves").join(format!("island_{seed}"))
    }

    /// Saved islands with their seed, the one played last first.
    pub fn islands(&self) -> Vec<(u64, PathBuf)> {
        let Ok(all) = std::fs::read_dir(self.root.join("saves")) else { return Vec::new() };
        let mut found: Vec<_> = all
            .flatten()
            .filter_map(|e| {
                let seed = e.file_name().to_str()?.strip_prefix("island_")?.parse().ok()?;
                let newest = std::fs::read_dir(e.path())
                    .ok()?
                    .flatten()
                    .filter(|f| f.path().extension().is_some_and(|x| x == "tps"))
                    .filter_map(|f| f.metadata().ok()?.modified().ok())
                    .max()?;
                Some((newest, seed, e.path()))
            })
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.into_iter().map(|f| (f.1, f.2)).collect()
    }
}

/// The finished game has no text window, so the reason of a crash goes into a file.
#[cfg(not(target_arch = "wasm32"))]
pub fn note_crashes(places: Option<&Places>) {
    let Some(file) = places.map(|p| p.root.join("crash.txt")) else { return };
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("{info}\n\n{}\n", std::backtrace::Backtrace::force_capture());
        // Nothing more can be done if the disk refuses.
        let _ = std::fs::write(&file, text);
        before(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_places() {
        let root = std::env::temp_dir().join(format!("tp_places_{}", std::process::id()));
        let p = Places::at(&root);
        assert!(p.islands().is_empty() && p.packs().is_none());
        for (seed, file) in [(7, "save_000001.tps"), (9, "save_000001.tps"), (11, "notes.txt")] {
            std::fs::create_dir_all(p.island(seed)).unwrap();
            std::fs::write(p.island(seed).join(file), "x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let seeds: Vec<u64> = p.islands().into_iter().map(|i| i.0).collect();
        assert_eq!(seeds, [9, 7], "newest first, and only folders with a save");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
