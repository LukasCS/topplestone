//! What belongs to which contraption, and how it follows its voxels.
//!
//! A contraption is made of ordinary voxels. A [`Part`] and the end of a [`Rope`] only remember
//! *which* voxels they are. When these come loose, break apart or land, the simulation says so
//! ([`Machines::came_loose`], [`Machines::body_split`], [`Machines::landed`]) and they go along.
//! When the voxels break, the part is broken. So nothing here can be stronger than what it is
//! built from, and everything can be blown up.

use crate::defs::{Kind, PartDef, Parts};
use glam::{IVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use tp_core::{
    BodyId, Edits, JointId, JointPlace, Mat, MatTable, Piece, VoxelGrid, WorldInfo, WorldShape,
};
use tp_physics::Bodies;

/// Number of a part or a rope. Never used twice in one world.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PartId(pub u32);

/// In which grid a voxel lies.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Host {
    World,
    Body(BodyId),
}

/// One voxel of the world or of a body.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Spot {
    pub host: Host,
    pub voxel: IVec3,
}

/// What hangs on a part that joins two things.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arm {
    pub host: Host,
    /// The voxels that the part touches. When all of them are gone, it lets go.
    pub cells: Vec<IVec3>,
    /// The place of the joint in the metres of the part's own grid, and of the arm's grid.
    /// The axis is x.
    pub on_part: JointPlace,
    pub on_arm: JointPlace,
    /// Wheels: metres from the axis to the furthest corner.
    pub radius: f32,
    /// Voxels that turn inside the hinge. They would rub against it, so the body does not have
    /// them while it moves; [`Machines::blocks`] draws them. Middle in metres of the arm.
    pub inside: Vec<(Vec3, Mat)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Name of its [`PartDef`].
    pub key: String,
    pub host: Host,
    /// Its voxels in the grid of the host.
    pub cells: Vec<(IVec3, Mat)>,
    /// How many voxels it was made of. With less than half of them it is broken.
    pub made_of: u32,
    /// Middle of its front side, in metres of the host's grid.
    pub at: Vec3,
    /// Unit vectors in the host's grid: away from the surface it was put on, and its axis.
    pub out: Vec3,
    pub axis: Vec3,
    pub arm: Option<Arm>,
    /// -1 to 1: what the player wants a motor, winch, wheel or bogie to do.
    pub drive: f32,
    /// Hinge: 0 = shut, otherwise the angle it goes to. Switch: 1 = on.
    pub goal: f32,
    /// Hinge: how far it can swing before it would hit something that stands still.
    pub room: [f32; 2],
    /// It goes back to where it started and then becomes ground again.
    pub coming_home: bool,
    #[serde(skip)]
    pub(crate) joint: Option<(JointId, Host, Host)>,
    /// Steps in a row with too much load.
    #[serde(skip)]
    pub(crate) strained: u8,
    /// Steps without motion, for hinges that become ground again.
    #[serde(skip)]
    pub(crate) quiet: u16,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RopeEnd {
    pub spot: Spot,
    /// Where it is tied, in metres of the grid.
    pub at: Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rope {
    pub ends: [RopeEnd; 2],
    /// Metres.
    pub length: f32,
    pub winch: Option<PartId>,
    /// Newton.
    pub strength: f32,
    /// Seconds it has been in a fire.
    pub burnt: f32,
    #[serde(skip)]
    pub(crate) joint: Option<(JointId, Host, Host)>,
    /// Metres per second that the winch pulls now.
    #[serde(skip)]
    pub(crate) pull: f32,
    #[serde(skip)]
    pub(crate) strained: u8,
    /// Newton, over the last few steps.
    #[serde(skip)]
    pub load: f32,
}

/// What is known about a body that carries parts.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Moved {
    /// Where the corner of its voxel (0, 0, 0) was in the world before it moved.
    pub home: Vec3,
    /// World voxels that were put away so that it can move: they come back with it.
    pub folds: Vec<(IVec3, Mat)>,
    /// Speed along the rails in metres per second, while it is on rails.
    pub rail: Option<crate::rails::Ride>,
    /// -1 (left) to 1 (right), for a cart with wheels.
    pub steer: f32,
    /// Steps until it may go on rails again.
    #[serde(skip)]
    pub(crate) off_rails: u16,
    #[serde(skip)]
    pub(crate) speed_before: Vec3,
}

