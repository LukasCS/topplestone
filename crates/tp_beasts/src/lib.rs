//! Creatures (design chapter 10): states, wishes and the poses of their parts.
//!
//! Movement comes from outside as a [`MoveFn`] (`tp_physics::move_box`). This crate only
//! says where a creature wants to go, and notices when a wall stops it.
//!
//! What the simulation has to do:
//! - call [`Beast::step`] once per step and apply [`Deed::crush`] to the world;
//! - fill [`Senses`] (the noise, the hit, the red wool);
//! - carry one with [`Beast::hold`], [`Beast::carry`] and [`Beast::release`];
//! - ask [`Beast::runs_into`] to knock the player over.
//!
//! A creature never dies. It is grumpy, dizzy or curled up. If it leaves the world, or swims
//! for too long without finding land, it is back at the place where it was born.

mod ground;
mod pose;
mod strider;

pub use strider::{STRIDE_SECONDS, Strider};

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use tp_core::{Crush, MatTable, MoveFn, VoxelGrid, Walker, hash01, sides_of};
use tp_data::CreatureDef;

/// Time a charge is announced (pawing the ground) before it runs.
pub const WINDUP_SECONDS: f32 = 0.6;
/// Red wool closer than this makes it charge.
pub const RED_WOOL_RADIUS: f32 = 10.0;
/// Dizzy time after a throw. After a charge `CreatureDef::dizzy_seconds` is used.
pub const THROWN_DIZZY_SECONDS: f32 = 1.5;
/// Peace after being dizzy, so that red wool cannot chain charges without a pause.
const CALM_SECONDS: f32 = 1.5;
/// It grazes at most this far from where it started.
const HOME_RADIUS: f32 = 16.0;
/// Swimming for this long without reaching land brings it home.
pub const SWIM_SECONDS: f32 = 20.0;
/// Metres outside the world at which it counts as lost (the same as for falling pieces).
const LOST_M: f32 = 8.0;
const DT: f32 = 1.0 / 60.0;

#[derive(Copy, Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Mood {
    #[default]
    Graze,
    /// Curled up.
    Alert,
    /// Runs at this point. The line is fixed when the wind-up ends.
    Charge { toward: Vec3 },
    Dizzy,
    /// Carried by the player. The simulation sets the place.
    Held,
    /// Flies after a throw until it touches the ground.
    Thrown,
}

/// One living creature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beast {
    /// Name of its `CreatureDef`.
    pub key: String,
    /// Fixed number, for random choices and for drawing.
    pub number: u32,
    pub walker: Walker,
    /// Level unit vector.
    pub facing: Vec3,
    pub mood: Mood,
    /// Seconds in this mood.
    pub time: f32,
    /// Metres walked, for the legs.
    pub walked: f32,
    /// Where it was born. It grazes around this place.
    pub home: Vec3,
    /// The grass spot it walks to.
    pub spot: Vec3,
    /// Graze: seconds it still stands and eats. Dizzy: seconds the dizziness lasts.
    pub wait: f32,
    /// Seconds until red wool counts again.
    pub calm: f32,
    /// How often it chose a new spot. Part of the random numbers.
    pub picks: u32,
    /// Seconds it has been in water or sea without a break.
    pub soaked: f32,
}

/// What a creature can notice in one step.
#[derive(Copy, Clone, Debug, Default)]
pub struct Senses {
    pub player: Vec3,
    /// The player holds red wool.
    pub red_wool: bool,
    /// The nearest loud thing of this step (blast or landing).
    pub noise: Option<Vec3>,
    /// The player or a body hit this creature from this place.
    pub hurt_from: Option<Vec3>,
}

/// What it did in one step.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Deed {
    /// It rammed a wall: the simulation applies this to the world.
    pub crush: Option<Crush>,
    pub mood_changed: bool,
}

/// The part of `v` that lies along the ground.
fn level(v: Vec3, up: Vec3) -> Vec3 {
    v - up * v.dot(up)
}

