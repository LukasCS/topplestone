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
    "climates/materials.toml",
    "climates/pack.toml",
    "climates/world.toml",
    "climates/prefabs/basalt_columns.toml",
    "climates/prefabs/cactus.toml",
    "climates/prefabs/cactus_ball.toml",
    "climates/prefabs/coral_ball.toml",
    "climates/prefabs/coral_fan.toml",
    "climates/prefabs/coral_tubes.toml",
    "climates/prefabs/dead_tree.toml",
    "climates/prefabs/ember_rock.toml",
    "climates/prefabs/fern.toml",
    "climates/prefabs/ice_spike.toml",
    "climates/prefabs/jungle_giant.toml",
    "climates/prefabs/jungle_tree.toml",
    "climates/prefabs/mushroom.toml",
    "climates/prefabs/palm.toml",
    "climates/prefabs/snow_drift.toml",
    "climates/prefabs/snow_pine.toml",
    "contraptions/pack.toml",
    "contraptions/prefabs/cart.toml",
    "contraptions/prefabs/crane.toml",
    "contraptions/prefabs/gate.toml",
    "contraptions/prefabs/mine_cart.toml",
    "contraptions/prefabs/windmill.toml",
    "contraptions/prefabs/wrecking_ball.toml",
    "frostwood/pack.toml",
    "frostwood/materials.toml",
    "frostwood/items.toml",
    "frostwood/world.toml",
    "frostwood/prefabs/frost_pine.toml",
    "scripted_example/pack.toml",
    "scripted_example/materials.toml",
    "scripted_example/items.toml",
];

pub fn files() -> Vec<PackFile> {
    FILES.iter().map(|&(path, text)| PackFile { path: path.into(), text: text.into() }).collect()
}
