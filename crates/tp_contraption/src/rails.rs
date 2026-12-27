//! Rails: how they join, and how a cart runs on them.
//!
//! Each rail is one square metre. Rails that lie side by side, at most two steps (50 cm) higher
//! or lower, join by themselves. Each has two ends at most; straight lines win over corners.
//! The line that a cart follows is smooth: a corner is an arc, and steps become a slope.
//!
//! A cart on rails is an ordinary body whose speed is set in every step, so that it stays on
//! the line. Along the line it is free: slopes, pushes, ropes and hits change its speed. If it
//! is too fast for a corner or a crest, or the rails end, it flies off.

use crate::defs::{Kind, PartDef};
use crate::machines::{Event, Host, Machines, News, PartId, Site};
use glam::{IVec3, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use tp_core::{BodyId, Edits, Mat, MatTable, VOXEL_M, VoxelGrid};
use tp_physics::{BODY_GRAVITY, STEP};

/// Voxels that two rails may differ in height.
const MAX_RISE: i32 = 2;
/// Metres to the line at which a cart catches the rails.
const CATCH: f32 = 0.35;
/// m/s² to the side that the rails can hold for a moment.
const SIDE_HOLD: f32 = 50.0;
/// m/s² that hold a cart down on a crest, more than its weight.
const DOWN_HOLD: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
struct Tile {
    part: PartId,
    /// Middle of its upper side, in world metres.
    at: Vec3,
    up: Vec3,
    /// The direction it was laid in.
    along: Vec3,
    links: [Option<usize>; 2],
}

/// The rails as a net. Made again when a rail was laid or broken.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rails {
    pub stale: bool,
    tiles: Vec<Tile>,
    by_part: HashMap<PartId, usize>,
}

impl Default for Rails {
    fn default() -> Self {
        Rails { stale: true, tiles: Vec::new(), by_part: HashMap::new() }
    }
}

/// A place on the rails: the tile, how far from its first to its second end (0 to 1).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnRail {
    pub tile: PartId,
    pub t: f32,
    /// Goes from the first to the second end of the tile when the cart rolls forward.
    pub ahead: bool,
}

/// How a cart stands on the rails.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ride {
    /// The bogie in front and its place, and the one behind.
    pub front: (PartId, OnRail),
    pub back: Option<(PartId, OnRail)>,
    /// Metres per second, forward is positive.
    pub speed: f32,
    /// The speed that the body got in the last step.
    given: Vec3,
    /// Side force in the last moments, m/s².
    sway: Vec3,
    /// Metres since the start, for turning wheels in the picture.
    pub way: f32,
}

impl Rails {
    fn mid(&self, i: usize, end: usize) -> Vec3 {
        let a = &self.tiles[i];
        match (a.links[end], a.links[1 - end]) {
            (Some(n), _) => (a.at + self.tiles[n].at) * 0.5,
            // An open end goes straight on.
            (None, Some(n)) => a.at + (a.at - (a.at + self.tiles[n].at) * 0.5),
            (None, None) => a.at + a.along * if end == 0 { -0.5 } else { 0.5 },
        }
    }

    /// Place, direction and length of the arc over a tile.
    fn arc(&self, i: usize, t: f32) -> (Vec3, Vec3, f32) {
        let (p0, p1, p2) = (self.mid(i, 0), self.tiles[i].at, self.mid(i, 1));
        let at = |t: f32| p0.lerp(p1, t).lerp(p1.lerp(p2, t), t);
        let dir = (p1 - p0).lerp(p2 - p1, t).normalize_or(self.tiles[i].along);
        let mut long = 0.0;
        for k in 0..6 {
            long += at(k as f32 / 6.0).distance(at((k + 1) as f32 / 6.0));
        }
        (at(t), dir, long.max(0.05))
    }