impl Beast {
    pub fn new(def: &CreatureDef, number: u32, feet: Vec3) -> Beast {
        let walker = Walker { width: def.width, height: def.height, ..Walker::player(feet) };
        // Every creature looks another way at the start.
        let up = walker.up;
        let [a, b] = sides_of(up);
        let angle = hash01(number as u64, 0, IVec3::ZERO, 7) * std::f32::consts::TAU;
        let facing = level(a * angle.sin() + b * angle.cos(), up).normalize_or(a);
        Beast {
            key: def.key.clone(),
            number,
            walker,
            facing,
            mood: Mood::Graze,
            time: 0.0,
            walked: 0.0,
            home: feet,
            spot: feet,
            wait: 1.0 + 2.0 * hash01(number as u64, 0, IVec3::ZERO, 8),
            calm: 0.0,
            picks: 0,
            soaked: 0.0,
        }
    }

    /// One step of 1/60 second.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        def: &CreatureDef,
        w: &VoxelGrid,
        t: &MatTable,
        senses: &Senses,
        move_box: MoveFn,
        step: u64,
        seed: u64,
    ) -> Deed {
        let before = self.mood;
        self.walker.up = w.info().up_at(self.walker.pos);
        let up = self.walker.up;
        self.facing = level(self.facing, up).normalize_or(sides_of(up)[0]);
        self.time += DT;
        self.calm = (self.calm - DT).max(0.0);
        let mut deed = Deed::default();

        self.notice(def, senses);
        match self.mood {
            Mood::Held => self.walker.vel = Vec3::ZERO,
            Mood::Thrown => {
                let side = level(self.walker.vel, up);
                self.walk(w, t, move_box, side);
                if self.time > 0.15 && (self.walker.on_ground || self.walker.wet > 0.5) {
                    self.set_mood(Mood::Dizzy);
                    self.wait = THROWN_DIZZY_SECONDS;
                }
            }
            Mood::Alert => {
                self.walk(w, t, move_box, Vec3::ZERO);
                if self.time >= def.curl_seconds {
                    self.graze_again();
                }
            }
            Mood::Dizzy => {
                // A short recoil from the wall, then it stands and sways.
                let back = if self.time < 0.15 { -self.facing * 1.5 } else { Vec3::ZERO };
                self.walk(w, t, move_box, back);
                if self.time >= self.wait {
                    self.calm = CALM_SECONDS;
                    self.graze_again();
                }
            }
            Mood::Charge { toward } => {
                deed.crush = self.charge(def, w, t, senses, move_box, toward);
            }
            Mood::Graze => self.graze(def, w, t, move_box, step, seed),
        }
        self.rescue(w);
        deed.mood_changed = std::mem::discriminant(&before) != std::mem::discriminant(&self.mood);
        deed
    }

    /// Back home if it fell out of the world or cannot get out of the water.
    fn rescue(&mut self, w: &VoxelGrid) {
        if self.mood == Mood::Held {
            self.soaked = 0.0;
            return;
        }
        self.soaked = if self.walker.wet > 0.3 { self.soaked + DT } else { 0.0 };
        let size = w.size_voxels().as_vec3() * tp_core::VOXEL_M;
        let p = self.walker.pos;
        // On the planet it can only get lost upward, or through a hole into the hollow middle.
        let info = w.info();
        let outside = if info.is_planet() {
            info.outside(p) > LOST_M || info.height(p) < -LOST_M * 0.5
        } else {
            p.cmplt(Vec3::splat(-LOST_M)).any() || p.cmpgt(size + LOST_M).any()
        };
        if outside || self.soaked > SWIM_SECONDS {
            self.walker.pos = self.home;
            self.walker.vel = Vec3::ZERO;
            self.soaked = 0.0;
            self.set_mood(Mood::Dizzy);
            self.wait = THROWN_DIZZY_SECONDS;
        }
    }

    /// Changes of mood that come from outside: a hit, red wool, a noise.
    fn notice(&mut self, def: &CreatureDef, s: &Senses) {
        if !matches!(self.mood, Mood::Graze | Mood::Alert) {
            return;
        }
        let feet = self.walker.pos;
        let up = self.walker.up;
        if let Some(from) = s.hurt_from {
            let toward = if level(from - feet, up).length_squared() > 1e-4 {
                from
            } else {
                feet + self.facing * 4.0
            };
            self.set_mood(Mood::Charge { toward });
            return;
        }
        if s.red_wool && self.calm <= 0.0 && self.sees_wool(s.player) {
            self.set_mood(Mood::Charge { toward: s.player });
            return;
        }
        if self.mood == Mood::Graze
            && s.noise.is_some_and(|n| n.distance(feet) <= def.alert_radius)
        {
            self.set_mood(Mood::Alert);
        }
    }

    fn sees_wool(&self, player: Vec3) -> bool {
        let up = self.walker.up;
        let d = player - self.walker.pos;
        level(d, up).length() <= RED_WOOL_RADIUS && d.dot(up).abs() <= 4.0
    }

    fn charge(
        &mut self,
        def: &CreatureDef,
        w: &VoxelGrid,
        t: &MatTable,
        senses: &Senses,
        move_box: MoveFn,
        mut toward: Vec3,
    ) -> Option<Crush> {
        let up = self.walker.up;
        let running = self.time - WINDUP_SECONDS;
        if running <= DT {
            // Wind-up: it paws the ground and follows the wool with its head.
            if senses.red_wool && self.sees_wool(senses.player) {
                toward = senses.player;
                self.mood = Mood::Charge { toward };
            }
            let aim = level(toward - self.walker.pos, up).normalize_or(self.facing);
            if running <= 0.0 {
                self.turn(aim, 7.0);
                self.walk(w, t, move_box, Vec3::ZERO);
                return None;
            }
            self.facing = aim;
        }
        if running >= def.charge_seconds {
            self.dizzy(def);
            return None;
        }
        let before = self.walker.pos;
        self.walk(w, t, move_box, self.facing * def.charge_speed);
        if self.walker.wet > 0.6 {
            self.graze_again();
            return None;
        }
        let gone = level(self.walker.pos - before, up).dot(self.facing);
        let stopped = self.walker.bumped > def.charge_speed * 0.35
            || (running > 0.25 && gone < def.charge_speed * DT * 0.25);
        if !stopped {
            return None;
        }
        self.dizzy(def);
        let radius_m = def.ram_radius_voxels * tp_core::VOXEL_M;
        let at = ground::wall_ahead(w, t, &self.walker, self.facing)
            .unwrap_or(self.walker.pos + self.facing * (def.width * 0.5 + tp_core::VOXEL_M));
        // Deep enough to bite through a wall, high enough to leave the floor whole.
        let height = (radius_m + 0.05).max(def.height * 0.6);
        let at = level(at + self.facing * 0.125, up) + up * (self.walker.pos.dot(up) + height);
        Some(Crush { at, radius_voxels: def.ram_radius_voxels, power: def.ram_power })
    }

    fn graze(
        &mut self,
        def: &CreatureDef,
        w: &VoxelGrid,
        t: &MatTable,
        move_box: MoveFn,
        step: u64,
        seed: u64,
    ) {
        if self.walker.wet > 0.3 {
            // Swim home. No look ahead: in the sea every way looks unsafe.
            let up = self.walker.up;
            let way = level(self.home - self.walker.pos, up).normalize_or(self.facing);
            self.turn(way, 2.5);
            self.walk(w, t, move_box, self.facing * def.walk_speed);
            self.wait = 0.0;
            self.spot = self.home;
            return;
        }
        if self.wait > 0.0 {
            self.wait -= DT;
            self.walk(w, t, move_box, Vec3::ZERO);
            if self.wait <= 0.0 {
                self.pick_spot(w, t, step, seed);
            }
            return;
        }
        let up = self.walker.up;
        let way = level(self.spot - self.walker.pos, up);
        // Arrived, or walking for too long at something it cannot reach.
        if way.length() < 0.3 || self.time > 12.0 {
            self.rest(step, seed);
            self.walk(w, t, move_box, Vec3::ZERO);
            return;
        }
        let dir = way.normalize_or(self.facing);
        self.turn(dir, 2.5);
        let ahead_ok = !self.walker.on_ground || ground::safe(w, t, &self.walker, self.facing);
        // It first turns roughly the right way, then walks.
        let wish = if ahead_ok && self.facing.dot(dir) > 0.7 {
            self.facing * def.walk_speed
        } else {
            Vec3::ZERO
        };
        if !ahead_ok && self.facing.dot(dir) > 0.95 {
            // It looks straight at a drop, the sea or a wall: go somewhere else.
            self.pick_spot(w, t, step, seed);
        }
        self.walk(w, t, move_box, wish);
        if self.walker.bumped > def.walk_speed * 0.5 {
            self.pick_spot(w, t, step, seed);
        }
    }

    fn rest(&mut self, step: u64, seed: u64) {
        let r = hash01(seed, step, IVec3::splat(self.number as i32), 101);
        self.wait = 2.0 + 3.5 * r;
        self.time = 0.0;
    }

    fn pick_spot(&mut self, w: &VoxelGrid, t: &MatTable, step: u64, seed: u64) {
        self.picks = self.picks.wrapping_add(1);
        let at = IVec3::new(self.number as i32, self.picks as i32, 0);
        self.spot = ground::grass_spot(w, t, &self.walker, self.home, HOME_RADIUS, |i, salt| {
            hash01(seed, step, at + IVec3::Z * i as i32, 200 + salt)
        });
        self.wait = 0.0;
        self.time = 0.0;
    }

    /// Turns toward a level direction, at most `rate` radians per second.
    fn turn(&mut self, dir: Vec3, rate: f32) {
        let up = self.walker.up;
        let angle = self.facing.cross(dir).dot(up).atan2(self.facing.dot(dir));
        let angle = angle.clamp(-rate * DT, rate * DT);
        let turned = glam::Quat::from_axis_angle(up, angle) * self.facing;
        self.facing = level(turned, up).normalize_or(self.facing);
    }

    fn walk(&mut self, w: &VoxelGrid, t: &MatTable, move_box: MoveFn, wish: Vec3) {
        let before = self.walker.pos;
        move_box(w, t, &mut self.walker, wish, DT);
        if self.walker.on_ground {
            let up = self.walker.up;
            self.walked += level(self.walker.pos - before, up).length();
            // The number only drives the legs. Keep it small so that it stays exact.
            self.walked %= 1000.0;
        }
    }

    fn set_mood(&mut self, mood: Mood) {
        self.mood = mood;
        self.time = 0.0;
    }

    fn dizzy(&mut self, def: &CreatureDef) {
        self.set_mood(Mood::Dizzy);
        self.wait = def.dizzy_seconds;
    }

    fn graze_again(&mut self) {
        self.set_mood(Mood::Graze);
        self.wait = 1.0;
        self.spot = self.walker.pos;
    }

    // ---- for the simulation ----

    /// A charging creature cannot be picked up.
    pub fn can_be_held(&self) -> bool {
        !matches!(self.mood, Mood::Charge { .. } | Mood::Held)
    }

    /// Picks it up. Returns false while it charges.
    pub fn hold(&mut self) -> bool {
        let can = self.can_be_held();
        if can {
            self.set_mood(Mood::Held);
        }
        can
    }

    /// Moves a held creature. `feet` is the middle of the bottom of its box.
    pub fn carry(&mut self, feet: Vec3) {
        self.walker.pos = feet;
        self.walker.vel = Vec3::ZERO;
    }

    /// Lets go. `vel` zero puts it down, anything else throws it.
    pub fn release(&mut self, vel: Vec3) {
        if self.mood == Mood::Held {
            self.walker.vel = vel;
            self.walker.on_ground = false;
            self.set_mood(Mood::Thrown);
        }
    }

    /// Ends a charge without a wall, for example after it ran into the player.
    pub fn stun(&mut self, def: &CreatureDef) {
        if matches!(self.mood, Mood::Charge { .. }) {
            self.dizzy(def);
        }
    }

    /// True while it runs and its box touches this walker.
    pub fn runs_into(&self, other: &Walker) -> bool {
        if !matches!(self.mood, Mood::Charge { .. }) || self.time <= WINDUP_SECONDS {
            return false;
        }
        let up = self.walker.up;
        let d = other.center() - self.walker.center();
        level(d, up).length() <= (self.walker.width + other.width) * 0.5 + 0.1
            && d.dot(up).abs() <= (self.walker.height + other.height) * 0.5
    }
}
