//! Stamps: a building with its parts, ropes and wires that can be copied, turned, mirrored,
//! put down again and saved as files of a pack.
//!
//! The voxels go into `prefabs/<name>.toml`, the same file that trees and rocks use, so every
//! part of the game that knows prefabs can build a stamp. The parts, ropes and wires go into
//! `machines/<name>.machine` beside it. That file is missing if there are none.

use crate::defs::{Kind, PartDef, Parts, Problem, full_name, line_of, simple_name};
use crate::machines::{Host, Machines, Part, PartId, Rope, RopeEnd, Site, Spot, grid_dir};
use crate::place::{dir_metres, metres, way_out};
use crate::run::{MAX_ROPE, ROPE_STRENGTH};
use glam::{IVec3, Vec3};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use tp_core::{Mat, MatTable, VoxelGrid};
use tp_data::PrefabDef;
use tp_physics::Bodies;

/// Voxels. The longest edge of a stamp, the same as for every prefab.
pub const MAX_EDGE: i32 = 128;

/// Why a stamp could not be made or saved, for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StampError(pub String);

impl std::fmt::Display for StampError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StampError {}

/// A part inside a stamp. All numbers count voxels from the corner of the stamp.
#[derive(Clone, Debug, PartialEq)]
pub struct StampPart {
    pub key: String,
    pub cells: Vec<IVec3>,
    /// Middle of its front side.
    pub at: Vec3,
    pub out: IVec3,
    pub axis: IVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StampRope {
    pub ends: [IVec3; 2],
    pub at: [Vec3; 2],
    /// Metres.
    pub length: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stamp {
    pub size: IVec3,
    /// The voxel that is put on the place that the player points at.
    pub anchor: IVec3,
    /// In the order y, z, x.
    pub cells: Vec<(IVec3, Mat)>,
    pub parts: Vec<StampPart>,
    pub ropes: Vec<StampRope>,
    /// Numbers in `parts`.
    pub wires: Vec<[usize; 2]>,
}

/// What a paste made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pasted {
    /// In the order of `Stamp::parts` and `Stamp::ropes`.
    pub parts: Vec<PartId>,
    pub ropes: Vec<PartId>,
    pub voxels: u32,
}

fn order(v: &IVec3) -> (i32, i32, i32) {
    (v.y, v.z, v.x)
}

impl Stamp {
    /// How many voxels of each material it takes, for a bill of materials.
    pub fn needs(&self) -> BTreeMap<Mat, u32> {
        let mut out = BTreeMap::new();
        for (_, m) in &self.cells {
            *out.entry(*m).or_insert(0) += 1;
        }
        out
    }

    /// Changes every place with `cell` (voxel to voxel), `point` and `dir`.
    fn change(&mut self, cell: &dyn Fn(IVec3) -> IVec3, point: &dyn Fn(Vec3) -> Vec3) {
        self.cells.iter_mut().for_each(|c| c.0 = cell(c.0));
        self.cells.sort_by_key(|c| order(&c.0));
        for p in &mut self.parts {
            p.cells.iter_mut().for_each(|c| *c = cell(*c));
            p.cells.sort_by_key(order);
            p.at = point(p.at);
        }
        for r in &mut self.ropes {
            r.ends = r.ends.map(cell);
            r.at = r.at.map(point);
        }
        self.anchor = cell(self.anchor);
    }

    /// Turns it by a quarter to the left, seen from above. Four times = nothing changed.
    pub fn turn(&mut self) {
        let deep = self.size.x;
        // x becomes -z, z becomes x.
        self.change(&|v| IVec3::new(v.z, v.y, deep - 1 - v.x), &|p| Vec3::new(p.z, p.y, deep as f32 - p.x));
        let dir = |d: IVec3| IVec3::new(d.z, d.y, -d.x);
        for p in &mut self.parts {
            (p.out, p.axis) = (dir(p.out), dir(p.axis));
        }
        self.size = IVec3::new(self.size.z, self.size.y, self.size.x);
    }

