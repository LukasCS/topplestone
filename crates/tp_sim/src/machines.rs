//! Hinges, ropes, carts and stamps inside the simulation.

use crate::{Event, REACH_M, Sim, StepOut, Target};
use glam::{IVec3, Vec3};
use tp_adventure::tame::Order;
use serde::{Deserialize, Serialize};
use tp_contraption::{Host, Machines, News, PartId, Pasted, Refused, Site, Spot, Stamp};
use tp_core::{Edits, sides_of};

/// The stamp that the player copied last.
pub const REST_NAME: &str = "my:copy";
/// Usual wind in metres per second, and what the wind horn adds.
const WIND: f32 = 5.0;
const GUST: f32 = 14.0;
/// How near a creature must stand to a cart to be tied to it.
const HARNESS_M: f32 = 6.0;
/// From the middle of the cart to the middle of the creature that pulls it.
const SHAFT_M: f32 = 4.6;
/// Share of the weight that is felt when it stands on wheels.
const ROLLS: f32 = 0.2;

/// What the player does with contraptions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MachineCommand {
    /// Puts a part ("contraptions:hinge") on the side `normal` of a world voxel.
    Place { key: String, on: IVec3, normal: IVec3, turned: bool },
    /// Opens a hinge, starts a motor, drives a cart: the part that owns this voxel.
    Use { target: Target },
    /// Ties a rope between two voxels, each with the side it is tied to. `length` in metres;
    /// nothing = as long as the way between them.
    Tie { ends: [(Target, IVec3); 2], length: Option<f32> },
    /// Joins a switch to a part, or takes the wire away again.
    Wire { from: Target, to: Target },
    /// Cuts the rope that the player looks at.
    CutRope,
    /// Drives the cart that the player stands on or looks at: forward and to the side, -1 to 1.
    Drive { forward: f32, steer: f32 },
    /// Turns a machine that stands still into ordinary ground.
    Park { target: Target },
    /// Builds a stamp with its anchor at this voxel. `turns` = quarter turns.
    Stamp { key: String, at: IVec3, turns: u8, mirror: bool },
    /// Remembers the box from `min` up to, but not including, `max` as [`REST_NAME`].
    Copy { min: IVec3, max: IVec3 },
}

impl Sim {
    pub fn machines(&self) -> &Machines {
        &self.machines
    }

    /// A stamp of the packs, or the copy that the player made, turned as he wants it.
    pub fn stamp(&self, key: &str, turns: u8, mirror: bool) -> Option<Stamp> {
        let mut s = match key {
            REST_NAME => self.powers.copy.clone()?,
            _ => self.addons.stamp(key)?.clone(),
        };
        if mirror {
            s.mirror(&self.addons.parts);
        }
        (0..turns & 3).for_each(|_| s.turn());
        Some(s)
    }

    /// The wind where the player is, in metres per second. It turns slowly.
    pub fn wind(&self) -> Vec3 {
        let up = self.world.info().up_at(self.player.pos);
        let [a, b] = sides_of(up);
        let t = self.steps as f32 / 60.0;
        let angle = 0.6 + (t * 0.011).sin() * 0.7;
        let strength = WIND * (1.0 + 0.35 * (t * 0.23).sin()) + GUST * (self.powers.gust / 3.0).min(1.0);
        (a * angle.cos() + b * angle.sin()) * strength
    }

    fn act<T>(
        &mut self,
        out: &mut StepOut,
        f: impl FnOnce(&mut Machines, &mut Site, &mut News) -> T,
    ) -> T {
        let (mut news, mut e) = (News::default(), Edits::new());
        let mut site = Site {
            world: &mut self.world,
            mats: &self.packs.mats,
            bodies: &mut self.bodies,
            edits: &mut e,
        };
        let r = f(&mut self.machines, &mut site, &mut news);
        self.reach.settle(&self.world, &self.packs.mats, &news.parked.changes);
        self.log.all(&e);
        self.log.not_rules(&news.parked);
        out.added.append(&mut news.added);
        for id in news.removed {
            self.impact.forget(id);
            if self.held() == Some(id) {
                self.held = None;
            }
            out.body_gone(id);
        }
        out.events.extend(news.events.into_iter().map(Event::Machine));
        r
    }

    /// Before every physics step.
    pub(crate) fn run_machines(&mut self, out: &mut StepOut) {
        if self.machines.is_empty() {
            return;
        }
        let wind = self.wind();
        self.act(out, |m, s, n| m.step(s, wind, n));
        if self.steps.is_multiple_of(6) && !self.cells.burning().is_empty() && self.machines.ropes().next().is_some() {
            let info = *self.world.info();
            let down = -self.player.up;
            let fires: Vec<Vec3> = self.cells.burning().iter().take(4000).map(|v| info.center(*v)).collect();
            let hot = |p: Vec3| fires.iter().any(|f| f.distance_squared(p) < 0.1);
            self.act(out, |m, s, n| m.burn(s.bodies, &hot, 0.1, down, n));
        }
    }

