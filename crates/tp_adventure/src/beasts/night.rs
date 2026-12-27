//! The Gloamer: comes at night and fears light. Lamps keep it away. When light holds it too
//! long it turns to stone and stands there until the next dark, or until somebody breaks it.
//! Its blow breaks walls that are not of stone, but only when a player is behind them: it
//! never eats buildings.

use super::{Critter, Mind, Senses};
use crate::adventure::Event;
use crate::defs::BeastDef;
use crate::vitals::Cause;
use crate::{Phase, level, ray, sees};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NightState {
    /// Walks around the player in the dark.
    Lurk,
    /// Runs at the player.
    Come,
    /// Lifts its arms. Time to step aside.
    Wind,
    /// Tired after a blow. Time to hit it.
    Rest,
    Flee,
    /// Stone. Light did this.
    Stone,
    /// Digs itself into the ground and is gone.
    Dig,
}

pub const WIND_SECONDS: f32 = 0.6;
pub const REST_SECONDS: f32 = 1.2;
pub const DIG_SECONDS: f32 = 1.5;
/// It loses the player at this distance.
const LOSES_M: f32 = 48.0;
/// Around a lit player it waits at this distance.
const RING_M: f32 = 9.0;

impl Critter {
    pub(super) fn step_night(&mut self, def: &BeastDef, s: &Senses, out: &mut Vec<Event>) -> bool {
        let Mind::Night { mut state, mut lit, mut brave, mut bright, mut wary } = self.mind else {
            return true;
        };
        let was = state;
        let up = self.up(s.w);
        let pos = self.motion.pos;
        let middle = self.middle(s.w, def);
        if self.is_beaten() {
            return false;
        }
        // The look for light goes through many voxels, so not in every step.
        if s.tick % 10 == self.id as u64 % 10 || self.time <= s.dt * 1.5 {
            bright = self.brightness(def, s);
            wary = s.player.is_some_and(|p| {
                let beside = p.middle + (middle - p.middle).normalize_or(up) * 0.6;
                s.lamps.at(s.w, beside) > def.fears_light
            });
        }
        let afraid = bright > def.fears_light;
        lit = if afraid { lit + s.dt } else { (lit - s.dt * 0.4).max(0.0) };
        if afraid && lit >= def.stone_seconds && !matches!(state, NightState::Stone | NightState::Dig) {
            state = NightState::Stone;
            out.push(Event::TurnedToStone { id: self.id });
            out.push(Event::Sound { name: "gloamer_stone", at: middle });
        }
        let phase = s.clock.phase(s.rules, up);
        let hunts = s.player.filter(|p| p.feet.distance(pos) < LOSES_M);
        let leaves = phase == Phase::Dawn || phase == Phase::Day || hunts.is_none();
        if leaves && !matches!(state, NightState::Stone | NightState::Dig | NightState::Wind) {
            state = NightState::Dig;
            out.push(Event::Sound { name: "gloamer_dig", at: pos });
        }
        let to = hunts.map_or(self.facing, |p| p.feet - pos);
        let flat = level(to, up);
        let far = flat.length();
        let dir = flat.normalize_or(self.facing);

        match state {
            NightState::Lurk => {
                // Courage grows, faster when others are there too.
                let friends = s.others.iter().filter(|o| o.1.distance(pos) < 16.0).count();
                brave += s.dt * (1.0 + 0.4 * friends as f32);
                // A player with a light is left alone much longer.
                let need = if wary { 12.0 } else { 2.0 }
                    + 4.0 * crate::roll(s.seed, self.id as u64, self.picks as u64);
                if afraid {
                    state = NightState::Flee;
                } else if far < 16.0 && brave > need {
                    state = NightState::Come;
                    self.picks = self.picks.wrapping_add(1);
                    out.push(Event::Sound { name: "gloamer_come", at: middle });
                } else {
                    let around = up.cross(dir) * if self.id.is_multiple_of(2) { 1.0 } else { -1.0 };
                    let near = ((far - RING_M) * 0.4).clamp(-1.0, 1.0);
                    let go = (around * 0.7 + dir * near).normalize_or(dir);
                    self.walk(def, s, go, def.speed);
                    self.turn(up, dir, 5.0, s.dt);
                }
            }
            NightState::Come => {
                self.turn(up, dir, 6.0, s.dt);
                let reach = def.width * 0.5 + 1.2;
                let level_with = to.dot(up).abs() < def.height + 0.6;
                let wall = self.motion.bumped > def.run_speed * 0.3
                    && ray(s.w, middle, self.facing, def.width * 0.5 + 0.6).is_some();
                if far < reach && level_with {
                    state = NightState::Wind;
                } else if wall && far < 6.0 && self.time > 0.8 {
                    // A wall between them: it hits the wall.
                    state = NightState::Wind;
                } else if (afraid && lit > def.stone_seconds * 0.6) || self.time > 9.0 {
                    state = NightState::Flee;
                } else {
                    self.walk(def, s, dir, def.run_speed);
                }
                if state == NightState::Wind {
                    out.push(Event::Sound { name: "gloamer_wind", at: middle });
                }
            }
            NightState::Wind => {
                // It turns only slowly now, so a step to the side helps.
                self.turn(up, dir, 1.2, s.dt);
                if self.time >= WIND_SECONDS {
                    state = NightState::Rest;
                    brave = 0.0;
                    let at = pos + self.facing * (def.width * 0.5 + 0.6) + up * (def.height * 0.55);
                    out.push(Event::Sound { name: "gloamer_blow", at });
                    let behind_wall = hunts.is_some_and(|p| !sees(s.w, middle, p.middle));
                    let hits = hunts.is_some_and(|p| {
                        level(p.middle - at, up).length() < 1.1 && (p.middle - at).dot(up).abs() < 1.6
                    });
                    if hits && !behind_wall {
                        let push = (self.facing + up * 0.35) * 5.0;
                        out.push(Event::Strike { by: self.id, cause: Cause::Beast, hurt: def.hurt, push });
                    }
                    if def.blow_power > 0.0 {
                        out.push(Event::Crush { at, radius: def.blow_radius, power: def.blow_power });
                    }
                }
            }
            NightState::Rest => {
                if self.time > REST_SECONDS {
                    // Again at once, if there is no light here.
                    state = if afraid { NightState::Flee } else { NightState::Come };
                }
            }
            NightState::Flee => {
                brave = 0.0;
                self.turn(up, -dir, 8.0, s.dt);
                self.walk(def, s, -dir, def.run_speed);
                if self.time > 3.0 && !afraid {
                    state = NightState::Lurk;
                }
            }
            NightState::Stone => {
                // It wakes up when it is dark again for a while. `lit` runs down slowly.
                if !afraid && lit <= 0.0 && phase == Phase::Night {
                    state = NightState::Lurk;
                    brave = 0.0;
                    out.push(Event::Sound { name: "gloamer_wake", at: middle });
                }
                lit = lit.min(def.stone_seconds + 2.0);
            }
            NightState::Dig => {
                if self.time > DIG_SECONDS {
                    return false;
                }
            }
        }
        if state != was {
            self.time = 0.0;
        }
        self.mind = Mind::Night { state, lit, brave, bright, wary };
        true
    }

    /// Goes in a direction: jumps over low things and slides along walls.
    fn walk(&mut self, def: &BeastDef, s: &Senses, dir: Vec3, speed: f32) {
        let up = self.up(s.w);
        let mut go = dir;
        if self.motion.bumped > speed * 0.3 {
            self.wish.jump = self.motion.on_ground;
            let side = if (s.tick / 90 + self.id as u64).is_multiple_of(2) { 0.9 } else { -0.9 };
            go = Quat::from_axis_angle(up, side) * dir;
        }
        // They keep apart, so each of them can be seen.
        for (_, o) in s.others {
            let d = level(self.motion.pos - *o, up);
            if d.length() < def.width * 1.6 {
                go += d.normalize_or(up.cross(dir)) * 0.6;
            }
        }
        self.wish.go = level(go, up).normalize_or(dir) * speed;
    }
}