    /// Swaps left and right (x). A gate then opens to the other side, as it should.
    pub fn mirror(&mut self, defs: &Parts) {
        let wide = self.size.x;
        self.change(
            &|v| IVec3::new(wide - 1 - v.x, v.y, v.z),
            &|p| Vec3::new(wide as f32 - p.x, p.y, p.z),
        );
        let dir = |d: IVec3| IVec3::new(-d.x, d.y, d.z);
        for p in &mut self.parts {
            p.out = dir(p.out);
            p.axis = dir(p.axis);
            // Turning to the left becomes turning to the right.
            if defs.get(&p.key).is_some_and(|d| d.kind == Kind::Hinge) {
                p.axis = -p.axis;
            }
        }
    }

    /// Where its voxels would go with the anchor at `at`. For the preview.
    pub fn places(&self, at: IVec3) -> impl Iterator<Item = (IVec3, Mat)> + '_ {
        self.cells.iter().map(move |&(v, m)| (at - self.anchor + v, m))
    }

    /// The places that are not free, or outside of the world. Empty = it fits.
    pub fn blocked(&self, w: &VoxelGrid, t: &MatTable, at: IVec3) -> Vec<IVec3> {
        self.places(at)
            .map(|p| p.0)
            .filter(|&v| w.info().canon(v).is_none_or(|c| !w.contains(c) || t.is_solid(w.get(c))))
            .collect()
    }

    // ---- files ----

    /// The files of this stamp: path inside the pack folder, and text.
    pub fn files(&self, name: &str, t: &MatTable, defs: &Parts) -> Result<Vec<(String, String)>, StampError> {
        if !simple_name(name) {
            return Err(StampError(format!("The name \"{name}\" must use small letters, digits and _.")));
        }
        if self.cells.is_empty() {
            return Err(StampError("The stamp is empty.".into()));
        }
        if self.size.max_element() > MAX_EDGE {
            return Err(StampError(format!("The stamp is longer than {MAX_EDGE} voxels.")));
        }
        let mut a = String::from("# A stamp. Numbers are voxels (25 cm). y is up. The anchor is put on the ground.\n");
        let v3 = |v: IVec3| format!("[{}, {}, {}]", v.x, v.y, v.z);
        let _ = writeln!(a, "anchor = {}", v3(self.anchor));
        for (min, size, m) in boxes(&self.cells) {
            let key = &t.get(m).key;
            let _ = write!(a, "\n[[box]]\nmin = {}\nsize = {}\nmat = \"{key}\"\n", v3(min), v3(size));
        }
        let mut out = vec![(format!("prefabs/{name}.toml"), a)];
        if self.parts.is_empty() && self.ropes.is_empty() {
            return Ok(out);
        }
        let mut b = format!("# Parts, ropes and wires of prefabs/{name}.toml. This file is TOML.\n");
        for p in &self.parts {
            let (lo, hi) = bounds(&p.cells);
            let _ = write!(
                b,
                "\n[[part]]\nkey = \"{}\"\nmin = {}\nsize = {}\nout = {}\naxis = {}\n",
                p.key,
                v3(lo),
                v3(hi - lo),
                v3(p.out),
                v3(p.axis)
            );
            let _ = defs;
            if (front_of(lo, hi, p.out) - p.at).abs().max_element() > 0.01 {
                let _ = writeln!(b, "at = {}", f3(p.at));
            }
        }
        for r in &self.ropes {
            let _ = write!(
                b,
                "\n[[rope]]\nfrom = {}\nto = {}\nfrom_at = {}\nto_at = {}\nlength = {:?}\n",
                v3(r.ends[0]),
                v3(r.ends[1]),
                f3(r.at[0]),
                f3(r.at[1]),
                r.length
            );
        }
        for w in &self.wires {
            let _ = write!(b, "\n# Numbers of the parts above, the first one is 0.\n[[wire]]\nfrom = {}\nto = {}\n", w[0], w[1]);
        }
        out.push((format!("machines/{name}.machine"), b));
        Ok(out)
    }