/// What the window can show and play. Places are world metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// Something started to move.
    Started { part: PartId, at: Vec3 },
    /// It is ground again.
    Parked { at: Vec3 },
    /// A part lost what it held: too much load, or the voxels are gone.
    LetGo { key: String, at: Vec3 },
    Broke { key: String, at: Vec3 },
    RopeSnapped { at: Vec3 },
    Grabbed { at: Vec3 },
    Switched { at: Vec3, on: bool },
    OnRails { at: Vec3 },
    Derailed { at: Vec3 },
}

/// What one call changed, for the simulation and the drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub added: Vec<BodyId>,
    pub removed: Vec<BodyId>,
    /// Voxels that became ground again. They are for everybody who reads edits, only not for
    /// the break rules: those get them with `ReachMap::settle`, like a landed piece.
    pub parked: Edits,
    pub events: Vec<Event>,
}

/// The things a contraption works on.
pub struct Site<'a> {
    pub world: &'a mut VoxelGrid,
    pub mats: &'a MatTable,
    pub bodies: &'a mut Bodies,
    /// World edits are added here. The break rules must see them. See also [`News::parked`].
    pub edits: &'a mut Edits,
}

/// All contraptions of a world. Can be saved with serde; see [`Machines::renumber`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Machines {
    #[serde(skip)]
    pub(crate) defs: Parts,
    pub(crate) next: u32,
    pub(crate) parts: BTreeMap<PartId, Part>,
    pub(crate) ropes: BTreeMap<PartId, Rope>,
    pub(crate) bodies: BTreeMap<BodyId, Moved>,
    /// From a switch or an axle to what it drives.
    pub(crate) wires: Vec<(PartId, PartId)>,
    #[serde(skip)]
    pub(crate) rails: crate::rails::Rails,
}

/// Which of the six directions of a voxel is this direction in metres? `None` if it is more
/// than about 35 degrees off, which happens after a part has landed askew.
pub(crate) fn grid_dir(info: &WorldInfo, v: IVec3, dir: Vec3) -> Option<IVec3> {
    let f = info.frame(v);
    let mut best = (0.8, IVec3::ZERO);
    for (along, step) in [(f.x, IVec3::X), (f.y, IVec3::Y), (f.z, IVec3::Z)] {
        let d = along.normalize_or_zero().dot(dir);
        if d.abs() > best.0 {
            best = (d.abs(), if d > 0.0 { step } else { -step });
        }
    }
    (best.1 != IVec3::ZERO).then_some(best.1)
}

/// The voxel of a piece that was at this world voxel.
pub(crate) fn in_piece(piece: &Piece, v: IVec3) -> Option<IVec3> {
    let p = match piece.grid.info().shape {
        WorldShape::Patch(p) => p.from_home(v)?.0,
        _ => v - piece.origin,
    };
    piece.grid.contains(p).then_some(p)
}

impl Machines {
    pub fn new(defs: Parts) -> Machines {
        Machines { defs, ..Machines::default() }
    }

    /// The parts that can be placed. After loading a save this must be set again.
    pub fn set_defs(&mut self, defs: Parts) {
        self.defs = defs;
    }

    pub fn defs(&self) -> &Parts {
        &self.defs
    }

    pub fn def(&self, id: PartId) -> Option<&PartDef> {
        self.defs.get(&self.parts.get(&id)?.key)
    }

    pub(crate) fn kind(&self, p: &Part) -> Option<Kind> {
        self.defs.get(&p.key).map(|d| d.kind)
    }

    pub fn part(&self, id: PartId) -> Option<&Part> {
        self.parts.get(&id)
    }

    pub fn parts(&self) -> impl Iterator<Item = (PartId, &Part)> {
        self.parts.iter().map(|(&i, p)| (i, p))
    }

    pub fn rope(&self, id: PartId) -> Option<&Rope> {
        self.ropes.get(&id)
    }

