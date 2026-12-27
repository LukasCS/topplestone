//! Sand, rubble, fresh water, sea and fire (design chapters 7.2 to 7.4).
//!
//! How it works:
//! - [`CellState`] remembers which voxels are awake. A quiet world has empty lists and costs nothing.
//! - [`step`] looks at every awake voxel once, moves it or lets it sleep.
//! - [`wake`] reads the edits of the whole tick, no matter who made them, and wakes everything
//!   that may be able to move now. So the caller must give **all** edits of a tick to `wake`,
//!   also those of `step`. Without that, falling sand stops in the air.
//!
//! The sea level comes from `w.info().sea_level`. Down comes from `w.down_at(voxel)`.
//!
//! On the planet a place beside a face has two names. Reading understands both; everything that
//! is remembered here (awake voxels, surfaces, flames) and every edit has the true address.

mod bucket;
mod fire;
mod flow;
mod level;
mod ponds;
mod set;

pub use bucket::{BUCKET_VOXELS, pour, scoop};
pub use fire::{FIRE_EVERY, douse_ball, ignite, ignite_ball, take_fire};
pub use flow::{SIGHT, wake, wake_bricks};

use glam::IVec3;
use set::VoxelSet;
use tp_core::{Caps, Edits, Mat, MatKind, MatTable, VoxelGrid};

/// What the rules need to know about a material.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Class {
    Air,
    Solid,
    Grain,
    Liquid,
    Sea,
    /// The state has not seen the material table yet. Handled like a solid that may be a grain.
    Unknown,
}

impl Class {
    fn of(kind: MatKind) -> Class {
        match kind {
            MatKind::Air => Class::Air,
            MatKind::Solid => Class::Solid,
            MatKind::Grain => Class::Grain,
            MatKind::Liquid => Class::Liquid,
            MatKind::Sea => Class::Sea,
        }
    }

    /// A grain can move into it.
    fn lets_grains_in(self) -> bool {
        matches!(self, Class::Air | Class::Liquid | Class::Sea)
    }

    /// It can move by itself.
    fn moves(self) -> bool {
        matches!(self, Class::Grain | Class::Liquid | Class::Unknown)
    }
}

/// Lists of active voxels. A quiet world has empty lists and costs nothing.
#[derive(Clone, Debug)]
pub struct CellState {
    caps: Caps,
    /// Copy of the material kinds, because `wake` gets no material table. Renewed by `step`.
    classes: [Class; 256],
    awake: VoxelSet,
    /// Water surfaces that changed: `level.rs` still has to look at them.
    surfaces: VoxelSet,
    /// Work space of `level.rs`, empty between ticks.
    seen: VoxelSet,
    /// Where fresh water can be at all.
    ponds: ponds::Ponds,
    fire: fire::Fire,
}

impl Default for CellState {
    fn default() -> Self {
        CellState::new(Caps::default())
    }
}

impl CellState {
    pub fn new(caps: Caps) -> CellState {
        let mut classes = [Class::Unknown; 256];
        for (m, _) in MatTable::new().iter() {
            classes[m.0 as usize] = Class::Solid;
        }
        classes[Mat::AIR.0 as usize] = Class::Air;
        classes[Mat::SEA.0 as usize] = Class::Sea;
        classes[Mat::WATER.0 as usize] = Class::Liquid;
        classes[Mat::RUBBLE.0 as usize] = Class::Grain;
        CellState {
            caps,
            classes,
            awake: VoxelSet::default(),
            surfaces: VoxelSet::default(),
            seen: VoxelSet::default(),
            ponds: ponds::Ponds::default(),
            fire: fire::Fire::default(),
        }
    }

    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    /// Voxels that the next tick will look at. Never more than `Caps::cells`.
    /// Zero means that nothing at all is awake.
    pub fn active(&self) -> usize {
        self.all_awake().min(self.caps.cells)
    }

    /// Awake voxels above the cap. They keep their place and get their turn in later ticks.
    pub fn waiting(&self) -> usize {
        self.all_awake() - self.active()
    }

    /// Burning world voxels, in a fixed order. For drawing, sound and saving.
    pub fn burning(&self) -> &[IVec3] {
        self.fire.voxels()
    }

    pub fn is_burning(&self, at: IVec3) -> bool {
        self.fire.contains(at)
    }

    fn learn(&mut self, t: &MatTable) {
        self.classes = std::array::from_fn(|i| Class::of(t.kind(Mat(i as u8))));
    }

    fn all_awake(&self) -> usize {
        self.awake.len() + self.surfaces.len()
    }

    #[inline]
    fn class(&self, m: Mat) -> Class {
        self.classes[m.0 as usize]
    }
}

/// One world tick (20 per second). Moves grains and water, spreads the sea and, on every
/// fourth tick, runs the fire. All changes go through `e`. Afterwards the caller gives the
/// same edits to `wake`, together with all other edits of the tick.
pub fn step(w: &mut VoxelGrid, t: &MatTable, s: &mut CellState, tick: u64, seed: u64, e: &mut Edits) {
    if s.all_awake() == 0 && s.fire.voxels().is_empty() {
        return;
    }
    s.learn(t);
    let moved = level::run(w, s, e);
    let left = s.caps.cells.saturating_sub(moved).max(1);
    flow::run(w, s, left, tick, seed, e);
    if tick.is_multiple_of(FIRE_EVERY) {
        fire::run(w, t, s, tick, seed, e);
    }
}
