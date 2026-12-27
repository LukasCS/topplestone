//! What raised Hearts give to the player: one power for each climate of the planet.

use crate::{Event, HeartState, Power, REACH_M, STEP, Sim, StepOut, Target};
use glam::{IVec3, Vec3};
use tp_core::{Cause, Edits, Mat, MatKind, hash_u64};

/// Metres that the rope of the Meadow reaches, and its speed.
const ROPE_M: f32 = 45.0;
const ROPE_SPEED: f32 = 17.0;
const HORN_M: f32 = 16.0;
const HORN_SPEED: f32 = 11.0;
/// The most push for one body, in newton seconds.
const HORN_PUSH: f32 = 9000.0;
const GREEN_M: f32 = 24.0;
const FROST_M: f32 = 18.0;
const FROST_RADIUS: f32 = 2.4;
const HAMMER_POWER: f32 = 140.0;
const HAMMER_RADIUS: f32 = 1.8;

#[derive(Default)]
pub(crate) struct Powers {
    /// Seconds until each power works again, in the order of `Power::ALL`.
    wait: [f32; 6],
    /// Where the rope pulls to, and seconds left.
    pub rope: Option<(Vec3, f32)>,
    /// Seconds of strong wind that are left.
    pub gust: f32,
    /// The stamp that the player copied last.
    pub copy: Option<tp_contraption::Stamp>,
    /// Step from which the walking stone may be looked at again.
    pub stone_again: u64,
}

impl Sim {
    /// Seconds until a power works again.
    pub fn power_wait(&self, p: Power) -> f32 {
        self.powers.wait[p as usize]
    }

    /// Where the rope of the Meadow is tied at the moment.
    pub fn rope_to(&self) -> Option<Vec3> {
        self.powers.rope.map(|r| r.0)
    }

    pub(crate) fn rest_powers(&mut self) {
        for w in &mut self.powers.wait {
            *w = (*w - STEP).max(0.0);
        }
        self.powers.gust = (self.powers.gust - STEP).max(0.0);
    }

    pub(crate) fn use_power(&mut self, p: Power, out: &mut StepOut) {
        if !self.has_power(p) {
            return out.say("You do not have this power yet. Raise the Heart of its land.");
        }
        if self.powers.wait[p as usize] > 0.0 {
            return;
        }
        let done = match p {
            Power::Rope => self.throw_rope(out),
            Power::WindHorn => self.blow_horn(out),
            Power::GreenHand => self.green_hand(out),
            Power::FrostBreath => self.frost_breath(out),
            Power::SeaLung => {
                out.say("You breathe under water and swim fast. This always works.");
                None
            }
            Power::QuakeHammer => self.quake_hammer(out),
        };
        if let Some((at, seconds)) = done {
            self.powers.wait[p as usize] = seconds;
            out.events.push(Event::PowerUsed { power: p, at });
        }
    }

    /// Pulls the player to a wall, or a light piece to the player.
    fn throw_rope(&mut self, out: &mut StepOut) -> Option<(Vec3, f32)> {
        let eye = self.player.eye();
        let Some(aim) = self.aim(ROPE_M) else {
            out.say("The rope finds nothing to hold.");
            return None;
        };
        let at = eye + self.look * aim.hit.distance;
        if let Target::Body(id, _) = aim.target
            && self.bodies.mass(id) <= crate::MAX_CARRY
            && !self.is_sleeping_heart(id)
        {
            let mass = self.bodies.mass(id);
            let way = (eye - at).normalize_or_zero() + self.player.up * 0.35;
            let speed = (aim.hit.distance * 0.9).clamp(4.0, 16.0);
            self.bodies.push(id, self.bodies.center(id), way * (speed * mass));
            return Some((at, 0.6));
        }
        self.powers.rope = Some((at, ROPE_M / ROPE_SPEED + 0.5));
        Some((at, 0.4))
    }

    /// Speed of the player while a rope pulls him.
    pub(crate) fn pull_of_rope(&mut self) -> Option<Vec3> {
        let (to, left) = self.powers.rope?;
        let up = self.player.up;
        let way = to - self.player.center();
        let stuck = left < ROPE_M / ROPE_SPEED && self.player.bumped > ROPE_SPEED * 0.6;
        if way.length() < 1.3 || left <= 0.0 || self.player.jump || stuck {
            self.powers.rope = None;
            self.player.jump = false;
            // A hop at the end, so that he comes over the edge he aimed at.
            self.player.vel = way.normalize_or_zero() * 3.0 + up * 6.5;
            return None;
        }
        self.powers.rope = Some((to, left - STEP));
        Some(way.normalize_or_zero() * ROPE_SPEED.min(way.length() / STEP))
    }

