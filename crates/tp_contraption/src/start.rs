//! From ground to moving thing and back: which voxels will move, taking them out, putting
//! them back.

use crate::defs::Kind;
use crate::find::{Cells, STEPS, Stop, flood, flood_loose, way_to_ground};
use crate::machines::{Arm, Event, Host, Machines, News, Part, PartId, Site, grid_dir, in_piece};
use glam::{IVec3, Mat3, Quat, Vec3};
use std::collections::{BTreeMap, HashMap, HashSet};
use tp_core::{
    BodyId, Caps, Cause, JointPlace, Mat, MatKind, MatTable, Piece, VOXEL_M, VoxelGrid, WorldShape,
};
use tp_physics::Bodies;

/// Why a thing cannot start or stop. `text` is for the player.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// Nothing touches the front of the part.
    Nothing,
    /// It is still connected to the ground. The voxels show one way from the thing to the
    /// ground, so that the player sees where he has to cut.
    Held(Vec<IVec3>),
    /// More voxels than one moving thing can have, or longer than 32 m.
    TooBig,
    /// Two hinges or axles hold it that do not lie in one line, so it cannot turn.
    Crossed(Vec<IVec3>),
    /// There is hardly any room around it.
    Tight,
    /// Too many things move already.
    TooMany,
    /// It lies askew, or its place is not free. These voxels are in the way.
    NoRoom(Vec<IVec3>),
    /// It moves already, or it stands already.
    Already,
    /// This part does not exist or cannot do that.
    Unknown,
}

impl Refused {
    pub fn text(&self) -> &'static str {
        match self {
            Refused::Nothing => "Nothing touches the front of this part yet.",
            Refused::Held(_) => "It is still held somewhere. The marked way leads to the ground.",
            Refused::TooBig => "This is too large to move.",
            Refused::Crossed(_) => "Two axes hold this at the same time. Leave a gap between the two halves.",
            Refused::Tight => "There is too little room around it.",
            Refused::TooMany => "Too many things move already.",
            Refused::NoRoom(_) => "There is no room for it here.",
            Refused::Already => "It does that already.",
            Refused::Unknown => "This part cannot do that.",
        }
    }
}

/// One thing that will move, for the preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// 1 m blocks and their voxels, in the bit order of `VoxelGrid::leaf_mask`.
    pub leaves: Vec<(IVec3, u64)>,
    pub voxels: u32,
    /// Voxels that are put away while it moves, because they would rub against something.
    pub folds: Vec<(IVec3, Mat)>,
}

/// What a start would do. Nothing has happened yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub groups: Vec<Group>,
    joints: Vec<PlannedJoint>,
}

#[derive(Clone, Debug, PartialEq)]
struct PlannedJoint {
    part: PartId,
    /// World voxels in front that the part touches.
    contacts: Vec<IVec3>,
    /// The part's front is inside of these.
    inside: Vec<(IVec3, Mat)>,
}

struct Region {
    cells: Cells,
    folds: Vec<(IVec3, Mat)>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Side {
    Empty,
    Fixed(Stop),
    In(usize),
}

/// Everything one search needs.
struct Search<'a> {
    m: &'a Machines,
    w: &'a VoxelGrid,
    t: &'a MatTable,
    /// World voxels of parts that a search may not go through.
    walls: HashMap<IVec3, PartId>,
    /// Only voxels in this box may move.
    within: Option<(IVec3, IVec3)>,
    regions: Vec<Region>,
    todo: Vec<PartId>,
    seen: HashSet<PartId>,
}

