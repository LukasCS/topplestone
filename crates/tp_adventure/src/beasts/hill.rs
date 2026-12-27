//! The Ambleknoll: a hill that walks, very slowly. One can climb it, build on it and ride it.
//! It goes around houses and water, lies down at night, and what was dug out of it grows
//! again. It is never beaten: when too much is missing it lies down and sulks.

use super::{Critter, Mind, Senses};
use crate::adventure::Event;
use crate::defs::BeastDef;
use crate::{Phase, ground, sides};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HillState {
    Walk { to: Vec3 },
    /// Stands and eats earth.
    Stand { seconds: f32 },
    /// Lies down for the night. Good to climb on.
    Rest,
    /// Too much was dug out of it.
    Sulk,
}

/// Radians per second. A turn around takes a minute, so nobody falls off.
const TURN: f32 = 0.1;
/// Steps of the ground that it can take, in metres.
const STEP_M: f32 = 1.6;
/// It sulks when less than this share of a body part is left, and stands up again later.
const SULKS_BELOW: f32 = 0.75;
const FINE_ABOVE: f32 = 0.92;

impl Critter {
    pub(super) fn step_hill(&mut self, def: &BeastDef, s: &Senses, out: &mut Vec<Event>) {
        let Mind::Hill { mut state } = self.mind else { return };
        let was = state;
        let up = self.up(s.w);
        let pos = self.motion.pos;
        let night = s.clock.phase(s.rules, up) == Phase::Night;
        let left = self.shells.iter().map(|p| p.left()).fold(1.0, f32::min);
        if left < SULKS_BELOW && state != HillState::Sulk {
            state = HillState::Sulk;
            out.push(Event::Sound { name: "ambleknoll_sulk", at: pos });
        }
        match state {
            HillState::Walk { to } => {
                let way = to - pos;
                let far = crate::level(way, up).length();
                self.turn(up, way, TURN, s.dt);
                let straight = self.facing.dot(crate::level(way, up).normalize_or(self.facing));
                if far < 1.5 || self.time > 240.0 || self.motion.wet > 0.4 {
                    state = HillState::Stand { seconds: 6.0 + 14.0 * self.chance(s) };
                } else if s.tick % 20 == self.id as u64 % 20 && !self.way_free(def, s, self.facing, 1.5) {
                    // Something stands in front of it. It stops, thinks and turns.
                    state = HillState::Stand { seconds: 2.0 };
                } else if straight > 0.5 {
                    self.wish.go = self.facing * def.speed * straight;
                }
                if night {
                    state = HillState::Rest;
                    out.push(Event::Sound { name: "ambleknoll_rest", at: pos });
                }
            }
            HillState::Stand { seconds } => {
                if night {
                    state = HillState::Rest;
                } else if self.time > seconds {
                    state = match self.next_way(def, s) {
                        Some(to) => HillState::Walk { to },
                        None => HillState::Stand { seconds: 5.0 },
                    };
                    if matches!(state, HillState::Stand { .. }) {
                        self.time = 0.0;
                    } else {
                        out.push(Event::Sound { name: "ambleknoll_step", at: pos });
                    }
                }
            }
            HillState::Rest => {
                if !night {
                    state = HillState::Stand { seconds: 4.0 };
                    out.push(Event::Sound { name: "ambleknoll_wake", at: pos });
                }
            }
            HillState::Sulk => {
                if left > FINE_ABOVE {
                    state = HillState::Stand { seconds: 3.0 };
                }
            }
        }
        if std::mem::discriminant(&state) != std::mem::discriminant(&was) {
            self.lay = matches!(was, HillState::Rest | HillState::Sulk);
            self.time = 0.0;
        }
        self.mind = Mind::Hill { state };
    }

    /// Is the ground in this direction good for its whole width?
    fn way_free(&self, def: &BeastDef, s: &Senses, dir: Vec3, ahead: f32) -> bool {
        let up = self.up(s.w);
        let half = def.width * 0.5;
        let side = up.cross(dir);
        let here = s.w.height(self.motion.pos);
        [-0.8f32, -0.3, 0.3, 0.8].iter().all(|k| {
            let p = self.motion.pos + dir * (half + ahead) + side * half * k;
            // Houses are left alone.
            if s.built.near(p + up, 2.0) {
                return false;
            }
            ground(s.w, p, STEP_M + 1.0, STEP_M + 1.0)
                .is_some_and(|g| (s.w.height(g) - here).abs() <= STEP_M)
        })
    }

    /// A place 12 to 30 m away to which the way looks free.
    fn next_way(&mut self, def: &BeastDef, s: &Senses) -> Option<Vec3> {
        let up = self.up(s.w);
        let (x, z) = sides(up);
        for i in 0..10 {
            // First more or less straight on, later anywhere.
            let wide = 0.6 + i as f32 * 0.35;
            let angle = (self.chance(s) - 0.5) * 2.0 * wide.min(std::f32::consts::PI);
            let mut dir = Quat::from_axis_angle(up, angle) * self.facing;
            // Not too far from home.
            let back = crate::level(self.home - self.motion.pos, up);
            if back.length() > 60.0 && i < 5 {
                let a = (self.chance(s) - 0.5) * 1.2;
                dir = Quat::from_axis_angle(up, a) * back.normalize_or(x + z);
            }
            if [1.5, 5.0].iter().all(|d| self.way_free(def, s, dir, *d)) {
                let far = 12.0 + 18.0 * self.chance(s);
                return Some(self.motion.pos + dir * far);
            }
        }
        None
    }

    /// Voxels grow back while it rests, about one in a hundred each second. The events tell
    /// the simulation which ones to fill.
    pub fn regrow(&mut self, body: &super::Body, dt: f32, tick: u64, out: &mut Vec<Event>) {
        let Mind::Hill { state } = self.mind else { return };
        if matches!(state, HillState::Walk { .. }) {
            return;
        }
        let every = (1.0 / dt.max(1e-4)) as u64;
        if every == 0 || tick % every != self.id as u64 % every.max(1) {
            return;
        }
        for (part, (shell, fresh)) in self.shells.iter_mut().zip(&body.parts).enumerate() {
            let many = (fresh.shell.count() / 100).max(1);
            let voxels = shell.grow(&fresh.shell, many);
            if !voxels.is_empty() {
                out.push(Event::Regrown { id: self.id, part, voxels });
            }
        }
    }
}

/// Carries a point (a player, a loose piece) that stands on a moving creature along with it.
/// `before` and `now` are feet and facing.
pub fn ride(up: Vec3, before: (Vec3, Vec3), now: (Vec3, Vec3), point: Vec3) -> Vec3 {
    let angle = before.1.cross(now.1).dot(up).atan2(before.1.dot(now.1));
    now.0 + Quat::from_axis_angle(up, angle) * (point - before.0)
}
