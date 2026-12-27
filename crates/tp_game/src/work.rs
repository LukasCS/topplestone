//! The eighth tool: hinges, wheels, ropes, wires, whole buildings (stamps) and the copier.
//! What is chosen is kept as a word, because packs can bring more of all of these.

use crate::hands::Hands;

use bevy::math::{IVec3, Vec3};
use tp_core::{Mat, VoxelGrid};
use tp_sim::tp_contraption::{Host, Kind, Stamp};
use tp_sim::{Aim, Command, MachineCommand, REST_NAME, Sim, Target};

/// What the tool does with a click.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Part(String),
    /// Two clicks: one for each end.
    Rope,
    /// Two clicks: the switch, then what it works.
    Wire,
    Stamp(String),
    /// Two clicks: two corners of the box that is remembered.
    Copy,
}

impl Work {
    pub fn word(&self) -> String {
        match self {
            Work::Part(k) => k.clone(),
            Work::Rope => "rope".into(),
            Work::Wire => "wire".into(),
            Work::Stamp(k) => format!("stamp {k}"),
            Work::Copy => "copy".into(),
        }
    }

    pub fn find(word: &str) -> Work {
        match word {
            "rope" => Work::Rope,
            "wire" => Work::Wire,
            "copy" => Work::Copy,
            w => match w.strip_prefix("stamp ") {
                Some(k) => Work::Stamp(k.into()),
                None => Work::Part(w.into()),
            },
        }
    }

    /// Everything that can be chosen in this world, in the order of the list on the screen.
    pub fn all(sim: &Sim) -> Vec<Work> {
        let a = sim.addons();
        let mut all: Vec<Work> = a.parts.all.iter().map(|p| Work::Part(p.key.clone())).collect();
        all.extend([Work::Rope, Work::Wire]);
        all.extend(a.stamps.iter().map(|s| Work::Stamp(s.0.clone())));
        all.push(Work::Copy);
        if sim.stamp(REST_NAME, 0, false).is_some() {
            all.push(Work::Stamp(REST_NAME.into()));
        }
        all
    }

    pub fn name(&self, sim: &Sim) -> String {
        match self {
            Work::Part(k) => sim.addons().parts.get(k).map_or_else(|| crate::hud::nice(k), |p| p.name.clone()),
            Work::Rope => "Rope".into(),
            Work::Wire => "Wire".into(),
            Work::Stamp(k) if k == REST_NAME => "Your copy".into(),
            Work::Stamp(k) => format!("{} (whole)", crate::hud::nice(k)),
            Work::Copy => "Copier".into(),
        }
    }

    pub fn text(&self, sim: &Sim) -> String {
        match self {
            Work::Part(k) => sim.addons().parts.get(k).map_or(String::new(), |p| p.text.clone()),
            Work::Rope => "Click two places to tie a rope between them. Left click cuts one.".into(),
            Work::Wire => "Click a switch, then what it should work. Again takes the wire away.".into(),
            Work::Stamp(k) => {
                let Some(s) = sim.stamp(k, 0, false) else { return String::new() };
                format!("A whole building, {} by {} by {} m.", m(s.size.x), m(s.size.y), m(s.size.z))
            }
            Work::Copy => "Click two corners. What lies between them can be built again.".into(),
        }
    }
}

fn m(voxels: i32) -> String {
    let v = voxels as f32 * 0.25;
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.2}") }
}

