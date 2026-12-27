//! What happens in every step: joints, motors, wind, wheels, ropes, and what gives way.

use crate::defs::Kind;
use crate::machines::{Event, Host, Machines, News, Part, PartId, Rope, RopeEnd, Site, Spot};
use glam::{IVec3, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use tp_core::{BodyId, Joint, JointEnd, JointKind, JointPlace, MatTable, Motor, VoxelGrid};
use tp_physics::{BODY_GRAVITY, Bodies, STEP};

/// Metres. The longest rope.
pub const MAX_ROPE: f32 = 64.0;
/// Newton. A rope that is tied without a winch.
pub const ROPE_STRENGTH: f32 = 900_000.0;
/// Materials lighter than this (kg per cubic metre) catch the wind: wool, thatch, leaves.
const CLOTH: f32 = 250.0;
/// Hits of the ground on a wheel are followed this fast (radians per second of the spring).
const SPRING: f32 = 24.0;
/// How well a wheel grips: sideways and forward force per force on the ground.
const GRIP: f32 = 0.9;
/// m/s² of a winch.
const SOFT: f32 = 1.5;

fn end_of(h: Host) -> JointEnd {
    match h {
        Host::World => JointEnd::World,
        Host::Body(b) => JointEnd::Body(b),
    }
}

/// A wheel in this step.
struct Rolling {
    id: PartId,
    hub: Vec3,
    axis: Vec3,
    forward: Vec3,
    /// How far the hub should rise so that the wheel stands on the ground. `None` = in the air.
    rise: Option<f32>,
    normal: Vec3,
    radius: f32,
    drive: f32,
}

impl Machines {
    /// One step of 1/60 second. Call it before `Bodies::step`. `wind` is the speed of the air
    /// in metres per second, in world directions.
    pub fn step(&mut self, s: &mut Site, wind: Vec3, news: &mut News) {
        self.check_life(s, news);
        self.follow_wires(s.bodies);
        self.make_joints(s.bodies);
        self.check_load(s, news);
        self.turn_things(s, wind);
        self.roll(s);
        self.ride_rails(s, news);
        self.pull_ropes(s);
        self.go_home(s, news);
        // Bodies that only lie around become ground like every other piece.
        let all = self.body_numbers();
        for &b in &all {
            s.bodies.set_keep(b, self.keeps(b));
        }
        for (b, m) in &mut self.bodies {
            m.speed_before = s.bodies.velocity(*b).0;
        }
    }

    // ---- life and death ----

    /// Drops voxels that are gone, and parts that lost half of theirs.
    fn check_life(&mut self, s: &mut Site, news: &mut News) {
        let (world, bodies) = (&*s.world, &*s.bodies);
        let mut loose: Vec<tp_core::JointId> = Vec::new();
        let is = |h: Host, v: IVec3| match h {
            Host::World => world.get(v),
            Host::Body(b) => bodies.piece(b).map_or(tp_core::Mat::AIR, |p| p.grid.get(v)),
        };
        let mut dead: Vec<PartId> = Vec::new();
        for (&id, p) in &mut self.parts {
            p.cells.retain(|&(v, m)| is(p.host, v) == m);
            // Only the top layer of a bogie is there while it moves.
            let whole = match self.defs.get(&p.key) {
                Some(d) if d.kind == Kind::Bogie && p.host != Host::World => p.made_of / d.size[0] as u32,
                _ => p.made_of,
            };
            if p.cells.len() * 2 < whole as usize || p.cells.is_empty() {
                dead.push(id);
                continue;
            }
            if let Some(a) = &mut p.arm {
                a.cells.retain(|&v| s.mats.is_solid(is(a.host, v)));
                // Both ends in the same grid: one of them became ground, or the other way round.
                if a.cells.is_empty() || a.host == p.host {
                    let at = Machines::world_place(bodies, p.host, p.at);
                    news.events.push(Event::LetGo { key: p.key.clone(), at });
                    loose.extend(p.joint.take().map(|j| j.0));
                    p.arm = None;
                }
            }
        }
        for id in dead {
            if let Some(p) = self.parts.remove(&id) {
                loose.extend(p.joint.map(|j| j.0));
                let at = Machines::world_place(bodies, p.host, p.at);
                news.events.push(Event::Broke { key: p.key, at });
                self.rails.stale = true;
            }
            self.drop_dead_wires();
        }
        let torn: Vec<PartId> = self
            .ropes
            .iter()
            .filter(|(_, r)| r.ends.iter().any(|e| !s.mats.is_solid(is(e.spot.host, e.spot.voxel))))
            .map(|(&i, _)| i)
            .collect();
        for j in loose {
            s.bodies.remove_joint(j);
        }
        for id in torn {
            self.remove_rope(s.bodies, id);
        }
    }

    /// Takes a rope away.
    pub fn remove_rope(&mut self, bodies: &mut Bodies, id: PartId) -> bool {
        let Some(r) = self.ropes.remove(&id) else { return false };
        if let Some((j, ..)) = r.joint {
            bodies.remove_joint(j);
        }
        true
    }

    /// The part lets go of what is in front of it. That is then an ordinary falling piece.
    pub(crate) fn let_go(&mut self, bodies: &mut Bodies, id: PartId) {
        if let Some(p) = self.parts.get_mut(&id) {
            if let Some((j, ..)) = p.joint.take() {
                bodies.remove_joint(j);
            }
            p.arm = None;
            (p.goal, p.coming_home) = (0.0, false);
        }
    }

    // ---- joints ----

    /// Makes the joints that are missing, and makes them again when an end moved to another body.
    pub(crate) fn make_joints(&mut self, bodies: &mut Bodies) {
        for p in self.parts.values_mut() {
            let Some(a) = &p.arm else { continue };
            let now = (p.host, a.host);
            if let Some((j, h1, h2)) = p.joint {
                if (h1, h2) == now && bodies.joint(j).is_some() {
                    continue;
                }
                bodies.remove_joint(j);
                p.joint = None;
            }
            let kind = match self.defs.get(&p.key).map(|d| d.kind) {
                Some(Kind::Hinge) => {
                    // A hair more than the motor uses, so that they do not work against each other.
                    JointKind::Pivot { limits: Some([p.room[0] - 0.01, p.room[1] + 0.01]) }
                }
                Some(Kind::Clamp) => JointKind::Fixed,
                _ => JointKind::Pivot { limits: None },
            };
            let joint = match (p.host, a.host) {
                (first, Host::Body(second)) => Joint {
                    first: end_of(first),
                    second,
                    on_first: a.on_part,
                    on_second: a.on_arm,
                    kind,
                    motor: None,
                    touch: false,
                },
                (Host::Body(second), Host::World) => {
                    // The body must be the second end. With the axis the other way round the
                    // angle keeps its sign.
                    let back = Quat::from_rotation_y(std::f32::consts::PI);
                    let flip = |j: JointPlace| JointPlace { at: j.at, turn: j.turn * back };
                    Joint {
                        first: JointEnd::World,
                        second,
                        on_first: flip(a.on_arm),
                        on_second: flip(a.on_part),
                        kind,
                        motor: None,
                        touch: false,
                    }
                }
                (Host::World, Host::World) => continue,
            };
            p.joint = bodies.add_joint(joint).map(|j| (j, now.0, now.1));
        }
        for r in self.ropes.values_mut() {
            let now = (r.ends[0].spot.host, r.ends[1].spot.host);
            if let Some((j, h1, h2)) = r.joint {
                if (h1, h2) == now && bodies.joint(j).is_some() {
                    continue;
                }
                bodies.remove_joint(j);
                r.joint = None;
            }
            let (a, b) = match now {
                (Host::World, Host::World) => continue,
                (x, y) if x == y => continue,
                (Host::Body(_), Host::World) => (r.ends[1], r.ends[0]),
                _ => (r.ends[0], r.ends[1]),
            };
            let Host::Body(second) = b.spot.host else { continue };
            let place = |e: &RopeEnd| JointPlace { at: e.at, turn: Quat::IDENTITY };
            let joint = Joint {
                first: end_of(a.spot.host),
                second,
                on_first: place(&a),
                on_second: place(&b),
                kind: JointKind::Rope { length: r.length },
                motor: None,
                touch: true,
            };
            r.joint = bodies.add_joint(joint).map(|j| (j, now.0, now.1));
        }
    }

    /// What carries too much lets go. One short knock is not enough, unless it is four times
    /// the strength.
    fn check_load(&mut self, s: &mut Site, news: &mut News) {
        let mut gone = Vec::new();
        for (&id, p) in &mut self.parts {
            let (Some((j, ..)), Some(d)) = (p.joint, self.defs.get(&p.key)) else { continue };
            let load = s.bodies.joint_state(j).map_or(0.0, |s| s.load);
            p.strained = if load > d.strength { p.strained.saturating_add(1) } else { 0 };
            if p.strained >= 4 || load > d.strength * 4.0 {
                let at = Machines::world_place(s.bodies, p.host, p.at);
                news.events.push(Event::LetGo { key: p.key.clone(), at });
                gone.push(id);
            }
        }
        for id in gone {
            self.let_go(s.bodies, id);
        }
        let mut torn = Vec::new();
        // Several tight ropes on one body share its weight.
        let tight = |r: &Rope| {
            let state = r.joint.and_then(|(j, ..)| s.bodies.joint_state(j));
            state.is_some_and(|x| x.value > r.length - 0.03)
        };
        let mut on: BTreeMap<Host, u32> = BTreeMap::new();
        for r in self.ropes.values().filter(|r| tight(r)) {
            *on.entry(r.ends[0].spot.host).or_default() += 1;
            *on.entry(r.ends[1].spot.host).or_default() += 1;
        }
        let mut loads: BTreeMap<PartId, f32> = BTreeMap::new();
        for (&id, r) in self.ropes.iter().filter(|r| tight(r.1)) {
            let of = |i: usize| match r.ends[i].spot.host {
                Host::World => 1.0,
                h => on.get(&h).map_or(1.0, |&n| n.max(1) as f32),
            };
            let mass = |b| self.held_mass(s.bodies, b);
            loads.insert(id, rope_load(&self.bodies, &mass, r, s, [of(0), of(1)]));
        }
        for (&id, r) in &mut self.ropes {
            let load = loads.get(&id).copied().unwrap_or(0.0);
            // Shown and used by winches: without the trembling of single steps.
            r.load += (load - r.load) * 0.1;
            r.strained = if load > r.strength { r.strained.saturating_add(1) } else { 0 };
            if r.strained >= 4 || load > r.strength * 4.0 {
                torn.push(id);
            }
        }
        for id in torn {
            self.snap(s.bodies, id, news);
        }
    }

    /// A body and everything that clamps hold on it.
    fn held_mass(&self, bodies: &Bodies, b: BodyId) -> f32 {
        let mut all = vec![b];
        let mut i = 0;
        while i < all.len() {
            let me = Host::Body(all[i]);
            for p in self.parts.values().filter(|p| self.kind(p) == Some(Kind::Clamp)) {
                let Some(a) = &p.arm else { continue };
                let other = if p.host == me { a.host } else if a.host == me { p.host } else { continue };
                if let Host::Body(o) = other
                    && !all.contains(&o)
                {
                    all.push(o);
                }
            }
            i += 1;
        }
        all.iter().map(|&b| bodies.mass(b)).sum()
    }

    pub(crate) fn snap(&mut self, bodies: &mut Bodies, id: PartId, news: &mut News) {
        if let Some([a, b]) = self.rope_ends(bodies, id) {
            news.events.push(Event::RopeSnapped { at: (a + b) * 0.5 });
            self.remove_rope(bodies, id);
        }
    }

    // ---- wires ----

    /// An axle that is turned by the wind drives what it is wired to.
    fn follow_wires(&mut self, bodies: &Bodies) {
        for i in 0..self.wires.len() {
            let (from, to) = self.wires[i];
            let Some(p) = self.parts.get(&from) else { continue };
            if self.kind(p) != Some(Kind::Axle) {
                continue;
            }
            let Some((_, _, Host::Body(b))) = p.joint else { continue };
            let axis = Machines::world_dir(bodies, p.host, p.axis);
            // One turn in four seconds is full power.
            let drive = (bodies.velocity(b).1.dot(axis) / 1.6).clamp(-1.0, 1.0);
            let drive = (drive * 8.0).round() / 8.0;
            if let Some(q) = self.parts.get_mut(&to) {
                q.drive = drive;
            }
        }
    }

    // ---- things that turn ----

    /// Bodies that hang on the rope of a winch, and whether the winch works now.
    fn winched(&self) -> BTreeMap<Host, bool> {
        let mut out = BTreeMap::new();
        for r in self.ropes.values() {
            let Some(w) = r.winch.and_then(|w| self.parts.get(&w)) else { continue };
            for e in r.ends.iter().filter(|e| e.spot.host != Host::World && e.spot.host != w.host) {
                *out.entry(e.spot.host).or_insert(false) |= w.drive != 0.0;
            }
        }
        out
    }

    fn turn_things(&mut self, s: &mut Site, wind: Vec3) {
        let winched = self.winched();
        let mut motors: Vec<(tp_core::JointId, Motor)> = Vec::new();
        for p in self.parts.values() {
            let (Some((j, ..)), Some(a), Some(d)) = (p.joint, &p.arm, self.defs.get(&p.key)) else {
                continue;
            };
            let angle = || s.bodies.joint_state(j).map_or(0.0, |x| x.value);
            let motor = match d.kind {
                // A drawbridge: the winch moves it, the hinge only holds it.
                Kind::Hinge if winched.contains_key(&a.host) => {
                    Motor { speed: 0.0, strength: d.friction }
                }
                Kind::Hinge => {
                    let goal = p.goal.clamp(p.room[0].min(0.0), p.room[1].max(0.0));
                    let left = goal - angle();
                    let speed = if left.abs() < 0.004 { 0.0 } else { (left * 6.0).clamp(-d.speed, d.speed) };
                    // Not much more than it needs: a door that meets an obstacle stops there and
                    // does not tear itself off.
                    let hub = Machines::world_place(s.bodies, p.host, p.at);
                    let need = match a.host {
                        Host::Body(b) => {
                            let far = s.bodies.center(b).distance(hub);
                            s.bodies.mass(b) * BODY_GRAVITY * (far + 0.5) * 2.0
                        }
                        Host::World => d.power,
                    };
                    Motor { speed, strength: d.power.min(need).max(d.friction) }
                }
                Kind::Axle if p.coming_home => {
                    let left = -angle();
                    let speed = if left.abs() < 0.004 { 0.0 } else { (left * 5.0).clamp(-1.2, 1.2) };
                    Motor { speed, strength: d.power.max(20_000.0).max(weight_moment(s.bodies, a.host)) }
                }
                Kind::Axle => {
                    let sail = if d.wind { sails(s, p, wind) } else { None };
                    match sail {
                        _ if d.speed > 0.0 => Motor { speed: p.drive * d.speed, strength: d.power },
                        Some(m) if m.strength > d.friction => Motor { strength: m.strength - d.friction, ..m },
                        _ => Motor { speed: 0.0, strength: d.friction },
                    }
                }
                _ => continue,
            };
            motors.push((j, motor));
        }
        for (j, m) in motors {
            let same = s.bodies.joint(j).and_then(|x| x.motor).is_some_and(|o| {
                (o.speed - m.speed).abs() < 0.002 && (o.strength - m.strength).abs() <= m.strength * 0.02
            });
            if !same {
                s.bodies.set_motor(j, Some(m));
            }
        }
    }

    // ---- wheels ----

    /// Wheels made of voxels are no circles, and the ground is made of steps. So the hub of a
    /// wheel is carried by a soft spring at the height at which a round wheel of its size would
    /// roll over the ground below. The wheel itself is still a body: it can be hit and broken,
    /// and when it is gone its corner of the cart drops down.
    fn roll(&mut self, s: &mut Site) {
        let info = *s.world.info();
        let mut all: BTreeMap<BodyId, Vec<Rolling>> = BTreeMap::new();
        for (&id, p) in &self.parts {
            let (Some(a), Some((j, ..))) = (&p.arm, p.joint) else { continue };
            if self.kind(p) != Some(Kind::Wheel) {
                continue;
            }
            let (Host::Body(cart), Host::Body(wheel)) = (p.host, a.host) else {
                // A wheel on something that stands still just turns.
                s.bodies.set_motor(j, Some(Motor { speed: 0.0, strength: 20.0 }));
                continue;
            };
            let hub = Machines::world_place(s.bodies, a.host, a.on_arm.at);
            let axis = Machines::world_dir(s.bodies, p.host, p.axis);
            let up = info.up_at(hub);
            let Some(forward) = axis.cross(up).try_normalize() else { continue };
            // While it rolls the hub stays at the height of the furthest corner, otherwise each
            // corner would throw the cart up. A cart that stands is let down onto the voxels.
            let speed = s.bodies.velocity(cart).0;
            let fast = (speed.length() * 1.5 - 0.1).clamp(0.0, 1.0);
            let low = lowest(s.bodies, wheel, a.on_arm.at, up, axis).min(a.radius);
            let radius = low + (a.radius + 0.01 - low) * fast;
            // Wheels on their side do not roll.
            let upright = axis.dot(up).abs() < 0.7;
            let (rise, normal) = if upright && radius > 0.1 {
                // Looks ahead a little: the spring needs time to lift the cart onto a step.
                let now = ground_under(s.world, s.mats, hub, up, forward, radius);
                let soon = hub + speed * 0.07;
                let soon = ground_under(s.world, s.mats, soon, up, forward, radius);
                if soon.0.unwrap_or(-1.0) > now.0.unwrap_or(-1.0) { soon } else { now }
            } else {
                (None, up)
            };
            all.entry(cart).or_default().push(Rolling {
                id,
                hub,
                axis,
                forward,
                rise,
                normal,
                radius: a.radius,
                drive: p.drive,
            });
        }
        for (cart, wheels) in all {
            let Some(first) = wheels.first().map(|w| w.forward) else { continue };
            let bodies = &mut *s.bodies;
            let mut mass = bodies.mass(cart);
            for w in &wheels {
                if let Some(Host::Body(b)) = self.parts[&w.id].arm.as_ref().map(|a| a.host) {
                    mass += bodies.mass(b);
                }
            }
            let on_ground = wheels.iter().filter(|w| w.rise.is_some()).count().max(1);
            let share = mass / on_ground as f32;
            let steer = self.bodies.get(&cart).map_or(0.0, |m| m.steer);
            let still = wheels.iter().all(|w| w.drive == 0.0);
            let mut pushes = Vec::new();
            for w in &wheels {
                let sign = w.forward.dot(first).signum();
                let (vel, spin) = bodies.velocity(cart);
                let v = vel + spin.cross(w.hub - bodies.center(cart));
                let along = v.dot(w.forward);
                let Some(d) = self.defs.get(&self.parts[&w.id].key) else { continue };
                let mut turning = along / w.radius.max(0.1);
                if let Some(rise) = w.rise {
                    let up = w.normal;
                    let g = info.gravity_at(w.hub, BODY_GRAVITY).length();
                    let mut lift = share * (g + SPRING * SPRING * rise - 1.7 * SPRING * v.dot(up));
                    lift = lift.clamp(0.0, share * g * 5.0);
                    let grip = GRIP * lift * STEP;
                    let side = (w.axis - up * w.axis.dot(up)).normalize_or(w.axis);
                    let before = (w.hub - bodies.center(cart)).dot(first).clamp(-1.0, 1.0);
                    let side = Quat::from_axis_angle(up, -steer * 0.5 * before) * side;
                    let ahead = side.cross(up).normalize_or(w.forward);
                    let ahead = if ahead.dot(w.forward) < 0.0 { -ahead } else { ahead };
                    let across = (-v.dot(side) * share * 0.6).clamp(-grip, grip);
                    let speed = v.dot(ahead);
                    let mut forth = if still {
                        // Rolling costs a little, and a cart that hardly rolls stands still.
                        let most = (share * g * 0.015 + d.friction / w.radius.max(0.2)) * STEP;
                        let most = if speed.abs() < 0.12 { most * 6.0 } else { most };
                        let most = if self.parts[&w.id].goal > 0.5 { share * 3.0 * STEP } else { most };
                        (-speed * share).clamp(-most, most)
                    } else {
                        let want = w.drive * sign * d.speed * w.radius;
                        let most = d.power / w.radius.max(0.2) * STEP;
                        ((want - speed) * share).clamp(-most, most)
                    };
                    forth = forth.clamp(-grip, grip);
                    pushes.push((w.hub, up * (lift * STEP) + side * across + ahead * forth));
                } else if !still {
                    turning = w.drive * sign * d.speed;
                }
                if let Some((j, ..)) = self.parts[&w.id].joint {
                    // Forward is `axis x up`, so rolling forward turns around the axis.
                    let speed = (turning * 50.0).round() / 50.0;
                    let m = Motor { speed, strength: 60.0 + share * 2.0 };
                    if bodies.joint(j).and_then(|x| x.motor).is_none_or(|o| o.speed != m.speed) {
                        bodies.set_motor(j, Some(m));
                    }
                }
            }
            for (at, impulse) in pushes {
                bodies.push(cart, at, impulse);
            }
        }
    }

    // ---- ropes ----

    /// World places of both ends of a rope.
    pub fn rope_ends(&self, bodies: &Bodies, id: PartId) -> Option<[Vec3; 2]> {
        let r = self.ropes.get(&id)?;
        Some(r.ends.map(|e| Machines::world_place(bodies, e.spot.host, e.at)))
    }

    /// Winches: ropes get shorter and longer.
    fn pull_ropes(&mut self, s: &mut Site) {
        for r in self.ropes.values_mut() {
            let Some(w) = r.winch.and_then(|w| self.parts.get(&w)) else { continue };
            let Some(d) = self.defs.get(&w.key) else { continue };
            let ends = r.ends.map(|e| Machines::world_place(s.bodies, e.spot.host, e.at));
            let far = ends[0].distance(ends[1]);
            // The drum starts and stops softly. A rope that jerks would tear things off.
            let mut want = w.drive * d.speed;
            if want > 0.0 && r.load > d.power {
                want = 0.0;
            }
            r.pull += (want - r.pull).clamp(-SOFT * STEP, SOFT * STEP);
            let mut length = r.length - r.pull * STEP;
            if want > 0.0 && r.length > far + 0.05 {
                // A loose rope is wound up fast.
                r.pull = 0.0;
                length = (r.length - 4.0 * STEP).max(far + 0.02);
            }
            let length = length.clamp(0.4, MAX_ROPE);
            if length == r.length {
                continue;
            }
            r.length = length;
            if let Some((j, ..)) = r.joint {
                s.bodies.set_rope(j, r.length);
            }
        }
    }

    /// Ties a rope from one voxel to another one. `None` as length = as long as the way
    /// between them. An end on a winch part can be pulled in. The rope does nothing while both
    /// ends are part of the ground; it starts to work when one of them comes loose.
    pub fn tie(
        &mut self,
        w: &VoxelGrid,
        t: &MatTable,
        bodies: &Bodies,
        ends: [(Spot, IVec3); 2],
        length: Option<f32>,
    ) -> Option<PartId> {
        let mut made = Vec::new();
        for (spot, normal) in ends {
            let (info, mat) = match spot.host {
                Host::World => (*w.info(), w.get(spot.voxel)),
                Host::Body(b) => {
                    let g = &bodies.piece(b)?.grid;
                    (*g.info(), g.get(spot.voxel))
                }
            };
            if !t.is_solid(mat) {
                return None;
            }
            let f = info.frame(spot.voxel);
            let n = normal.clamp(IVec3::NEG_ONE, IVec3::ONE).as_vec3();
            // Tied on the side that was clicked.
            let mut at = f.at + (f.x * n.x + f.y * n.y + f.z * n.z) * 0.5;
            // On a winch or on the block above a hook: in line with the middle of that part, so
            // that it hangs straight.
            let mut v = spot.voxel;
            for _ in 0..4 {
                if let Some(p) = self.part_at(Spot { host: spot.host, voxel: v }).and_then(|p| self.parts.get(&p)) {
                    let to = p.at - at;
                    let side = to - p.out * to.dot(p.out);
                    let way = f.x * n.x + f.y * n.y + f.z * n.z;
                    if p.out.dot(way.normalize_or_zero()).abs() > 0.9 && side.length() < 0.3 {
                        at += side;
                    }
                    break;
                }
                match info.step(v, -normal.clamp(IVec3::NEG_ONE, IVec3::ONE)) {
                    Some(b) => v = b,
                    None => break,
                }
            }
            made.push(RopeEnd { spot, at });
        }
        if made[0].spot == made[1].spot {
            return None;
        }
        let winch = made.iter().find_map(|e| {
            self.part_at(e.spot).filter(|&p| self.def(p).is_some_and(|d| d.kind == Kind::Winch))
        });
        // The winch is always the first end, so that the other one is what hangs.
        if winch.is_some() && self.part_at(made[0].spot) != winch {
            made.swap(0, 1);
        }
        let place = |e: &RopeEnd| Machines::world_place(bodies, e.spot.host, e.at);
        let far = place(&made[0]).distance(place(&made[1]));
        let length = length.unwrap_or(far).max(far.min(MAX_ROPE)).clamp(0.4, MAX_ROPE);
        if far > MAX_ROPE {
            return None;
        }
        let strength = winch.and_then(|w| self.def(w)).map_or(ROPE_STRENGTH, |d| d.strength);
        let id = self.new_id();
        let ends = [made[0], made[1]];
        self.ropes.insert(id, Rope { ends, length, winch, strength, burnt: 0.0, joint: None, pull: 0.0, strained: 0, load: 0.0 });
        Some(id)
    }

    // ---- coming home ----

    /// Hinges that are shut, and things that were told to come home, become ground again.
    fn go_home(&mut self, s: &mut Site, news: &mut News) {
        const QUIET: u16 = 20;
        let winched = self.winched();
        let mut ready: Vec<PartId> = Vec::new();
        for (&id, p) in &mut self.parts {
            let (Some(a), Some((j, ..))) = (&p.arm, p.joint) else { continue };
            let kind = self.defs.get(&p.key).map(|d| d.kind);
            let shuts = kind == Some(Kind::Hinge) && p.goal == 0.0;
            let state = s.bodies.joint_state(j).map_or(1.0, |x| x.value.abs());
            let spin = match a.host {
                Host::Body(b) => s.bodies.velocity(b).1.length(),
                Host::World => 0.0,
            };
            let pulled = winched.get(&a.host) == Some(&true);
            let calm = (shuts && !pulled || p.coming_home) && state < 0.012 && spin < 0.05;
            p.quiet = if calm { p.quiet.saturating_add(1) } else { 0 };
            if p.quiet >= QUIET && p.quiet.is_multiple_of(QUIET) {
                ready.push(id);
            }
        }
        let mut done: BTreeSet<BodyId> = BTreeSet::new();
        for id in ready {
            let ids = self.joined(id);
            if ids.is_empty() || ids.iter().any(|b| done.contains(b)) {
                continue;
            }
            // Every joint of the whole thing must be quiet, and one of them hangs on the ground.
            let mine = |h: Host| matches!(h, Host::Body(b) if ids.contains(&b));
            let all_calm = self.parts.values().all(|p| {
                let Some(a) = &p.arm else { return true };
                !(mine(p.host) || mine(a.host)) || p.quiet >= QUIET
            });
            let held = self.parts.values().any(|p| {
                p.arm.as_ref().is_some_and(|a| {
                    p.host == Host::World && mine(a.host) || a.host == Host::World && mine(p.host)
                })
            });
            if all_calm && held && self.put_down(s, &ids, true, news).is_ok() {
                done.extend(ids);
            }
        }
    }

    // ---- using things ----

    /// The player uses a part: a hinge opens and shuts, a motor, winch, wheel or bogie goes
    /// forward, stops, goes back and stops, a clamp lets go or grabs, a switch uses everything
    /// that it is wired to. What stands still is started first. `eye` and `look` say where the
    /// player is: a gate opens away from him, a cart drives where he looks.
    pub fn use_part(
        &mut self,
        s: &mut Site,
        id: PartId,
        eye: Vec3,
        look: Vec3,
        news: &mut News,
    ) -> Result<(), crate::start::Refused> {
        self.use_deep(s, id, eye, look, news, 0)
    }

    fn use_deep(
        &mut self,
        s: &mut Site,
        id: PartId,
        eye: Vec3,
        look: Vec3,
        news: &mut News,
        depth: u32,
    ) -> Result<(), crate::start::Refused> {
        use crate::start::Refused;
        let kind = self.parts.get(&id).and_then(|p| self.kind(p)).ok_or(Refused::Unknown)?;
        let running = |m: &Machines| m.parts[&id].arm.is_some();
        let next = |d: f32, before: f32| match (d, before) {
            (0.0, b) if b > 0.0 => (-1.0, 0.0),
            (0.0, _) => (1.0, 1.0),
            (d, b) => (0.0, if d > 0.0 { b } else { 0.0 }),
        };
        match kind {
            Kind::Hinge => {
                if !running(self) {
                    self.start(s, id, None, news)?;
                }
                let p = &self.parts[&id];
                if p.goal != 0.0 {
                    self.shut(id);
                } else {
                    let goal = self.opens_to(s.bodies, id, eye);
                    if goal == 0.0 {
                        return Err(Refused::Tight);
                    }
                    self.open(id, goal);
                }
                Ok(())
            }
            Kind::Axle | Kind::Wheel | Kind::Bogie => {
                let moves = match self.parts[&id].host {
                    Host::Body(b) if kind == Kind::Bogie => self.bodies.contains_key(&b),
                    _ => running(self),
                };
                if !moves {
                    self.start(s, id, None, news)?;
                }
                let drives = self.def(id).is_some_and(|d| d.speed > 0.0);
                if !drives {
                    return Ok(());
                }
                if kind == Kind::Axle {
                    let p = self.parts.get_mut(&id).ok_or(Refused::Unknown)?;
                    // `room` is free for axles: it remembers the last direction.
                    (p.drive, p.room[0]) = next(p.drive, p.room[0]);
                    p.coming_home = false;
                    return Ok(());
                }
                self.drive_cart(s.bodies, id, look);
                Ok(())
            }
            Kind::Winch => {
                // What hangs on its rope is taken out of the ground.
                let mine = |h: &Rope| h.winch == Some(id);
                let ropes: Vec<PartId> = self.ropes.iter().filter(|r| mine(r.1)).map(|r| *r.0).collect();
                for r in ropes {
                    let hosts = self.ropes[&r].ends.map(|e| e.spot.host);
                    // A rope that leads from a crane to the ground may stay tied to it.
                    match self.start_hanging(s, r, news) {
                        Err(e) if hosts == [Host::World; 2] => return Err(e),
                        _ => {}
                    }
                }
                let p = self.parts.get_mut(&id).ok_or(Refused::Unknown)?;
                (p.drive, p.room[0]) = next(p.drive, p.room[0]);
                Ok(())
            }
            Kind::Clamp => self.use_clamp(s, id, news),
            Kind::Switch => {
                let at = self.place_of(s.bodies, id).unwrap_or_default();
                let p = self.parts.get_mut(&id).ok_or(Refused::Unknown)?;
                p.goal = 1.0 - p.goal;
                news.events.push(Event::Switched { at, on: p.goal > 0.5 });
                let to: Vec<PartId> = self.wires.iter().filter(|w| w.0 == id).map(|w| w.1).collect();
                let mut first = Ok(());
                if depth < 4 {
                    for t in to {
                        let r = self.use_deep(s, t, eye, look, news, depth + 1);
                        first = first.and(r);
                    }
                }
                first
            }
            Kind::Rail => Err(Refused::Unknown),
        }
    }

    /// Which way a shut hinge opens: away from the player, if there is enough room.
    fn opens_to(&self, bodies: &Bodies, id: PartId, eye: Vec3) -> f32 {
        let p = &self.parts[&id];
        let Some(Host::Body(b)) = p.arm.as_ref().map(|a| a.host) else { return 0.0 };
        let hinge = Machines::world_place(bodies, p.host, p.at);
        let axis = Machines::world_dir(bodies, p.host, p.axis);
        let middle = bodies.center(b);
        let way = axis.cross(middle - hinge);
        let away = if way.dot(middle - eye) >= 0.0 { 1 } else { 0 };
        let (best, other) = (p.room[away], p.room[1 - away]);
        // Things with a lying axis open downward or upward, to the side with more room.
        let goal = if best.abs() < 0.6 && other.abs() > best.abs() { other } else { best };
        if goal.abs() < 0.12 { 0.0 } else { goal }
    }

    /// Sets the angle for all hinges of the same gate.
    fn open(&mut self, id: PartId, goal: f32) {
        let (arm, axis) = {
            let p = &self.parts[&id];
            (p.arm.as_ref().map(|a| a.host), p.axis)
        };
        for q in self.parts.values_mut() {
            if q.arm.is_some() && q.arm.as_ref().map(|a| a.host) == arm {
                q.goal = if q.axis.dot(axis) < 0.0 { -goal } else { goal };
                q.coming_home = false;
            }
        }
    }

    fn shut(&mut self, id: PartId) {
        self.open(id, 0.0);
    }

    /// Forward, stop, back, stop. All wheels or bogies of the cart do the same.
    fn drive_cart(&mut self, bodies: &Bodies, id: PartId, look: Vec3) {
        let Some(host) = self.parts.get(&id).map(|p| p.host) else { return };
        let mine: Vec<PartId> = self
            .parts()
            .filter(|(_, p)| p.host == host && self.kind(p) == self.kind(&self.parts[&id]))
            .map(|(i, _)| i)
            .collect();
        let going = mine.iter().any(|i| self.parts[i].drive != 0.0);
        let want = if going {
            0.0
        } else {
            let ahead = self.cart_forward(bodies, host);
            if ahead.dot(look) < 0.0 { -1.0 } else { 1.0 }
        };
        self.set_cart_drive(host, want, 0.0);
    }

    /// The direction that counts as forward for the wheels or bogies of a body.
    pub fn cart_forward(&self, bodies: &Bodies, host: Host) -> Vec3 {
        let Host::Body(b) = host else { return Vec3::ZERO };
        let first = self.parts.values().find(|p| {
            p.host == host && matches!(self.kind(p), Some(Kind::Wheel | Kind::Bogie))
        });
        let Some(p) = first else { return Vec3::ZERO };
        let axis = bodies.pose(b).1 * p.axis;
        if self.kind(p) == Some(Kind::Bogie) {
            return axis;
        }
        axis.cross(bodies.pose(b).1 * Vec3::Y).normalize_or_zero()
    }

    /// Drives a cart: `forward` from -1 to 1, `steer` from -1 (left) to 1 (right). The front
    /// wheels run to one side then and those at the back to the other one.
    pub fn set_cart_drive(&mut self, host: Host, forward: f32, steer: f32) {
        let defs = &self.defs;
        let kind = |p: &Part| defs.get(&p.key).map(|d| d.kind);
        for p in self.parts.values_mut().filter(|p| p.host == host) {
            match kind(p) {
                Some(Kind::Bogie | Kind::Wheel) => {
                    p.drive = forward.clamp(-1.0, 1.0);
                    // Stopping means braking. A cart that nobody has driven yet rolls freely.
                    p.goal = if forward == 0.0 { 1.0 } else { 0.0 };
                }
                _ => {}
            }
        }
        if let Host::Body(b) = host
            && let Some(m) = self.bodies.get_mut(&b)
        {
            m.steer = steer.clamp(-1.0, 1.0);
        }
    }

    /// Sets a motor, winch, wheel or bogie directly, for keys that are held down. -1 to 1.
    pub fn set_drive(&mut self, id: PartId, drive: f32) {
        if let Some(p) = self.parts.get_mut(&id)
            && drive.is_finite()
        {
            p.drive = drive.clamp(-1.0, 1.0);
            p.coming_home = false;
        }
    }
}

/// Newton metres that hold the weight of a body at one metre from its axis.
fn weight_moment(bodies: &Bodies, h: Host) -> f32 {
    match h {
        Host::Body(b) => bodies.mass(b) * BODY_GRAVITY,
        Host::World => 0.0,
    }
}

/// Newton in a tight rope if it were alone, from what it did to the speed of the things on it in the last step.
fn rope_load(
    known: &BTreeMap<BodyId, crate::machines::Moved>,
    mass: &dyn Fn(BodyId) -> f32,
    r: &Rope,
    s: &Site,
    share: [f32; 2],
) -> f32 {
    let ends = r.ends.map(|e| Machines::world_place(s.bodies, e.spot.host, e.at));
    let Some(way) = (ends[0] - ends[1]).try_normalize() else { return 0.0 };
    let pull = |e: &RopeEnd, way: Vec3| {
        let Host::Body(b) = e.spot.host else { return None };
        let before = known.get(&b)?.speed_before;
        let g = s.world.info().gravity_at(s.bodies.center(b), BODY_GRAVITY);
        let a = (s.bodies.velocity(b).0 - before) / STEP;
        Some((a - g).dot(way) * mass(b))
    };
    let a = pull(&r.ends[1], way).map(|f| f / share[1]);
    let b = pull(&r.ends[0], -way).map(|f| f / share[0]);
    let mass = |e: &RopeEnd| match e.spot.host {
        Host::Body(b) => mass(b),
        Host::World => f32::MAX,
    };
    match (a, b) {
        // The lighter thing says it more exactly: other joints hold the heavy one.
        (Some(a), Some(b)) => if mass(&r.ends[1]) <= mass(&r.ends[0]) { a } else { b },
        (Some(a), None) | (None, Some(a)) => a,
        _ => 0.0,
    }
}

/// What the wind does to the light voxels in front of an axle: a windmill.
fn sails(s: &Site, p: &Part, wind: Vec3) -> Option<Motor> {
    let a = p.arm.as_ref()?;
    let Host::Body(b) = a.host else { return None };
    let grid = &s.bodies.piece(b)?.grid;
    let axis = Machines::world_dir(s.bodies, p.host, p.axis);
    let blow = wind.dot(axis).abs();
    if blow < 0.3 {
        return None;
    }
    let (on, line) = (a.on_arm.at, a.on_arm.turn * Vec3::X);
    let info = grid.info();
    // Voxels of cloth, and the sum of their distances from the axis.
    let (mut sum, mut far) = (0.0f32, 0.0f32);
    for i in 0..grid.brick_count() {
        let brick = grid.brick(i);
        if brick.is_empty() {
            continue;
        }
        let corner = grid.brick_pos(i) * tp_core::BRICK_V;
        for (n, m) in brick.to_mats().into_iter().enumerate() {
            let m = tp_core::Mat(m);
            if m.is_air() || s.mats.get(m).density > CLOTH {
                continue;
            }
            let n = n as i32;
            let d = info.center(corner + IVec3::new(n & 7, n >> 6, n >> 3 & 7)) - on;
            let r = (d - line * d.dot(line)).length();
            sum += r;
            far = far.max(r);
        }
    }
    if sum == 0.0 {
        return None;
    }
    let area = tp_core::VOXEL_M * tp_core::VOXEL_M;
    Some(Motor {
        // The tips go half as fast as the wind, small wheels at most one turn in two seconds.
        speed: (blow * 0.55 / far.max(0.5)).min(3.0),
        strength: 0.6 * 1.2 * blow * blow * area * sum,
    })
}

/// Metres from the hub to the lowest corner of a wheel as it is turned now.
fn lowest(bodies: &Bodies, b: BodyId, on: Vec3, up: Vec3, axis: Vec3) -> f32 {
    let Some(piece) = bodies.piece(b) else { return 0.0 };
    let back = bodies.pose(b).1.inverse();
    let (down, axis) = (back * -up, back * axis);
    let down = (down - axis * down.dot(axis)).normalize_or_zero();
    let info = piece.grid.info();
    let mut far = 0.0f32;
    for (v, _) in piece.grid.filled() {
        let f = info.frame(v);
        let half = (f.x.dot(down).abs() + f.y.dot(down).abs() + f.z.dot(down).abs()) * 0.5;
        far = far.max((f.at - on).dot(down) + half);
    }
    far
}

/// How far the hub has to rise so that a round wheel touches the ground, and which way the
/// ground pushes.
fn ground_under(
    w: &VoxelGrid,
    t: &MatTable,
    hub: Vec3,
    up: Vec3,
    forward: Vec3,
    radius: f32,
) -> (Option<f32>, Vec3) {
    const RAYS: i32 = 5;
    let (mut best, mut left, mut right) = (f32::MIN, f32::MIN, f32::MIN);
    for k in -RAYS..=RAYS {
        let x = k as f32 / RAYS as f32 * radius * 0.92;
        let Some(h) = w.raycast(t, hub + forward * x, -up, radius + 0.6) else { continue };
        // A wall in front is not a step that a wheel can climb.
        if h.distance < radius * 0.35 {
            continue;
        }
        let rise = (radius * radius - x * x).sqrt() - h.distance;
        best = best.max(rise);
        // Slope: heights a bit before and a bit behind the hub.
        if k < 0 {
            left = left.max(-h.distance);
        }
        if k > 0 {
            right = right.max(-h.distance);
        }
    }
    if best < -0.12 {
        return (None, up);
    }
    let slope = if left > f32::MIN && right > f32::MIN { (right - left) / (radius * 1.1) } else { 0.0 };
    let slope = slope.clamp(-0.6, 0.6);
    (Some(best.min(0.4)), (up - forward * slope).normalize())
}