    /// Saves it into the pack `pack` below the folder `packs`. A new pack is made if there is
    /// none. An older stamp with the same name is only replaced with `replace`.
    pub fn save(
        &self,
        packs: &Path,
        pack: &str,
        name: &str,
        t: &MatTable,
        defs: &Parts,
        replace: bool,
    ) -> Result<Vec<PathBuf>, StampError> {
        if !simple_name(pack) {
            return Err(StampError(format!("The pack name \"{pack}\" must use small letters, digits and _.")));
        }
        let files = self.files(name, t, defs)?;
        let dir = packs.join(pack);
        let fail = |p: &Path, e: std::io::Error| StampError(format!("{}: {e}", p.display()));
        if !replace && let Some(f) = files.iter().map(|f| dir.join(&f.0)).find(|f| f.exists()) {
            return Err(StampError(format!("{} exists already.", f.display())));
        }
        // Which other packs must be there: those of the materials and the parts.
        let mut needs: BTreeSet<String> = BTreeSet::new();
        let keys = self.needs().into_keys().map(|m| t.get(m).key.clone());
        for key in keys.chain(self.parts.iter().map(|p| p.key.clone())) {
            if let Some((p, _)) = key.split_once(':') {
                needs.insert(p.to_string());
            }
        }
        needs.remove(pack);
        let meta = dir.join("pack.toml");
        let mut all: Vec<(PathBuf, String)> = files.into_iter().map(|(f, x)| (dir.join(f), x)).collect();
        let machine = dir.join(format!("machines/{name}.machine"));
        let stale = replace && machine.exists() && !all.iter().any(|f| f.0 == machine);
        match std::fs::read_to_string(&meta) {
            Ok(old) => {
                #[derive(Deserialize)]
                struct Meta {
                    #[serde(default)]
                    needs: Vec<String>,
                }
                let has: Meta = toml::from_str(&old)
                    .map_err(|e| StampError(format!("{}: {}", meta.display(), e.message())))?;
                if !needs.iter().all(|n| has.needs.contains(n)) {
                    if !old.starts_with(OURS) {
                        let all: Vec<_> = needs.iter().cloned().collect();
                        return Err(StampError(format!(
                            "{} must have these packs in \"needs\": {}",
                            meta.display(),
                            all.join(", ")
                        )));
                    }
                    needs.extend(has.needs);
                    all.push((meta, pack_file(pack, &needs)));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => all.push((meta, pack_file(pack, &needs))),
            Err(e) => return Err(fail(&meta, e)),
        }
        for (path, text) in &all {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| fail(d, e))?;
            }
            // First beside it, so that a crash never leaves half a file.
            let part = path.with_extension("new");
            std::fs::write(&part, text).map_err(|e| fail(&part, e))?;
            std::fs::rename(&part, path).map_err(|e| fail(path, e))?;
        }
        if stale {
            // The new stamp has no parts, the old one had some: they would be wrong now.
            let text = "# This stamp has no parts.\n";
            std::fs::write(&machine, text).map_err(|e| fail(&machine, e))?;
        }
        Ok(all.into_iter().map(|f| f.0).collect())
    }