impl Search<'_> {
    fn outside(&self, v: IVec3) -> bool {
        self.within.is_some_and(|(lo, hi)| v.cmplt(lo).any() || v.cmpge(hi).any())
    }

    fn solid(&self, v: IVec3) -> bool {
        self.t.kind(self.w.get(v)) == MatKind::Solid
    }

    /// The solid voxels in front of (or behind) a part.
    fn faces(&self, id: PartId, p: &Part, front: bool) -> Vec<IVec3> {
        let info = self.w.info();
        let mut out = Vec::new();
        for &(c, _) in &p.cells {
            let Some(d) = grid_dir(info, c, if front { p.out } else { -p.out }) else { continue };
            if let Some(n) = info.step(c, d)
                && self.walls.get(&n) != Some(&id)
                && !p.cells.iter().any(|o| o.0 == n)
                && self.solid(n)
            {
                out.push(n);
            }
        }
        out.sort_unstable_by_key(|v| v.to_array());
        out.dedup();
        out
    }

    fn find(&mut self, starts: &[IVec3], more: &dyn Fn(IVec3, Mat) -> bool) -> Side {
        if starts.is_empty() {
            return Side::Empty;
        }
        if let Some(i) = self.regions.iter().position(|r| starts.iter().any(|&s| r.cells.has(s))) {
            return Side::In(i);
        }
        let skip = |v: IVec3, m: Mat| {
            self.walls.contains_key(&v)
                || self.outside(v)
                || self.regions.iter().any(|r| r.cells.has(v))
                || more(v, m)
        };
        match flood(self.w, self.t, starts, &skip) {
            Ok(c) if c.count == 0 => Side::Empty,
            Ok(c) => self.add(c),
            Err(e) => Side::Fixed(e),
        }
    }

    fn add(&mut self, cells: Cells) -> Side {
        self.regions.push(Region { cells, folds: Vec::new() });
        let i = self.regions.len() - 1;
        // Other parts that touch it: what is on their other side may move too.
        let near: Vec<PartId> = self
            .m
            .parts()
            .filter(|(id, p)| {
                p.host == Host::World
                    && self.m.kind(p).is_some_and(Kind::joins)
                    && !self.seen.contains(id)
                    && [true, false].iter().any(|&front| {
                        self.faces(*id, p, front).iter().any(|&v| self.regions[i].cells.has(v))
                    })
            })
            .map(|(id, _)| id)
            .collect();
        for id in near {
            if self.seen.insert(id) {
                self.todo.push(id);
            }
        }
        Side::In(i)
    }

    /// The thing is still connected to the ground, for example a gate that touches its frame.
    /// Then only what is made of the same material as the place in front of the part moves,
    /// and whatever hangs on that alone.
    fn cut_out(&mut self, starts: &[IVec3]) -> Side {
        let mats: Vec<Mat> = starts.iter().map(|&v| self.w.get(v)).collect();
        let near = |s: &Self, v: IVec3| {
            // A thing that stands on sand is no ground here, but the lowest layer always is.
            s.walls.contains_key(&v) || s.outside(v) || s.regions.iter().any(|r| r.cells.has(v))
        };
        let same = |v: IVec3, m: Mat| near(self, v) || !mats.contains(&m);
        let Ok(own) = flood_loose(self.w, self.t, starts, &same) else { return Side::Fixed(Stop::Ground) };
        if own.count == 0 {
            return Side::Fixed(Stop::Ground);
        }
        // A crate with a frame stands on the ground beside its planks. Everything above that
        // height goes along, unless it is more than the thing itself: then it is a house.
        let low = own.voxels().map(|v| v.y).min().unwrap_or(0);
        let above = |v: IVec3, _: Mat| near(self, v) || v.y < low;
        if let Ok(all) = flood_loose(self.w, self.t, starts, &above)
            && all.count <= own.count * 2
        {
            return self.add(all);
        }
        let Side::In(i) = self.add(own) else { return Side::Fixed(Stop::Ground) };
        let info = *self.w.info();
        let mut tried: HashSet<IVec3> = HashSet::new();
        for v in self.regions[i].cells.voxels().collect::<Vec<_>>() {
            for d in STEPS {
                let Some(n) = info.step(v, d) else { continue };
                if !self.solid(n) || self.regions[i].cells.has(n) || !tried.insert(n) {
                    continue;
                }
                let skip = |v: IVec3, _: Mat| {
                    self.walls.contains_key(&v)
                        || self.outside(v)
                        || self.regions.iter().any(|r| r.cells.has(v))
                };
                // Small things only: a lamp or a beam, not the hill that it leans on.
                if let Ok(more) = flood(self.w, self.t, &[n], &skip) {
                    self.regions[i].cells.add_all(&more);
                }
            }
        }
        if self.regions[i].cells.count > Caps::MAX_BODY_VOXELS {
            return Side::Fixed(Stop::TooBig);
        }
        Side::In(i)
    }

    /// The round thing in front of a wheel axle, although it stands on the ground: all voxels
    /// that are not further from the axis than it is wide in its upper half.
    fn wheel(&mut self, p: &Part, starts: &[IVec3]) -> Side {
        if let Some(i) = self.regions.iter().position(|r| starts.iter().any(|&s| r.cells.has(s))) {
            return Side::In(i);
        }
        let info = *self.w.info();
        let up = info.up_at(p.at);
        let place = |v: IVec3| {
            let d = info.center(v) - p.at;
            let deep = d.dot(p.out);
            (deep, (d - p.out * deep).length(), d.dot(up))
        };
        let high = |v: IVec3, _: Mat| {
            let (deep, far, high) = place(v);
            !(0.0..1.3).contains(&deep) || high < -0.02 || far > 3.1 || self.walls.contains_key(&v)
        };
        let Ok(top) = flood(self.w, self.t, starts, &high) else { return Side::Fixed(Stop::Ground) };
        let far = top.voxels().map(|v| place(v).1).fold(0.0, f32::max) + 0.03;
        let disc = |v: IVec3, _: Mat| {
            let (deep, r, _) = place(v);
            !(0.0..1.3).contains(&deep) || r > far || self.walls.contains_key(&v)
        };
        match flood(self.w, self.t, starts, &disc) {
            Ok(c) if c.count > 0 && far < 3.0 => self.add(c),
            _ => Side::Fixed(Stop::Ground),
        }
    }

    fn front_of(&mut self, p: &Part, fronts: &[IVec3]) -> Side {
        if self.m.kind(p) == Some(Kind::Wheel) {
            let s = self.wheel(p, fronts);
            if matches!(s, Side::In(_)) {
                return s;
            }
        }
        self.find(fronts, &|_, _| false)
    }
}

/// The turn that brings x to the axis of a part. The same for the same axis.
fn frame_of(axis: Vec3) -> Quat {
    let side = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
    let y = (side - axis * side.dot(axis)).normalize();
    Quat::from_mat3(&Mat3::from_cols(axis, y, axis.cross(y))).normalize()
}

impl Machines {
    /// World voxels of parts that things turn on. The search for a moving thing stops there.
    fn walls(&self) -> HashMap<IVec3, PartId> {
        let mut out = HashMap::new();
        for (id, p) in self.parts() {
            let stops = self.kind(p).is_some_and(|k| k.joins() || k == Kind::Rail);
            if p.host == Host::World && stops {
                out.extend(p.cells.iter().map(|c| (c.0, id)));
            }
        }
        out
    }

