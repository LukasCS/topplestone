//! The player's own movement: walking, being knocked over, coming back from outside.

use crate::{Event, STEP, Sim, StepOut};
use glam::Vec3;
use tp_core::VOXEL_M;

/// The lungs of the Lagoon Heart: times faster in water.
const SWIM_POWER: f32 = 1.7;

const WALK: f32 = 4.5;
const RUN: f32 = 7.0;
const FLY: f32 = 9.0;
const FLY_FAST: f32 = 18.0;
/// Seconds on the ground after a heavy hit.
const DOWN_SECONDS: f32 = 1.0;
/// Hits after this time do not count, so that a rolling stone cannot hold the player down.
const SAFE_SECONDS: f32 = 2.0;
/// The player can fly this far out over the sea, and this high above the world.
const OUTSIDE_M: f32 = 12.0;
const ABOVE_M: f32 = 40.0;

#[derive(Default)]
pub(crate) struct Legs {
    dir: Vec3,
    run: bool,
    pub down_left: f32,
    safe_left: f32,
    was_wet: bool,
}

impl Sim {
    pub(crate) fn wish(&mut self, dir: Vec3, run: bool, jump: bool, fly: bool) {
        self.legs.dir = if dir.is_finite() { dir.clamp_length_max(1.0) } else { Vec3::ZERO };
        self.legs.run = run;
        self.player.jump |= jump;
        // Adventurers have no wings.
        self.player.flying = fly && self.life.is_free();
    }

    /// He wants to walk or runs, for hunger.
    pub(crate) fn works_hard(&self) -> bool {
        self.legs.run && self.legs.dir.length_squared() > 0.01
    }

    pub(crate) fn move_player(&mut self, out: &mut StepOut) {
        let l = &mut self.legs;
        l.down_left = (l.down_left - STEP).max(0.0);
        l.safe_left = (l.safe_left - STEP).max(0.0);
        let speed = match (self.player.flying, l.run) {
            (false, false) => WALK,
            (false, true) => RUN,
            (true, false) => FLY,
            (true, true) => FLY_FAST,
        };
        let mut wish = l.dir * speed;
        if l.down_left > 0.0 {
            wish = Vec3::ZERO;
            self.player.jump = false;
        }
        wish *= self.load() * self.life.speed();
        if self.player.wet > 0.4 && self.has_power(crate::Power::SeaLung) {
            wish *= SWIM_POWER;
        }
        // Pulled along a rope he hangs in the air and goes where the rope goes.
        let pulled = self.pull_of_rope();
        if let Some(way) = pulled {
            (self.player.flying, wish) = (true, way);
        }

        let (w, t) = (&self.world, &self.packs.mats);
        self.bodies.push_walker(0, w, t, &mut self.player);
        let falling = -self.player.vel.dot(self.player.up);
        tp_physics::move_box(w, t, &mut self.player, wish, STEP);
        if pulled.is_some() {
            self.player.flying = false;
        }
        let wet = self.player.wet > 0.15;
        if wet && !self.legs.was_wet && falling > 1.5 {
            out.small(Event::Splash { at: self.player.pos });
        }
        // A little room, or wading in waves would splash all the time.
        self.legs.was_wet = wet || self.legs.was_wet && self.player.wet > 0.0;
        self.stay_near(out);
    }

    /// Nobody gets lost outside the world.
    fn stay_near(&mut self, out: &mut StepOut) {
        let info = *self.world.info();
        if info.is_planet() {
            // One can fall right through the hollow planet, but not fly away into space.
            let (p, up) = (self.player.pos, self.player.up);
            let far = info.outside(p) - ABOVE_M;
            if far > 0.0 {
                self.player.pos = p - up * far;
                self.player.vel -= up * self.player.vel.dot(up).max(0.0);
            }
            return;
        }
        let size = self.world.size_voxels().as_vec3() * VOXEL_M;
        let up = self.player.up;
        let p = self.player.pos;
        let above = up * ABOVE_M;
        let (lo, hi) = (-OUTSIDE_M + above.min(Vec3::ZERO), size + OUTSIDE_M + above.max(Vec3::ZERO));
        let inside = p.clamp(lo, hi);
        if p == inside {
            return;
        }
        let below = (p - inside).dot(up) < 0.0;
        if below {
            self.player.pos = self.marks.player;
            self.player.vel = Vec3::ZERO;
            out.events.push(Event::Jumped);
            out.say("You fell off the world. The Hearth called you back.");
        } else {
            self.player.pos = inside;
        }
    }

    /// Knocks the player over. `push` is a change of speed in metres per second.
    pub(crate) fn bonk(&mut self, push: Vec3, out: &mut StepOut) {
        if self.legs.safe_left > 0.0 {
            return;
        }
        self.legs.down_left = DOWN_SECONDS;
        self.legs.safe_left = SAFE_SECONDS;
        self.player.vel += push.clamp_length_max(9.0);
        self.player.on_ground = false;
        out.events.push(Event::Bonk { at: self.player.center() });
    }
}