    /// Makes a stamp of a prefab and the text of its `.machine` file, if it has one. Entries
    /// with mistakes are left out and reported.
    pub fn read(def: &PrefabDef, machine: Option<(&str, &str)>, defs: &Parts) -> (Stamp, Vec<Problem>) {
        let (grid, anchor) = def.build();
        // The files count from their own zero, a stamp from its lowest corner.
        let corner = def.anchor - anchor;
        let mut s = Stamp { anchor, ..Stamp::default() };
        s.cells = grid.filled().collect();
        s.cells.sort_by_key(|c| order(&c.0));
        s.size = s.cells.iter().fold(IVec3::ONE, |a, c| a.max(c.0 + 1));
        let Some((file, text)) = machine else { return (s, Vec::new()) };
        let pack = def.key.split(':').next().unwrap_or("core");
        let bad = |line: u32, reason: String| Problem { file: file.to_string(), line, reason };
        let raw: RawMachine = match toml::from_str(text) {
            Ok(r) => r,
            Err(e) => {
                let line = e.span().map_or(0, |x| line_of(text, x.start));
                return (s, vec![bad(line, e.message().to_string())]);
            }
        };
        let mut problems = Vec::new();
        let mats: HashMap<IVec3, Mat> = s.cells.iter().copied().collect();
        // A part with a mistake keeps its number, so that wires still mean the right ones.
        let mut numbers: Vec<Option<usize>> = Vec::new();
        for entry in raw.part {
            let line = line_of(text, entry.span().start);
            let read = entry.into_inner().try_into::<RawPart>().map_err(|e| e.message().to_string());
            match read.and_then(|p| part_of(p, pack, corner, &mats, defs)) {
                Ok(p) => {
                    numbers.push(Some(s.parts.len()));
                    s.parts.push(p);
                }
                Err(e) => {
                    numbers.push(None);
                    problems.push(bad(line, e));
                }
            }
        }
        for entry in raw.rope {
            let line = line_of(text, entry.span().start);
            let read = entry.into_inner().try_into::<RawRope>().map_err(|e| e.message().to_string());
            match read.and_then(|r| rope_of(r, corner, &mats)) {
                Ok(r) => s.ropes.push(r),
                Err(e) => problems.push(bad(line, e)),
            }
        }
        for entry in raw.wire {
            let line = line_of(text, entry.span().start);
            let of = |n: usize| numbers.get(n).copied();
            match entry.into_inner().try_into::<RawWire>() {
                Err(e) => problems.push(bad(line, e.message().to_string())),
                Ok(w) => match (of(w.from), of(w.to)) {
                    (Some(Some(a)), Some(Some(b))) => s.wires.push([a, b]),
                    // The part itself was reported already.
                    (Some(_), Some(_)) => {}
                    _ => problems.push(bad(line, format!("there is no part {}", w.from.max(w.to)))),
                },
            }
        }
        (s, problems)
    }
}

const OURS: &str = "# Made by the stamp tool.";

fn pack_file(pack: &str, needs: &BTreeSet<String>) -> String {
    let needs: Vec<String> = needs.iter().map(|n| format!("\"{n}\"")).collect();
    format!(
        "{OURS} Change what you like; without this line it is never written again.\n\
         id = \"{pack}\"\nname = \"{pack}\"\nversion = \"1.0.0\"\ngame = \"0.1\"\nneeds = [{}]\n",
        needs.join(", ")
    )
}

fn f3(v: Vec3) -> String {
    // Hundredths of a voxel are 2.5 mm.
    let r = |x: f32| (x * 100.0).round() / 100.0;
    format!("[{:?}, {:?}, {:?}]", r(v.x), r(v.y), r(v.z))
}

fn bounds(cells: &[IVec3]) -> (IVec3, IVec3) {
    cells.iter().fold((IVec3::MAX, IVec3::MIN), |(a, b), &v| (a.min(v), b.max(v + 1)))
}

/// Middle of the side of a box.
fn front_of(lo: IVec3, hi: IVec3, out: IVec3) -> Vec3 {
    let middle = (lo + hi).as_vec3() * 0.5;
    middle + (hi - lo).as_vec3() * 0.5 * out.as_vec3()
}

