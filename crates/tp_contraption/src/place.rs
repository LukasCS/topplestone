//! Putting a part on something, and clamps.

use crate::defs::{Kind, PartDef};
use crate::machines::{Arm, Event, Host, Machines, News, Part, PartId, Site, Spot};
use crate::start::Refused;
use glam::{IVec3, Quat, Vec3};
use tp_core::{BodyId, JointPlace, Mat, MatTable, VOXEL_M, VoxelGrid, WorldInfo};

/// Where a part would be: for the preview, and for [`Machines::place`].
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub key: String,
    pub cells: Vec<(IVec3, Mat)>,
    /// Middle of the front side, away from the surface, and the axis. World metres.
    pub at: Vec3,
    pub out: Vec3,
    pub axis: Vec3,
    /// Nothing solid is in the way.
    pub free: bool,
}

/// `IVec3` directions of a part in the grid: away from the surface, along, across.
pub(crate) type Sides = [IVec3; 3];

/// A place in voxels of the grid from a place in metres, and back, near one voxel.
pub(crate) fn metres(info: &WorldInfo, near: IVec3, address: Vec3) -> Vec3 {
    let f = info.frame(near);
    let d = address - near.as_vec3() - 0.5;
    f.at + f.x * d.x + f.y * d.y + f.z * d.z
}

/// The way straight out of a side of a voxel. Near the eight points of the planet voxels are
/// slanted, so this is not the direction to the next voxel.
pub(crate) fn way_out(info: &WorldInfo, near: IVec3, d: IVec3) -> Vec3 {
    let f = info.frame(near);
    let side = match d.abs().max_position() {
        0 => f.y.cross(f.z),
        1 => f.y,
        _ => f.x.cross(f.y),
    };
    side.normalize_or(Vec3::Y) * dir_metres(info, near, d).dot(side).signum()
}

pub(crate) fn dir_metres(info: &WorldInfo, near: IVec3, d: IVec3) -> Vec3 {
    let f = info.frame(near);
    let d = d.as_vec3();
    (f.x * d.x + f.y * d.y + f.z * d.z).normalize_or(Vec3::Y)
}

/// The voxels of a part whose lowest corner toward `sides` is `first`, and the middle of its
/// front in voxels.
pub(crate) fn cells_of(def: &PartDef, first: IVec3, sides: Sides) -> (Vec<(IVec3, Mat)>, Vec3) {
    let [out, along, across] = sides;
    let mut cells = Vec::new();
    for a in 0..def.size[0] {
        let mat = def.mats[(a as usize).min(def.mats.len() - 1)];
        for b in 0..def.size[1] {
            for c in 0..def.size[2] {
                cells.push((first + out * a + along * b + across * c, mat));
            }
        }
    }
    let half = |d: IVec3, n: i32| d.as_vec3() * (n - 1) as f32 * 0.5;
    let middle = first.as_vec3() + 0.5 + half(along, def.size[1]) + half(across, def.size[2]);
    (cells, middle + out.as_vec3() * (def.size[0] as f32 - 0.5))
}