    /// What would move if this part or rope started. `within` = only voxels inside this box
    /// may move (first voxel, one past the last), for things that the search cannot tell apart.
    /// Changes nothing: ask it while the player looks at the part, and draw the answer.
    pub fn plan(
        &self,
        w: &VoxelGrid,
        t: &MatTable,
        id: PartId,
        within: Option<(IVec3, IVec3)>,
    ) -> Result<Plan, Refused> {
        let mut s = self.new_search(w, t, within);
        if let Some(r) = self.ropes.get(&id) {
            // The second end is what hangs: a ball, a bucket, a hook.
            let ends = r.ends.iter().rev().filter(|e| e.spot.host == Host::World);
            let starts: Vec<IVec3> = ends.map(|e| e.spot.voxel).collect();
            return self.finish_things(s, &starts);
        }
        {
            let p = self.parts.get(&id).ok_or(Refused::Unknown)?;
            let kind = self.kind(p).ok_or(Refused::Unknown)?;
            if kind == Kind::Bogie {
                if p.host != Host::World {
                    return Err(Refused::Already);
                }
                let starts: Vec<IVec3> = p.cells.iter().map(|c| c.0).collect();
                let found = s.find(&starts, &|_, _| false);
                self.checked(&s, found, &starts)?;
            } else if kind.joins() {
                if p.arm.is_some() {
                    return Err(Refused::Already);
                }
                if p.host != Host::World {
                    return Err(Refused::Unknown);
                }
                s.seen.insert(id);
                s.todo.push(id);
            } else {
                return Err(Refused::Unknown);
            }
        }
        self.search(s, Some(id))
    }

    /// What would come loose with one of these voxels.
    pub(crate) fn plan_things(
        &self,
        w: &VoxelGrid,
        t: &MatTable,
        starts: &[IVec3],
    ) -> Result<Plan, Refused> {
        self.finish_things(self.new_search(w, t, None), starts)
    }

    fn finish_things(&self, mut s: Search, starts: &[IVec3]) -> Result<Plan, Refused> {
        let mut found = Side::Empty;
        for &v in starts {
            found = s.find(&[v], &|_, _| false);
            if matches!(found, Side::In(_)) {
                break;
            }
        }
        if !matches!(found, Side::In(_)) {
            found = starts.first().map_or(Side::Empty, |&v| s.cut_out(&[v]));
        }
        self.checked(&s, found, starts)?;
        self.search(s, None)
    }