    pub fn ropes(&self) -> impl Iterator<Item = (PartId, &Rope)> {
        self.ropes.iter().map(|(&i, r)| (i, r))
    }

    pub fn wires(&self) -> &[(PartId, PartId)] {
        &self.wires
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.ropes.is_empty()
    }

    /// The part that this voxel belongs to.
    pub fn part_at(&self, spot: Spot) -> Option<PartId> {
        self.parts()
            .find(|(_, p)| p.host == spot.host && p.cells.iter().any(|c| c.0 == spot.voxel))
            .map(|(i, _)| i)
    }

    /// The part that a voxel belongs to or that moves this body: what the player means when he
    /// uses a gate and not its hinge.
    pub fn part_of(&self, spot: Spot) -> Option<PartId> {
        self.part_at(spot).or_else(|| {
            let Host::Body(_) = spot.host else { return None };
            let arm = |p: &Part| p.arm.as_ref().is_some_and(|a| a.host == spot.host);
            let mine = |(_, p): &(PartId, &Part)| arm(p) || p.host == spot.host;
            // What holds the body counts more than what sits on it.
            self.parts().filter(mine).min_by_key(|(i, p)| (!arm(p), *i)).map(|(i, _)| i)
        })
    }

    pub(crate) fn new_id(&mut self) -> PartId {
        self.next += 1;
        PartId(self.next)
    }

    pub(crate) fn insert(&mut self, p: Part) -> PartId {
        let id = self.new_id();
        self.parts.insert(id, p);
        self.rails.stale = true;
        id
    }

    /// Joins a switch, or an axle that something else turns, to the parts it drives.
    /// A second call takes the wire away again. Returns whether there is a wire now.
    pub fn wire(&mut self, from: PartId, to: PartId) -> bool {
        if from == to || !self.parts.contains_key(&from) || !self.parts.contains_key(&to) {
            return false;
        }
        match self.wires.iter().position(|&w| w == (from, to)) {
            Some(i) => {
                self.wires.remove(i);
                false
            }
            None => {
                self.wires.push((from, to));
                true
            }
        }
    }

    /// Does the simulation have to leave this body alone, although it is not moving? True for
    /// a cart on its wheels or rails. Bodies with a joint never become ground anyway.
    pub fn keeps(&self, id: BodyId) -> bool {
        self.bodies.get(&id).is_some_and(|m| m.rail.is_some())
            || self.parts.values().any(|p| {
                p.arm.is_some()
                    && (p.host == Host::Body(id) || p.arm.as_ref().is_some_and(|a| a.host == Host::Body(id)))
            })
    }

    // ---- following the voxels ----

    /// Call this right after `Bodies::add` for every piece that came loose from the world.
    pub fn came_loose(&mut self, piece: &Piece, id: BodyId) {
        let home = piece.home_point();
        let to = |v: IVec3, m: Option<Mat>| {
            let p = in_piece(piece, v)?;
            let now = piece.grid.get(p);
            (!now.is_air() && m.is_none_or(|m| m == now)).then_some(p)
        };
        if self.follow(Host::World, Host::Body(id), &to, &|p| p - home, Quat::IDENTITY) {
            self.bodies.entry(id).or_insert(Moved { home, ..Moved::default() });
        }
    }

    /// Call this when a body fell apart, before the old one is forgotten. `parts` are the new
    /// bodies with the place of their grid in the old grid (`Piece::origin` of `tp_break::split`).
    /// `old` is the grid info of the old body.
    pub fn body_split(&mut self, id: BodyId, old: &WorldInfo, parts: &[(BodyId, IVec3)], bodies: &Bodies) {
        let was = self.bodies.remove(&id).unwrap_or_default();
        for (n, &(new, origin)) in parts.iter().enumerate() {
            let Some(piece) = bodies.piece(new) else { continue };
            let corner = old.corner(origin);
            let to = |v: IVec3, m: Option<Mat>| {
                let p = v - origin;
                let now = piece.grid.get(p);
                (!now.is_air() && m.is_none_or(|m| m == now)).then_some(p)
            };
            if self.follow(Host::Body(id), Host::Body(new), &to, &|p| p - corner, Quat::IDENTITY) {
                let folds = if n == 0 { was.folds.clone() } else { Vec::new() };
                let m = Moved { home: was.home + corner, folds, off_rails: 30, ..Moved::default() };
                self.bodies.insert(new, m);
            }
        }
        self.forget_body(id);
    }