/// A small model for the buttons.
pub fn model(sim: &Sim, w: &Work) -> VoxelGrid {
    let t = sim.mats();
    let m = |name: &str| crate::models::mat(t, name);
    let line = |list: &[IVec3], mat: Mat| {
        let mut g = VoxelGrid::for_voxels(IVec3::splat(12));
        for v in list {
            g.fill_box(*v, *v + 2, mat);
        }
        g
    };
    match w {
        Work::Part(k) => {
            let Some(d) = sim.addons().parts.get(k) else { return VoxelGrid::for_voxels(IVec3::ONE) };
            // On a piece of wall, so that one sees which side is the back.
            let size = IVec3::new(d.size[2], d.size[1], d.size[0]).max(IVec3::ONE);
            let back = size.max(IVec3::splat(3));
            let mut g = VoxelGrid::for_voxels(IVec3::new(back.x, back.y, size.z + 1));
            g.fill_box(IVec3::ZERO, IVec3::new(back.x, back.y, 1), m("core:planks"));
            let at = IVec3::new((back.x - size.x) / 2, (back.y - size.y) / 2, 1);
            for z in 0..size.z {
                let mat = d.mats.get(z as usize).or(d.mats.last()).copied().unwrap_or(Mat::RUBBLE);
                let lo = at + IVec3::Z * z;
                g.fill_box(lo, IVec3::new(lo.x + size.x, lo.y + size.y, lo.z + 1), mat);
            }
            g
        }
        Work::Rope => {
            let hang = [10, 7, 5, 5, 7, 10];
            line(&hang.iter().enumerate().map(|(i, y)| IVec3::new(i as i32 * 2, *y, 5)).collect::<Vec<_>>(), m("core:thatch"))
        }
        Work::Wire => {
            let zig = [2, 2, 6, 6, 10, 10];
            line(&zig.iter().enumerate().map(|(i, y)| IVec3::new(i as i32 * 2, *y, 5)).collect::<Vec<_>>(), m("core:copper"))
        }
        Work::Copy => {
            let mut g = VoxelGrid::for_voxels(IVec3::splat(12));
            g.fill_box(IVec3::ZERO, IVec3::splat(12), m("core:lamp"));
            for (lo, hi) in [([1, 1, 0], [11, 11, 12]), ([0, 1, 1], [12, 11, 11]), ([1, 0, 1], [11, 12, 11])] {
                g.fill_box(IVec3::from_array(lo), IVec3::from_array(hi), Mat::AIR);
            }
            g.fill_box(IVec3::splat(4), IVec3::splat(8), m("core:brick"));
            g
        }
        Work::Stamp(k) => {
            let Some(s) = sim.stamp(k, 0, false) else { return VoxelGrid::for_voxels(IVec3::ONE) };
            let mut g = VoxelGrid::for_voxels(s.size.max(IVec3::ONE));
            for &(v, mat) in &s.cells {
                g.set(v, mat);
            }
            g
        }
    }
}

/// What the right button does with this work. `None` = only the first of two clicks, or nothing.
pub fn click(h: &mut Hands, work: &Work, aim: &Aim, turns: u8, mirror: bool) -> Option<Command> {
    let normal = aim.hit.normal;
    let first = h.first_end.take();
    let c = match work {
        Work::Part(key) => {
            let Target::World(on) = aim.target else { return None };
            MachineCommand::Place { key: key.clone(), on, normal, turned: turns & 1 == 1 }
        }
        Work::Rope | Work::Wire => {
            let Some((from, side)) = first else {
                h.first_end = Some((aim.target, normal));
                return None;
            };
            if *work == Work::Wire {
                MachineCommand::Wire { from, to: aim.target }
            } else {
                MachineCommand::Tie { ends: [(from, side), (aim.target, normal)], length: None }
            }
        }
        Work::Stamp(key) => {
            let at = h.free?.0;
            MachineCommand::Stamp { key: key.clone(), at, turns, mirror }
        }
        Work::Copy => {
            let Target::World(at) = aim.target else { return None };
            match first {
                Some((Target::World(from), _)) => {
                    MachineCommand::Copy { min: from.min(at), max: from.max(at) + 1 }
                }
                _ => {
                    h.first_end = Some((aim.target, normal));
                    return None;
                }
            }
        }
    };
    Some(Command::Machine(c))
}

