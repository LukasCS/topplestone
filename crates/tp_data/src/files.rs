//! Reads the pack folder from disk. Never fails: what cannot be read becomes a problem.

use crate::{PackFile, Problem};
use std::path::Path;

/// Larger files are refused. A pack is small text.
const MAX_BYTES: u64 = 1 << 20;
const MAX_FILES: usize = 2_000;
/// packs / pack / prefabs / file, with one level to spare.
const MAX_DEPTH: u32 = 3;

pub fn read_dir(dir: &Path) -> (Vec<PackFile>, Vec<Problem>) {
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for (path, full) in list(dir, &mut problems) {
        match std::fs::metadata(&full) {
            Ok(m) if m.len() > MAX_BYTES => {
                problems.push(problem(&path, "the file is larger than 1 MB"));
                continue;
            }
            _ => {}
        }
        match std::fs::read_to_string(&full) {
            Ok(text) => files.push(PackFile { path, text }),
            Err(e) => problems.push(problem(&path, &format!("cannot read the file: {e}"))),
        }
    }
    (files, problems)
}

/// Every `.toml` file below `dir` as (pack path, real path), sorted by pack path.
pub fn list(dir: &Path, problems: &mut Vec<Problem>) -> Vec<(String, std::path::PathBuf)> {
    let mut out = Vec::new();
    walk(dir, "", 0, &mut out, problems);
    out.sort();
    out
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: u32,
    out: &mut Vec<(String, std::path::PathBuf)>,
    problems: &mut Vec<Problem>,
) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            let name = if prefix.is_empty() { "packs" } else { prefix };
            problems.push(problem(name, &format!("cannot read the folder: {e}")));
            return;
        }
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let full = entry.path();
        if full.is_dir() {
            if depth < MAX_DEPTH {
                walk(&full, &path, depth + 1, out, problems);
            }
        } else if name.ends_with(".toml") && depth > 0 {
            if out.len() >= MAX_FILES {
                problems.push(problem(&path, "too many files; the rest is not read"));
                return;
            }
            out.push((path, full));
        }
    }
}

fn problem(file: &str, reason: &str) -> Problem {
    Problem { file: file.to_string(), line: 0, reason: reason.to_string() }
}