    /// Call this when a body became ground, before it is removed. `changes` are the voxels
    /// that were written.
    pub fn landed(&mut self, id: BodyId, w: &VoxelGrid, bodies: &Bodies) {
        if !self.bodies.contains_key(&id) {
            return;
        }
        let Some(piece) = bodies.piece(id) else { return };
        let (pos, rot) = bodies.pose(id);
        let (from, info) = (*piece.grid.info(), *w.info());
        let to = |v: IVec3, _: Option<Mat>| {
            let want = piece.grid.get(v);
            let at = pos + rot * from.center(v);
            // Landing puts voxels up to one step beside their exact place.
            let near = info.voxel_at(at);
            let fits = |v: &IVec3| w.get(*v) == want;
            std::iter::once(near)
                .chain(crate::find::STEPS.into_iter().filter_map(|d| info.step(near, d)))
                .filter_map(|v| info.canon(v))
                .find(fits)
        };
        self.follow(Host::Body(id), Host::World, &to, &|p| pos + rot * p, rot);
        self.bodies.remove(&id);
        self.rails.stale = true;
    }

    /// Call this when a body is gone for good (out of the world, turned into rubble).
    pub fn forget_body(&mut self, id: BodyId) {
        let host = Host::Body(id);
        self.bodies.remove(&id);
        self.parts.retain(|_, p| p.host != host);
        for p in self.parts.values_mut() {
            if p.arm.as_ref().is_some_and(|a| a.host == host) {
                p.arm = None;
                p.joint = None;
            }
        }
        self.ropes.retain(|_, r| r.ends.iter().all(|e| e.spot.host != host));
        self.drop_dead_wires();
    }

    pub(crate) fn drop_dead_wires(&mut self) {
        let parts = &self.parts;
        self.wires.retain(|(a, b)| parts.contains_key(a) && parts.contains_key(b));
        for r in self.ropes.values_mut() {
            r.winch = r.winch.filter(|w| parts.contains_key(w));
        }
    }

    /// Moves everything from one grid to another one. `to` finds the new voxel, `place` and
    /// `turn` change metres and directions. Returns true if anything went along.
    fn follow(
        &mut self,
        from: Host,
        into: Host,
        to: &dyn Fn(IVec3, Option<Mat>) -> Option<IVec3>,
        place: &dyn Fn(Vec3) -> Vec3,
        turn: Quat,
    ) -> bool {
        let mut any = false;
        let joint = |p: &JointPlace| JointPlace { at: place(p.at), turn: (turn * p.turn).normalize() };
        for p in self.parts.values_mut() {
            if p.host == from {
                let cells: Vec<(IVec3, Mat)> =
                    p.cells.iter().filter_map(|&(v, m)| Some((to(v, Some(m))?, m))).collect();
                // A part that is torn apart goes with its larger half.
                if cells.len() * 2 >= p.cells.len() && !cells.is_empty() {
                    (p.host, p.cells) = (into, cells);
                    (p.at, p.out, p.axis) = (place(p.at), turn * p.out, turn * p.axis);
                    if let Some(a) = &mut p.arm {
                        a.on_part = joint(&a.on_part);
                    }
                    any = true;
                    self.rails.stale = true;
                }
            }
            if let Some(a) = &mut p.arm
                && a.host == from
            {
                let cells: Vec<IVec3> = a.cells.iter().filter_map(|&v| to(v, None)).collect();
                if !cells.is_empty() {
                    (a.host, a.cells, a.on_arm) = (into, cells, joint(&a.on_arm));
                    a.inside.iter_mut().for_each(|c| c.0 = place(c.0));
                    any = true;
                }
            }
        }
        for e in self.ropes.values_mut().flat_map(|r| &mut r.ends) {
            if e.spot.host == from
                && let Some(v) = to(e.spot.voxel, None)
            {
                *e = RopeEnd { spot: Spot { host: into, voxel: v }, at: place(e.at) };
                any = true;
            }
        }
        any
    }

