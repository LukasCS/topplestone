//! The packs that are compiled into the program. A new file in `packs/` must be added to
//! this list; the test `data_builtin` fails if it is forgotten.

use crate::PackFile;

macro_rules! packs {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../packs/", $path)))),*]
    };
}

const FILES: &[(&str, &str)] = packs![
    "core/pack.toml",
    "core/materials.toml",
    "core/items.toml",
    "core/world.toml",
    "core/prefabs/boulder.toml",
    "core/prefabs/bush.toml",
    "core/prefabs/oak.toml",
    "core/prefabs/oak_small.toml",
    "core/prefabs/oak_tall.toml",
    "core/creatures/tumbleback.toml",
    "frostwood/pack.toml",
    "frostwood/materials.toml",
    "frostwood/items.toml",
    "frostwood/world.toml",
    "frostwood/prefabs/frost_pine.toml",
];

pub fn files() -> Vec<PackFile> {
    FILES.iter().map(|&(path, text)| PackFile { path: path.into(), text: text.into() }).collect()
}
