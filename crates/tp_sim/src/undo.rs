//! Undo and redo of what the player dug and built.

use crate::{Sim, StepOut};
use std::collections::VecDeque;
use tp_core::{Change, Edits};

/// Steps that can be undone.
pub const MAX_UNDO: usize = 50;

struct Step {
    changes: Vec<Change>,
    /// Simulation step in which it was done.
    at: u64,
    /// Something fell because of it.
    fell: bool,
}

#[derive(Default)]
pub(crate) struct Undo {
    done: VecDeque<Step>,
    undone: Vec<Step>,
}

impl Undo {
    pub fn len(&self) -> usize {
        self.done.len()
    }

    /// Something came loose. It belongs to the edits since `from`.
    pub fn mark_fallen(&mut self, from: u64) {
        for s in self.done.iter_mut().rev().take_while(|s| s.at >= from) {
            s.fell = true;
        }
    }
}

impl Sim {
    /// Remembers an edit of the player. All edits of one command are one step.
    pub(crate) fn remember(&mut self, e: Edits) {
        if e.is_empty() {
            return;
        }
        self.undo.undone.clear();
        if self.undo.done.len() == MAX_UNDO {
            self.undo.done.pop_front();
        }
        self.undo.done.push_back(Step { changes: e.changes, at: self.steps, fell: false });
    }

    /// Voxels that something else changed in the meantime stay as they are.
    pub(crate) fn undo(&mut self, out: &mut StepOut) {
        let Some(s) = self.undo.done.pop_back() else { return out.say("There is nothing to undo.") };
        let mut e = Edits::new();
        for c in s.changes.iter().rev() {
            if self.world.get(c.at) == c.new {
                e.set(&mut self.world, c.at, c.old);
            }
        }
        if !self.trade(&e.changes) {
            e.undo(&mut self.world, &mut Edits::new());
            self.undo.done.push_back(s);
            return out.say("You no longer have what is needed to put it back.");
        }
        self.log.all(&e);
        if s.fell {
            out.say("Undone. What fell stays where it is.");
        }
        self.undo.undone.push(s);
    }

    pub(crate) fn redo(&mut self, out: &mut StepOut) {
        let Some(s) = self.undo.undone.pop() else { return out.say("There is nothing to redo.") };
        let mut e = Edits::new();
        for c in &s.changes {
            if self.world.get(c.at) == c.old {
                e.set(&mut self.world, c.at, c.new);
            }
        }
        if !self.trade(&e.changes) {
            e.undo(&mut self.world, &mut Edits::new());
            self.undo.undone.push(s);
            return out.say("You do not have enough for that.");
        }
        self.log.all(&e);
        self.undo.done.push_back(Step { at: self.steps, fell: false, ..s });
    }
}