    /// After loading a save the materials can have new numbers too.
    pub fn rename_mats(&mut self, new: impl Fn(Mat) -> Mat) {
        for p in self.parts.values_mut() {
            p.cells.iter_mut().for_each(|c| c.1 = new(c.1));
            if let Some(a) = &mut p.arm {
                a.inside.iter_mut().for_each(|c| c.1 = new(c.1));
            }
        }
        for m in self.bodies.values_mut() {
            m.folds.iter_mut().for_each(|c| c.1 = new(c.1));
        }
    }

    /// After loading a save the bodies have new numbers. What belongs to a body that is gone
    /// is dropped. The joints are made again by the next step.
    pub fn renumber(&mut self, new: impl Fn(BodyId) -> Option<BodyId>) {
        let old: BTreeSet<BodyId> = self.body_numbers();
        for &b in &old {
            if new(b).is_none() {
                self.forget_body(b);
            }
        }
        let host = |h: &mut Host| {
            if let Host::Body(b) = h
                && let Some(n) = new(*b)
            {
                *b = n;
            }
        };
        for p in self.parts.values_mut() {
            host(&mut p.host);
            p.joint = None;
            if let Some(a) = &mut p.arm {
                host(&mut a.host);
            }
        }
        for r in self.ropes.values_mut() {
            r.joint = None;
            r.ends.iter_mut().for_each(|e| host(&mut e.spot.host));
        }
        let bodies = std::mem::take(&mut self.bodies);
        self.bodies = bodies.into_iter().filter_map(|(b, m)| Some((new(b)?, m))).collect();
        self.rails.stale = true;
    }

    /// All bodies that belong to contraptions.
    pub fn body_numbers(&self) -> BTreeSet<BodyId> {
        let mut out: BTreeSet<BodyId> = self.bodies.keys().copied().collect();
        let mut add = |h: Host| {
            if let Host::Body(b) = h {
                out.insert(b);
            }
        };
        for p in self.parts.values() {
            add(p.host);
            p.arm.iter().for_each(|a| add(a.host));
        }
        self.ropes.values().flat_map(|r| &r.ends).for_each(|e| add(e.spot.host));
        out
    }

    /// The bodies that move together with this part: joined by joints, not by ropes.
    pub fn joined(&self, id: PartId) -> BTreeSet<BodyId> {
        let mut out = BTreeSet::new();
        let Some(p) = self.parts.get(&id) else { return out };
        let mut todo: Vec<Host> = vec![p.host];
        todo.extend(p.arm.as_ref().map(|a| a.host));
        while let Some(h) = todo.pop() {
            let Host::Body(b) = h else { continue };
            if !out.insert(b) {
                continue;
            }
            for q in self.parts.values() {
                let Some(a) = &q.arm else { continue };
                if a.host == h {
                    todo.push(q.host);
                } else if q.host == h {
                    todo.push(a.host);
                }
            }
        }
        out
    }

    // ---- places in the world ----

    /// World metres of a place in the grid of a host.
    pub(crate) fn world_place(bodies: &Bodies, h: Host, p: Vec3) -> Vec3 {
        match h {
            Host::World => p,
            Host::Body(b) => {
                let (pos, rot) = bodies.pose(b);
                pos + rot * p
            }
        }
    }

    pub(crate) fn world_dir(bodies: &Bodies, h: Host, d: Vec3) -> Vec3 {
        match h {
            Host::World => d,
            Host::Body(b) => bodies.pose(b).1 * d,
        }
    }

    /// Where a part is now, in world metres.
    pub fn place_of(&self, bodies: &Bodies, id: PartId) -> Option<Vec3> {
        let p = self.parts.get(&id)?;
        Some(Machines::world_place(bodies, p.host, p.at))
    }

    /// Angle of a hinge or an axle in radians against its start.
    pub fn angle_of(&self, bodies: &Bodies, id: PartId) -> Option<f32> {
        let (j, ..) = self.parts.get(&id)?.joint?;
        bodies.joint_state(j).map(|s| s.value)
    }
}