    /// Place, forward direction and up of a point on the rails.
    fn look(&self, r: &OnRail) -> Option<(Vec3, Vec3, Vec3)> {
        let i = *self.by_part.get(&r.tile)?;
        let (p, d, _) = self.arc(i, r.t);
        let d = if r.ahead { d } else { -d };
        let up = self.tiles[i].up;
        Some((p, d, (up - d * up.dot(d)).normalize_or(up)))
    }

    /// Goes some metres forward. The second value is what was left at an open end.
    fn go(&self, r: OnRail, metres: f32) -> Option<(OnRail, f32)> {
        let mut r = r;
        let mut left = metres;
        for _ in 0..16 {
            let i = *self.by_part.get(&r.tile)?;
            let (.., long) = self.arc(i, r.t);
            let sign = if r.ahead { 1.0 } else { -1.0 };
            let t = r.t + left * sign / long;
            if (0.0..=1.0).contains(&t) {
                return Some((OnRail { t, ..r }, 0.0));
            }
            let end = usize::from(t > 1.0);
            let used = if end == 1 { 1.0 - r.t } else { -r.t } * long * sign;
            left -= used;
            r.t = end as f32;
            let Some(n) = self.tiles[i].links[end] else { return Some((r, left)) };
            // Which end of the next tile is this one?
            let enter = usize::from(self.tiles[n].links[1] == Some(i));
            let into = enter == 0;
            // Going toward growing t here means going away from the end where we enter.
            let growing = end == 1;
            r = OnRail {
                tile: self.tiles[n].part,
                t: enter as f32,
                ahead: if growing == r.ahead { into } else { !into },
            };
        }
        Some((r, left))
    }

    /// The nearest place on the rails.
    fn nearest(&self, p: Vec3) -> Option<(OnRail, f32)> {
        let mut best: Option<(OnRail, f32)> = None;
        for (i, tile) in self.tiles.iter().enumerate() {
            if tile.at.distance_squared(p) > 1.2 {
                continue;
            }
            for k in 0..=20 {
                let t = k as f32 / 20.0;
                let far = self.arc(i, t).0.distance(p);
                if best.is_none_or(|b| far < b.1) {
                    best = Some((OnRail { tile: tile.part, t, ahead: true }, far));
                }
            }
        }
        // A bit finer.
        if let Some((r, far)) = &mut best
            && let Some(&i) = self.by_part.get(&r.tile)
        {
            for k in -10..=10 {
                let t = (r.t + k as f32 / 200.0).clamp(0.0, 1.0);
                let d = self.arc(i, t).0.distance(p);
                if d < *far {
                    (r.t, *far) = (t, d);
                }
            }
        }
        best
    }
}

/// Which of the 16 voxels of a rail are rails (true) or sleepers (false). `ends` = in which
/// of the four directions +x, -x, +z, -z it goes on.
fn pattern(ends: [bool; 4]) -> [Option<bool>; 16] {
    let mut out = [None; 16];
    let along_x = ends[0] || ends[1];
    let along_z = ends[2] || ends[3];
    for z in 0..4i32 {
        for x in 0..4i32 {
            let side = |v: i32| v == 0 || v == 3;
            let cell = &mut out[(x + 4 * z) as usize];
            if along_x && along_z {
                // A corner: two arcs around the inner corner of the tile.
                let cx = if ends[0] { 4.0 } else { 0.0 };
                let cz = if ends[2] { 4.0 } else { 0.0 };
                let r = glam::vec2(x as f32 + 0.5 - cx, z as f32 + 0.5 - cz).length();
                *cell = match r {
                    r if r < 1.2 || (3.0..4.2).contains(&r) => Some(true),
                    r if r < 4.2 && (x + z) % 2 == 0 => Some(false),
                    _ => None,
                };
            } else if along_z {
                *cell = if side(x) { Some(true) } else if z % 2 == 0 { Some(false) } else { None };
            } else {
                *cell = if side(z) { Some(true) } else if x % 2 == 0 { Some(false) } else { None };
            }
        }
    }
    out
}

const SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