/// Few boxes for many voxels: each one grows along x, then z, then y as far as it can.
fn boxes(cells: &[(IVec3, Mat)]) -> Vec<(IVec3, IVec3, Mat)> {
    let mut left: HashMap<IVec3, Mat> = cells.iter().copied().collect();
    let mut out = Vec::new();
    for &(at, m) in cells {
        if left.get(&at) != Some(&m) {
            continue;
        }
        let mut size = IVec3::ONE;
        for (axis, step) in [(0, IVec3::X), (2, IVec3::Z), (1, IVec3::Y)] {
            loop {
                let from = at + step * size[axis];
                let mut side = size;
                side[axis] = 1;
                let all = (0..side.x * side.y * side.z).all(|i| {
                    let d = IVec3::new(i % side.x, i / side.x % side.y, i / side.x / side.y);
                    left.get(&(from + d)) == Some(&m)
                });
                if !all {
                    break;
                }
                size[axis] += 1;
            }
        }
        for i in 0..size.x * size.y * size.z {
            left.remove(&(at + IVec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y)));
        }
        out.push((at, size, m));
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMachine {
    #[serde(default)]
    part: Vec<toml::Spanned<toml::Value>>,
    #[serde(default)]
    rope: Vec<toml::Spanned<toml::Value>>,
    #[serde(default)]
    wire: Vec<toml::Spanned<toml::Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    key: String,
    min: IVec3,
    size: IVec3,
    out: IVec3,
    axis: IVec3,
    at: Option<Vec3>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRope {
    from: IVec3,
    to: IVec3,
    from_at: Vec3,
    to_at: Vec3,
    length: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWire {
    from: usize,
    to: usize,
}

fn part_of(
    p: RawPart,
    pack: &str,
    corner: IVec3,
    mats: &HashMap<IVec3, Mat>,
    defs: &Parts,
) -> Result<StampPart, String> {
    let key = full_name(pack, &p.key);
    let def: &PartDef = defs.get(&key).ok_or_else(|| format!("there is no part \"{key}\""))?;
    let one = |d: IVec3| (-1..=1).contains(&d.min_element()) && d.max_element() <= 1 && d.abs().element_sum() == 1;
    if !one(p.out) || !one(p.axis) {
        return Err("out and axis must be one step in one direction, for example [0, 1, 0]".into());
    }
    if p.size.min_element() < 1 || p.size.max_element() > 8 {
        return Err("size: each number must be from 1 to 8".into());
    }
    if p.min.min_element() < -256 || p.min.max_element() > 256 {
        return Err("min is too far away".into());
    }
    let lo = p.min - corner;
    let mut cells = Vec::new();
    for i in 0..p.size.x * p.size.y * p.size.z {
        let v = lo + IVec3::new(i % p.size.x, i / p.size.x / p.size.z, i / p.size.x % p.size.z);
        if mats.get(&v).is_some_and(|m| def.mats.contains(m)) {
            cells.push(v);
        }
    }
    if cells.is_empty() {
        return Err(format!("the prefab has no voxels of \"{key}\" there"));
    }
    let at = p.at.map_or(front_of(lo, lo + p.size, p.out), |a| a - corner.as_vec3());
    if !at.is_finite() || (at - lo.as_vec3()).length() > 32.0 {
        return Err("at is too far away from the part".into());
    }
    cells.sort_by_key(order);
    Ok(StampPart { key, cells, at, out: p.out, axis: p.axis })
}

fn rope_of(r: RawRope, corner: IVec3, mats: &HashMap<IVec3, Mat>) -> Result<StampRope, String> {
    let far = |v: IVec3| v.min_element() < -256 || v.max_element() > 256;
    if far(r.from) || far(r.to) {
        return Err("from or to is too far away".into());
    }
    let ends = [r.from - corner, r.to - corner];
    if ends.iter().any(|e| !mats.contains_key(e)) {
        return Err("both ends of a rope must be tied to a voxel of the prefab".into());
    }
    if !(0.4..=MAX_ROPE).contains(&r.length) {
        return Err(format!("length: {} is not between 0.4 and {MAX_ROPE}", r.length));
    }
    let at = [r.from_at - corner.as_vec3(), r.to_at - corner.as_vec3()];
    let near = |i: usize| at[i].is_finite() && (at[i] - ends[i].as_vec3() - 0.5).length() < 2.0;
    if !near(0) || !near(1) {
        return Err("from_at and to_at must be beside their voxel".into());
    }
    Ok(StampRope { ends, at, length: r.length })
}

impl Machines {
    /// Copies a box of the world (first voxel, one past the last) with all parts, ropes and
    /// wires that lie in it as a whole. A machine that is moving is copied as it was built.
    pub fn copy(&self, w: &VoxelGrid, t: &MatTable, bodies: &Bodies, lo: IVec3, hi: IVec3) -> Result<Stamp, StampError> {
        if (hi - lo).max_element() > MAX_EDGE {
            return Err(StampError(format!("A stamp can be {MAX_EDGE} voxels (32 m) long at most.")));
        }
        let info = w.info();
        let mut cells: HashMap<IVec3, Mat> = HashMap::new();
        // Real voxel of the world to voxel of the box.
        let mut place: HashMap<IVec3, IVec3> = HashMap::new();
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let v = IVec3::new(x, y, z);
                    let Some(c) = info.canon(v) else { continue };
                    let m = w.get(c);
                    place.insert(c, v);
                    if t.is_solid(m) && m != Mat::BEDROCK {
                        cells.insert(v, m);
                    }
                }
            }
        }
        // Bodies as they were built.
        let home = |h: Host, v: IVec3| -> Option<IVec3> {
            let c = match h {
                Host::World => v,
                Host::Body(b) => {
                    let m = self.bodies.get(&b)?;
                    let at = m.home + bodies.piece(b)?.grid.info().center(v);
                    info.canon(info.voxel_at(at))?
                }
            };
            place.get(&c).copied()
        };
        for (&b, m) in &self.bodies {
            let Some(piece) = bodies.piece(b) else { continue };
            for (v, mat) in piece.grid.filled() {
                if let Some(v) = home(Host::Body(b), v) {
                    cells.entry(v).or_insert(mat);
                }
            }
            for (v, mat) in &m.folds {
                if let Some(v) = place.get(v) {
                    cells.entry(*v).or_insert(*mat);
                }
            }
        }
        if cells.is_empty() {
            return Err(StampError("There is nothing in this box.".into()));
        }
        let (low, high) = cells.keys().fold((IVec3::MAX, IVec3::MIN), |(a, b), &v| (a.min(v), b.max(v + 1)));
        let mut s = Stamp { size: high - low, ..Stamp::default() };
        s.anchor = IVec3::new(s.size.x / 2, 0, s.size.z / 2);
        s.cells = cells.iter().map(|(&v, &m)| (v - low, m)).collect();
        s.cells.sort_by_key(|c| order(&c.0));
        // A place in metres to voxels of the stamp, near a voxel of which both are known.
        let point = |h: Host, p: Vec3, near: IVec3| {
            let p = match h {
                Host::World => p,
                Host::Body(b) => p + self.bodies.get(&b).map_or(Vec3::ZERO, |m| m.home),
            };
            let c = info.canon(near).unwrap_or(near);
            let f = info.frame(c);
            let d = p - f.at;
            let part = |a: Vec3| d.dot(a) / a.length_squared().max(1e-9);
            // Seen from a voxel behind a seam x and z are other directions: then the way
            // through the frame of the box voxel is the right one.
            (near - low).as_vec3() + 0.5 + Vec3::new(part(f.x), part(f.y), part(f.z))
        };
        let mut numbers: BTreeMap<PartId, usize> = BTreeMap::new();
        for (&id, p) in &self.parts {
            let mut own: Vec<IVec3> = p.cells.iter().filter_map(|c| home(p.host, c.0)).collect();
            if own.len() < p.cells.len() || own.is_empty() {
                continue;
            }
            let near = own[0];
            let c = info.canon(near).unwrap_or(near);
            let dirs = (grid_dir(info, c, p.out), grid_dir(info, c, p.axis));
            let (Some(out), Some(axis)) = dirs else { continue };
            let def = self.defs.get(&p.key);
            if def.is_some_and(|d| d.kind == Kind::Bogie) && p.host != Host::World {
                // Its feet are put away while it moves.
                let low = own.iter().copied().fold(near, |a, v| a.min(v));
                let deep = def.map_or(1, |d| d.size[0]) - 1;
                let below = (0..16 * deep).map(|i| low + IVec3::new(i & 3, -1 - i / 16, i >> 2 & 3));
                own.extend(below.filter(|v| cells.contains_key(v)));
            }
            let at = point(p.host, p.at, near);
            own.iter_mut().for_each(|v| *v -= low);
            own.sort_by_key(order);
            numbers.insert(id, s.parts.len());
            s.parts.push(StampPart { key: p.key.clone(), cells: own, at, out, axis });
        }
        for r in self.ropes.values() {
            let e = r.ends.map(|e| home(e.spot.host, e.spot.voxel));
            let [Some(a), Some(b)] = e else { continue };
            let at = [point(r.ends[0].spot.host, r.ends[0].at, a), point(r.ends[1].spot.host, r.ends[1].at, b)];
            s.ropes.push(StampRope { ends: [a - low, b - low], at, length: r.length });
        }
        for (a, b) in &self.wires {
            if let (Some(&a), Some(&b)) = (numbers.get(a), numbers.get(b)) {
                s.wires.push([a, b]);
            }
        }
        Ok(s)
    }

    /// Builds a stamp with its anchor at `at`. With `replace` solid voxels in the way are
    /// replaced, otherwise all places must be free ([`Stamp::blocked`]).
    pub fn paste(&mut self, s: &mut Site, stamp: &Stamp, at: IVec3, replace: bool) -> Result<Pasted, crate::Refused> {
        let info = *s.world.info();
        let blocked = stamp.blocked(s.world, s.mats, at);
        let outside = |v: &IVec3| info.canon(*v).is_none_or(|c| !s.world.contains(c) || s.world.get(c) == Mat::BEDROCK);
        if !blocked.is_empty() && (!replace || blocked.iter().any(outside)) {
            return Err(crate::Refused::NoRoom(blocked.into_iter().take(64).collect()));
        }
        let base = at - stamp.anchor;
        let mats: HashMap<IVec3, Mat> = stamp.cells.iter().copied().collect();
        for &(v, m) in &stamp.cells {
            s.edits.set(s.world, base + v, m);
        }
        let mut out = Pasted { voxels: stamp.cells.len() as u32, ..Pasted::default() };
        let mut ids: Vec<Option<PartId>> = Vec::new();
        for p in &stamp.parts {
            let cells: Vec<(IVec3, Mat)> = p
                .cells
                .iter()
                .filter_map(|&v| Some((info.canon(base + v)?, *mats.get(&v)?)))
                .collect();
            let (Some(near), true) = (p.cells.first(), self.defs.get(&p.key).is_some() && !cells.is_empty()) else {
                ids.push(None);
                continue;
            };
            let near = base + *near;
            let id = self.insert(Part {
                key: p.key.clone(),
                host: Host::World,
                made_of: cells.len() as u32,
                cells,
                at: metres(&info, near, base.as_vec3() + p.at),
                out: way_out(&info, near, p.out),
                axis: if p.axis == p.out { way_out(&info, near, p.axis) } else { dir_metres(&info, near, p.axis) },
                arm: None,
                drive: 0.0,
                goal: 0.0,
                room: [0.0; 2],
                coming_home: false,
                joint: None,
                strained: 0,
                quiet: 0,
            });
            ids.push(Some(id));
            out.parts.push(id);
        }
        for r in &stamp.ropes {
            let end = |i: usize| {
                let v = base + r.ends[i];
                let spot = Spot { host: Host::World, voxel: info.canon(v)? };
                Some(RopeEnd { spot, at: metres(&info, v, base.as_vec3() + r.at[i]) })
            };
            let (Some(a), Some(b)) = (end(0), end(1)) else { continue };
            let is_winch = |e: &RopeEnd| {
                self.part_at(e.spot).filter(|&p| self.def(p).is_some_and(|d| d.kind == Kind::Winch))
            };
            let winch = is_winch(&a).or_else(|| is_winch(&b));
            let strength = winch.and_then(|w| self.def(w)).map_or(ROPE_STRENGTH, |d| d.strength);
            let id = self.new_id();
            let rope = Rope { ends: [a, b], length: r.length, winch, strength, burnt: 0.0, joint: None, pull: 0.0, strained: 0, load: 0.0 };
            self.ropes.insert(id, rope);
            out.ropes.push(id);
        }
        for w in &stamp.wires {
            if let (Some(Some(a)), Some(Some(b))) = (ids.get(w[0]), ids.get(w[1])) {
                self.wires.push((*a, *b));
            }
        }
        Ok(out)
    }
}
