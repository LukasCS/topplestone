//! What happens when things hit each other: damage, noise, splashes.

use crate::edits::olds;
use crate::{Event, Sim, StepOut};
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet};
use tp_core::{BodyId, Cause, Change, Crush, Edits, Mat, VOXEL_M};
use tp_physics::{BodyHit, PhysOut, Struck};

/// Steps after a blast in which new pieces still get its push and its name.
const FRESH: u64 = 9;
/// Joule from which a hit is worth a sound.
const HEARD: f32 = 60.0;
const LOUD: f32 = 20_000.0;
/// Sounds of hits in one step.
const MOST_HEARD: usize = 6;
/// A piece knocks the player over from this speed and mass on.
const BONK_SPEED: f32 = 4.0;
const BONK_MASS: f32 = 15.0;

struct Recent {
    at: Vec3,
    radius: f32,
    cause: Cause,
    step: u64,
}

#[derive(Default)]
pub(crate) struct Impact {
    crushes_left: usize,
    /// Crushes of this tick, in the space of each body.
    damage: BTreeMap<BodyId, Vec<Crush>>,
    /// Creatures that were hit, and from where.
    pub hurt: Vec<(u32, Vec3)>,
    recent: Vec<Recent>,
    /// Place, radius, power and step of blasts.
    pub pushes: Vec<(Vec3, f32, f32, u64)>,
    wet: BTreeSet<BodyId>,
}

impl Impact {
    pub fn new_tick(&mut self, crushes: usize) {
        self.crushes_left = crushes;
    }

    pub fn remember(&mut self, at: Vec3, radius: f32, cause: Cause, step: u64) {
        self.recent.retain(|r| step - r.step <= FRESH);
        self.recent.push(Recent { at, radius, cause, step });
    }

    /// A blast or impact that explains why something came loose here.
    pub fn cause_at(&self, at: Vec3, step: u64) -> Option<Cause> {
        let near = |r: &&Recent| step - r.step <= FRESH && r.at.distance(at) < r.radius;
        self.recent.iter().rev().find(near).map(|r| r.cause)
    }

    pub fn fresh_pushes(&mut self, step: u64) -> Vec<(Vec3, f32, f32)> {
        self.pushes.retain(|p| step - p.3 <= FRESH);
        self.pushes.iter().map(|p| (p.0, p.1, p.2)).collect()
    }

    pub fn forget(&mut self, id: BodyId) {
        self.damage.remove(&id);
        self.wet.remove(&id);
    }
}

/// Share of the speed that a body keeps after it broke through something of this toughness.
fn kept_speed(toughness: f32) -> f32 {
    (0.92 - toughness * 0.007).clamp(0.3, 0.9)
}

impl Sim {
    pub(crate) fn impacts(&mut self, phys: &PhysOut, out: &mut StepOut) {
        let mut heard = 0;
        let mut through: BTreeMap<BodyId, f32> = BTreeMap::new();
        for h in &phys.hits {
            if self.held() != Some(h.body) && h.energy > HEARD && heard < MOST_HEARD {
                heard += 1;
                self.sound_of(h, out);
            }
            if h.energy > LOUD {
                self.noises.push(h.at);
            }
            self.mods_hit(h.body, h.energy);
            if h.other == Struck::Player {
                let mass = self.bodies.mass(h.body);
                if h.speed > BONK_SPEED && mass > BONK_MASS {
                    let up = self.player.up;
                    self.hurt_by_piece(mass, h.speed, h.normal);
                    self.bonk(-h.normal * (h.speed * 0.6).min(7.0) + up * 2.0, out);
                }
                continue;
            }
            if self.impact.crushes_left == 0 || self.held() == Some(h.body) {
                continue;
            }
            let Some(crush) = Crush::from_energy(h.at, h.energy) else { continue };
            self.impact.crushes_left -= 1;
            self.crush_body(h.body, &crush);
            match h.other {
                Struck::Body(id) => self.crush_body(id, &crush),
                _ => {
                    if let Some(keep) = self.crush_world(&crush, h.normal, out) {
                        let k = through.entry(h.body).or_insert(keep);
                        *k = k.min(keep);
                    }
                }
            }
        }
        // It broke through: the hit does not stop it. That is how a tower goes through a roof.
        for (id, keep) in through {
            let (before, now) = (self.bodies.velocity_before(id), self.bodies.velocity(id));
            self.bodies.set_velocity(id, now.0.lerp(before.0, keep), now.1.lerp(before.1, keep));
        }
    }