impl Machines {
    /// Finds out which rails join, if that may have changed.
    pub(crate) fn join_rails(&mut self, w: &VoxelGrid) {
        if !self.rails.stale {
            return;
        }
        let info = w.info();
        let mut tiles: Vec<Tile> = Vec::new();
        let mut by_leaf: HashMap<IVec3, Vec<(i32, usize)>> = HashMap::new();
        let mut leaves: Vec<IVec3> = Vec::new();
        for (part, p) in self.parts() {
            if p.host != Host::World || self.kind(p) != Some(Kind::Rail) || p.cells.is_empty() {
                continue;
            }
            // The place in the middle and not a voxel: some of them can be broken.
            let up = info.up_at(p.at);
            let v = info.voxel_at(p.at - up * (VOXEL_M * 0.5) + (p.axis + p.axis.cross(up)) * 0.05);
            let Some(v): Option<IVec3> = info.canon(v) else { continue };
            by_leaf.entry(IVec3::new(v.x >> 2, 0, v.z >> 2)).or_default().push((v.y, tiles.len()));
            leaves.push(v);
            tiles.push(Tile { part, at: p.at, up, along: p.axis, links: [None; 2] });
        }
        // Who could join whom, in the four directions.
        let mut could: Vec<[Option<usize>; 4]> = vec![[None; 4]; tiles.len()];
        for (i, &v) in leaves.iter().enumerate() {
            for (k, d) in SIDES.into_iter().enumerate() {
                let Some((l, _)) = info.canon_leaf(IVec3::new(v.x >> 2, v.y >> 2, v.z >> 2) + d) else { continue };
                let Some(there) = by_leaf.get(&l.with_y(0)) else { continue };
                could[i][k] = there
                    .iter()
                    .filter(|(y, n)| (y - v.y).abs() <= MAX_RISE && *n != i)
                    .min_by_key(|(y, n)| ((y - v.y).abs(), *n))
                    .map(|(_, n)| *n);
            }
        }
        let want: Vec<Vec<usize>> = could
            .iter()
            .zip(&leaves)
            .zip(&tiles)
            .map(|((c, &v), tile)| {
                let all: Vec<usize> = c.iter().flatten().copied().collect();
                if all.len() <= 2 {
                    return all;
                }
                let f = info.frame(v);
                let laid_x = f.x.normalize_or_zero().dot(tile.along).abs() > 0.7;
                let pair = |a: usize| Some(vec![c[a]?, c[a + 1]?]);
                let (first, second) = if laid_x { (0, 2) } else { (2, 0) };
                pair(first).or_else(|| pair(second)).unwrap_or_else(|| all[..2].to_vec())
            })
            .collect();
        let mut links: Vec<Vec<usize>> = vec![Vec::new(); tiles.len()];
        let mut tie = |a: usize, b: usize| {
            if !links[a].contains(&b) && links[a].len() < 2 && links[b].len() < 2 {
                links[a].push(b);
                links[b].push(a);
            }
        };
        for i in 0..tiles.len() {
            for &n in want[i].iter().filter(|&&n| want[n].contains(&i)) {
                tie(i, n);
            }
        }
        for (i, c) in could.iter().enumerate() {
            for &n in c.iter().flatten().filter(|&&n| could[n].contains(&Some(i))) {
                tie(i, n);
            }
        }
        for (t, l) in tiles.iter_mut().zip(&links) {
            t.links = [l.first().copied(), l.get(1).copied()];
        }
        let by_part = tiles.iter().enumerate().map(|(i, t)| (t.part, i)).collect();
        self.rails = Rails { stale: false, tiles, by_part };
    }