/// What a click would build, and whether it fits.
pub fn preview(sim: &Sim, h: &Hands, work: &Work, look: Vec3) -> Option<(Vec<(IVec3, Mat)>, bool)> {
    let aim = h.aim.as_ref()?;
    let (w, t) = (sim.world(), sim.mats());
    match work {
        Work::Part(key) => {
            let Target::World(on) = aim.target else { return None };
            let fit = sim.machines().fit(w, t, key, on, aim.hit.normal, look, h.quarter & 1 == 1)?;
            Some((fit.cells, fit.free))
        }
        Work::Stamp(key) => {
            let at = h.free?.0;
            let s: Stamp = sim.stamp(key, h.quarter, h.tip & 1 == 1)?;
            let ok = s.blocked(w, t, at).is_empty();
            Some((s.places(at).collect(), ok))
        }
        Work::Copy => {
            let (Target::World(at), Some((Target::World(from), _))) = (aim.target, h.first_end) else { return None };
            // Only the edges of the box, or the preview would hide what is copied.
            let (lo, hi) = (from.min(at) - 1, from.max(at) + 1);
            if (hi - lo).max_element() > 130 {
                return None;
            }
            let mut all = Vec::new();
            for k in 0..3 {
                let (a, b) = ((k + 1) % 3, (k + 2) % 3);
                for i in lo[k]..=hi[k] {
                    for (x, y) in [(lo[a], lo[b]), (lo[a], hi[b]), (hi[a], lo[b]), (hi[a], hi[b])] {
                        let mut v = IVec3::ZERO;
                        (v[k], v[a], v[b]) = (i, x, y);
                        if w.get(v).is_air() {
                            all.push((v, Mat::RUBBLE));
                        }
                    }
                }
            }
            Some((all, true))
        }
        Work::Rope | Work::Wire => None,
    }
}

/// Where a remembered first click is now, in the world.
pub fn end_place(sim: &Sim, (target, _): (Target, IVec3)) -> Option<Vec3> {
    match target {
        Target::World(v) => Some(sim.world().info().center(v)),
        Target::Body(id, v) => {
            let info = *sim.bodies().piece(id)?.grid.info();
            let (pos, rot) = sim.bodies().pose(id);
            Some(pos + rot * info.center(v))
        }
        _ => None,
    }
}

/// What E would do with the part in view, in words.
pub struct Look {
    pub words: String,
}

/// What E would do with this part. `None` = there is no part.
pub fn look_at(sim: &Sim, target: Target) -> Option<Look> {
    let id = sim.part_at(target)?;
    let (machines, t) = (sim.machines(), sim.mats());
    let part = machines.part(id)?;
    let def = machines.defs().get(&part.key)?;
    let verb = match def.kind {
        Kind::Hinge => "Swing",
        Kind::Clamp => "Grab or let go",
        Kind::Winch => "Pull in, let out",
        Kind::Switch => "Switch",
        Kind::Rail => return None,
        _ => "Start, stop",
    };
    let mut look = Look { words: format!("E  {verb}: {}", def.name) };
    let rests = part.host == Host::World && part.arm.is_none() && !matches!(def.kind, Kind::Switch | Kind::Winch);
    if !rests {
        return Some(look);
    }
    match machines.plan(sim.world(), t, id, None) {
        Ok(p) => {
            let voxels: u32 = p.groups.iter().flat_map(|g| &g.leaves).map(|l| l.1.count_ones()).sum();
            look.words += &format!("    ({voxels} voxels move)");
        }
        Err(e) => look.words = e.text().into(),
    }
    Some(look)
}

/// A cart that moves, close enough to be driven with the arrow keys.
pub fn cart_near(sim: &Sim) -> bool {
    let (machines, me) = (sim.machines(), sim.player().pos);
    machines.parts().any(|(id, p)| {
        let wheels = machines.defs().get(&p.key).is_some_and(|d| matches!(d.kind, Kind::Wheel | Kind::Bogie));
        wheels
            && matches!(p.host, Host::Body(_))
            && machines.place_of(sim.bodies(), id).is_some_and(|at| at.distance(me) < 7.0)
    })
}

/// Do two targets lie on the same part? For the preview, which is slow for large machines.
pub fn same_part(sim: &Sim, a: Target, b: Target) -> bool {
    a == b || sim.part_at(a).is_some_and(|p| sim.part_at(b) == Some(p))
}

/// Free places where the crosshair meets the ground, for things that are put down.
pub fn point_of(eye: Vec3, look: Vec3, aim: &Aim) -> Vec3 {
    eye + look * aim.hit.distance
}

