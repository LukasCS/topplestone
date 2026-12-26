//! Creatures inside the simulation: what they notice, what they break, who hits them.

use crate::edits::olds;
use crate::{Event, Sim, StepOut};
use glam::Vec3;
use tp_beasts::{Beast, Senses};
use tp_core::{Cause, Crush, Edits, Mat, Walker};

/// A body faster than this makes a creature angry when it hits.
const ANGRY_SPEED: f32 = 3.0;
/// Speed that the player gets from a charging creature.
const RAM_PUSH: f32 = 7.0;
/// Newton seconds that a ram gives to loose pieces in front.
const RAM_BODIES: f32 = 1500.0;

/// The box of a walker, lowest and highest corner.
pub(crate) fn walker_box(b: &Walker) -> (Vec3, Vec3) {
    let up = b.down.up();
    let half = (Vec3::ONE - up.abs()) * (b.width * 0.5);
    let head = b.pos + up * b.height;
    (b.pos.min(head) - half, b.pos.max(head) + half)
}

/// Distance at which a ray enters the box of a walker, if it does before `max`.
pub(crate) fn ray_meets(b: &Walker, from: Vec3, dir: Vec3, max: f32) -> Option<f32> {
    let (lo, hi) = walker_box(b);
    let (mut near, mut far) = (0.0f32, max);
    for a in 0..3 {
        if dir[a].abs() < 1e-6 {
            if from[a] < lo[a] || from[a] > hi[a] {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((lo[a] - from[a]) / dir[a], (hi[a] - from[a]) / dir[a]);
        near = near.max(t1.min(t2));
        far = far.min(t1.max(t2));
    }
    (near <= far && near < max).then_some(near)
}

impl Sim {
    /// False if the list is full or the creature is unknown.
    pub(crate) fn add_beast(&mut self, name: &str, feet: Vec3) -> bool {
        let Some(def) = self.packs.creature(name) else { return false };
        if self.beasts.len() >= self.cfg.caps.beasts {
            return false;
        }
        let number = self.beasts.iter().map(|b| b.number + 1).max().unwrap_or(0);
        self.beasts.push(Beast::new(def, number, feet));
        true
    }

    /// The player hit it with something.
    pub(crate) fn hit_beast(&mut self, number: u32, out: &mut StepOut) {
        let Some(i) = self.beasts.iter().position(|b| b.number == number) else { return };
        let at = self.beasts[i].walker.center();
        if !self.in_reach(at, out) {
            return;
        }
        let mat = self.packs.mats.find("core:stone").unwrap_or(Mat::RUBBLE);
        out.small(Event::Hit { at, mat, energy: 0.0 });
        self.impact.hurt.push((number, self.player.pos));
    }

    pub(crate) fn move_beasts(&mut self, out: &mut StepOut) {
        let red = self.packs.mats.find("core:wool_red");
        let red_wool = red.is_some() && self.tools.show == red;
        let hurt = std::mem::take(&mut self.impact.hurt);
        let mut beasts = std::mem::take(&mut self.beasts);
        for (i, b) in beasts.iter_mut().enumerate() {
            // A creature whose pack was removed stands still.
            let Some(def) = self.packs.creature(&b.key) else { continue };
            let at = b.walker.pos;
            let senses = Senses {
                player: self.player.pos,
                red_wool,
                noise: self
                    .noises
                    .iter()
                    .copied()
                    .min_by(|a, b| a.distance_squared(at).total_cmp(&b.distance_squared(at))),
                hurt_from: hurt.iter().find(|h| h.0 == b.number).map(|h| h.1),
            };
            if self.held_beast() != Some(b.number) {
                self.bodies.push_walker(i + 1, &self.world, &self.packs.mats, &mut b.walker);
            }
            let deed = b.step(
                def,
                &self.world,
                &self.packs.mats,
                &senses,
                tp_physics::move_box,
                self.steps,
                self.cfg.seed,
            );
            if b.runs_into(&self.player) {
                let push = b.facing * RAM_PUSH + b.walker.down.up() * 3.5;
                b.stun(def);
                self.bonk(push, out);
            }
            if let Some(crush) = deed.crush {
                self.ram(&crush, b.facing, out);
            }
        }
        self.beasts = beasts;
    }

    /// A charge ended at a wall.
    fn ram(&mut self, crush: &Crush, facing: Vec3, out: &mut StepOut) {
        let mut e = Edits::new();
        let plan = tp_break::crush(&self.world, &self.packs.mats, crush);
        e.apply(&mut self.world, &plan);
        self.noises.push(crush.at);
        let mat = self.world.get(tp_core::voxel_at(crush.at + facing * 0.5));
        out.events.push(Event::Hit { at: crush.at, mat, energy: 5000.0 });
        if let Some((at, mat, voxels)) = Sim::describe(olds(&e.changes)) {
            out.events.push(Event::Broke { at, mat, voxels });
            self.goal.toppled += voxels as u64;
            self.impact.remember(crush.at, 3.0, Cause::Impact, self.steps);
        }
        self.log.all(&e);
        for id in self.bodies.near(crush.at, 2.0) {
            if !self.is_sleeping_heart(id) {
                let push = facing * RAM_BODIES.min(self.bodies.mass(id) * 8.0);
                self.bodies.push(id, crush.at, push);
            }
        }
    }

    /// The physics does not report hits against creatures, so look for fast bodies near them.
    pub(crate) fn bodies_hit_beasts(&mut self) {
        for id in self.bodies.ids() {
            let speed = self.bodies.velocity(id).0;
            if speed.length() < ANGRY_SPEED || self.held() == Some(id) {
                continue;
            }
            let Some((lo, hi)) = self.bodies.bounds(id) else { continue };
            for b in &self.beasts {
                let (a, z) = walker_box(&b.walker);
                if (a - 0.1).cmple(hi).all() && (z + 0.1).cmpge(lo).all() {
                    self.impact.hurt.push((b.number, self.bodies.center(id)));
                }
            }
        }
    }
}