impl Machines {
    /// Where a part would go. `on` is the voxel that the player points at, `normal` the side
    /// of it, `look` the direction he looks in. `turned` turns the part by 90 degrees: a hinge
    /// then has a lying axis.
    pub fn fit(
        &self,
        w: &VoxelGrid,
        t: &MatTable,
        key: &str,
        on: IVec3,
        normal: IVec3,
        look: Vec3,
        turned: bool,
    ) -> Option<Fit> {
        let def = self.defs.get(key)?;
        let info = w.info();
        if normal.abs().element_sum() != 1 {
            return None;
        }
        // On the surface of the planet all of this happens in the grid around one voxel.
        let first = on + normal;
        let near = info.canon(on)?;
        let f = info.frame(on);
        let flat = |d: Vec3| {
            let (x, z) = (f.x.normalize_or_zero().dot(d), f.z.normalize_or_zero().dot(d));
            if x.abs() >= z.abs() { IVec3::X * if x < 0.0 { -1 } else { 1 } } else { IVec3::Z * if z < 0.0 { -1 } else { 1 } }
        };
        let ahead = flat(look);
        let other = IVec3::new(ahead.z, 0, -ahead.x);
        let ground = matches!(def.kind, Kind::Rail | Kind::Bogie);
        let (first, sides): (IVec3, Sides) = if ground {
            if normal != IVec3::Y {
                return None;
            }
            // Whole metres, so that rails always meet.
            let along = if turned { other } else { ahead };
            let mut first = IVec3::new(on.x & !3, first.y, on.z & !3);
            // The corner where along and across start.
            let across = IVec3::Y.cross(along);
            for d in [along, across] {
                first += (-d).max(IVec3::ZERO) * 3;
            }
            (first, [normal, along, across])
        } else {
            let lying = normal.y != 0;
            let along = match (lying, turned) {
                (false, false) => IVec3::Y,
                (false, true) => normal.cross(IVec3::Y),
                (true, false) => other,
                (true, true) => ahead,
            };
            let along = if along.min_element() < 0 { -along } else { along };
            let across = normal.cross(along).abs();
            // The voxel that he points at is in the middle, or just before it.
            let back = along * ((def.size[1] - 1) / 2) + across * ((def.size[2] - 1) / 2);
            (first - back, [normal, along, across])
        };
        let (cells, front) = cells_of(def, first, sides);
        let mut real = Vec::with_capacity(cells.len());
        let mut free = true;
        for (v, m) in cells {
            let c = info.canon(v).filter(|&c| w.contains(c))?;
            free &= !t.is_solid(w.get(c));
            real.push((c, m));
        }
        real.sort_by_key(|(v, _)| (v.y, v.z, v.x));
        real.dedup_by_key(|c| c.0);
        let axis = if def.kind == Kind::Hinge || ground { sides[1] } else { sides[0] };
        let _ = near;
        Some(Fit {
            key: def.key.clone(),
            cells: real,
            at: metres(info, on, front),
            out: way_out(info, on, sides[0]),
            axis: if axis == sides[0] { way_out(info, on, axis) } else { dir_metres(info, on, axis) },
            free,
        })
    }

    /// Builds a part. Rails beside it change their form so that they join.
    pub fn place(&mut self, s: &mut Site, f: &Fit) -> Option<PartId> {
        let def = self.defs.get(&f.key)?.clone();
        if f.cells.iter().any(|c| s.mats.is_solid(s.world.get(c.0))) {
            return None;
        }
        for &(v, m) in &f.cells {
            s.edits.set(s.world, v, m);
        }
        let id = self.insert(Part {
            key: def.key,
            host: Host::World,
            cells: f.cells.clone(),
            made_of: f.cells.len() as u32,
            at: f.at,
            out: f.out,
            axis: f.axis,
            arm: None,
            drive: 0.0,
            goal: 0.0,
            room: [0.0; 2],
            coming_home: false,
            joint: None,
            strained: 0,
            quiet: 0,
        });
        if def.kind == Kind::Rail {
            self.dress_rails(s.world, s.mats, s.edits);
        }
        Some(id)
    }

    /// Lets go, or grabs what is in front.
    pub(crate) fn use_clamp(&mut self, s: &mut Site, id: PartId, news: &mut News) -> Result<(), Refused> {
        let p = self.parts.get(&id).ok_or(Refused::Unknown)?;
        let here = Machines::world_place(s.bodies, p.host, p.at);
        if p.arm.is_some() {
            news.events.push(Event::LetGo { key: p.key.clone(), at: here });
            self.let_go(s.bodies, id);
            return Ok(());
        }
        if let Some((b, cells)) = self.body_in_front(s, id) {
            self.grab(s, id, b, cells);
            news.events.push(Event::Grabbed { at: here });
            return Ok(());
        }
        // Something that is part of the ground: it is taken out first.
        let host = self.parts[&id].host;
        if host == Host::World {
            // Built together means held. So the first use lets go.
            self.start(s, id, None, news)?;
            news.events.push(Event::LetGo { key: self.parts[&id].key.clone(), at: here });
            self.let_go(s.bodies, id);
            return Ok(());
        }
        let starts = self.ground_in_front(s, id);
        if starts.is_empty() {
            return Err(Refused::Nothing);
        }
        let plan = self.plan_things(s.world, s.mats, &starts)?;
        self.go(s, &plan, news)?;
        let (b, cells) = self.body_in_front(s, id).ok_or(Refused::Nothing)?;
        self.grab(s, id, b, cells);
        news.events.push(Event::Grabbed { at: here });
        Ok(())
    }

