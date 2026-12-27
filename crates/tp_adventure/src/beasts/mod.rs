//! Creatures of the adventure pack: how they think, how their parts move, how they are hit.
//!
//! A creature only says where it wants to go ([`Wish`]). The physics moves it and writes back
//! what happened ([`Motion`]). "Up" is asked for at every place, so all of this works on an
//! island and on a round planet.

mod hill;
mod nester;
mod night;
mod pose;

pub use hill::{HillState, ride};
pub use nester::NesterState;
pub use night::NightState;
pub use pose::{Body, BodyPart};

use crate::adventure::Event;
use crate::built::Built;
use crate::defs::{BeastDef, Behaviour, Rules};
use crate::light::{Lamps, brightness};
use crate::shell::Shell;
use crate::{Clock, World, level, roll, sides, up_at};
use glam::{IVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Written by the physics after every step.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// The feet, in metres.
    pub pos: Vec3,
    pub vel: Vec3,
    pub on_ground: bool,
    /// Speed lost against a wall in the last step, in metres per second.
    pub bumped: f32,
    /// 0 = dry, 1 = under water.
    pub wet: f32,
}

/// Where a creature wants to go. Read by the physics.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    /// Metres per second. On the ground only the level part counts.
    pub go: Vec3,
    pub flying: bool,
    pub jump: bool,
}

/// The mind of each kind of creature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Mind {
    Nester { state: NesterState, nest: Option<Vec3>, gift_day: u32 },
    Hill { state: HillState },
    Night {
        state: NightState,
        /// Seconds in the light.
        lit: f32,
        /// Courage to run into the light.
        brave: f32,
        /// Brightness at its head, looked at six times a second.
        bright: f32,
        /// It has seen that the player stands in light.
        wary: bool,
    },
    /// The game moves it (`tp_beasts`); this crate only keeps its trust, see `tame`.
    Hauler,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Critter {
    /// Name of its [`BeastDef`].
    pub key: String,
    pub id: u32,
    pub motion: Motion,
    pub wish: Wish,
    /// Level unit vector.
    pub facing: Vec3,
    pub health: f32,
    pub mind: Mind,
    /// Seconds in the present state.
    pub time: f32,
    /// Metres walked, for the legs.
    pub walked: f32,
    /// Where it came into the world.
    pub home: Vec3,
    /// One for each part of its body, in the order of the body file. Empty = soft all over.
    pub shells: Vec<Shell>,
    picks: u32,
    /// It lay down in its last state. Only for the way it gets up.
    lay: bool,
}

/// The player as a creature sees him.
#[derive(Copy, Clone, Debug, Default)]
pub struct Seen {
    pub feet: Vec3,
    pub middle: Vec3,
}

/// What creatures know in one step.
pub struct Senses<'a> {
    pub rules: &'a Rules,
    pub w: &'a dyn World,
    pub clock: &'a Clock,
    pub lamps: &'a Lamps,
    pub built: &'a Built,
    /// `None` in free building, or when he sleeps or has fainted: then nobody hunts.
    pub player: Option<Seen>,
    /// The nearest loud thing of this step: a blast, a landing, a blow on this creature.
    pub noise: Option<Vec3>,
    /// Free places for a nest, highest first.
    pub perches: &'a [Vec3],
    /// Feet of the other creatures of the same kind.
    pub others: &'a [(u32, Vec3)],
    pub dt: f32,
    pub seed: u64,
    pub tick: u64,
}

impl Critter {
    pub fn new(key: &str, def: &BeastDef, id: u32, feet: Vec3, w: &dyn World) -> Critter {
        let (x, z) = sides(up_at(w, feet));
        let a = roll(id as u64, 1, 2) * std::f32::consts::TAU;
        let mind = match def.behaviour {
            Behaviour::Nester => Mind::Nester { state: NesterState::Roam, nest: None, gift_day: 0 },
            Behaviour::Hill => Mind::Hill { state: HillState::Stand { seconds: 2.0 } },
            Behaviour::Night => {
                let state = NightState::Lurk;
                Mind::Night { state, lit: 0.0, brave: 0.0, bright: 0.0, wary: false }
            }
            Behaviour::Hauler => Mind::Hauler,
        };
        Critter {
            key: key.into(),
            id,
            motion: Motion { pos: feet, ..Default::default() },
            wish: Wish::default(),
            facing: x * a.cos() + z * a.sin(),
            health: def.health,
            mind,
            time: 0.0,
            walked: 0.0,
            home: feet,
            shells: Vec::new(),
            picks: 0,
            lay: false,
        }
    }

    pub fn up(&self, w: &dyn World) -> Vec3 {
        up_at(w, self.motion.pos)
    }

    /// The middle of the body.
    pub fn middle(&self, w: &dyn World, def: &BeastDef) -> Vec3 {
        self.motion.pos + self.up(w) * (def.height * 0.5)
    }

    /// Beaten, and about to leave the world.
    pub fn is_beaten(&self) -> bool {
        self.health <= 0.0
    }

    /// Standing as stone. It can be mined and does nothing.
    pub fn is_stone(&self) -> bool {
        matches!(self.mind, Mind::Night { state: NightState::Stone, .. })
    }