    fn new_search<'a>(
        &'a self,
        w: &'a VoxelGrid,
        t: &'a MatTable,
        within: Option<(IVec3, IVec3)>,
    ) -> Search<'a> {
        Search {
            m: self,
            w,
            t,
            walls: self.walls(),
            within,
            regions: Vec::new(),
            todo: Vec::new(),
            seen: HashSet::new(),
        }
    }

    /// Looks behind all parts that touch something that moves.
    fn search(&self, mut s: Search, id: Option<PartId>) -> Result<Plan, Refused> {
        let mut joints: Vec<PlannedJoint> = Vec::new();
        while let Some(q) = s.todo.pop() {
            let p = &self.parts[&q];
            let fronts = s.faces(q, p, true);
            let backs = s.faces(q, p, false);
            let mut a = s.front_of(p, &fronts);
            let b = s.find(&backs, &|_, _| false);
            if Some(q) == id {
                if fronts.is_empty() {
                    return Err(Refused::Nothing);
                }
                let moves = |x: &Side| matches!(x, Side::In(_));
                if !moves(&a) && !moves(&b) {
                    a = s.cut_out(&fronts);
                    if !moves(&a) {
                        self.checked(&s, a, &fronts)?;
                    }
                }
            }
            match (a, b) {
                // Both sides are one thing: the part is inside of it and joins nothing.
                (Side::In(i), Side::In(k)) if i == k => {
                    if Some(q) == id {
                        return Err(Refused::Held(Vec::new()));
                    }
                }
                // A clamp does not grab the ground by itself.
                (Side::Fixed(_), Side::In(_)) if Some(q) != id && self.kind(p) == Some(Kind::Clamp) => {}
                (Side::In(_), _) | (Side::Fixed(_), Side::In(_)) => {
                    joints.push(PlannedJoint { part: q, contacts: fronts, inside: Vec::new() });
                }
                _ => {}
            }
        }
        self.finish_plan(s, joints)
    }

    fn checked(&self, s: &Search, found: Side, starts: &[IVec3]) -> Result<(), Refused> {
        match found {
            Side::In(_) => Ok(()),
            Side::Empty => Err(Refused::Nothing),
            Side::Fixed(Stop::TooBig) => Err(Refused::TooBig),
            Side::Fixed(Stop::Ground) => {
                let skip = |v: IVec3| s.walls.contains_key(&v);
                Err(Refused::Held(way_to_ground(s.w, s.t, starts, &skip)))
            }
        }
    }

    fn finish_plan(&self, mut s: Search, mut joints: Vec<PlannedJoint>) -> Result<Plan, Refused> {
        joints.sort_by_key(|j| j.part);
        let info = *s.w.info();
        // Parts whose back is on something that moves go with it.
        let mut rides: Vec<(usize, Vec<IVec3>)> = Vec::new();
        for (id, p) in self.parts() {
            if p.host != Host::World || !p.cells.iter().any(|c| s.walls.contains_key(&c.0)) {
                continue;
            }
            let count = |s: &Search, faces: &[IVec3]| -> Option<usize> {
                (0..s.regions.len()).find(|&i| {
                    let own = faces.iter().filter(|&&v| s.regions[i].cells.has(v)).count();
                    own * 2 > faces.len()
                })
            };
            let backs = s.faces(id, p, false);
            let on = if backs.is_empty() { count(&s, &s.faces(id, p, true)) } else { count(&s, &backs) };
            if let Some(i) = on {
                rides.push((i, p.cells.iter().map(|c| c.0).collect()));
            }
        }
        for (i, cells) in rides {
            for v in cells {
                s.regions[i].cells.add(v);
            }
        }
        // Only the top layer of a bogie is left while it moves. What is below would hit the rails
        // of a slope, which are steps. Wheels are drawn instead.
        for (_, p) in self.parts() {
            if p.host == Host::World && self.kind(p) == Some(Kind::Bogie) {
                for &(v, m) in &p.cells {
                    let Some(i) = s.regions.iter().position(|r| r.cells.has(v)) else { continue };
                    let above = grid_dir(&info, v, p.out).and_then(|d| info.step(v, d));
                    if above.is_some_and(|l| p.cells.iter().any(|c| c.0 == l)) {
                        s.regions[i].cells.remove(v);
                        s.regions[i].folds.push((v, m));
                    }
                }
            }
        }
        // The corners of what swings on a hinge would turn into the hinge: the voxels right in
        // front of it are put away, and the ones behind them hold.
        for j in &mut joints {
            let p = &self.parts[&j.part];
            if self.kind(p) != Some(Kind::Hinge) {
                continue;
            }
            let of = |v: IVec3| s.regions.iter().position(|r| r.cells.has(v));
            let next = |v: IVec3| {
                let n = info.step(v, grid_dir(&info, v, p.out)?)?;
                (of(n).is_some() && of(n) == of(v)).then_some(n)
            };
            let behind: Vec<IVec3> = j.contacts.iter().filter_map(|&v| next(v)).collect();
            if behind.len() < j.contacts.len() {
                continue;
            }
            let Some(i) = of(j.contacts[0]) else { continue };
            for v in std::mem::replace(&mut j.contacts, behind) {
                let m = s.w.get(v);
                s.regions[i].cells.remove(v);
                s.regions[i].folds.push((v, m));
                j.inside.push((v, m));
            }
        }
        // What turns must not rub against anything.
        for j in &joints {
            let p = &self.parts[&j.part];
            if !matches!(self.kind(p), Some(Kind::Hinge | Kind::Axle)) {
                continue;
            }
            let Some(i) = s.regions.iter().position(|r| j.contacts.iter().any(|&v| r.cells.has(v)))
            else {
                continue;
            };
            let before = s.regions[i].cells.count;
            let rubs = |v: IVec3| {
                !j.contacts.contains(&v)
                    // The room for the hinge itself.
                    && !j.inside.iter().any(|&(c, _)| STEPS.iter().any(|&d| info.step(c, d) == Some(v)))
                    && STEPS.iter().any(|&d| {
                        info.step(v, d).is_some_and(|n| {
                            s.t.is_solid(s.w.get(n))
                                && !s.regions[i].cells.has(n)
                                && !s.walls.contains_key(&n)
                                && !s.regions[i].folds.iter().any(|f| f.0 == n)
                        })
                    })
            };
            let rubbing: Vec<IVec3> = s.regions[i].cells.voxels().filter(|&v| rubs(v)).collect();
            for &v in &rubbing {
                s.regions[i].cells.remove(v);
                s.regions[i].folds.push((v, s.w.get(v)));
            }
            if !rubbing.is_empty() {
                // Bits that are not connected any more are put away too.
                let inside = |v: IVec3, _: Mat| !s.regions[i].cells.has(v);
                let rest = flood(s.w, s.t, &j.contacts, &inside).unwrap_or_default();
                for v in s.regions[i].cells.voxels().collect::<Vec<_>>() {
                    if !rest.has(v) {
                        s.regions[i].cells.remove(v);
                        s.regions[i].folds.push((v, s.w.get(v)));
                    }
                }
            }
            if s.regions[i].cells.count * 2 < before {
                return Err(Refused::Tight);
            }
        }
        // The rest of that edge of a wing swings past the post by a hair. Flush sides that slide
        // along each other jam and tear the hinge, so that edge is put away in the same way.
        for j in &mut joints {
            let p = &self.parts[&j.part];
            let Some(&(first, _)) = j.inside.first() else { continue };
            let Some(i) = s.regions.iter().position(|r| j.contacts.iter().any(|&v| r.cells.has(v)))
            else {
                continue;
            };
            let has = |v: IVec3| s.regions[i].cells.has(v);
            let next = |v: IVec3| info.step(v, grid_dir(&info, v, p.out)?).filter(|&n| has(n));
            let post = |v: IVec3| {
                let gap = info.step(v, grid_dir(&info, v, -p.out)?)?;
                let post = info.step(gap, grid_dir(&info, gap, -p.out)?)?;
                (!s.t.is_solid(s.w.get(gap)) && s.t.is_solid(s.w.get(post)) && !has(post)).then_some(())
            };
            let mut edge: Vec<IVec3> = Vec::new();
            for way in [p.axis, -p.axis] {
                let mut v = first;
                while let Some(n) = grid_dir(&info, v, way).and_then(|d| info.step(v, d)) {
                    v = n;
                    if j.inside.iter().any(|c| c.0 == v) {
                        continue;
                    }
                    // What hangs on this voxel alone would fall off.
                    let holds = STEPS.iter().filter_map(|&d| info.step(v, d)).any(|n| {
                        has(n) && next(n).is_none() && next(v) != Some(n)
                    });
                    if !has(v) || next(v).is_none() || post(v).is_none() || holds {
                        break;
                    }
                    edge.push(v);
                }
            }
            for v in edge {
                let m = s.w.get(v);
                s.regions[i].cells.remove(v);
                s.regions[i].folds.push((v, m));
                j.inside.push((v, m));
            }
        }
        for (n, j) in joints.iter().enumerate() {
            let of = |j: &PlannedJoint| {
                let front = s.regions.iter().position(|r| j.contacts.iter().any(|&v| r.cells.has(v)));
                let part = &self.parts[&j.part];
                let back = s.regions.iter().position(|r| part.cells.iter().any(|c| r.cells.has(c.0)));
                (front, back)
            };
            let turns = |p: &Part| matches!(self.kind(p), Some(Kind::Hinge | Kind::Axle));
            let p = &self.parts[&j.part];
            for k in &joints[n + 1..] {
                let q = &self.parts[&k.part];
                let ((a, b), (c, d)) = (of(j), of(k));
                if !turns(p) || !turns(q) || !((a, b) == (c, d) || (a, b) == (d, c)) {
                    continue;
                }
                let way = q.at - p.at;
                let beside = (way - p.axis * way.dot(p.axis)).length();
                if p.axis.dot(q.axis).abs() < 0.99 || beside > 0.05 {
                    return Err(Refused::Crossed(q.cells.iter().map(|c| c.0).collect()));
                }
            }
        }
        let mut groups = Vec::new();
        for r in s.regions {
            if r.cells.count == 0 {
                continue;
            }
            let leaves = r.cells.leaves();
            let (lo, hi) = leaves
                .iter()
                .fold((IVec3::MAX, IVec3::MIN), |b, l| (b.0.min(l.0), b.1.max(l.0)));
            let flat = info.shape == WorldShape::Flat;
            if r.cells.count > Caps::MAX_BODY_VOXELS
                || flat && ((hi - lo + 1) * 4).max_element() > Caps::MAX_BODY_AXIS
            {
                return Err(Refused::TooBig);
            }
            groups.push(Group { leaves, voxels: r.cells.count, folds: r.folds });
        }
        Ok(Plan { groups, joints })
    }

    /// Lets a part move what is in front of it: takes the voxels out of the world and makes
    /// bodies of them. Also for a rope (what hangs on it) and for a bogie (its cart).
    pub fn start(
        &mut self,
        s: &mut Site,
        id: PartId,
        within: Option<(IVec3, IVec3)>,
        news: &mut News,
    ) -> Result<(), Refused> {
        let plan = self.plan(s.world, s.mats, id, within)?;
        self.go(s, &plan, news)?;
        let at = self.place_of(s.bodies, id).or_else(|| Some(self.rope_ends(s.bodies, id)?[1]));
        news.events.push(Event::Started { part: id, at: at.unwrap_or_default() });
        Ok(())
    }

    /// Like `start` for a rope, but only for things that hang free.
    pub(crate) fn start_hanging(&mut self, s: &mut Site, rope: PartId, news: &mut News) -> Result<(), Refused> {
        let r = self.ropes.get(&rope).ok_or(Refused::Unknown)?;
        let ends = r.ends.iter().rev().filter(|e| e.spot.host == Host::World);
        let starts: Vec<IVec3> = ends.map(|e| e.spot.voxel).collect();
        let mut search = self.new_search(s.world, s.mats, None);
        let found = starts.iter().map(|&v| search.find(&[v], &|_, _| false)).find(|f| matches!(f, Side::In(_)));
        self.checked(&search, found.unwrap_or(Side::Fixed(Stop::Ground)), &starts)?;
        let plan = self.search(search, None)?;
        self.go(s, &plan, news)
    }

    pub(crate) fn go(&mut self, s: &mut Site, plan: &Plan, news: &mut News) -> Result<(), Refused> {
        let most = if cfg!(target_arch = "wasm32") { 16 } else { 40 };
        if self.body_numbers().len() + plan.groups.len() > most {
            return Err(Refused::TooMany);
        }
        // Everything is cut out before anything becomes a body, so that a list that is full
        // in the middle cannot leave half a machine.
        let mut pieces = Vec::new();
        for g in &plan.groups {
            let (grid, origin) = s.world.copy_out(&g.leaves);
            pieces.push((Piece { grid, origin, burning: Vec::new(), cause: Cause::Cut }, g));
        }
        let mut made: Vec<BodyId> = Vec::new();
        for (piece, _) in &pieces {
            match s.bodies.add(s.mats, piece.clone(), Vec3::ZERO, Vec3::ZERO) {
                Some(b) => made.push(b),
                None => {
                    for b in made {
                        s.bodies.remove(b);
                    }
                    return Err(Refused::TooMany);
                }
            }
        }
        // The room to swing is measured while the arm still is in the world.
        let mut rooms: BTreeMap<PartId, [f32; 2]> = BTreeMap::new();
        for j in &plan.joints {
            let p = &self.parts[&j.part];
            let own = pieces.iter().find(|(q, _)| {
                j.contacts.iter().any(|&v| in_piece(q, v).is_some_and(|l| !q.grid.get(l).is_air()))
            });
            if let (Some(Kind::Hinge), Some((q, g)), Some(d)) = (self.kind(p), own, self.def(j.part)) {
                // All parts on the same line are no obstacle.
                let mut free: Vec<IVec3> = g.folds.iter().map(|f| f.0).collect();
                for k in &plan.joints {
                    let o = &self.parts[&k.part];
                    let way = o.at - p.at;
                    if (way - p.axis * way.dot(p.axis)).length() < 0.05 {
                        free.extend(o.cells.iter().map(|c| c.0));
                    }
                }
                rooms.insert(j.part, room_to_swing(s.world, s.mats, p, d.swing, q, &free));
            }
        }
        for ((piece, g), &b) in pieces.iter().zip(&made) {
            for v in piece.grid.filled().map(|(v, _)| v) {
                let at = match piece.grid.info().shape {
                    WorldShape::Patch(p) => p.home(v),
                    _ => Some(v + piece.origin),
                };
                if let Some(at) = at {
                    s.edits.set(s.world, at, Mat::AIR);
                }
            }
            for &(v, _) in &g.folds {
                s.edits.set(s.world, v, Mat::AIR);
            }
            // The lower layers of a bogie are put away. They are no loss.
            for p in self.parts.values_mut().filter(|p| p.host == Host::World) {
                p.cells.retain(|c| !g.folds.contains(c));
            }
            self.came_loose(piece, b);
            let m = self.bodies.entry(b).or_default();
            m.home = piece.home_point();
            m.folds.extend_from_slice(&g.folds);
            m.off_rails = 0;
            news.added.push(b);
        }
        let lines = self.hinge_lines(plan);
        // What turns stands a hair off the part, so that flush sides do not rub.
        let mut gaps: BTreeMap<BodyId, Vec3> = BTreeMap::new();
        for j in &plan.joints {
            let p = &self.parts[&j.part];
            // The front is in one of the new bodies, or it is fixed and the back moves.
            let mut arm = None;
            for ((piece, _), &b) in pieces.iter().zip(&made) {
                let cells: Vec<IVec3> = j
                    .contacts
                    .iter()
                    .filter_map(|&v| in_piece(piece, v))
                    .filter(|&v| !piece.grid.get(v).is_air())
                    .collect();
                if !cells.is_empty() {
                    arm = Some((Host::Body(b), cells, piece.home_point()));
                    break;
                }
            }
            let (host, cells, home) = arm.unwrap_or((Host::World, j.contacts.clone(), Vec3::ZERO));
            if host == p.host {
                continue;
            }
            // Nothing has moved yet, so all bodies are at home and not turned.
            let base = Machines::world_place(s.bodies, p.host, Vec3::ZERO);
            let (own_at, axis) = lines.get(&j.part).copied().unwrap_or((p.at, p.axis));
            let at = own_at + base;
            let turn = frame_of(axis);
            let turns = matches!(self.kind(p), Some(Kind::Hinge | Kind::Axle));
            let mut gap = |b: BodyId, way: Vec3| *gaps.entry(b).or_insert(way * GAP);
            let (on_part, on_arm) = match (p.host, host) {
                (Host::World, Host::Body(b)) if turns => (own_at, at - home - gap(b, p.out)),
                (Host::Body(b), Host::World) if turns => (own_at - gap(b, -p.out), at - home),
                _ => (own_at, at - home),
            };
            let inside = j.inside.iter().map(|&(v, m)| (s.world.info().center(v) - home, m)).collect();
            let radius = match host {
                Host::Body(b) => wheel_radius(s.bodies, b, at - home, axis),
                Host::World => 0.0,
            };
            let arm = Arm {
                host,
                cells,
                on_part: JointPlace { at: on_part, turn },
                on_arm: JointPlace { at: on_arm, turn },
                radius,
                inside,
            };
            let room = rooms.get(&j.part).copied();
            if let Some(p) = self.parts.get_mut(&j.part) {
                (p.arm, p.joint, p.goal, p.quiet, p.coming_home) = (Some(arm), None, 0.0, 0, false);
                p.room = room.unwrap_or([0.0; 2]);
                p.strained = 0;
            }
        }
        for (b, gap) in gaps {
            let (pos, rot) = s.bodies.pose(b);
            s.bodies.set_pose(b, pos + gap, rot);
        }
        self.rails.stale = true;
        self.make_joints(s.bodies);
        Ok(())
    }

    /// Hinges that carry the same wing must be on one straight line, or they work against each
    /// other. On the round planet a row of voxels is not quite straight. So the pivots go onto
    /// the line from the first hinge to the last one. Place and axis for each such hinge.
    fn hinge_lines(&self, plan: &Plan) -> BTreeMap<PartId, (Vec3, Vec3)> {
        let mut out = BTreeMap::new();
        let mut rows: Vec<Vec<PartId>> = Vec::new();
        for j in &plan.joints {
            let p = &self.parts[&j.part];
            if self.kind(p) != Some(Kind::Hinge) {
                continue;
            }
            let row = rows.iter_mut().find(|r| {
                let q = &self.parts[&r[0]];
                let way = q.at - p.at;
                let beside = (way - p.axis * way.dot(p.axis)).length();
                q.host == p.host && p.axis.dot(q.axis).abs() > 0.99 && beside < 0.05
            });
            match row {
                Some(r) => r.push(j.part),
                None => rows.push(vec![j.part]),
            }
        }
        for row in rows.iter().filter(|r| r.len() > 1) {
            let along = self.parts[&row[0]].axis;
            let far = |id: &PartId| self.parts[id].at.dot(along);
            let ends = (
                row.iter().min_by(|a, b| far(a).total_cmp(&far(b))),
                row.iter().max_by(|a, b| far(a).total_cmp(&far(b))),
            );
            let (Some(a), Some(b)) = ends else { continue };
            let (a, b) = (self.parts[a].at, self.parts[b].at);
            let Some(line) = (b - a).try_normalize() else { continue };
            for id in row {
                let p = &self.parts[id];
                let axis = if p.axis.dot(line) < 0.0 { -line } else { line };
                out.insert(*id, (a + line * (p.at - a).dot(line), axis));
            }
        }
        out
    }

    // ---- back to ground ----

    /// Makes ground of a contraption again, so that the player can go on building on it.
    /// A gate or a windmill first turns back to where it was; the answer is `Ok` at once and
    /// [`Event::Parked`] comes when it has arrived. A cart is put on the voxel grid where it
    /// stands, turned to the nearest of the four sides.
    pub fn park(&mut self, s: &mut Site, id: PartId, news: &mut News) -> Result<(), Refused> {
        let bodies = self.joined(id);
        if bodies.is_empty() {
            return Err(Refused::Already);
        }
        let hangs = |p: &Part| {
            let ends = [Some(p.host), p.arm.as_ref().map(|a| a.host)];
            ends.contains(&Some(Host::World))
                && ends.iter().any(|h| matches!(h, Some(Host::Body(b)) if bodies.contains(b)))
        };
        let hung: Vec<PartId> = self.parts().filter(|(_, p)| p.arm.is_some() && hangs(p)).map(|p| p.0).collect();
        if hung.is_empty() {
            return self.put_down(s, &bodies, false, news);
        }
        if self.put_down(s, &bodies, true, news).is_ok() {
            return Ok(());
        }
        for (id, p) in &mut self.parts {
            let mine = p.arm.is_some() && (hung.contains(id) || matches!(p.host, Host::Body(b) if bodies.contains(&b)));
            if mine {
                (p.coming_home, p.goal, p.drive) = (true, 0.0, 0.0);
            }
        }
        Ok(())
    }

    /// Writes bodies back into the world. `home` = only if all of them are where they came from.
    pub(crate) fn put_down(
        &mut self,
        s: &mut Site,
        ids: &std::collections::BTreeSet<BodyId>,
        home: bool,
        news: &mut News,
    ) -> Result<(), Refused> {
        /// Metres and radians that still count as "at home".
        const NEAR: f32 = 0.04;
        let info = *s.world.info();
        let mut blocked = Vec::new();
        // How the whole thing moved since it was ground: one turn and one shift for all of it.
        // The heaviest body decides.
        let main = ids.iter().max_by(|a, b| s.bodies.mass(**a).total_cmp(&s.bodies.mass(**b)));
        let Some(&main) = main else { return Err(Refused::Already) };
        let Some(from) = self.bodies.get(&main).map(|m| m.home) else { return Err(Refused::Unknown) };
        let (pos, rot) = s.bodies.pose(main);
        let at_home = ids.iter().all(|b| {
            let (pos, rot) = s.bodies.pose(*b);
            let r = s.bodies.piece(*b).map_or(0.0, |p| p.grid.size_voxels().max_element() as f32 * VOXEL_M);
            self.bodies.get(b).is_some_and(|m| {
                pos.distance(m.home) < NEAR * 2.0 && rot.to_scaled_axis().length() * r.max(1.0) < NEAR * 4.0
            })
        });
        if home && !at_home {
            return Err(Refused::NoRoom(Vec::new()));
        }
        let mut tries = vec![(Quat::IDENTITY, Vec3::ZERO)];
        if !at_home {
            tries.clear();
            let middle = s.bodies.center(main);
            let up = info.up_at(middle);
            // The turn to the nearest side, and the shift to the voxel grid.
            let v = info.voxel_at(middle);
            let f = info.frame(v);
            let grid = [f.x.normalize_or(Vec3::X), f.y.normalize_or(Vec3::Y), f.z.normalize_or(Vec3::Z)];
            let snap = |d: Vec3| {
                let all = grid.iter().flat_map(|&g| [g, -g]);
                all.max_by(|a, b| a.dot(d).total_cmp(&b.dot(d))).unwrap_or(d)
            };
            let (x, y) = (snap(rot * Vec3::X), snap(rot * Vec3::Y));
            if x.dot(y).abs() > 0.3 || (rot * Vec3::Y).dot(y) < 0.85 || y.dot(up).abs() < 0.9 {
                return Err(Refused::NoRoom(Vec::new()));
            }
            let z = x.cross(y).normalize();
            let turn = Quat::from_mat3(&Mat3::from_cols(z.cross(-y).normalize_or(x), y, z)).normalize();
            // The middle of one voxel of the main body goes to the middle of a world voxel.
            let Some(piece) = s.bodies.piece(main) else { return Err(Refused::Unknown) };
            let near = piece.grid.info().address(rot.inverse() * (middle - pos)).floor().as_ivec3();
            let p = piece.grid.info().center(near);
            let now = pos + rot * p;
            let base = info.center(info.voxel_at(now)) - turn * (p + from);
            for k in 0..4 {
                for side in [Vec3::ZERO, f.x, -f.x, f.z, -f.z] {
                    tries.push((turn, base + up * (k as f32 * VOXEL_M) + side));
                }
            }
        }
        'tries: for (turn, shift) in tries {
            let mut writes: Vec<(IVec3, Mat)> = Vec::new();
            let mut taken: HashSet<IVec3> = HashSet::new();
            let mut maps: BTreeMap<BodyId, HashMap<IVec3, IVec3>> = BTreeMap::new();
            blocked.clear();
            let free = |v: IVec3| s.world.contains(v) && !s.mats.is_solid(s.world.get(v));
            for &b in ids {
                let (Some(piece), Some(m)) = (s.bodies.piece(b), self.bodies.get(&b)) else { continue };
                let mut map = HashMap::new();
                for (v, mat) in piece.grid.filled() {
                    let at = turn * (m.home + piece.grid.info().center(v)) + shift;
                    let to = info.canon(info.voxel_at(at));
                    match to {
                        Some(to) if free(to) && taken.insert(to) => {
                            map.insert(v, to);
                            writes.push((to, mat));
                        }
                        Some(to) => blocked.push(to),
                        None => continue 'tries,
                    }
                }
                maps.insert(b, map);
            }
            if !blocked.is_empty() {
                continue;
            }
            // Folded voxels come back where there is room for them. A bogie gets its feet back.
            let mut feet: Vec<(IVec3, IVec3, Mat)> = Vec::new();
            for m in ids.iter().filter_map(|b| self.bodies.get(b)) {
                for &(v, mat) in &m.folds {
                    let to = info.canon(info.voxel_at(turn * info.center(v) + shift));
                    if let Some(to) = to.filter(|&to| free(to) && taken.insert(to)) {
                        writes.push((to, mat));
                        feet.push((v, to, mat));
                    }
                }
            }
            for (to, mat) in writes {
                news.parked.set(s.world, to, mat);
            }
            let middle = s.bodies.center(main);
            for (&b, map) in &maps {
                let place = |p: Vec3, home: Vec3| turn * (p + home) + shift;
                let home = self.bodies[&b].home;
                for p in self.parts.values_mut() {
                    if p.host == Host::Body(b) {
                        p.cells = p.cells.iter().filter_map(|&(v, m)| Some((*map.get(&v)?, m))).collect();
                        let (at, out, axis) = (place(p.at, home), turn * p.out, turn * p.axis);
                        (p.host, p.at, p.out, p.axis) = (Host::World, at, out, axis);
                        let missing = (p.made_of as usize).saturating_sub(p.cells.len());
                        // A bogie gets its lower layers back.
                        if let Some(d) = self.defs.get(&p.key).filter(|d| d.kind == Kind::Bogie) {
                            let own = feet.iter().filter(|f| {
                                let way = info.center(f.1) - p.at;
                                let deep = -way.dot(p.out);
                                (0.0..d.size[0] as f32 * VOXEL_M).contains(&deep)
                                    && (way + p.out * deep).length() < 0.6
                            });
                            let more: Vec<_> = own.take(missing).map(|f| (f.1, f.2)).collect();
                            p.cells.extend(more);
                            p.cells.sort_by_key(|(v, _)| (v.y, v.z, v.x));
                        }
                    }
                    let near = |a: &Arm| a.host == Host::Body(b);
                    if p.arm.as_ref().is_some_and(near) {
                        (p.arm, p.goal, p.drive) = (None, 0.0, 0.0);
                    }
                    if p.host == Host::World {
                        p.coming_home = false;
                    }
                }
                for e in self.ropes.values_mut().flat_map(|r| &mut r.ends) {
                    if e.spot.host == Host::Body(b)
                        && let Some(&v) = map.get(&e.spot.voxel)
                    {
                        e.spot = crate::machines::Spot { host: Host::World, voxel: v };
                        e.at = place(e.at, home);
                    }
                }
            }
            for p in self.parts.values_mut() {
                // Nothing of it moves any more.
                if p.host == Host::World && p.arm.as_ref().is_some_and(|a| a.host == Host::World) {
                    p.arm = None;
                }
            }
            for &b in ids {
                for j in s.bodies.joints_of(b) {
                    s.bodies.remove_joint(j);
                }
                s.bodies.remove(b);
                self.bodies.remove(&b);
                news.removed.push(b);
            }
            self.rails.stale = true;
            news.events.push(Event::Parked { at: middle });
            return Ok(());
        }
        blocked.truncate(64);
        Err(Refused::NoRoom(blocked))
    }
}

