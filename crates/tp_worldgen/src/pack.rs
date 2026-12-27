//! The pack `climates`: ground, plants and stones of the planet, as plain pack files. They lie
//! in `pack/climates` of this crate and can be copied to `packs/` as they are.

use tp_data::PackFile;

macro_rules! files {
    ($($path:literal),* $(,)?) => {
        [$(PackFile {
            path: $path.to_string(),
            text: include_str!(concat!("../pack/", $path)).to_string(),
        }),*]
    };
}

/// All files of the pack, for `PackSet::from_files`.
pub fn climate_pack() -> Vec<PackFile> {
    files![
        "climates/pack.toml",
        "climates/materials.toml",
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
    ]
    .into()
}