    fn sound_of(&self, h: &BodyHit, out: &mut StepOut) {
        if self.is_heart_body(h.body)
            && self.bodies.piece(h.body).is_some_and(|p| p.grid.solid_count() <= 8)
        {
            return out.small(Event::HeartHit { at: h.at });
        }
        let inside = self.world.info().voxel_at(h.at - h.normal * 0.1);
        let mut mat = self.world.get(inside);
        if h.other != Struck::World || !self.packs.mats.is_solid(mat) {
            let (pos, rot) = self.bodies.pose(h.body);
            let local = rot.inverse() * (h.at + h.normal * 0.1 - pos);
            mat = self.bodies.piece(h.body).map_or(Mat::RUBBLE, |p| p.grid.get(p.grid.info().voxel_at(local)));
            if mat.is_air() {
                mat = Mat::RUBBLE;
            }
        }
        out.small(Event::Hit { at: h.at, mat, energy: h.energy });
    }

    fn crush_body(&mut self, id: BodyId, c: &Crush) {
        let (pos, rot) = self.bodies.pose(id);
        let local = Crush { at: rot.inverse() * (c.at - pos), ..*c };
        self.impact.damage.entry(id).or_default().push(local);
    }

    /// Breaks the world at a contact. Returns how much speed the body keeps, if it broke
    /// something. `normal` points out of the world.
    pub(crate) fn crush_world(&mut self, c: &Crush, normal: Vec3, out: &mut StepOut) -> Option<f32> {
        let mut e = Edits::new();
        let plan = tp_break::crush(&self.world, &self.packs.mats, c);
        e.apply(&mut self.world, &plan);
        let (at, mat, voxels) = self.describe(olds(&e.changes))?;
        let mats = &self.packs.mats;
        let tough = e.changes.iter().map(|c| mats.toughness(c.old) as f32).sum::<f32>() / voxels as f32;
        out.small(Event::Broke { at, mat, voxels });
        self.goal.toppled += voxels as u64;
        // Solid ground behind it swallows the blow; a roof or a wall does not.
        let radius = c.radius_voxels * VOXEL_M;
        let behind = (1..=6).filter(|&k| {
            let p = c.at - normal * (radius + k as f32 * VOXEL_M);
            mats.is_solid(self.world.get(self.world.info().voxel_at(p)))
        });
        let backed = behind.count() >= 5;
        self.impact.remember(c.at, radius + 2.0, Cause::Impact, self.steps);
        self.log.all(&e);
        Some(if backed { 0.15 } else { kept_speed(tough) })
    }

    /// On each world tick: all blows of the last three steps at once, because a tower of
    /// 25,000 voxels should not be rebuilt eight times.
    pub(crate) fn damage_bodies(&mut self, out: &mut StepOut) {
        for (id, crushes) in std::mem::take(&mut self.impact.damage) {
            let Some(piece) = self.bodies.piece(id) else { continue };
            let mut changes: Vec<Change> = Vec::new();
            for c in &crushes {
                changes.extend(tp_break::crush(&piece.grid, &self.packs.mats, c));
            }
            if changes.is_empty() {
                continue;
            }
            changes.sort_unstable_by_key(|c| c.at.to_array());
            changes.dedup_by_key(|c| c.at);
            if let Some((_, mat, voxels)) = self.describe(olds(&changes)) {
                let at = changes.iter().map(|c| self.body_point(id, c.at)).sum::<Vec3>() / changes.len() as f32;
                out.small(Event::Broke { at, mat, voxels });
            }
            self.damage_body(id, &changes, out);
        }
    }

    /// Splashes of pieces that fall into water or sea.
    pub(crate) fn bodies_in_water(&mut self, out: &mut StepOut) {
        for id in self.bodies.ids() {
            let Some((lo, hi)) = self.bodies.bounds(id) else { continue };
            let middle = (lo + hi) * 0.5;
            let info = self.world.info();
            let down = -info.up_at(middle);
            let low = middle + down * ((hi - lo) * 0.5 * down.abs()).element_sum();
            let wet = [low - down * VOXEL_M, middle]
                .into_iter()
                .find(|&p| self.packs.mats.is_liquid(self.world.get(info.voxel_at(p))));
            match wet {
                Some(at) => {
                    if self.impact.wet.insert(id) && self.bodies.velocity(id).0.dot(down) > 2.0 {
                        out.small(Event::Splash { at });
                    }
                }
                None => {
                    self.impact.wet.remove(&id);
                }
            }
        }
    }
}