/// Metres between a part and what turns in front of it. On a small planet the flat undersides
/// of long beams hang up to 1 cm lower than the round layer they lie in.
const GAP: f32 = 0.03;

/// How far a hinge can turn to both sides before a voxel of the arm would be inside of
/// something solid. Without this a gate would press against its own post until the hinge breaks.
fn room_to_swing(
    w: &VoxelGrid,
    t: &MatTable,
    p: &Part,
    most: [f32; 2],
    piece: &Piece,
    free: &[IVec3],
) -> [f32; 2] {
    const STEP: f32 = 0.06;
    const MOST_POINTS: usize = 700;
    let info = w.info();
    let home = piece.home_point();
    let grid = &piece.grid;
    let edge = |v: IVec3| STEPS.iter().any(|&d| grid.get(v + d).is_air());
    let mut outer: Vec<IVec3> = grid.filled().map(|(v, _)| v).filter(|&v| edge(v)).collect();
    if outer.len() * 8 > MOST_POINTS * 8 {
        // The ones far from the axis meet something first, the ones near it hit the post.
        outer.sort_by(|a, b| {
            let r = |v: &IVec3| {
                let d = home + grid.info().center(*v) - p.at;
                (d - p.axis * d.dot(p.axis)).length()
            };
            r(a).total_cmp(&r(b))
        });
        let n = outer.len();
        outer = (0..MOST_POINTS).map(|i| outer[if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 }]).collect();
    }
    let points: Vec<Vec3> = outer
        .iter()
        .flat_map(|&v| {
            let f = grid.info().frame(v);
            (0..8).map(move |i| {
                let s = |b: i32| if i >> b & 1 == 1 { 0.5 } else { -0.5 };
                home + f.at + f.x * s(0) + f.y * s(1) + f.z * s(2) - p.at
            })
        })
        .collect();
    let own = |v: IVec3| {
        in_piece(piece, v).is_some_and(|l| !grid.get(l).is_air())
            || free.contains(&v)
    };
    let hits = |angle: f32| {
        let q = Quat::from_axis_angle(p.axis, angle);
        points.iter().any(|&d| {
            // A hair toward the axis: two things may lie flush side by side.
            let at = p.at + q * d;
            let level = (at - p.at) - p.axis * (at - p.at).dot(p.axis);
            let v = info.voxel_at(at - level.normalize_or_zero() * 0.005);
            t.is_solid(w.get(v)) && !info.canon(v).is_some_and(own)
        })
    };
    let far = |sign: f32, most: f32| {
        let mut a = 0.0f32;
        while a < most {
            let next = (a + STEP).min(most);
            if hits(sign * next) {
                break;
            }
            a = next;
        }
        // Not the last bit, so that it does not touch.
        if a < most { (a - 0.04).max(0.0) } else { a }
    };
    [-far(-1.0, -most[0]), far(1.0, most[1])]
}

/// Metres from an axis to the furthest corner of a body.
fn wheel_radius(bodies: &Bodies, b: BodyId, at: Vec3, axis: Vec3) -> f32 {
    let Some(piece) = bodies.piece(b) else { return 0.0 };
    let info = piece.grid.info();
    let mut far = 0.0f32;
    for (v, _) in piece.grid.filled() {
        for c in info.box_corners(v, v + 1) {
            let d = c - at;
            far = far.max((d - axis * d.dot(axis)).length());
        }
    }
    far
}
