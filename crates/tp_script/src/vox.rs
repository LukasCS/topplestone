//! Reads MagicaVoxel models (`.vox`) and turns them into pack files: a prefab and materials.
//!
//! The file can come from anywhere, so nothing in it is trusted: sizes, numbers and the tree of
//! objects are checked, and a wrong file gives an error text, never a crash.

use glam::{IVec3, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

/// A prefab can be this long on each edge.
pub const PREFAB_EDGE: i32 = 128;
/// Voxels of all objects together.
const MAX_VOXELS: usize = 4_000_000;
/// Objects and groups, counted each time they are used.
const MAX_NODES: usize = 20_000;
const MAX_DEPTH: u32 = 64;

/// A model with y up. The lowest corner is (0, 0, 0).
#[derive(Clone, Debug, PartialEq)]
pub struct VoxModel {
    pub size: IVec3,
    /// Place and number in the palette (1 to 255), each place once, sorted by y, z, x.
    pub voxels: Vec<(IVec3, u8)>,
    /// Colour of each number. Entry 0 is not used.
    pub colors: Vec<[u8; 3]>,
    /// 0 to 1.
    pub glow: Vec<f32>,
    pub glass: Vec<bool>,
}

struct Bytes<'a>(&'a [u8]);

type Dict<'a> = BTreeMap<&'a [u8], &'a [u8]>;

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("the file ends too early")?;
        self.0 = rest;
        Ok(head)
    }
    fn int(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn len(&mut self) -> Result<usize, String> {
        usize::try_from(self.int()?).map_err(|_| "a length is negative".to_string())
    }
    /// A list of things with four bytes each.
    fn fours(&mut self) -> Result<&'a [u8], String> {
        let n = self.len()?;
        self.take(n.checked_mul(4).ok_or("a length is too large")?)
    }
    fn dict(&mut self) -> Result<Dict<'a>, String> {
        let mut out = Dict::new();
        for _ in 0..self.len()? {
            let n = self.len()?;
            let key = self.take(n)?;
            let n = self.len()?;
            out.insert(key, self.take(n)?);
        }
        Ok(out)
    }
}

fn text<'a>(d: &Dict<'a>, key: &str) -> Option<&'a str> {
    std::str::from_utf8(d.get(key.as_bytes())?).ok().map(str::trim)
}

fn hidden(d: &Dict<'_>) -> bool {
    text(d, "_hidden") == Some("1")
}

/// Turns and mirrors, as rows of a matrix, and a move.
#[derive(Copy, Clone)]
struct Place {
    rows: [IVec3; 3],
    shift: IVec3,
}

impl Place {
    const NONE: Place = Place { rows: [IVec3::X, IVec3::Y, IVec3::Z], shift: IVec3::ZERO };

    fn turn(&self, v: IVec3) -> IVec3 {
        IVec3::new(self.rows[0].dot(v), self.rows[1].dot(v), self.rows[2].dot(v))
    }

    /// First `inner`, then `self`.
    fn after(&self, inner: &Place) -> Place {
        let [x, y, z] = [IVec3::X, IVec3::Y, IVec3::Z].map(|a| self.turn(inner.turn(a)));
        let row = |i: usize| IVec3::new(x[i], y[i], z[i]);
        let shift = self.turn(inner.shift).saturating_add(self.shift);
        let far = IVec3::splat(100_000);
        Place { rows: [row(0), row(1), row(2)], shift: shift.clamp(-far, far) }
    }

    fn read(d: &Dict<'_>) -> Result<Place, String> {
        let mut p = Place::NONE;
        if let Some(t) = text(d, "_t") {
            let n: Vec<i32> = t.split_whitespace().filter_map(|n| n.parse().ok()).collect();
            let &[x, y, z] = &n[..] else { return Err("a position needs three numbers".into()) };
            let far = IVec3::splat(100_000);
            p.shift = IVec3::new(x, y, z).clamp(-far, far);
        }
        if let Some(r) = text(d, "_r") {
            let bits: u8 = r.parse().map_err(|_| "a rotation is no number")?;
            let (a, b) = ((bits & 3) as usize, (bits >> 2 & 3) as usize);
            if a > 2 || b > 2 || a == b {
                return Err("a rotation is not possible".into());
            }
            let unit = |i: usize, minus: u8| {
                let mut v = IVec3::ZERO;
                v[i] = if bits & minus != 0 { -1 } else { 1 };
                v
            };
            p.rows = [unit(a, 16), unit(b, 32), unit(3 - a - b, 64)];
        }
        Ok(p)
    }
}