    fn blow_horn(&mut self, out: &mut StepOut) -> Option<(Vec3, f32)> {
        let (eye, look) = (self.player.eye(), self.look);
        let reach = |p: Vec3| {
            let d = p - eye;
            let far = d.length();
            let inside = far < HORN_M && (far < 1.5 || d.normalize_or(look).dot(look) > 0.75);
            inside.then(|| 1.0 - 0.6 * far / HORN_M)
        };
        for id in self.bodies.near(eye + look * (HORN_M * 0.5), HORN_M) {
            if self.is_sleeping_heart(id) || self.held() == Some(id) || self.walking_stone() == Some(id) {
                continue;
            }
            let center = self.bodies.center(id);
            if let Some(share) = reach(center) {
                let mass = self.bodies.mass(id);
                let push = (HORN_SPEED * share * mass).min(HORN_PUSH);
                self.bodies.push(id, center, (look + self.player.up * 0.25) * push);
            }
        }
        for b in &mut self.beasts {
            if let Some(share) = reach(b.walker.center()) {
                b.walker.vel += (look + b.walker.up * 0.4) * (HORN_SPEED * share);
            }
        }
        for j in &mut self.items {
            if let Some(share) = reach(j.pos) {
                j.vel += look * (HORN_SPEED * share * 1.5);
            }
        }
        self.life_push(reach, look * HORN_SPEED);
        // It blows out fires.
        for k in 1..6 {
            tp_cells::douse_ball(&mut self.cells, eye + look * (k as f32 * 2.5), 0.8 + k as f32 * 0.6);
        }
        self.powers.gust = 6.0;
        self.noises.push(eye);
        out.events.push(Event::Hit { at: eye, mat: Mat::AIR, energy: 0.0 });
        Some((eye + look * 2.0, 3.0))
    }

    fn green_hand(&mut self, out: &mut StepOut) -> Option<(Vec3, f32)> {
        let Some(hit) = self.world.raycast(&self.packs.mats, self.player.eye(), self.look, GREEN_M) else {
            out.say("Point at open ground.");
            return None;
        };
        let info = *self.world.info();
        let ground = self.packs.mats.get(hit.mat).key.clone();
        let choice: &[&str] = match ground.as_str() {
            "core:sand" => &["climates:palm", "climates:cactus", "climates:cactus_ball"],
            "climates:snow" => &["climates:snow_pine"],
            "climates:ash" => &["climates:dead_tree", "climates:mushroom"],
            "climates:lush_grass" => &["climates:jungle_tree", "climates:fern", "climates:palm"],
            "core:grass" | "core:dirt" | "core:moss" => &["core:oak", "core:oak_small", "core:bush"],
            _ => {
                out.say("Nothing grows on this. Try grass, sand or snow.");
                return None;
            }
        };
        let foot = hit.voxel + IVec3::Y;
        let pick = hash_u64(self.cfg.seed, self.steps, foot, 60) as usize;
        for i in 0..choice.len() {
            let key = choice[(pick + i) % choice.len()];
            if let Some(e) = self.put_prefab(key, foot, true) {
                if let Some((at, mat, voxels)) = self.describe(e.changes.iter().map(|c| (c.at, c.new))) {
                    out.events.push(Event::Placed { at, mat, voxels });
                }
                self.log.all(&e);
                self.remember(e);
                return Some((info.center(foot), 4.0));
            }
        }
        out.say("There is no room for it to grow.");
        None
    }

    /// Writes a prefab with its anchor at this voxel. With `whole` it must fit: only air, plants
    /// and water in its way, and nobody inside. The caller announces the edits.
    pub(crate) fn put_prefab(&mut self, key: &str, foot: IVec3, whole: bool) -> Option<Edits> {
        let (grid, anchor) = self.packs.prefab(key)?.build();
        let base = foot - anchor;
        if !self.world.info().fits(base, base + grid.size_voxels()) {
            return None;
        }
        let cells: Vec<(IVec3, Mat)> = grid.filled().map(|(v, m)| (base + v, m)).collect();
        if whole {
            let blocked = |v: IVec3| {
                self.packs.mats.is_solid(self.world.get(v)) && v.y >= foot.y || self.is_in_player(v)
            };
            let n = cells.iter().filter(|c| blocked(c.0)).count();
            if n * 12 > cells.len() {
                return None;
            }
        }
        let mut e = Edits::new();
        for (v, m) in cells {
            let old = self.world.get(v);
            if !self.packs.mats.is_solid(old) && !self.is_in_player(v) {
                e.set(&mut self.world, v, m);
            }
        }
        (!e.is_empty()).then_some(e)
    }