    /// Gives every rail the look of its joints: straight or corner. Returns how many changed.
    pub(crate) fn dress_rails(&mut self, w: &mut VoxelGrid, t: &MatTable, e: &mut Edits) -> usize {
        self.join_rails(w);
        let info = *w.info();
        let mut changed = 0;
        for tile in self.rails.tiles.clone() {
            let Some(def) = self.def(tile.part).cloned() else { continue };
            let Some(p) = self.parts.get_mut(&tile.part) else { continue };
            let middle = info.voxel_at(p.at - tile.up * (VOXEL_M * 0.5) + (p.axis + p.axis.cross(tile.up)) * 0.05);
            let Some(middle) = info.canon(middle) else { continue };
            let corner = IVec3::new(middle.x & !3, middle.y, middle.z & !3);
            let mut ends = [false; 4];
            for n in tile.links.into_iter().flatten() {
                let way = self.rails.tiles[n].at - tile.at;
                let f = info.frame(middle);
                let (x, z) = (f.x.normalize_or_zero().dot(way), f.z.normalize_or_zero().dot(way));
                let k = if x.abs() > z.abs() { usize::from(x < 0.0) } else { 2 + usize::from(z < 0.0) };
                ends[k] = true;
            }
            if ends == [false; 4] {
                let f = info.frame(middle);
                let x = f.x.normalize_or_zero().dot(tile.along).abs() > 0.7;
                ends = if x { [true, true, false, false] } else { [false, false, true, true] };
            }
            let mut cells: Vec<(IVec3, Mat)> = Vec::new();
            for (n, c) in pattern(ends).into_iter().enumerate() {
                let v = corner + IVec3::new(n as i32 & 3, 0, n as i32 >> 2);
                if let Some(rail) = c {
                    let last = def.mats[def.mats.len() - 1];
                    cells.push((v, if rail { def.mats[0] } else { last }));
                }
            }
            if cells.iter().map(|c| c.0).eq(p.cells.iter().map(|c| c.0)) && cells == p.cells {
                continue;
            }
            // A damaged rail keeps its holes.
            if p.cells.len() < p.made_of as usize {
                continue;
            }
            // Only free places are filled.
            if cells.iter().any(|(v, _)| t.is_solid(w.get(*v)) && !p.cells.iter().any(|c| c.0 == *v)) {
                continue;
            }
            for (v, _) in p.cells.iter().filter(|c| !cells.iter().any(|n| n.0 == c.0)) {
                e.set(w, *v, Mat::AIR);
            }
            for &(v, m) in &cells {
                e.set(w, v, m);
            }
            p.made_of = cells.len() as u32;
            p.cells = cells;
            changed += 1;
        }
        changed
    }

    /// Bogies of a body: number, place on the rail (body metres), up and forward.
    fn bogies(&self, b: BodyId) -> Vec<Bogie> {
        let height = |d: &PartDef| d.size[0] as f32 * VOXEL_M;
        self.parts()
            .filter(|(_, p)| p.host == Host::Body(b))
            .filter_map(|(id, p)| {
                let d = self.defs.get(&p.key).filter(|d| d.kind == Kind::Bogie)?;
                let foot = p.at - p.out * height(d);
                let motor = (p.drive * d.speed.min(MOST_SPEED), d.power.min(MOST_PULL));
                Some((id, foot, p.out, p.axis, motor, p.goal > 0.5))
            })
            .collect()
    }

    pub(crate) fn ride_rails(&mut self, s: &mut Site, news: &mut News) {
        let ids: Vec<BodyId> = self.bodies.keys().copied().collect();
        self.join_rails(s.world);
        for b in ids {
            let bogies = self.bogies(b);
            let Some(m) = self.bodies.get_mut(&b) else { continue };
            if bogies.is_empty() || !s.bodies.contains(b) {
                m.rail = None;
                continue;
            }
            if m.off_rails > 0 {
                m.off_rails -= 1;
                continue;
            }
            let (pos, rot) = s.bodies.pose(b);
            let ride = match m.rail {
                Some(r) => Some(r),
                None => {
                    let r = catch(&self.rails, &bogies, pos, rot, s.bodies.velocity(b));
                    if let Some(r) = r {
                        let at = self.rails.look(&r.front.1).map_or(pos, |l| l.0);
                        news.events.push(Event::OnRails { at });
                    }
                    r
                }
            };
            let next = ride.map(|r| ride_on(&self.rails, r, &bogies, s, b));
            let m = self.bodies.entry(b).or_default();
            match next {
                None => {}
                Some(Next::On(r)) => m.rail = Some(r),
                Some(Next::Off { fell }) => {
                    m.rail = None;
                    m.off_rails = if fell { 60 } else { 15 };
                    if fell {
                        news.events.push(Event::Derailed { at: s.bodies.center(b) });
                    }
                }
            }
        }
    }