    pub(crate) fn machines_blast(&mut self, at: Vec3, radius: f32, out: &mut StepOut) {
        if !self.machines.is_empty() {
            let down = -self.world.info().up_at(at);
            self.act(out, |m, s, n| m.blast(s.bodies, at, radius, down, n));
        }
    }

    fn spot(&self, t: Target) -> Option<Spot> {
        match t {
            Target::World(voxel) => Some(Spot { host: Host::World, voxel }),
            Target::Body(id, voxel) if self.bodies.contains(id) => Some(Spot { host: Host::Body(id), voxel }),
            _ => None,
        }
    }

    fn spot_place(&self, s: Spot) -> Vec3 {
        match s.host {
            Host::World => self.world.info().center(s.voxel),
            Host::Body(id) => self.body_point(id, s.voxel),
        }
    }

    /// The part of a contraption that this voxel belongs to, or that holds what it belongs to.
    pub fn part_at(&self, t: Target) -> Option<PartId> {
        let spot = self.spot(t)?;
        self.machines.part_at(spot).or_else(|| self.machines.part_of(spot))
    }

    pub(crate) fn machine_command(&mut self, c: &MachineCommand, out: &mut StepOut) {
        let (eye, look) = (self.player.eye(), self.look);
        let refused = |r: Result<(), Refused>, out: &mut StepOut| {
            if let Err(r) = r {
                out.say(r.text());
            }
        };
        match c {
            MachineCommand::Place { key, on, normal, turned } => {
                if !self.in_reach(self.world.info().center(*on), out) {
                    return;
                }
                let fit = self.machines.fit(&self.world, &self.packs.mats, key, *on, *normal, look, *turned);
                let Some(fit) = fit.filter(|f| f.free) else { return out.say("There is no room for that here.") };
                if fit.cells.iter().any(|c| self.is_in_player(c.0)) {
                    return out.say("You are standing there.");
                }
                let costs = crate::life::counts(fit.cells.iter().map(|c| c.1));
                if !self.pay(&costs) {
                    return out.say(&format!("You need {}.", self.names_of(&costs)));
                }
                let at = self.world.info().center(fit.cells[0].0);
                let (mat, n) = (fit.cells[0].1, fit.cells.len() as u32);
                if self.act(out, |m, s, _| m.place(s, &fit)).is_some() {
                    out.events.push(Event::Placed { at, mat, voxels: n });
                }
            }
            MachineCommand::Use { target } => {
                let Some(id) = self.part_at(*target) else { return };
                let place = self.spot(*target).map(|s| self.spot_place(s)).unwrap_or(Vec3::INFINITY);
                if self.in_reach(place, out) {
                    let r = self.act(out, |m, s, n| m.use_part(s, id, eye, look, n));
                    refused(r, out);
                }
            }
            MachineCommand::Tie { ends, length } => {
                let spots = [self.spot(ends[0].0), self.spot(ends[1].0)];
                let [Some(a), Some(b)] = spots else { return };
                // One end must be near; the other one may be up on a crane.
                if self.spot_place(b).distance(eye).min(self.spot_place(a).distance(eye)) > REACH_M {
                    return out.say("That is too far away.");
                }
                let ends = [(a, ends[0].1), (b, ends[1].1)];
                let (w, t) = (&self.world, &self.packs.mats);
                let length = length.filter(|l| l.is_finite());
                if self.machines.tie(w, t, &self.bodies, ends, length).is_none() {
                    out.say("The rope is too short for that.");
                }
            }
            MachineCommand::Wire { from, to } => {
                if let (Some(a), Some(b)) = (self.part_at(*from), self.part_at(*to)) {
                    let on = self.machines.wire(a, b);
                    out.say(if on { "Joined." } else { "The wire is gone." });
                }
            }
            MachineCommand::CutRope => {
                let down = -self.player.up;
                if let Some((id, _)) = self.machines.rope_on_ray(&self.bodies, eye, look, REACH_M, down) {
                    self.act(out, |m, s, n| m.cut(s.bodies, id, n));
                }
            }
            MachineCommand::Drive { forward, steer } => {
                if let Some(host) = self.my_cart() {
                    self.machines.set_cart_drive(host, *forward, *steer);
                }
            }
            MachineCommand::Park { target } => {
                if let Some(id) = self.part_at(*target) {
                    let r = self.act(out, |m, s, n| m.park(s, id, n));
                    refused(r, out);
                }
            }
            MachineCommand::Stamp { key, at, turns, mirror } => {
                let Some(stamp) = self.stamp(key, *turns, *mirror) else { return out.say("There is no such stamp.") };
                if self.world.info().center(*at).distance(eye) > REACH_M * 3.0 {
                    return out.say("That is too far away.");
                }
                if stamp.places(*at).any(|c| self.is_in_player(c.0)) {
                    return out.say("You are standing there.");
                }
                let costs: Vec<_> = stamp.needs().into_iter().collect();
                if !self.pay(&costs) {
                    return out.say(&format!("You need {}.", self.names_of(&costs)));
                }
                if let Err(r) = self.paste(&stamp, *at, out) {
                    self.pay_back(&costs);
                    out.say(r);
                }
            }
            MachineCommand::Copy { min, max } => {
                match self.machines.copy(&self.world, &self.packs.mats, &self.bodies, *min, *max) {
                    Ok(s) => {
                        out.say(&format!("Copied: {} voxels. Now it can be built again.", s.cells.len()));
                        self.powers.copy = Some(s);
                    }
                    Err(e) => out.say(&e.0),
                }
            }
        }
    }