enum Node {
    Move { child: i32, layer: i32, hidden: bool, place: Place },
    Group(Vec<i32>),
    Shape(Option<i32>),
}

struct Object<'a> {
    size: IVec3,
    voxels: &'a [u8],
}

/// Reads a `.vox` file. All visible objects become one model.
pub fn read(file: &[u8]) -> Result<VoxModel, String> {
    let mut b = Bytes(file);
    if b.take(4) != Ok(b"VOX ") {
        return Err("this is no .vox file".into());
    }
    b.int()?; // version: 150 and 200 look the same here
    if b.take(4)? != b"MAIN" {
        return Err("the main part is missing".into());
    }
    let own = b.len()?;
    b.int()?;
    b.take(own)?;

    let mut size = None;
    let mut objects: Vec<Object<'_>> = Vec::new();
    let mut nodes: HashMap<i32, Node> = HashMap::new();
    let mut hidden_layers: Vec<i32> = Vec::new();
    let mut colors = default_palette();
    let mut glow = vec![0.0; 256];
    let mut glass = vec![false; 256];
    while !b.0.is_empty() {
        let kind = b.take(4)?;
        let own = b.len()?;
        // Only MAIN has parts inside. If another one had, they are read as if they followed.
        b.int()?;
        let mut c = Bytes(b.take(own)?);
        match kind {
            b"SIZE" => {
                let s = IVec3::new(c.int()?, c.int()?, c.int()?);
                if s.cmplt(IVec3::ONE).any() || s.cmpgt(IVec3::splat(256)).any() {
                    return Err(format!("an object has the size {s}; 1 to 256 is possible"));
                }
                size = Some(s);
            }
            b"XYZI" => {
                let size = size.take().ok_or("an object has no size")?;
                objects.push(Object { size, voxels: c.fours()? });
            }
            b"RGBA" => {
                // The first colour in the file has the number 1.
                for (i, rgba) in c.take(255 * 4)?.chunks_exact(4).enumerate() {
                    colors[i + 1] = [rgba[0], rgba[1], rgba[2]];
                }
            }
            b"nTRN" => {
                let id = c.int()?;
                let hidden = hidden(&c.dict()?);
                let (child, _reserved, layer, frames) = (c.int()?, c.int()?, c.int()?, c.int()?);
                let place = if frames > 0 { Place::read(&c.dict()?)? } else { Place::NONE };
                nodes.insert(id, Node::Move { child, layer, hidden, place });
            }
            b"nGRP" => {
                let id = c.int()?;
                c.dict()?;
                let ids = c.fours()?.chunks_exact(4);
                let ids = ids.map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                nodes.insert(id, Node::Group(ids));
            }
            b"nSHP" => {
                let id = c.int()?;
                c.dict()?;
                // More than one model means an animation: take its first picture.
                let model = if c.len()? > 0 { Some(c.int()?) } else { None };
                nodes.insert(id, Node::Shape(model));
            }
            b"LAYR" => {
                let id = c.int()?;
                if hidden(&c.dict()?) {
                    hidden_layers.push(id);
                }
            }
            b"MATL" => {
                let id = c.int()?;
                let d = c.dict()?;
                // Number 256 stands for colour 0, which nobody can see.
                if let Some(id @ 1..=255) = usize::try_from(id).ok() {
                    let number = |k: &str| text(&d, k)?.parse::<f32>().ok().filter(|v| v.is_finite());
                    match text(&d, "_type") {
                        Some("_emit") => glow[id] = number("_emit").unwrap_or(1.0).clamp(0.0, 1.0),
                        Some("_glass" | "_blend") => glass[id] = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let places = places(&nodes, &hidden_layers, objects.len())?;
    let object = |i: i32| usize::try_from(i).ok().and_then(|i| objects.get(i));
    let total: usize = places.iter().filter_map(|p| object(p.0)).map(|o| o.voxels.len() / 4).sum();
    if total > MAX_VOXELS {
        return Err(format!("the model has {total} voxels; {MAX_VOXELS} are possible"));
    }
    let mut all: HashMap<IVec3, u8> = HashMap::with_capacity(total);
    for (i, place) in places {
        let o = object(i).ok_or_else(|| format!("the object {i} has no voxels"))?;
        let pivot = o.size / 2;
        for v in o.voxels.chunks_exact(4) {
            let at = IVec3::new(v[0].into(), v[1].into(), v[2].into());
            if v[3] == 0 || at.cmpge(o.size).any() {
                continue;
            }
            // Turn the middle of the voxel around the pivot. Doubled, to stay with whole numbers.
            let middle = place.turn((at - pivot) * 2 + 1);
            let at = middle.div_euclid(IVec3::splat(2)) + place.shift;
            // In MagicaVoxel z is up. Turning (not mirroring) makes y up.
            all.insert(IVec3::new(at.x, at.z, -at.y), v[3]);
        }
    }
    let lo = all.keys().copied().reduce(IVec3::min).ok_or("there is no visible voxel in it")?;
    let hi = all.keys().copied().fold(lo, IVec3::max);
    let mut voxels: Vec<(IVec3, u8)> = all.into_iter().map(|(v, c)| (v - lo, c)).collect();
    voxels.sort_by_key(|&(v, _)| (v.y, v.z, v.x));
    Ok(VoxModel { size: hi - lo + 1, voxels, colors, glow, glass })
}

/// Walks through the tree of objects: which object stands where.
fn places(
    nodes: &HashMap<i32, Node>,
    hidden_layers: &[i32],
    objects: usize,
) -> Result<Vec<(i32, Place)>, String> {
    // Old files have no tree: each object stands on its own.
    if nodes.is_empty() {
        return Ok((0..objects.min(MAX_NODES) as i32).map(|i| (i, Place::NONE)).collect());
    }
    let mut out = Vec::new();
    let mut open = vec![(0_i32, Place::NONE, 0_u32)];
    let mut count = 0;
    while let Some((id, place, depth)) = open.pop() {
        count += 1;
        if count > MAX_NODES || depth > MAX_DEPTH {
            return Err("the tree of objects is too large or goes in a circle".into());
        }
        match nodes.get(&id) {
            Some(Node::Move { child, layer, hidden, place: own }) => {
                if !hidden && !hidden_layers.contains(layer) {
                    open.push((*child, place.after(own), depth + 1));
                }
            }
            Some(Node::Group(ids)) => {
                if ids.len() > MAX_NODES || open.len() > MAX_NODES {
                    return Err("the tree of objects is too large".into());
                }
                open.extend(ids.iter().rev().map(|&i| (i, place, depth + 1)));
            }
            Some(Node::Shape(model)) => out.extend(model.map(|m| (m, place))),
            None => return Err(format!("the object {id} is missing")),
        }
    }
    Ok(out)
}

/// The colours that MagicaVoxel uses when the file has none: a cube of 6 x 6 x 6 colours
/// without black, then ten steps each of blue, green, red and grey.
pub fn default_palette() -> Vec<[u8; 3]> {
    let six = [0xff, 0xcc, 0x99, 0x66, 0x33, 0x00];
    let mut out = vec![[0; 3]];
    for r in six {
        for g in six {
            out.extend(six.map(|b| [r, g, b]));
        }
    }
    out.truncate(216); // the last one was black
    let ten = [0xee, 0xdd, 0xbb, 0xaa, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    out.extend(ten.map(|v| [v, 0, 0]));
    out.extend(ten.map(|v| [0, v, 0]));
    out.extend(ten.map(|v| [0, 0, v]));
    out.extend(ten.map(|v| [v, v, v]));
    out
}

/// A material that a model can use: full name and colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub key: String,
    pub color: [u8; 3],
}

/// How colours become materials.
#[derive(Clone, Debug)]
pub enum Colors {
    /// Every colour becomes the most similar one of these materials.
    Nearest(Vec<Paint>),
    /// Every colour becomes a new material of the pack, called `<name>_<number>`.
    /// At most so many; similar colours are put together.
    New { most: usize },
}

/// Text files for a pack.
#[derive(Clone, Debug, PartialEq)]
pub struct PackText {
    /// For the end of `materials.toml`. Empty with [`Colors::Nearest`].
    pub materials: String,
    /// File names below `prefabs/` and their text. One, or more for models over 128 voxels.
    pub prefabs: Vec<(String, String)>,
    /// Number of boxes in all prefabs.
    pub boxes: usize,
}

/// How different two colours look. The weights follow the eye.
fn difference(a: [u8; 3], b: [u8; 3]) -> u64 {
    let d = |i: usize| u64::from(a[i].abs_diff(b[i])).pow(2);
    3 * d(0) + 6 * d(1) + 2 * d(2)
}

/// Turns a model into pack files. `name` is the name of the prefab: small letters, digits, `_`.
pub fn to_pack(model: &VoxModel, name: &str, colors: &Colors) -> Result<PackText, String> {
    let simple = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_');
    if name.is_empty() || name.len() > 32 || !name.bytes().all(simple) {
        return Err("the name must have 1 to 32 small letters, digits or _".into());
    }
    let parts = (model.size - 1) / PREFAB_EDGE + 1;
    if parts.max_element() > 2 {
        let most = PREFAB_EDGE * 2;
        return Err(format!("the model is {} voxels large; {most} is possible", model.size));
    }
    let mut uses = [0_u64; 256];
    for &(_, c) in &model.voxels {
        uses[c as usize] += 1;
    }
    let mut keys: Vec<String> = vec![String::new(); 256];
    let mut materials = String::new();
    match colors {
        Colors::Nearest(paints) => {
            for c in (1..256).filter(|&c| uses[c] > 0) {
                let best = paints.iter().min_by_key(|p| difference(p.color, model.colors[c]));
                keys[c].clone_from(&best.ok_or("there is no material to choose from")?.key);
            }
        }
        Colors::New { most } => {
            let leader = group(model, uses, (*most).clamp(1, 200));
            let mut names: BTreeMap<usize, String> = BTreeMap::new();
            for c in 1..256 {
                if let Some(l) = leader[c] {
                    let next = format!("{name}_{}", names.len() + 1);
                    keys[c].clone_from(names.entry(l).or_insert(next));
                }
            }
            for (&c, key) in &names {
                materials += &material(key, model, c);
            }
        }
    }

    // Every part has the same anchor point in the model, so all of them can be placed at the
    // same spot and fit together.
    let anchor = IVec3::new(model.size.x / 2, 0, model.size.z / 2);
    let mut prefabs = Vec::new();
    let mut boxes = 0;
    for part in cells(IVec3::ZERO, parts) {
        let list = merge(model, part * PREFAB_EDGE, &keys);
        if list.is_empty() {
            continue;
        }
        let mut file = name.to_string();
        let mut t = String::from("# Made from a .vox model. Numbers are voxels (25 cm), y is up.\n");
        if parts != IVec3::ONE {
            let _ = write!(file, "_{}{}{}", part.x, part.y, part.z);
            t += "# One of several parts. Place all of them at the same point.\n";
        }
        let _ = writeln!(t, "anchor = [{}, {}, {}]", anchor.x, anchor.y, anchor.z);
        for (min, size, key) in &list {
            let _ = write!(
                t,
                "\n[[box]]\nmin = [{}, {}, {}]\nsize = [{}, {}, {}]\nmat = \"{key}\"\n",
                min.x, min.y, min.z, size.x, size.y, size.z
            );
        }
        if t.len() > 1 << 20 {
            return Err(format!(
                "the prefab \"{file}\" would be larger than 1 MB ({} boxes); use fewer colours or \
                 a smaller model",
                list.len()
            ));
        }
        boxes += list.len();
        prefabs.push((format!("{file}.toml"), t));
    }
    Ok(PackText { materials, prefabs, boxes })
}

/// Puts similar colours together until at most `most` are left. The result names a leader for
/// every used colour. Glowing and glass colours only join their like.
fn group(model: &VoxModel, mut weight: [u64; 256], most: usize) -> Vec<Option<usize>> {
    let mut leader: Vec<Option<usize>> = (0..256).map(|c| (weight[c] > 0).then_some(c)).collect();
    let kind = |c: usize| (model.glass[c], model.glow[c] > 0.0);
    loop {
        let live: Vec<usize> = (1..256).filter(|&c| leader[c] == Some(c)).collect();
        // The cheapest pair. Rare colours go first; equal colours cost nothing.
        let mut best: Option<(u64, usize, usize)> = None;
        for (i, &a) in live.iter().enumerate() {
            for &b in live[i + 1..].iter().filter(|&&b| kind(a) == kind(b)) {
                let cost = difference(model.colors[a], model.colors[b]) * weight[a].min(weight[b]);
                if best.is_none_or(|x| cost < x.0) {
                    best = Some((cost, a, b));
                }
            }
        }
        let Some((_, a, b)) = best.filter(|x| x.0 == 0 || live.len() > most) else { return leader };
        let (keep, join) = if weight[a] >= weight[b] { (a, b) } else { (b, a) };
        weight[keep] += weight[join];
        for l in leader.iter_mut().filter(|l| **l == Some(join)) {
            *l = Some(keep);
        }
    }
}

fn material(key: &str, model: &VoxModel, c: usize) -> String {
    let [r, g, b] = model.colors[c];
    let [dr, dg, db] = [r, g, b].map(|v| (u32::from(v) * 93 / 100) as u8);
    let mut t = format!(
        "\n[[material]]\nkey = \"{key}\"\ncolor_a = \"#{r:02x}{g:02x}{b:02x}\"\n\
         color_b = \"#{dr:02x}{dg:02x}{db:02x}\"\ndensity = 1500\ntoughness = 25\nreach = 5\n"
    );
    if model.glass[c] {
        t += "see_through = true\nsound = \"glass\"\n";
    }
    if model.glow[c] > 0.0 {
        let _ = writeln!(t, "glow = {:.2}", model.glow[c]);
    }
    t
}

/// Covers the voxels of one part with boxes: few, but not always the fewest.
fn merge<'k>(model: &VoxModel, lo: IVec3, keys: &'k [String]) -> Vec<(IVec3, IVec3, &'k str)> {
    let size = (model.size - lo).min(IVec3::splat(PREFAB_EDGE));
    let at = |v: IVec3| (v.x + size.x * (v.z + size.z * v.y)) as usize;
    // Colours with the same material are the same here. 0 = empty.
    let mut names: Vec<&str> = vec![""];
    let mut number = [0_u16; 256];
    let mut grid = vec![0_u16; size.element_product() as usize];
    for &(v, c) in &model.voxels {
        let v = v - lo;
        if v.cmplt(IVec3::ZERO).any() || v.cmpge(size).any() {
            continue;
        }
        let n = &mut number[c as usize];
        if *n == 0 {
            let key = keys[c as usize].as_str();
            let i = names.iter().position(|&k| k == key).unwrap_or(names.len());
            if i == names.len() {
                names.push(key);
            }
            *n = i as u16;
        }
        grid[at(v)] = *n;
    }
    let mut out = Vec::new();
    for start in cells(IVec3::ZERO, size) {
        let m = grid[at(start)];
        if m == 0 {
            continue;
        }
        let mut len = IVec3::ONE;
        // Grow along x, then z, then y, as long as the material is the same.
        for axis in [0, 2, 1] {
            while start[axis] + len[axis] < size[axis] {
                let (mut next, mut plane) = (start, len);
                next[axis] += len[axis];
                plane[axis] = 1;
                if !cells(next, plane).all(|v| grid[at(v)] == m) {
                    break;
                }
                len[axis] += 1;
            }
        }
        for v in cells(start, len) {
            grid[at(v)] = 0;
        }
        out.push((start + lo, len, names[m as usize]));
    }
    out
}

fn cells(from: IVec3, size: IVec3) -> impl Iterator<Item = IVec3> {
    (0..size.y).flat_map(move |y| {
        (0..size.z).flat_map(move |z| (0..size.x).map(move |x| from + IVec3::new(x, y, z)))
    })
}

impl VoxModel {
    /// A picture of the model from the front, above and one side.
    pub fn picture(&self, width: u32, height: u32) -> Vec<u8> {
        let map: HashMap<IVec3, u8> = self.voxels.iter().copied().collect();
        let size = self.size.as_vec3();
        let view = crate::picture::View {
            eye: size * 0.5 + Vec3::new(0.62, 0.55, 0.9).normalize() * size.length() * 1.6,
            target: size * 0.5,
            up: Vec3::Y,
            zoom: 0.36,
        };
        let color = |v: IVec3| map.get(&v).map(|&c| self.colors[c as usize]);
        crate::picture::draw(&view, self.size, color, width, height)
    }
}
