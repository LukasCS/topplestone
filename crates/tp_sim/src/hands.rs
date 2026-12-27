//! Holding, putting down and throwing of pieces, the Heart and creatures.

use crate::{HeartState, STEP, Sim, StepOut, Target};
use glam::{Quat, Vec3};
use std::collections::HashMap;
use tp_core::WorldInfo;

/// The heaviest thing that can be carried, in kilograms.
pub const MAX_CARRY: f32 = 500.0;
/// Things can be picked up from this far.
const GRAB_M: f32 = 6.0;
const NEAREST: f32 = 1.5;
const FURTHEST: f32 = 6.0;
const NORMAL: f32 = 3.0;
/// A throw gives this many newton seconds, but not more than this speed.
const THROW_PUSH: f32 = 900.0;
const THROW_SPEED: f32 = 14.0;
/// The hand lets go when the thing is stuck this far away for half a second.
const STRETCH_M: f32 = 3.0;

#[derive(Copy, Clone, Debug)]
pub(crate) enum Held {
    Body { id: tp_core::BodyId, away: f32, rot: Quat, stuck: f32 },
    Beast { number: u32, away: f32 },
}

impl Sim {
    pub(crate) fn is_sleeping_heart(&self, id: tp_core::BodyId) -> bool {
        self.hearts.iter().any(|h| matches!(h.state, HeartState::Falling { body, .. } if body == id))
    }

    pub(crate) fn grab(&mut self, out: &mut StepOut) {
        if self.held.is_some() {
            return self.drop_held();
        }
        let Some(aim) = self.aim(GRAB_M) else { return };
        match aim.target {
            Target::Beast(number) => {
                if let Some(b) = self.beasts.iter_mut().find(|b| b.number == number) {
                    if b.hold() {
                        self.held = Some(Held::Beast { number, away: NORMAL });
                    } else {
                        out.say("It is too angry for that.");
                    }
                }
            }
            Target::Body(id, _) => self.take(id, out),
            Target::Critter(_) => out.say("It does not want to be carried."),
            Target::World(at) => {
                if self.world.get(at) == tp_core::Mat::HEART {
                    return out.say("The Heart sleeps. It wakes when it falls 8 metres.");
                }
                // A piece that has landed is ground now, but it can still be picked up.
                if let Some(piece) = self.pieces.landed_at(&self.world, at)
                    && self.bodies.has_room()
                    && let Some(id) = self.lift(&piece, out)
                {
                    self.take(id, out);
                }
            }
        }
    }

    fn take(&mut self, id: tp_core::BodyId, out: &mut StepOut) {
        if self.is_sleeping_heart(id) {
            return out.say("The Heart sleeps. It wakes when it falls 8 metres.");
        }
        if self.bodies.mass(id) > MAX_CARRY {
            return out.say("That is too heavy to carry. Break it into smaller pieces.");
        }
        let rot = self.bodies.pose(id).1;
        self.held = Some(Held::Body { id, away: NORMAL, rot, stuck: 0.0 });
    }

    pub(crate) fn adjust_held(&mut self, nearer: f32, turn: Quat) {
        match &mut self.held {
            Some(Held::Body { away, rot, .. }) => {
                if nearer.is_finite() {
                    *away = (*away + nearer).clamp(NEAREST, FURTHEST);
                }
                if turn.is_finite() && turn.length_squared() > 1e-6 {
                    *rot = (turn.normalize() * *rot).normalize();
                }
            }
            Some(Held::Beast { away, .. }) if nearer.is_finite() => {
                *away = (*away + nearer).clamp(NEAREST, FURTHEST);
            }
            _ => {}
        }
    }

    pub(crate) fn drop_held(&mut self) {
        match self.held.take() {
            Some(Held::Body { id, .. }) => {
                // Put down, not thrown: the swing of the hand does not count.
                let vel = self.bodies.velocity(id).0;
                self.bodies.release(id, -vel * 0.8);
            }
            Some(Held::Beast { number, .. }) => self.free_beast(number, Vec3::ZERO),
            None => {}
        }
    }

    pub(crate) fn throw_held(&mut self) {
        let Some(held) = self.held.take() else { return };
        let speed = |mass: f32| (THROW_PUSH / mass.max(1.0)).min(THROW_SPEED);
        match held {
            Held::Body { id, .. } => {
                let push = self.look * speed(self.bodies.mass(id));
                self.bodies.release(id, push);
            }
            Held::Beast { number, .. } => {
                let mass = self.beasts.iter().find(|b| b.number == number);
                let mass = mass.and_then(|b| self.packs.creature(&b.key)).map_or(200.0, |d| d.mass);
                // It helps by kicking, so it flies a little better than a stone.
                let up = self.player.up;
                self.free_beast(number, self.look * (speed(mass) * 1.6) + up * 2.0);
            }
        }
    }

