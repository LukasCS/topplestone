//! Which voxels move together. A search from voxel to voxel that stops at the parts that join
//! two things, and at the ground.

use glam::IVec3;
use std::collections::{HashMap, VecDeque};
use tp_core::{Caps, LEAF_V, Mat, MatKind, MatTable, VoxelGrid, leaf_bit};

/// Down comes last, so that a search on a stack goes down first and finds the ground fast.
pub(crate) const STEPS: [IVec3; 6] =
    [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::NEG_Y];

/// A set of voxels, one word for each 1 m block.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cells {
    leaves: HashMap<IVec3, u64>,
    pub count: u32,
}

fn bit(v: IVec3) -> u64 {
    let p = v & 3;
    1 << leaf_bit(p.x, p.y, p.z)
}

impl Cells {
    pub fn has(&self, v: IVec3) -> bool {
        self.leaves.get(&(v >> 2)).is_some_and(|m| m & bit(v) != 0)
    }

    /// True if it was not there before.
    pub fn add(&mut self, v: IVec3) -> bool {
        let m = self.leaves.entry(v >> 2).or_default();
        let new = *m & bit(v) == 0;
        *m |= bit(v);
        self.count += new as u32;
        new
    }

    pub fn remove(&mut self, v: IVec3) {
        if let Some(m) = self.leaves.get_mut(&(v >> 2))
            && *m & bit(v) != 0
        {
            *m &= !bit(v);
            self.count -= 1;
        }
    }

    pub fn add_all(&mut self, other: &Cells) {
        for v in other.voxels() {
            self.add(v);
        }
    }

    /// In a fixed order, so that two equal runs give equal results.
    pub fn leaves(&self) -> Vec<(IVec3, u64)> {
        let mut all: Vec<_> = self.leaves.iter().filter(|l| *l.1 != 0).map(|(&l, &m)| (l, m)).collect();
        all.sort_unstable_by_key(|(l, _)| (l.y, l.z, l.x));
        all
    }

    pub fn voxels(&self) -> impl Iterator<Item = IVec3> {
        self.leaves().into_iter().flat_map(|(leaf, m)| {
            (0..64).filter(move |b| m >> b & 1 == 1).map(move |b| {
                leaf * LEAF_V + IVec3::new(b & 3, b >> 4, b >> 2 & 3)
            })
        })
    }
}

/// Why a search did not end in a part that can move.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Ground,
    TooBig,
}

/// The lowest layer, and what lies on sand or snow: such a floor carries houses too.
pub(crate) fn is_ground(w: &VoxelGrid, t: &MatTable, v: IVec3, m: Mat) -> bool {
    let info = w.info();
    m == Mat::BEDROCK
        || info.is_anchor(v)
        || info.step(v, IVec3::NEG_Y).is_some_and(|b| t.kind(w.get(b)) == MatKind::Grain)
}

/// All solids that are connected with `starts` through sides. `skip` says where the search
/// may not go.
pub(crate) fn flood(
    w: &VoxelGrid,
    t: &MatTable,
    starts: &[IVec3],
    skip: &dyn Fn(IVec3, Mat) -> bool,
) -> Result<Cells, Stop> {
    search(w, t, starts, skip, true)
}

/// The same, but for things that will be lifted off: only the lowest layer of the world is
/// ground, and not what lies on sand.
pub(crate) fn flood_loose(
    w: &VoxelGrid,
    t: &MatTable,
    starts: &[IVec3],
    skip: &dyn Fn(IVec3, Mat) -> bool,
) -> Result<Cells, Stop> {
    search(w, t, starts, skip, false)
}

fn search(
    w: &VoxelGrid,
    t: &MatTable,
    starts: &[IVec3],
    skip: &dyn Fn(IVec3, Mat) -> bool,
    sand: bool,
) -> Result<Cells, Stop> {
    let info = w.info();
    let mut out = Cells::default();
    let mut todo = Vec::new();
    let mut look = |v: IVec3, todo: &mut Vec<IVec3>| -> Result<(), Stop> {
        let m = w.get(v);
        // Sand carries, but it is never part of a thing that moves.
        if t.kind(m) != MatKind::Solid || skip(v, m) || !out.add(v) {
            return Ok(());
        }
        if m == Mat::BEDROCK || info.is_anchor(v) || sand && is_ground(w, t, v, m) {
            return Err(Stop::Ground);
        }
        if out.count > Caps::MAX_BODY_VOXELS {
            return Err(Stop::TooBig);
        }
        todo.push(v);
        Ok(())
    };
    for &s in starts {
        look(s, &mut todo)?;
    }
    while let Some(v) = todo.pop() {
        for d in STEPS {
            if let Some(n) = info.step(v, d) {
                look(n, &mut todo)?;
            }
        }
    }
    Ok(out)
}

/// The shortest way through solids from `starts` to the ground, for showing the player where
/// a thing is still held. Gives up after 60,000 voxels and then returns what is known: nothing.
pub(crate) fn way_to_ground(
    w: &VoxelGrid,
    t: &MatTable,
    starts: &[IVec3],
    skip: &dyn Fn(IVec3) -> bool,
) -> Vec<IVec3> {
    const MOST: usize = 60_000;
    let info = w.info();
    let mut from: HashMap<IVec3, IVec3> = HashMap::new();
    let mut todo: VecDeque<IVec3> = VecDeque::new();
    for &s in starts {
        if t.kind(w.get(s)) == MatKind::Solid && !skip(s) && from.insert(s, s).is_none() {
            todo.push_back(s);
        }
    }
    while let Some(v) = todo.pop_front() {
        if is_ground(w, t, v, w.get(v)) {
            let mut way = vec![v];
            let mut at = v;
            while from[&at] != at {
                at = from[&at];
                way.push(at);
            }
            way.reverse();
            return way;
        }
        if from.len() > MOST {
            break;
        }
        for d in STEPS.into_iter().rev() {
            if let Some(n) = info.step(v, d)
                && t.kind(w.get(n)) == MatKind::Solid
                && !skip(n)
                && !from.contains_key(&n)
            {
                from.insert(n, v);
                todo.push_back(n);
            }
        }
    }
    Vec::new()
}