    /// Places a little in front of a part, in world metres.
    fn in_front(&self, s: &Site, id: PartId) -> Vec<Vec3> {
        let p = &self.parts[&id];
        let info = match p.host {
            Host::World => *s.world.info(),
            Host::Body(b) => match s.bodies.piece(b) {
                Some(p) => *p.grid.info(),
                None => return Vec::new(),
            },
        };
        let mut out = Vec::new();
        for far in [0.6, 1.2] {
            for &(c, _) in &p.cells {
                // Only voxels of the front layer.
                let on = info.center(c);
                if (p.at - on).dot(p.out).abs() < VOXEL_M * 0.75 {
                    out.push(Machines::world_place(s.bodies, p.host, on + p.out * (VOXEL_M * far)));
                }
            }
        }
        out
    }

    fn body_in_front(&self, s: &Site, id: PartId) -> Option<(BodyId, Vec<IVec3>)> {
        let own = self.parts[&id].host;
        let points = self.in_front(s, id);
        for b in s.bodies.near(*points.first()?, 3.0) {
            if own == Host::Body(b) {
                continue;
            }
            let (pos, rot) = s.bodies.pose(b);
            let grid = &s.bodies.piece(b)?.grid;
            let back = rot.inverse();
            let mut cells: Vec<IVec3> = points
                .iter()
                .map(|&p| grid.info().voxel_at(back * (p - pos)))
                .filter(|&v| s.mats.is_solid(grid.get(v)))
                .collect();
            cells.sort_unstable_by_key(|v| v.to_array());
            cells.dedup();
            if !cells.is_empty() {
                return Some((b, cells));
            }
        }
        None
    }

    fn ground_in_front(&self, s: &Site, id: PartId) -> Vec<IVec3> {
        let info = s.world.info();
        let mut out: Vec<IVec3> = self
            .in_front(s, id)
            .into_iter()
            .filter_map(|p| info.canon(info.voxel_at(p)))
            .filter(|&v| s.mats.is_solid(s.world.get(v)))
            .collect();
        out.sort_unstable_by_key(|v| v.to_array());
        out.dedup();
        out
    }

    /// Holds a body as it is now.
    fn grab(&mut self, s: &Site, id: PartId, b: BodyId, cells: Vec<IVec3>) {
        let Some(p) = self.parts.get(&id) else { return };
        let at = Machines::world_place(s.bodies, p.host, p.at);
        let turn = match p.host {
            Host::World => Quat::IDENTITY,
            Host::Body(h) => s.bodies.pose(h).1,
        };
        let (pos, rot) = s.bodies.pose(b);
        let back = rot.inverse();
        let arm = Arm {
            host: Host::Body(b),
            cells,
            on_part: JointPlace { at: p.at, turn: Quat::IDENTITY },
            on_arm: JointPlace { at: back * (at - pos), turn: back * turn },
            radius: 0.0,
            inside: Vec::new(),
        };
        self.bodies.entry(b).or_insert(crate::machines::Moved { home: pos, ..Default::default() });
        if let Some(p) = self.parts.get_mut(&id) {
            (p.arm, p.joint, p.strained) = (Some(arm), None, 0);
        }
    }

    /// The voxel in front of a part, for tests and for the tool that shows it.
    pub fn front_voxel(&self, w: &VoxelGrid, id: PartId) -> Option<Spot> {
        let p = self.parts.get(&id)?;
        let v = w.info().voxel_at(p.at + p.out * (VOXEL_M * 0.5));
        (p.host == Host::World).then_some(Spot { host: Host::World, voxel: v })
    }
}
