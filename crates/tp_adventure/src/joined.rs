//! Joins the rules to the voxel grid and the pack reader of the game (feature `joined`).
//! This is the only file that knows `tp_core` and `tp_data`.

use crate::World;
use crate::beasts::{Body, BodyPart};
use crate::pack::PackText;
use crate::shell::Shell;
use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use tp_core::{Mat, MatKind, MatTable, VoxelGrid};
use tp_data::{CreatureDef, PackFile, PackSet, Problem};

/// The world of the game as the rules see it: the flat island or the round planet.
pub struct Voxels<'a> {
    pub grid: &'a VoxelGrid,
    pub mats: &'a MatTable,
}

impl Voxels<'_> {
    fn get(&self, at: Vec3) -> Mat {
        self.grid.get(self.grid.info().voxel_at(at))
    }
}

impl World for Voxels<'_> {
    fn down(&self, at: Vec3) -> Vec3 {
        -self.grid.info().up_at(at)
    }
    fn height(&self, at: Vec3) -> f32 {
        self.grid.info().height(at)
    }
    fn solid(&self, at: Vec3) -> bool {
        self.mats.is_solid(self.get(at))
    }
    fn wet(&self, at: Vec3) -> bool {
        matches!(self.mats.kind(self.get(at)), MatKind::Liquid | MatKind::Sea)
    }
    fn material(&self, at: Vec3) -> Option<&str> {
        let m = self.get(at);
        (!m.is_air()).then(|| self.mats.get(m).key.as_str())
    }
}

/// The body files of the packs in the form that `tp_data` reads: `bodies/x.adv` becomes
/// `creatures/x.toml` of the same pack. Give them to `PackSet::from_files` together with the
/// files of the other packs.
pub fn body_files(files: &[PackText]) -> Vec<PackFile> {
    let mut out = Vec::new();
    for f in files {
        let Some((pack, name)) = f.path.split_once('/') else { continue };
        if name == "pack.adv" {
            out.push(PackFile { path: format!("{pack}/pack.toml"), text: f.text.clone() });
        } else if let Some(body) = name.strip_prefix("bodies/").and_then(|n| n.strip_suffix(".adv")) {
            out.push(PackFile { path: format!("{pack}/creatures/{body}.toml"), text: f.text.clone() });
        }
    }
    out
}

/// The voxels of a creature as the fight rules need them.
pub fn body_of(def: &CreatureDef, mats: &MatTable) -> Body {
    let part = |p: &tp_data::CreaturePart| BodyPart {
        name: p.name.clone(),
        joint: p.joint,
        pivot: p.pivot,
        shell: Shell::new(p.grid.size_voxels(), def.voxel_m, |v: IVec3| {
            let m = p.grid.get(v);
            // Empty is 0, and even the softest material is something.
            if m.is_air() { 0 } else { mats.toughness(m).max(1) }
        }),
    };
    Body { parts: def.parts.iter().map(part).collect() }
}

/// Reads the bodies of the adventure packs. `others` = the files of the packs whose
/// materials they use (`core`). Returns the models for drawing, the bodies for
/// [`crate::Adventure::ready`], and mistakes.
pub fn load_bodies(others: &[PackFile], files: &[PackText]) -> (PackSet, BTreeMap<String, Body>, Vec<Problem>) {
    let mut all = others.to_vec();
    all.extend(body_files(files));
    let set = PackSet::from_files(&all, None);
    let bodies = set.creatures.iter().map(|c| (c.key.clone(), body_of(c, &set.mats))).collect();
    let problems = set.problems.clone();
    (set, bodies, problems)
}
