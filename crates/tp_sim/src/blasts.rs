//! Thrown and placed jars, and what happens when they go off.

use crate::edits::olds;
use crate::{Event, HeartState, LiveItem, STEP, Sim, StepOut};
use glam::{Quat, Vec3};
use tp_core::{Blast, BodyId, Cause, Edits, VOXEL_M, hash01};

/// Jars that can exist at the same time.
pub const MAX_ITEMS: usize = 64;
/// Blasts in one world tick. More than this go off one tick later, so a pile of jars rolls
/// like thunder and never freezes the game.
pub const BLASTS_PER_TICK: usize = 6;
/// A jar inside a blast goes off after this time.
const CHAIN_SECONDS: f32 = 0.15;
const JAR_RADIUS: f32 = 0.16;
const JAR_GRAVITY: f32 = 14.0;
const THROW_SPEED: f32 = 13.0;
/// Newton seconds per unit of blast power at the centre, and the most speed it gives.
const PUSH: f32 = 40.0;
const PUSH_SPEED: f32 = 13.0;

impl Sim {
    pub(crate) fn use_item(&mut self, key: &str, at: Option<Vec3>, out: &mut StepOut) {
        let Some(fuse) = self.packs.item(key).map(|d| d.fuse) else {
            return out.say(&format!("There is no item named {key}."));
        };
        if self.items.len() >= MAX_ITEMS {
            return out.say("There are enough jars around.");
        }
        if at.is_some_and(|p| !p.is_finite() || p.distance(self.player.eye()) > crate::REACH_M) {
            self.in_reach(at.unwrap_or(Vec3::INFINITY), out);
            return;
        }
        if !self.takes_item(key) {
            return out.say("You have none left. Make some at the crafting table.");
        }
        let fuse_left = fuse.max(0.0);
        let up = self.player.up;
        let (pos, vel, spin) = match at {
            Some(p) if !p.is_finite() || !self.in_reach(p, out) => return,
            Some(p) => (p + up * (JAR_RADIUS + 0.01), Vec3::ZERO, Vec3::ZERO),
            None => {
                let eye = self.player.eye();
                // Not into the wall in front of the face.
                let free = self.world.raycast(&self.packs.mats, eye, self.look, 0.6);
                let away = free.map_or(0.6, |h| (h.distance - JAR_RADIUS).max(0.0));
                let vel = self.look * THROW_SPEED + up * 1.5 + self.player.vel;
                let spin = |salt| hash01(self.cfg.seed, self.steps, glam::IVec3::ZERO, salt) * 12.0 - 6.0;
                (eye + self.look * away, vel, Vec3::new(spin(1), spin(2), spin(3)))
            }
        };
        let number = self.next_item;
        self.next_item += 1;
        self.items.push(LiveItem {
            item: key.to_string(),
            number,
            pos,
            rot: Quat::IDENTITY,
            fuse_left,
            vel,
            spin,
        });
    }

    /// Jars fly, bounce and roll. A small ball against voxels and pieces.
    pub(crate) fn move_items(&mut self) {
        let t = &self.packs.mats;
        let info = *self.world.info();
        for j in &mut self.items {
            let up = info.up_at(j.pos);
            j.fuse_left -= STEP;
            if t.is_solid(self.world.get(info.voxel_at(j.pos))) {
                // Buried by an edit or a landing: come up.
                j.pos += up * VOXEL_M;
                j.vel = Vec3::ZERO;
                continue;
            }
            j.vel += info.gravity_at(j.pos, JAR_GRAVITY) * STEP;
            if t.is_liquid(self.world.get(info.voxel_at(j.pos))) {
                j.vel *= 0.94;
                j.spin *= 0.94;
            }
            let mut way = j.vel * STEP;
            for _ in 0..3 {
                let long = way.length();
                if long < 1e-6 {
                    break;
                }
                let far = long + JAR_RADIUS;
                let world = self.world.raycast(t, j.pos, way, far);
                let near = world.map_or(far, |h| h.distance);
                let hit = match self.bodies.raycast(t, j.pos, way, near) {
                    Some((id, h)) => {
                        let own = self.bodies.piece(id).map(|p| *p.grid.info());
                        let out = own.map_or(h.normal.as_vec3(), |i| crate::way_of(&i, h.voxel, h.normal));
                        Some((h.distance, self.bodies.pose(id).1 * out))
                    }
                    None => world.map(|h| (h.distance, crate::way_of(&info, h.voxel, h.normal))),
                };
                let Some((distance, normal)) = hit else {
                    j.pos += way;
                    break;
                };
                let done = (distance - JAR_RADIUS).max(0.0).min(long);
                j.pos += way * (done / long);
                let into = j.vel.dot(normal).min(0.0);
                let bounce = if into < -1.0 { 0.35 } else { 0.0 };
                let along = j.vel - normal * j.vel.dot(normal);
                // Rolling slows down at every touch.
                j.vel = along * if into < -1.0 { 0.75 } else { 0.96 } - normal * into * bounce;
                j.spin = normal.cross(along) / JAR_RADIUS;
                let rest = way * (1.0 - done / long);
                way = rest - normal * rest.dot(normal);
            }
            if j.spin.length_squared() > 1e-6 {
                let turn = Quat::from_scaled_axis(j.spin.clamp_length_max(25.0) * STEP);
                j.rot = (turn * j.rot).normalize();
            }
        }
        let low = |p: Vec3| !info.is_planet() && p.y < -8.0;
        self.items.retain(|j| info.outside(j.pos) < 60.0 && !low(j.pos));
    }