    /// The line of all rails, for tests and for drawing: places every 12.5 cm or so.
    pub fn rail_line(&mut self, w: &VoxelGrid) -> Vec<(PartId, Vec<Vec3>)> {
        self.join_rails(w);
        let r = &self.rails;
        (0..r.tiles.len())
            .map(|i| (r.tiles[i].part, (0..=8).map(|k| r.arc(i, k as f32 / 8.0).0).collect()))
            .collect()
    }

    /// Number of joints of each rail (0 to 2).
    pub fn rail_joints(&mut self, w: &VoxelGrid) -> BTreeMap<PartId, usize> {
        self.join_rails(w);
        self.rails.tiles.iter().map(|t| (t.part, t.links.iter().flatten().count())).collect()
    }
}

enum Next {
    On(Ride),
    Off { fell: bool },
}

/// Number, foot, up, forward, motor (speed and pull), brake.
type Bogie = (PartId, Vec3, Vec3, Vec3, (f32, f32), bool);

/// Puts a cart on rails that are near enough.
fn catch(rails: &Rails, bogies: &[Bogie], pos: Vec3, rot: Quat, (vel, _): (Vec3, Vec3)) -> Option<Ride> {
    let forward = rot * bogies[0].3;
    let mut on: Vec<(PartId, OnRail, f32)> = Vec::new();
    for &(id, at, up, ..) in bogies {
        let p = pos + rot * at;
        let Some((mut r, far)) = rails.nearest(p) else { continue };
        let (_, d, u) = rails.look(&r)?;
        // It must stand upright and look along the rails.
        if far > CATCH || (rot * up).dot(u) < 0.8 || d.dot(forward).abs() < 0.75 {
            continue;
        }
        r.ahead = d.dot(forward) > 0.0;
        on.push((id, r, (rot * at).dot(forward)));
    }
    if on.is_empty() || on.len() < bogies.len().min(2) {
        return None;
    }
    on.sort_by(|a, b| b.2.total_cmp(&a.2));
    let back = (on.len() > 1).then(|| (on[on.len() - 1].0, on[on.len() - 1].1));
    let (_, d, _) = rails.look(&on[0].1)?;
    let speed = vel.dot(d);
    Some(Ride {
        front: (on[0].0, on[0].1),
        back,
        speed,
        given: vel,
        sway: Vec3::ZERO,
        way: 0.0,
    })
}

fn basis(f: Vec3, u: Vec3) -> Mat3 {
    let f = f.normalize_or(Vec3::X);
    let u = (u - f * u.dot(f)).normalize_or(Vec3::Y);
    Mat3::from_cols(f, u, f.cross(u))
}

