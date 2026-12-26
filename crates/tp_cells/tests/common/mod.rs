//! A small world with the cell rules running in it, the way `tp_sim` runs them.
#![allow(dead_code)]

use glam::IVec3;
use tp_cells::{CellState, step, wake};
use tp_core::testkit;
use tp_core::{Caps, Edits, Mat, MatTable, VoxelGrid};

pub struct Room {
    pub w: VoxelGrid,
    pub t: MatTable,
    pub s: CellState,
    pub tick: u64,
    pub seed: u64,
}

impl Room {
    pub fn new(w: VoxelGrid) -> Room {
        Room { w, t: testkit::materials(), s: CellState::new(Caps::DESKTOP), tick: 0, seed: 1 }
    }

    /// 64 x 64 x 64 m, ground at voxel layer 32.
    pub fn flat() -> Room {
        Room::new(testkit::flat_64(&testkit::materials()))
    }

    pub fn mat(&self, name: &str) -> Mat {
        testkit::mat(&self.t, name)
    }

    /// Gives edits from outside to the rules, like the simulation does at the end of a tick.
    pub fn finish(&mut self, e: Edits) {
        wake(&mut self.s, &self.w, &e);
    }

    pub fn set(&mut self, at: [i32; 3], m: Mat) {
        let mut e = Edits::new();
        e.set(&mut self.w, at.into(), m);
        self.finish(e);
    }

    /// A box of one material, as normal edits.
    pub fn fill(&mut self, lo: [i32; 3], hi: [i32; 3], m: Mat) {
        let mut e = Edits::new();
        for y in lo[1]..hi[1] {
            for z in lo[2]..hi[2] {
                for x in lo[0]..hi[0] {
                    e.set(&mut self.w, IVec3::new(x, y, z), m);
                }
            }
        }
        self.finish(e);
    }

    pub fn tick(&mut self) -> Edits {
        let mut e = Edits::new();
        step(&mut self.w, &self.t, &mut self.s, self.tick, self.seed, &mut e);
        self.tick += 1;
        wake(&mut self.s, &self.w, &e);
        e
    }

    pub fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    /// Lets it go to sleep and checks that it did not change.
    pub fn settle(&mut self, ticks: usize) {
        let hash = self.w.hash();
        self.run(ticks);
        assert_eq!(self.w.hash(), hash, "it should lie still");
        assert_eq!(self.s.active(), 0);
    }

    /// Everything sleeps, as if the world had just been made.
    pub fn forget(&mut self) {
        self.s = CellState::new(Caps::DESKTOP);
    }

    pub fn run_until_quiet(&mut self, max: usize) -> usize {
        for n in 0..max {
            if self.s.active() == 0 && self.s.burning().is_empty() {
                return n;
            }
            self.tick();
        }
        panic!("still {} awake and {} burning after {max} ticks", self.s.active(), self.s.burning().len());
    }

    pub fn count(&self, m: Mat) -> usize {
        self.w.filled().filter(|c| c.1 == m).count()
    }

    /// First and last voxel of a material.
    pub fn bounds(&self, m: Mat) -> (IVec3, IVec3) {
        self.w.filled().filter(|c| c.1 == m).fold((IVec3::MAX, IVec3::MIN), |(lo, hi), (v, _)| {
            (lo.min(v), hi.max(v))
        })
    }

    /// Lowest and highest top of a material over an area of x and z.
    pub fn tops(&self, m: Mat, lo: [i32; 2], hi: [i32; 2]) -> (i32, i32) {
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        for z in lo[1]..hi[1] {
            for x in lo[0]..hi[0] {
                let top = (0..self.w.size_voxels().y).rev().find(|&y| self.w.get(IVec3::new(x, y, z)) == m);
                let top = top.unwrap_or(-1);
                (low, high) = (low.min(top), high.max(top));
            }
        }
        (low, high)
    }

    pub fn nothing_hangs(&self, m: Mat) {
        for (v, _) in self.w.filled().filter(|c| c.1 == m) {
            assert!(!self.w.get(v - IVec3::Y).is_air(), "it hangs at {v}");
        }
    }
}