    fn free_beast(&mut self, number: u32, vel: Vec3) {
        if let Some(b) = self.beasts.iter_mut().find(|b| b.number == number) {
            b.release(vel);
        }
    }

    /// Called before every physics step.
    pub(crate) fn carry(&mut self, out: &mut StepOut) {
        let eye = self.player.eye();
        match self.held {
            Some(Held::Body { id, away, rot, stuck }) => {
                if !self.bodies.contains(id) {
                    self.held = None;
                    return;
                }
                let place = eye + self.look * away;
                let far = self.bodies.center(id).distance(place) > STRETCH_M;
                let stuck = if far { stuck + STEP } else { 0.0 };
                self.held = Some(Held::Body { id, away, rot, stuck });
                if stuck > 0.5 {
                    self.drop_held();
                    return out.say("It got stuck and slipped out of your hands.");
                }
                self.bodies.hold(id, place, rot);
            }
            Some(Held::Beast { number, away }) => {
                let up = self.player.up;
                // Not through walls.
                let free = self.world.raycast(&self.packs.mats, eye, self.look, away + 0.8);
                let away = free.map_or(away, |h| (h.distance - 0.8).clamp(0.3, away));
                let Some(b) = self.beasts.iter_mut().find(|b| b.number == number) else {
                    self.held = None;
                    return;
                };
                let goal = eye + self.look * away - up * (b.walker.height * 0.5);
                b.carry(b.walker.pos.lerp(goal, 0.3));
            }
            None => {}
        }
    }

    /// How much of his speed the player keeps with what he carries.
    pub(crate) fn load(&self) -> f32 {
        let mass = match self.held {
            Some(Held::Body { id, .. }) => self.bodies.mass(id),
            Some(Held::Beast { .. }) => 180.0,
            None => 0.0,
        };
        1.0 - 0.4 * (mass / MAX_CARRY).min(1.0)
    }

    /// Takes a landed piece out of the ground again.
    fn lift(&mut self, piece: &tp_break::Loose, out: &mut StepOut) -> Option<tp_core::BodyId> {
        // Fire on it, by voxel, before the voxels are gone.
        let burning = tp_cells::take_fire(&mut self.cells, piece.voxels());
        let mut e = tp_core::Edits::new();
        let mut p = tp_break::take_out(&mut self.world, piece, &mut e);
        p.burning = burning.into_iter().filter_map(|v| crate::pieces::to_local(&p, v)).collect();
        self.log.all(&e);
        let id = self.bodies.add(&self.packs.mats, p, Vec3::ZERO, Vec3::ZERO)?;
        out.added.push(id);
        Some(id)
    }
}

/// Landed pieces that are light enough to be picked up again: which voxels they became.
#[derive(Default)]
pub(crate) struct Landed {
    list: std::collections::VecDeque<HashMap<glam::IVec3, tp_core::Mat>>,
}

impl Landed {
    const MOST: usize = 64;

    pub fn add(&mut self, changes: &[tp_core::Change]) {
        if self.list.len() == Self::MOST {
            self.list.pop_front();
        }
        self.list.push_back(changes.iter().map(|c| (c.at, c.new)).collect());
    }

    /// The piece that owns this voxel, if all of it is still there.
    pub fn find(&mut self, w: &tp_core::VoxelGrid, at: glam::IVec3) -> Option<tp_break::Loose> {
        let i = self.list.iter().rposition(|p| p.contains_key(&at))?;
        let piece = self.list.remove(i)?;
        if !piece.iter().all(|(&v, &m)| w.get(v) == m) {
            return None;
        }
        let mut leaves: std::collections::BTreeMap<[i32; 3], u64> = Default::default();
        for v in piece.keys() {
            let p = *v & 3;
            *leaves.entry(tp_core::leaf_of_voxel(*v).to_array()).or_default() |= 1 << tp_core::leaf_bit(p.x, p.y, p.z);
        }
        let leaves = leaves.into_iter().map(|(l, m)| (l.into(), m)).collect();
        Some(tp_break::Loose { leaves, cause: tp_core::Cause::Cut })
    }
}

/// Middle of the 2 x 2 x 2 voxels of a Heart whose lowest corner is `at`, in the metres of its
/// grid.
pub(crate) fn heart_middle(info: &WorldInfo, at: glam::IVec3) -> Vec3 {
    info.point(at.as_dvec3() + 1.0)
}