    fn frost_breath(&mut self, out: &mut StepOut) -> Option<(Vec3, f32)> {
        let (eye, look) = (self.player.eye(), self.look);
        let mats = &self.packs.mats;
        let hit = self.world.raycast_where(eye, look, FROST_M, |m| !m.is_air());
        let at = eye + look * hit.map_or(FROST_M * 0.6, |h| h.distance);
        let ice = mats.find("core:ice")?;
        let wet: Vec<IVec3> = self
            .world
            .ball(at, FROST_RADIUS)
            .into_iter()
            .map(|b| b.0)
            .filter(|&v| matches!(mats.kind(self.world.get(v)), MatKind::Liquid | MatKind::Sea))
            .collect();
        let mut e = Edits::new();
        for v in wet {
            if !self.is_in_player(v) {
                e.set(&mut self.world, v, ice);
            }
        }
        tp_cells::douse_ball(&mut self.cells, at, FROST_RADIUS * 1.5);
        // Ice that swims on the sea holds by itself, like a piece that has landed there.
        self.reach.settle(&self.world, &self.packs.mats, &e.changes);
        self.note_float(&e.changes);
        self.log.not_rules(&e);
        out.events.push(Event::Blast { at, radius: FROST_RADIUS, cold: true });
        Some((at, 0.5))
    }

    fn quake_hammer(&mut self, out: &mut StepOut) -> Option<(Vec3, f32)> {
        let Some(aim) = self.aim(REACH_M) else {
            out.say("The hammer hits only air.");
            return None;
        };
        let at = self.player.eye() + self.look * aim.hit.distance + self.look * (HAMMER_RADIUS * 0.4);
        self.impact.remember(at, HAMMER_RADIUS * 3.0, Cause::Impact, self.steps);
        match aim.target {
            Target::World(v) => {
                let mat = self.world.get(v);
                let plan: Vec<tp_core::Change> = self
                    .world
                    .ball(at, HAMMER_RADIUS)
                    .into_iter()
                    .map(|(v, d)| (v, self.world.get(v), HAMMER_POWER * (1.0 - 0.4 * d / HAMMER_RADIUS)))
                    .filter(|&(_, m, power)| self.packs.mats.breaks(m, power))
                    .map(|(at, old, _)| tp_core::Change { at, old, new: Mat::AIR })
                    .collect();
                let mut e = Edits::new();
                e.apply(&mut self.world, &plan);
                self.dug(e, v, mat, out);
            }
            Target::Body(id, _) => {
                let (pos, rot) = self.bodies.pose(id);
                let c = tp_core::Crush {
                    at: rot.inverse() * (at - pos),
                    radius_voxels: HAMMER_RADIUS / tp_core::VOXEL_M,
                    power: HAMMER_POWER,
                };
                let plan = self.bodies.piece(id).map(|p| tp_break::crush(&p.grid, &self.packs.mats, &c));
                self.damage_body(id, &plan.unwrap_or_default(), out);
            }
            Target::Beast(n) => self.hit_beast(n, out),
            Target::Critter(_) => {
                self.strike_critter(out);
            }
        }
        let ids: Vec<_> = self.bodies.ids().collect();
        for id in ids {
            self.push_from(id, at, HAMMER_RADIUS * 3.0, HAMMER_POWER * 0.6);
        }
        for h in &self.hearts {
            if let HeartState::Asleep { at: v } = h.state {
                let p = crate::hands::heart_middle(self.world.info(), v);
                if p.distance(at) < HAMMER_RADIUS + 0.5 {
                    out.events.push(Event::HeartHit { at: p });
                }
            }
        }
        self.noises.push(at);
        out.events.push(Event::Hit { at, mat: self.packs.mats.find("core:stone").unwrap_or(Mat::RUBBLE), energy: 60_000.0 });
        Some((at, 1.6))
    }
}
