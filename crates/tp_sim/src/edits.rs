//! Who still has to hear about which voxel changes.

use std::collections::BTreeSet;
use tp_core::{Change, Edits};

/// Edits that wait for their readers. Each reader empties its own list.
#[derive(Default)]
pub(crate) struct Log {
    /// For `tp_break::after_edit`, once per world tick.
    pub rules: Edits,
    /// For `tp_cells::wake`, once per world tick.
    pub cells: Edits,
    /// For `Bodies::step`, every step.
    pub phys: Edits,
    /// For the window, every step.
    pub bricks: BTreeSet<u32>,
}

impl Log {
    /// A normal change of the world.
    pub fn all(&mut self, e: &Edits) {
        self.rules.append(e);
        self.not_rules(e);
    }

    /// A change that the break rules know already: a part they handed out was taken away, or
    /// a landed piece was announced with `ReachMap::settle`.
    pub fn not_rules(&mut self, e: &Edits) {
        self.cells.append(e);
        self.phys.append(e);
        self.bricks.extend(&e.bricks);
    }
}

/// What a change took away, for `Sim::describe`.
pub(crate) fn olds(changes: &[Change]) -> impl Iterator<Item = (glam::IVec3, tp_core::Mat)> + '_ {
    changes.iter().map(|c| (c.at, c.old))
}