    pub(crate) fn paste(&mut self, stamp: &Stamp, at: IVec3, out: &mut StepOut) -> Result<(), &'static str> {
        let Pasted { voxels, .. } = self
            .act(out, |m, s, n| {
                let r = m.paste(s, stamp, at, false);
                if !stamp.parts.is_empty() {
                    // Machines hold what hangs on them, like one that was parked. Without this
                    // the sails of a windmill fall off where the 1 m blocks lie badly.
                    n.parked.append(s.edits);
                    *s.edits = Edits::new();
                }
                r
            })
            .map_err(|r| r.text())?;
        let mat = stamp.cells.first().map_or(tp_core::Mat::RUBBLE, |c| c.1);
        out.events.push(Event::Placed { at: self.world.info().center(at), mat, voxels });
        Ok(())
    }

    /// Ties a tame creature to the nearest cart, or unties it.
    pub(crate) fn harness(&mut self, beast: u32, out: &mut StepOut) {
        let Some(at) = self.beasts.iter().find(|b| b.number == beast).map(|b| b.walker.center()) else { return };
        let Some(t) = self.life.adv.tames.iter_mut().find(|t| t.beast == beast && t.is_tame()) else {
            return out.say("It does not trust you enough. Feed it first.");
        };
        if matches!(t.order, Order::Pull { .. }) {
            t.order = Order::Follow;
            return out.say("The cart is free again.");
        }
        let (machines, bodies) = (&self.machines, &self.bodies);
        let wheel = |p: &tp_contraption::Part| {
            self.addons.parts.get(&p.key).is_some_and(|d| d.kind == tp_contraption::Kind::Wheel)
        };
        let near = machines
            .parts()
            .filter(|p| wheel(p.1))
            .filter_map(|(id, _)| Some((id, machines.place_of(bodies, id)?.distance(at))))
            .filter(|p| p.1 < HARNESS_M)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((id, _)) = near else { return out.say("Bring it beside a cart first.") };
        let host = |s: &Sim| s.machines.parts().find(|p| p.0 == id).map(|p| p.1.host);
        if host(self) == Some(Host::World) {
            // The cart stood still as ground.
            let (eye, look) = (self.player.eye(), self.look);
            if let Err(r) = self.act(out, |m, s, n| m.use_part(s, id, eye, look, n)) {
                return out.say(r.text());
            }
        }
        let Some(Host::Body(cart)) = host(self) else { return out.say("This cart does not come loose.") };
        // Nobody drives it and nothing brakes: it rolls freely.
        self.machines.set_cart_drive(Host::Body(cart), f32::MIN_POSITIVE, 0.0);
        if let Some(t) = self.life.adv.tames.iter_mut().find(|t| t.beast == beast) {
            t.order = Order::Pull { cart: cart.0 };
        }
        out.say("It pulls the cart now. Walk, and it comes after you.");
    }

    /// Carts roll after the creatures that pull them.
    pub(crate) fn haul(&mut self) {
        for t in &mut self.life.adv.tames {
            let Order::Pull { cart } = t.order else { continue };
            let id = tp_core::BodyId(cart);
            let beast = self.beasts.iter().find(|b| b.number == t.beast);
            let (Some(b), true) = (beast, self.bodies.contains(id)) else {
                t.order = Order::Follow;
                continue;
            };
            let up = b.walker.up;
            let middle = self.bodies.center(id);
            let way = tp_adventure::level(b.walker.center() - middle, up);
            let far = way.length();
            if far > HARNESS_M * 2.5 {
                t.order = Order::Stay;
                continue;
            }
            let mass = self.bodies.mass(id);
            self.life.load_kg = mass * ROLLS;
            if far < SHAFT_M {
                continue;
            }
            let way = way / far;
            let speed = self.bodies.velocity(id).0.dot(way);
            let want = b.walker.vel.dot(way).max(0.0) + (far - SHAFT_M) * 2.0;
            let push = (want - speed).clamp(0.0, 0.2) * mass;
            // At the front end, so that the cart turns after the animal.
            self.bodies.push(id, middle + way * 1.8, way * push);
        }
    }

    /// The body below the feet or in the view, if it is a cart.
    fn my_cart(&self) -> Option<Host> {
        let p = &self.player;
        let below = self.bodies.raycast(&self.packs.mats, p.pos + p.up * 0.3, -p.up, 1.0);
        let seen = || self.bodies.raycast(&self.packs.mats, p.eye(), self.look, REACH_M);
        let id = below.or_else(seen)?.0;
        let host = Host::Body(id);
        (self.machines.cart_forward(&self.bodies, host) != Vec3::ZERO).then_some(host)
    }
}