fn ride_on(rails: &Rails, r: Ride, bogies: &[Bogie], s: &mut Site, b: BodyId) -> Next {
    let mut r = r;
    let find = |id: PartId| bogies.iter().find(|x| x.0 == id);
    let Some(front) = find(r.front.0) else { return Next::Off { fell: true } };
    let back = r.back.and_then(|(id, on)| Some((find(id)?, on)));
    if r.back.is_some() && back.is_none() {
        r.back = None;
    }
    let Some((_, along, up)) = rails.look(&r.front.1) else { return Next::Off { fell: true } };
    let (pos, rot) = s.bodies.pose(b);
    let com = s.bodies.center(b);
    let g = s.world.info().gravity_at(com, BODY_GRAVITY);

    // What the last step changed: weight on a slope, pushes, ropes, hits.
    let (vel, _) = s.bodies.velocity(b);
    let change = vel - r.given;
    let knock = change - g * STEP;
    if (knock - along * knock.dot(along)).length() > 5.0 {
        return Next::Off { fell: true };
    }
    r.speed += change.dot(along);
    let ((want, pull), brake) = (front.4, front.5);
    let slope = g.dot(along);
    if want != 0.0 {
        r.speed += (want - r.speed).clamp(-pull * STEP, pull * STEP);
        // The motor holds the cart on a slope.
        r.speed -= slope * STEP;
    } else if brake {
        r.speed -= r.speed.clamp(-6.0 * STEP, 6.0 * STEP) + slope * STEP;
        if r.speed.abs() < 0.02 {
            r.speed = 0.0;
        }
    } else {
        let most = (0.08 + 0.02 * r.speed.abs()) * STEP;
        r.speed -= r.speed.clamp(-most, most);
        if r.speed.abs() < 0.05 && slope.abs() < 0.3 {
            r.speed = 0.0;
        }
    }
    r.speed = r.speed.clamp(-30.0, 30.0);

    let ds = r.speed * STEP;
    let Some((on, left)) = rails.go(r.front.1, ds) else { return Next::Off { fell: true } };
    let mut ends = left;
    let Some((p1, d1, u1)) = rails.look(&on) else { return Next::Off { fell: true } };
    r.front.1 = on;
    let (mut middle, mut f, mut u) = (p1, d1, u1);
    let (mut mid_l, mut f_l, mut u_l) = (front.1, front.3, front.2);
    if let Some((back, was)) = back {
        // The bogie behind keeps its distance.
        let long = front.1.distance(back.1);
        let Some((mut on, left)) = rails.go(was, ds) else { return Next::Off { fell: true } };
        if left != 0.0 {
            ends = left;
        }
        for _ in 0..3 {
            let Some((p2, ..)) = rails.look(&on) else { return Next::Off { fell: true } };
            let Some((better, _)) = rails.go(on, p1.distance(p2) - long) else { break };
            on = better;
        }
        let Some((p2, _, u2)) = rails.look(&on) else { return Next::Off { fell: true } };
        r.back = Some((back.0, on));
        middle = (p1 + p2) * 0.5;
        f = (p1 - p2).normalize_or(d1);
        u = (u1 + u2).normalize_or(u1);
        mid_l = (front.1 + back.1) * 0.5;
        f_l = front.1 - back.1;
        u_l = front.2;
    }
    if ends.abs() > 1e-4 {
        if r.speed.abs() > 1.5 {
            // Off the end, and it keeps its speed.
            return Next::Off { fell: false };
        }
        r.speed = 0.0;
    }
    // Forces that the line would need.
    let bend = (f - rot * f_l.normalize_or(Vec3::X)) / STEP * r.speed;
    r.sway = r.sway.lerp(bend, 0.1);
    let level = r.sway - u * r.sway.dot(u);
    let down = (r.sway - g).dot(u);
    if level.length() > SIDE_HOLD || down < -DOWN_HOLD {
        return Next::Off { fell: true };
    }
    let turn = Quat::from_mat3(&(basis(f, u) * basis(f_l, u_l).transpose())).normalize();
    let com_l = rot.inverse() * (com - pos);
    let goal = middle + turn * (com_l - mid_l);
    let mut twist = turn * rot.inverse();
    if twist.w < 0.0 {
        twist = -twist;
    }
    // Half of the weight's pull within the step is taken back, so that it does not sag.
    let v = ((goal - com) / STEP - g * (STEP * 0.6)).clamp_length_max(45.0);
    let v = if (goal - com).length() > 1.0 { return Next::Off { fell: true } } else { v };
    s.bodies.set_velocity(b, v, (twist.to_scaled_axis() / STEP).clamp_length_max(20.0));
    r.given = v;
    r.way += ds;
    let _ = up;
    Next::On(r)
}

/// Metres per second and m/s²: more than this a part file cannot ask of a bogie.
const MOST_SPEED: f32 = 20.0;
const MOST_PULL: f32 = 10.0;
