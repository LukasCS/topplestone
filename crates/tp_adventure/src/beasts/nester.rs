//! The Crownwing: a bird that looks for the highest thing a player has built and nests there.
//! Each morning something lies in the nest. When the tower falls, it looks for the next one.

use super::{Critter, Mind, Senses};
use crate::adventure::Event;
use crate::defs::BeastDef;
use crate::{Phase, VOXEL_M, World, ground, level, ray, sides};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NesterState {
    /// Circles around its nest or its home.
    Roam,
    /// Flies to a place that it chose.
    Come { to: Vec3 },
    /// Sits on the new place and gathers twigs.
    Build { at: Vec3 },
    Sit,
    /// Something loud: up and away for a while.
    Scared,
}

const BUILD_SECONDS: f32 = 8.0;
const SCARED_SECONDS: f32 = 14.0;
/// It hears loud things this near.
const HEARS_M: f32 = 12.0;
/// A new tower must be so much higher before it moves.
const HIGHER_M: f32 = 2.0;

impl Critter {
    pub(super) fn step_nester(&mut self, def: &BeastDef, s: &Senses, out: &mut Vec<Event>) {
        let Mind::Nester { mut state, mut nest, mut gift_day } = self.mind else { return };
        let was = state;
        let up = self.up(s.w);
        let pos = self.motion.pos;
        let phase = s.clock.phase(s.rules, up);

        // The nest needs something below it.
        if nest.is_some_and(|n| !s.w.solid(n)) {
            nest = None;
            state = NesterState::Scared;
            out.push(Event::Sound { name: "crownwing_alarm", at: pos });
        }
        if s.noise.is_some_and(|n| n.distance(pos) < HEARS_M) && state != NesterState::Scared {
            state = NesterState::Scared;
            out.push(Event::Sound { name: "crownwing_alarm", at: pos });
        }

        match state {
            NesterState::Roam => {
                let middle = nest.unwrap_or(self.home);
                self.circle(def, s, middle, 7.0 + def.width * 4.0);
                // It looks around once a second.
                if s.tick % 60 == self.id as u64 % 60 {
                    let better = s.perches.iter().copied().find(|p| {
                        nest.is_none_or(|n| s.w.height(*p) > s.w.height(n) + HIGHER_M)
                    });
                    if let Some(to) = better {
                        state = NesterState::Come { to };
                    } else if nest.is_some() && (self.time > 16.0 || phase == Phase::Night) {
                        state = NesterState::Come { to: nest.unwrap_or(pos) };
                    }
                }
            }
            NesterState::Come { to } => {
                let seat = seat(s.w, to);
                if !s.w.solid(to) || self.time > 60.0 {
                    state = NesterState::Roam;
                } else if pos.distance(seat) < 0.35 {
                    state = if nest == Some(to) { NesterState::Sit } else { NesterState::Build { at: to } };
                } else {
                    self.fly_to(def, s, seat);
                }
            }
            NesterState::Build { at } => {
                self.wish.flying = true;
                if !s.w.solid(at) {
                    state = NesterState::Scared;
                } else if self.time > BUILD_SECONDS {
                    nest = Some(at);
                    // The first gift comes after a whole night.
                    gift_day = s.clock.day(s.rules);
                    state = NesterState::Sit;
                    if let Some(material) = &def.nest {
                        out.push(Event::Nest { at, up, material: material.clone() });
                    }
                    out.push(Event::Sound { name: "crownwing_song", at });
                }
            }
            NesterState::Sit => {
                let Some(at) = nest else {
                    self.mind = Mind::Nester { state: NesterState::Roam, nest, gift_day };
                    return;
                };
                // On the rim of the nest, which may have been stamped below it by now.
                self.wish.flying = true;
                self.wish.go = (seat(s.w, at) - pos).clamp_length_max(1.0);
                let day = s.clock.day(s.rules);
                if phase == Phase::Day && day > gift_day {
                    gift_day = day;
                    if let Some(key) = &def.gift {
                        out.push(Event::Gift { at: seat(s.w, at), key: key.clone(), count: 1 });
                    }
                    out.push(Event::Sound { name: "crownwing_song", at });
                }
                // By day it takes a flight now and then, and looks for a higher place.
                if phase != Phase::Night && self.time > 30.0 + 40.0 * crate::roll(s.seed, self.id as u64, day as u64) {
                    state = NesterState::Roam;
                }
            }
            NesterState::Scared => {
                let middle = nest.unwrap_or(self.home);
                self.circle(def, s, middle, 14.0);
                if self.time > SCARED_SECONDS {
                    state = match nest {
                        Some(to) => NesterState::Come { to },
                        None => NesterState::Roam,
                    };
                }
            }
        }
        if std::mem::discriminant(&state) != std::mem::discriminant(&was) {
            self.time = 0.0;
        }
        self.mind = Mind::Nester { state, nest, gift_day };
    }

    /// Flies on a circle above a point.
    fn circle(&mut self, def: &BeastDef, s: &Senses, middle: Vec3, radius: f32) {
        let up = self.up(s.w);
        let pos = self.motion.pos;
        let out = level(pos - middle, up);
        let around = up.cross(out.normalize_or(sides(up).0));
        // Height above the middle, and above whatever lies below just now.
        let floor = ground(s.w, pos, 0.2, 12.0).map_or(-1e9, |g| s.w.height(g));
        let want = (s.w.height(middle) + 5.0).max(floor + 6.0);
        let climb = ((want - s.w.height(pos)) * 0.8).clamp(-2.0, 3.0);
        let inward = ((out.length() - radius) * 0.4).clamp(-1.0, 1.0);
        let dir = (around - out.normalize_or(Vec3::ZERO) * inward).normalize_or(around);
        self.fly(def, s, dir * def.run_speed + up * climb, true);
    }

    fn fly_to(&mut self, def: &BeastDef, s: &Senses, to: Vec3) {
        let up = self.up(s.w);
        let way = to - self.motion.pos;
        let far = level(way, up).length();
        // It comes from above: high while it is far, then down onto the place.
        let aim = way + up * (far * 0.5).min(4.0);
        let speed = def.run_speed.min(0.8 + way.length() * 1.2);
        // The place itself is solid: near it there is nothing to avoid.
        self.fly(def, s, aim.normalize_or_zero() * speed, way.length() > 5.0);
    }

    fn fly(&mut self, def: &BeastDef, s: &Senses, go: Vec3, avoid: bool) {
        let up = self.up(s.w);
        let mut go = go;
        let dir = go.normalize_or_zero();
        let middle = self.motion.pos + up * (def.height * 0.5);
        let blocked = avoid && go.length() > 1.5 && ray(s.w, middle, dir, 2.5).is_some();
        if blocked || self.motion.bumped > 0.3 {
            // Over it, not through it.
            go = go * 0.25 + up * def.run_speed * 0.8;
        }
        self.wish.flying = true;
        self.wish.go = go;
        self.turn(up, level(go, up), 3.0, s.dt);
    }
}

/// Where its feet are when it sits on a built voxel. The nest may lie in between.
fn seat(w: &dyn World, voxel: Vec3) -> Vec3 {
    let up = crate::up_at(w, voxel);
    let mut top = voxel;
    for _ in 0..4 {
        if !w.solid(top + up * VOXEL_M) {
            break;
        }
        top += up * VOXEL_M;
    }
    top + up * (VOXEL_M * 0.5 + 0.02)
}