    /// One step. False = it is gone and must be taken out.
    pub fn step(&mut self, def: &BeastDef, s: &Senses, out: &mut Vec<Event>) -> bool {
        self.time += s.dt;
        self.shells.iter_mut().for_each(|p| p.step(s.dt));
        let up = self.up(s.w);
        self.facing = level(self.facing, up).normalize_or(sides(up).0);
        if self.motion.on_ground {
            self.walked = (self.walked + level(self.motion.vel, up).length() * s.dt) % 1000.0;
        }
        self.wish = Wish::default();
        match def.behaviour {
            Behaviour::Nester => self.step_nester(def, s, out),
            Behaviour::Hill => self.step_hill(def, s, out),
            Behaviour::Night => return self.step_night(def, s, out),
            Behaviour::Hauler => {}
        }
        true
    }

    /// Turns toward a level direction, at most `rate` radians per second.
    fn turn(&mut self, up: Vec3, dir: Vec3, rate: f32, dt: f32) {
        let dir = level(dir, up).normalize_or(self.facing);
        let angle = self.facing.cross(dir).dot(up).atan2(self.facing.dot(dir));
        let turned = Quat::from_axis_angle(up, angle.clamp(-rate * dt, rate * dt)) * self.facing;
        self.facing = level(turned, up).normalize_or(self.facing);
    }

    /// A number from 0 to 1 that is another one at every call.
    fn chance(&mut self, s: &Senses) -> f32 {
        self.picks = self.picks.wrapping_add(1);
        roll(s.seed, self.id as u64, self.picks as u64)
    }

    fn brightness(&self, def: &BeastDef, s: &Senses) -> f32 {
        let head = self.motion.pos + self.up(s.w) * (def.height * 0.8);
        brightness(s.rules, s.w, s.clock, s.lamps, head)
    }

    /// The first body part on a line: distance, number of the part, voxel in it. A creature
    /// without voxels counts as a soft column.
    pub fn hit_by_ray(
        &self,
        def: &BeastDef,
        body: Option<&Body>,
        w: &dyn World,
        from: Vec3,
        dir: Vec3,
        max: f32,
    ) -> Option<(f32, Option<(usize, IVec3)>)> {
        let up = self.up(w);
        let middle = self.middle(w, def);
        // A quick look first: far away from the line?
        let along = (middle - from).dot(dir).clamp(0.0, max);
        let size = def.width.max(def.height);
        if (from + dir * along).distance(middle) > size * 1.5 {
            return None;
        }
        if let Some(body) = body.filter(|b| b.parts.len() == self.shells.len() && !self.shells.is_empty()) {
            return self
                .poses(def, body, w)
                .iter()
                .zip(&self.shells)
                .enumerate()
                .filter_map(|(i, ((corner, turn), shell))| {
                    let back = turn.inverse();
                    let (d, v) = shell.ray(back * (from - corner), back * dir, max)?;
                    Some((d, Some((i, v))))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
        }
        let steps = (max / 0.05) as u32;
        (0..=steps).map(|i| i as f32 * 0.05).find_map(|d| {
            let q = from + dir * d - self.motion.pos;
            let h = q.dot(up);
            let inside = (0.0..=def.height).contains(&h) && level(q, up).length() <= def.width * 0.5;
            inside.then_some((d, None))
        })
    }

    /// Something hits it. `spot` = part and voxel. Returns the damage that counted.
    #[allow(clippy::too_many_arguments)]
    pub fn hurt(
        &mut self,
        rules: &Rules,
        def: &BeastDef,
        w: &dyn World,
        spot: Option<(usize, IVec3)>,
        blow: &crate::gear::Blow,
        from: Vec3,
        out: &mut Vec<Event>,
    ) -> f32 {
        let f = &rules.numbers.fight;
        let mut hard = false;
        if let Some((part, v)) = spot
            && let Some(shell) = self.shells.get_mut(part)
        {
            let soft_too = def.behaviour == Behaviour::Hill;
            let chip = shell.chip(rules, v, blow.radius, blow.power * f.weapon_power, soft_too);
            hard = chip.hard;
            if !chip.gone.is_empty() {
                out.push(Event::Chipped { id: self.id, part, voxels: chip.gone });
            }
        }
        let up = self.up(w);
        let mut hurt = blow.hurt * if hard { f.through_shell } else { 1.0 };
        let name = if hard { "shell_hit" } else { "beast_hurt" };
        out.push(Event::Sound { name, at: self.middle(w, def) });
        let away = level(self.motion.pos - from, up).normalize_or(-self.facing);
        match &mut self.mind {
            Mind::Night { state, .. } => {
                if *state == NightState::Stone {
                    // Stone does not feel. It must be broken like stone: by power.
                    hurt = blow.power * 0.35;
                } else {
                    // A light blow does not stop the arms that are already up.
                    let steady = if *state == NightState::Wind && blow.push < 7.0 { 1.0 } else { def.steady };
                    self.motion.vel += (away + up * 0.3) * blow.push * (1.0 - steady);
                    if *state != NightState::Flee && self.health - hurt < def.health * 0.3 {
                        *state = NightState::Flee;
                        self.time = 0.0;
                    }
                }
                self.health -= hurt;
            }
            // These two are never beaten. They go away or sulk.
            Mind::Nester { state, .. } => {
                *state = NesterState::Scared;
                self.time = 0.0;
            }
            Mind::Hill { .. } | Mind::Hauler => {}
        }
        hurt
    }
}