    /// Jars whose time is over go off, oldest first.
    pub(crate) fn blasts(&mut self, out: &mut StepOut) {
        for _ in 0..BLASTS_PER_TICK {
            let Some(i) = self.items.iter().position(|j| j.fuse_left <= 0.0) else { return };
            let j = self.items.remove(i);
            self.mods.item_used(&j);
            // The pack with this item may be gone since it was thrown.
            if let Some(effect) = self.packs.item(&j.item).map(|d| d.effect.clone()) {
                self.blast(&Blast { at: j.pos, effect }, out);
            }
        }
    }

    pub(crate) fn blast(&mut self, b: &Blast, out: &mut StepOut) {
        let radius = b.effect.radius.clamp(0.0, tp_break::MAX_BLAST_M);
        let mats = &self.packs.mats;
        out.events.push(Event::Blast { at: b.at, radius, cold: b.effect.puts_out_fire });
        self.noises.push(b.at);

        let mut e = Edits::new();
        let plan = tp_break::blast(&self.world, mats, b);
        e.apply(&mut self.world, &plan);
        if b.effect.puts_out_fire {
            tp_cells::douse_ball(&mut self.cells, b.at, radius);
        }
        if b.effect.sets_fire {
            tp_cells::ignite_ball(&mut self.cells, &self.world, mats, b.at, radius);
        }
        let broken = olds(&e.changes).filter(|c| mats.is_solid(c.1) && self.world.get(c.0).is_air());
        if let Some((at, mat, voxels)) = self.describe(broken) {
            out.small(Event::Broke { at, mat, voxels });
            self.goal.toppled += voxels as u64;
        }
        self.collect(tp_adventure::adventure::How::Blast, &e.changes, b.at);
        self.log.all(&e);

        // Pieces in the air or on the ground.
        let ids: Vec<BodyId> = self.bodies.ids().collect();
        for id in ids {
            let Some((lo, hi)) = self.bodies.bounds(id) else { continue };
            let nearest = b.at.clamp(lo, hi);
            if nearest.distance(b.at) >= radius * 2.0 {
                continue;
            }
            if nearest.distance(b.at) < radius
                && let Some(piece) = self.bodies.piece(id)
            {
                let (pos, rot) = self.bodies.pose(id);
                let local = Blast { at: rot.inverse() * (b.at - pos), effect: b.effect.clone() };
                let plan = tp_break::blast(&piece.grid, &self.packs.mats, &local);
                self.damage_body(id, &plan, out);
            }
        }
        if b.effect.power > 0.0 {
            self.impact.remember(b.at, radius * 2.0, Cause::Blast, self.steps);
            self.impact.pushes.push((b.at, radius * 2.0, b.effect.power, self.steps));
            let ids: Vec<BodyId> = self.bodies.ids().collect();
            for id in ids {
                self.push_from(id, b.at, radius * 2.0, b.effect.power);
            }
            self.push_living(b.at, radius * 2.0, b.effect.power, out);
        }

        for j in &mut self.items {
            let d = j.pos.distance(b.at);
            if d < radius && b.effect.power > 0.0 {
                j.fuse_left = j.fuse_left.min(CHAIN_SECONDS);
            }
            if d < radius * 2.0 && b.effect.power > 0.0 {
                let away = (j.pos - b.at).normalize_or(self.player.up);
                j.vel += (away + self.player.up * 0.4) * (8.0 * (1.0 - d / (radius * 2.0)));
            }
        }
        for h in &self.hearts {
            let HeartState::Asleep { at } = h.state else { continue };
            let at = crate::hands::heart_middle(self.world.info(), at);
            if at.distance(b.at) < radius + 0.5 {
                out.events.push(Event::HeartHit { at });
            }
        }
        if b.effect.power > 0.0 {
            self.blast_reaches(b.at, radius, b.effect.power);
            self.machines_blast(b.at, radius, out);
        }
    }

    /// Pushes a body away from a blast.
    pub(crate) fn push_from(&mut self, id: BodyId, at: Vec3, radius: f32, power: f32) {
        // A sleeping Heart cannot be blown awake: the tower has to come down.
        let alone = self.is_sleeping_heart(id)
            && self.bodies.piece(id).is_some_and(|p| p.grid.solid_count() <= 8);
        let Some((lo, hi)) = self.bodies.bounds(id) else { return };
        let (nearest, center) = (at.clamp(lo, hi), self.bodies.center(id));
        let strength = 1.0 - nearest.distance(at) / radius;
        if strength <= 0.0 || alone || self.held() == Some(id) {
            return;
        }
        let up = self.world.info().up_at(at);
        let mass = self.bodies.mass(id).max(1.0);
        let speed = (PUSH * power * strength / mass).min(PUSH_SPEED);
        let way = ((center - at).normalize_or(up) + up * 0.35).normalize_or(up);
        // Between the nearest side and the middle: pieces turn a little, but do not whirl.
        self.bodies.push(id, center.lerp(nearest, 0.25), way * (speed * mass));
    }

    fn push_living(&mut self, at: Vec3, radius: f32, power: f32, out: &mut StepOut) {
        let push = |center: Vec3, up: Vec3| {
            let strength = 1.0 - center.distance(at) / radius;
            let speed = (power * 0.1).min(PUSH_SPEED) * strength;
            (strength > 0.0).then(|| ((center - at).normalize_or(up) + up * 0.4) * speed)
        };
        let up = self.player.up;
        if let Some(v) = push(self.player.center(), up) {
            if v.length() > 2.5 {
                self.bonk(v, out);
            } else {
                self.player.vel += v;
            }
        }
        for b in &mut self.beasts {
            if let Some(v) = push(b.walker.center(), b.walker.up)
                && !matches!(b.mood, tp_beasts::Mood::Held)
            {
                b.walker.vel += v;
                if v.length() > 2.5 {
                    self.impact.hurt.push((b.number, at));
                }
            }
        }
    }
}
