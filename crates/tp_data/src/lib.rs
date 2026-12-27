//! Reads data packs: check, patch, order, reload (design chapters 8 and 14.1).
//!
//! A pack is a folder of TOML files. The base game is the pack `core` and has no special
//! rights. A mistake never stops the game: the broken entry is skipped and reported as a
//! [`Problem`] with file, line and reason. `packs/README.md` describes every file.

mod builtin;
mod files;
mod load;
mod read;
mod shapes;
mod watch;

use glam::{IVec3, Vec3};
use std::path::Path;
use tp_core::{Effect, Mat, MatTable, VoxelGrid};

pub use watch::Watcher;

/// One text file of a pack. `path` is relative to the `packs` folder, with forward slashes:
/// "core/materials.toml". The first part is the folder of the pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackFile {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub needs: Vec<String>,
}

/// A mistake in a pack. The entry is skipped and the game goes on.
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Thrown with the left button or placed with the right one. Goes off after `fuse`.
    Thrown,
}

/// A thing from `items.toml`, for example "core:blast_jar".
#[derive(Clone, Debug, PartialEq)]
pub struct ItemDef {
    pub key: String,
    pub name: String,
    pub kind: ItemKind,
    pub fuse: f32,
    pub effect: Effect,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PartShape {
    Box { min: IVec3, size: IVec3 },
    Ball { center: Vec3, radius: f32 },
    /// Stands on `base` and goes up.
    Cylinder { base: Vec3, radius: f32, height: f32 },
    Cone { base: Vec3, radius: f32, height: f32 },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PrefabPart {
    pub shape: PartShape,
    /// Air carves a hole into the parts before it.
    pub mat: Mat,
    /// Do not overwrite earlier parts.
    pub only_empty: bool,
}

/// A shape from `prefabs/*.toml`. Numbers are voxels, y is up.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabDef {
    /// "pack:file_name"
    pub key: String,
    /// The point that is put on the ground.
    pub anchor: IVec3,
    pub parts: Vec<PrefabPart>,
}

impl PrefabDef {
    /// Builds the voxels. The second value is the anchor inside the new grid.
    /// The parts are applied in order.
    pub fn build(&self) -> (VoxelGrid, IVec3) {
        let (grid, lo) = shapes::build(&self.parts);
        (grid, self.anchor - lo)
    }
}

/// What is scattered over the land, from `world.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterDef {
    pub prefab: String,
    /// For each hectare of island. They only stand where ground and height fit, so a thing
    /// that only grows high up crowds the hills.
    pub per_hectare: f32,
    pub ground: Vec<Mat>,
    /// Metres above the bottom of the world.
    pub min_height: f32,
    pub max_height: f32,
    pub min_gap: f32,
}

/// One part of a creature's body, made of small voxels.
#[derive(Clone, Debug, PartialEq)]
pub struct CreaturePart {
    /// "body", "head", "leg_fl" and so on.
    pub name: String,
    pub grid: VoxelGrid,
    /// Place of the joint in the creature's space, in metres. Feet middle = 0, front = +z.
    pub joint: Vec3,
    /// The joint inside `grid`, in metres of the part.
    pub pivot: Vec3,
}

/// A creature from `creatures/*.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct CreatureDef {
    pub key: String,
    pub name: String,
    /// Voxel edge of the parts in metres (0.0625 for the Tumbleback).
    pub voxel_m: f32,
    pub parts: Vec<CreaturePart>,
    pub width: f32,
    pub height: f32,
    pub mass: f32,
    pub walk_speed: f32,
    pub charge_speed: f32,
    pub charge_seconds: f32,
    pub curl_seconds: f32,
    pub dizzy_seconds: f32,
    pub alert_radius: f32,
    /// Crush when a charge ends at a wall.
    pub ram_radius_voxels: f32,
    pub ram_power: f32,
}

/// Everything the packs contain, checked and with all names resolved.
#[derive(Clone, Debug, Default)]
pub struct PackSet {
    pub mats: MatTable,
    pub items: Vec<ItemDef>,
    pub prefabs: Vec<PrefabDef>,
    pub scatter: Vec<ScatterDef>,
    pub creatures: Vec<CreatureDef>,
    /// In load order.
    pub packs: Vec<PackInfo>,
    /// Shown on screen and in the log.
    pub problems: Vec<Problem>,
}

impl PackSet {
    /// Reads packs from text. Materials that `keep` already knows keep their numbers, so the
    /// voxels of a running world stay right after a reload. Never fails: see `problems`.
    pub fn from_files(files: &[PackFile], keep: Option<&MatTable>) -> PackSet {
        load::load(files, keep)
    }

    /// Reads every pack folder below `dir`.
    pub fn load_dir(dir: &Path, keep: Option<&MatTable>) -> PackSet {
        let (files, mut problems) = files::read_dir(dir);
        let mut set = load::load(&files, keep);
        problems.append(&mut set.problems);
        set.problems = problems;
        set
    }

    /// The packs that are built into the program (browser, tests).
    pub fn builtin() -> PackSet {
        load::load(&builtin::files(), None)
    }

    /// The files of these packs, for readers of other things that packs can hold.
    pub fn builtin_files() -> Vec<PackFile> {
        builtin::files()
    }

    pub fn item(&self, key: &str) -> Option<&ItemDef> {
        self.items.iter().find(|i| i.key == key)
    }

    pub fn prefab(&self, key: &str) -> Option<&PrefabDef> {
        self.prefabs.iter().find(|p| p.key == key)
    }

    pub fn creature(&self, key: &str) -> Option<&CreatureDef> {
        self.creatures.iter().find(|c| c.key == key)
    }
}
