//! Turns pack files into a [`PackSet`]: order of packs, materials, patches, then everything
//! that names a material.

use crate::read::{Bad, Fields, Read, line_of};
use crate::{
    CreatureDef, CreaturePart, ItemDef, ItemKind, PackFile, PackInfo, PackSet, PartShape,
    PrefabDef, PrefabPart, Problem, ScatterDef, shapes,
};
use std::collections::{BTreeMap, BTreeSet};
use toml::de::DeTable;
use tp_core::{Burn, Effect, Mat, MatDef, MatKind, MatTable, NEVER_BREAKS};

/// Names that the engine owns. Packs may only change how they look.
const FIXED: [&str; 6] =
    ["core:air", "core:bedrock", "core:sea", "core:water", "core:rubble", "core:heart"];
const SOUNDS: [&str; 5] = ["stone", "wood", "soft", "glass", "metal"];
const MAX_NAME: usize = 40;

pub fn load(files: &[PackFile], keep: Option<&MatTable>) -> PackSet {
    let mut l = Loader::new(keep);
    let folders = l.folders(files);
    let order = l.order(&folders);
    for &i in &order {
        l.materials(&folders[i]);
    }
    l.patch_materials();
    l.resolve_burns();
    for &i in &order {
        let pack = &folders[i];
        l.items(pack);
        l.prefabs(pack);
        l.creatures(pack);
    }
    for &i in &order {
        l.scatter(&folders[i]);
    }
    l.patch_items();
    l.patch_creatures();
    for &i in &order {
        l.set.packs.push(folders[i].info.clone());
    }
    l.set
}

/// The files of one pack folder that could be read as a pack.
struct Folder<'f> {
    info: PackInfo,
    meta_path: &'f str,
    /// File name inside the folder, for example "materials.toml" or "prefabs/oak.toml".
    files: Vec<(&'f str, &'f PackFile)>,
}

#[derive(Clone, Default)]
struct MatFields {
    kind: Option<MatKind>,
    color_a: Option<[u8; 3]>,
    color_b: Option<[u8; 3]>,
    glow: Option<f32>,
    see_through: Option<bool>,
    density: Option<f32>,
    toughness: Option<u16>,
    reach: Option<u8>,
    grip: Option<u8>,
    sound: Option<String>,
    /// Seconds, chance, name of what is left, line of that name.
    burn: Option<(f32, f32, Option<String>, u32)>,
}

impl MatFields {
    fn read(f: &Fields<'_, '_>) -> Read<MatFields> {
        let kind = match f.str("kind")? {
            None => None,
            Some("solid") => Some(MatKind::Solid),
            Some("grain") => Some(MatKind::Grain),
            Some(other) => {
                return Err(f.bad("kind", format!("\"{other}\" is not \"solid\" or \"grain\"")));
            }
        };
        let toughness = match f.str("toughness") {
            Ok(Some("never")) => Some(NEVER_BREAKS),
            Ok(None) => None,
            _ => f.int("toughness", 0, NEVER_BREAKS as i64 - 1)?.map(|n| n as u16),
        };
        let sound = match f.str("sound")? {
            Some(s) if !SOUNDS.contains(&s) => {
                return Err(f.bad("sound", format!("\"{s}\" is not one of {}", SOUNDS.join(", "))));
            }
            s => s.map(str::to_string),
        };
        let burn = match f.table("burn")? {
            None => None,
            Some(b) => {
                let seconds = b.need("seconds", b.num("seconds", 0.1, 3600.0)?)?;
                let catch = b.need("catch", b.num("catch", 0.0, 1.0)?)?;
                let leaves = b.str("leaves")?.map(str::to_string);
                let line = b.line_of_key("leaves");
                b.finish()?;
                Some((seconds, catch, leaves, line))
            }
        };
        Ok(MatFields {
            kind,
            color_a: f.color("color_a")?,
            color_b: f.color("color_b")?,
            glow: f.num("glow", 0.0, 1.0)?,
            see_through: f.bool("see_through")?,
            density: f.num("density", 1.0, 30_000.0)?,
            toughness,
            reach: f.int("reach", 0, 64)?.map(|n| n as u8),
            grip: f.int("grip", 1, 16)?.map(|n| n as u8),
            sound,
            burn,
        })
    }

    fn apply(&self, d: &mut MatDef) {
        macro_rules! set {
            ($($field:ident),*) => { $(if let Some(v) = self.$field.clone() { d.$field = v; })* };
        }
        set!(kind, color_a, color_b, glow, see_through, density, toughness, reach, grip, sound);
    }

    /// Only looks and sound, which is all that a fixed material may change.
    fn only_looks(&self) -> bool {
        self.kind.is_none()
            && self.density.is_none()
            && self.toughness.is_none()
            && self.reach.is_none()
            && self.grip.is_none()
            && self.see_through.is_none()
            && self.burn.is_none()
    }
}

#[derive(Default)]
struct ItemFields {
    name: Option<String>,
    fuse: Option<f32>,
    radius: Option<f32>,
    power: Option<f32>,
    sets_fire: Option<bool>,
    puts_out_fire: Option<bool>,
    convert: Option<Vec<(Mat, Mat)>>,
}

impl ItemFields {
    fn apply(&self, d: &mut ItemDef) {
        if let Some(v) = &self.name {
            d.name = v.clone();
        }
        if let Some(v) = self.fuse {
            d.fuse = v;
        }
        let e = &mut d.effect;
        macro_rules! set {
            ($($field:ident),*) => { $(if let Some(v) = self.$field.clone() { e.$field = v; })* };
        }
        set!(radius, power, sets_fire, puts_out_fire, convert);
    }
}

#[derive(Default)]
struct CreatureFields {
    name: Option<String>,
    numbers: [Option<f32>; 11],
}

/// Key, lowest and highest value of every number of a creature.
const CREATURE_NUMBERS: [(&str, f32, f32); 11] = [
    ("width", 0.2, 6.0),
    ("height", 0.2, 6.0),
    ("mass", 1.0, 100_000.0),
    ("walk_speed", 0.0, 20.0),
    ("charge_speed", 0.0, 30.0),
    ("charge_seconds", 0.0, 60.0),
    ("curl_seconds", 0.0, 60.0),
    ("dizzy_seconds", 0.0, 60.0),
    ("alert_radius", 0.0, 100.0),
    ("ram_radius_voxels", 0.0, 8.0),
    ("ram_power", 0.0, 65_535.0),
];

impl CreatureFields {
    fn read(f: &Fields<'_, '_>) -> Read<CreatureFields> {
        let mut out = CreatureFields { name: f.str("name")?.map(str::to_string), ..Default::default() };
        for (i, (key, lo, hi)) in CREATURE_NUMBERS.into_iter().enumerate() {
            out.numbers[i] = f.num(key, lo, hi)?;
        }
        Ok(out)
    }

    fn apply(&self, d: &mut CreatureDef) {
        if let Some(v) = &self.name {
            d.name = v.clone();
        }
        let targets = [
            &mut d.width,
            &mut d.height,
            &mut d.mass,
            &mut d.walk_speed,
            &mut d.charge_speed,
            &mut d.charge_seconds,
            &mut d.curl_seconds,
            &mut d.dizzy_seconds,
            &mut d.alert_radius,
            &mut d.ram_radius_voxels,
            &mut d.ram_power,
        ];
        for (target, value) in targets.into_iter().zip(self.numbers) {
            if let Some(v) = value {
                *target = v;
            }
        }
    }
}

/// A change to an entry of another pack, applied after all entries exist.
struct Patch<T> {
    file: String,
    line: u32,
    pack: String,
    target: String,
    fields: T,
}

struct Loader {
    set: PackSet,
    mat_patches: Vec<Patch<MatFields>>,
    item_patches: Vec<Patch<ItemFields>>,
    creature_patches: Vec<Patch<CreatureFields>>,
    /// Burn rules whose `leaves` name can only be resolved when all materials exist.
    burns: Vec<(Mat, (f32, f32, Option<String>, u32), String, String)>,
    defined: BTreeSet<String>,
}

fn full_name(pack: &str, name: &str) -> String {
    if name.contains(':') { name.to_string() } else { format!("{pack}:{name}") }
}

fn simple_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The full name of a new entry. A pack can only define names of its own.
fn own_name(f: &Fields<'_, '_>, key: &str, pack: &str) -> Read<String> {
    let name = f.need(key, f.str(key)?)?;
    let short = name.strip_prefix(pack).and_then(|r| r.strip_prefix(':')).unwrap_or(name);
    if !simple_name(short) {
        return Err(f.bad(
            key,
            format!("\"{name}\" is not a name of this pack (small letters, digits and _)"),
        ));
    }
    Ok(format!("{pack}:{short}"))
}

impl Loader {
    fn new(keep: Option<&MatTable>) -> Loader {
        let mut mats = keep.cloned().unwrap_or_default();
        // A reload starts the fixed materials from their own looks again.
        for (_, def) in MatTable::new().iter() {
            mats.add(def.clone());
        }
        Loader {
            set: PackSet { mats, ..PackSet::default() },
            mat_patches: Vec::new(),
            item_patches: Vec::new(),
            creature_patches: Vec::new(),
            burns: Vec::new(),
            defined: BTreeSet::new(),
        }
    }

    fn report(&mut self, file: &str, line: u32, reason: impl Into<String>) {
        self.set.problems.push(Problem { file: file.to_string(), line, reason: reason.into() });
    }

    fn bad(&mut self, file: &str, bad: Bad) {
        self.report(file, bad.line, bad.reason);
    }

    /// Parses one file and hands its top table to `read`. A syntax mistake skips the file.
    fn file(&mut self, file: &PackFile, read: impl FnOnce(&mut Loader, &Fields<'_, '_>)) {
        let text = file.text.strip_prefix('\u{feff}').unwrap_or(&file.text);
        match DeTable::parse(text) {
            Ok(table) => {
                let top = Fields::new(text, 1, table.get_ref());
                read(self, &top);
                if let Err(bad) = top.finish() {
                    self.bad(&file.path, bad);
                }
            }
            Err(e) => {
                let line = e.span().map_or(0, |s| line_of(text, s.start));
                self.report(&file.path, line, format!("not valid TOML: {}", e.message()));
            }
        }
    }

    /// Calls `read` for every `[[key]]` entry; a failing entry is reported and skipped.
    fn each(
        &mut self,
        path: &str,
        top: &Fields<'_, '_>,
        key: &str,
        mut read: impl FnMut(&mut Loader, &Fields<'_, '_>) -> Read<()>,
    ) {
        match top.tables(key) {
            Ok(entries) => {
                for (_, entry) in entries {
                    if let Err(bad) = read(self, &entry) {
                        self.bad(path, bad);
                    }
                }
            }
            Err(bad) => self.bad(path, bad),
        }
    }

    // ---- which packs, and in which order ----

    fn folders<'f>(&mut self, files: &'f [PackFile]) -> Vec<Folder<'f>> {
        let mut by_folder: BTreeMap<&str, Vec<(&str, &PackFile)>> = BTreeMap::new();
        for file in files {
            match file.path.split_once('/') {
                Some((folder, name)) => by_folder.entry(folder).or_default().push((name, file)),
                None => self.report(&file.path, 0, "a pack file must be inside a pack folder"),
            }
        }
        let mut out: Vec<Folder<'f>> = Vec::new();
        for (folder, mut files) in by_folder {
            files.sort_by_key(|f| f.0);
            let Some(&(_, meta)) = files.iter().find(|f| f.0 == "pack.toml") else {
                self.report(&format!("{folder}/pack.toml"), 0, "pack.toml is missing");
                continue;
            };
            for &(name, file) in &files {
                let known = matches!(
                    name,
                    "pack.toml" | "materials.toml" | "items.toml" | "world.toml"
                ) || ["prefabs/", "creatures/"].iter().any(|d| {
                    name.strip_prefix(d).is_some_and(|n| !n.contains('/'))
                });
                if !known {
                    self.report(&file.path, 0, "this file name is not part of a pack");
                }
            }
            let mut info = None;
            let mut lines = 1;
            self.file(meta, |l, top| match read_info(top) {
                Ok((i, game_line, game)) => {
                    let ours = env!("CARGO_PKG_VERSION");
                    if game.as_deref().is_some_and(|g| !ours.starts_with(&format!("{g}."))) {
                        let g = game.unwrap_or_default();
                        l.report(&meta.path, game_line, format!("made for game {g}, this is {ours}"));
                    }
                    info = Some(i);
                    lines = top.line_of_key("id");
                }
                Err(bad) => l.bad(&meta.path, bad),
            });
            let Some(info) = info else { continue };
            if out.iter().any(|p| p.info.id == info.id) {
                let reason = format!("there is already a pack with the id \"{}\"", info.id);
                self.report(&meta.path, lines, reason);
                continue;
            }
            out.push(Folder { info, meta_path: &meta.path, files });
        }
        out
    }

    /// Packs load after the packs they need, then by name.
    fn order(&mut self, folders: &[Folder<'_>]) -> Vec<usize> {
        let mut order: Vec<usize> = Vec::new();
        let mut done: BTreeSet<&str> = BTreeSet::new();
        loop {
            let next = (0..folders.len())
                .filter(|&i| !done.contains(folders[i].info.id.as_str()))
                .filter(|&i| folders[i].info.needs.iter().all(|n| done.contains(n.as_str())))
                .min_by_key(|&i| &folders[i].info.id);
            let Some(i) = next else { break };
            done.insert(&folders[i].info.id);
            order.push(i);
        }
        for f in folders {
            if done.contains(f.info.id.as_str()) {
                continue;
            }
            let missing: Vec<&str> = f
                .info
                .needs
                .iter()
                .map(String::as_str)
                .filter(|n| !done.contains(n))
                .collect();
            let reason = format!(
                "needs {}, which is missing or waits for this pack; the pack is not loaded",
                missing.join(", ")
            );
            self.report(f.meta_path, 0, reason);
        }
        order
    }

    // ---- materials ----

    fn materials(&mut self, pack: &Folder<'_>) {
        let id = pack.info.id.clone();
        let Some(&(_, file)) = pack.files.iter().find(|f| f.0 == "materials.toml") else { return };
        self.file(file, |l, top| {
            l.each(&file.path, top, "material", |l, f| {
                let key = own_name(f, "key", &id)?;
                let fields = MatFields::read(f)?;
                f.finish()?;
                if FIXED.contains(&key.as_str()) {
                    return Err(f.bad("key", format!("{key} is fixed; change its looks with [[patch]]")));
                }
                if !l.defined.insert(key.clone()) {
                    return Err(f.bad("key", format!("{key} is defined twice")));
                }
                f.need("color_a", fields.color_a)?;
                f.need("density", fields.density)?;
                f.need("toughness", fields.toughness)?;
                f.need("reach", fields.reach)?;
                let mut def = MatDef::plain(&key);
                def.color_b = fields.color_a.unwrap_or(def.color_a);
                fields.apply(&mut def);
                let Some(m) = l.set.mats.add(def) else {
                    return Err(f.bad("key", "there is no room: 256 materials at most"));
                };
                if let Some(burn) = fields.burn {
                    l.burns.push((m, burn, file.path.clone(), id.clone()));
                }
                Ok(())
            });
            l.each(&file.path, top, "patch", |l, f| {
                let target = full_name(&id, f.need("target", f.str("target")?)?);
                let fields = MatFields::read(f)?;
                f.finish()?;
                let line = f.line_of_key("target");
                let (file, pack) = (file.path.clone(), id.clone());
                l.mat_patches.push(Patch { file, line, pack, target, fields });
                Ok(())
            });
        });
    }

    fn patch_materials(&mut self) {
        for p in std::mem::take(&mut self.mat_patches) {
            let Some(m) = self.set.mats.find(&p.target) else {
                self.report(&p.file, p.line, format!("patch: there is no material \"{}\"", p.target));
                continue;
            };
            if FIXED.contains(&p.target.as_str()) && (!p.fields.only_looks() || m.is_air()) {
                let reason = format!("patch: only colours, glow and sound of {} can change", p.target);
                self.report(&p.file, p.line, reason);
                continue;
            }
            let mut def = self.set.mats.get(m).clone();
            p.fields.apply(&mut def);
            self.set.mats.add(def);
            if let Some(burn) = p.fields.burn {
                self.burns.push((m, burn, p.file, p.pack));
            }
        }
    }

    fn resolve_burns(&mut self) {
        for (m, (seconds, catch, leaves, line), file, pack) in std::mem::take(&mut self.burns) {
            let leaves = match leaves {
                None => Mat::AIR,
                Some(name) => {
                    let full = full_name(&pack, &name);
                    self.set.mats.find(&full).unwrap_or_else(|| {
                        let reason = format!("leaves: there is no material \"{full}\"; it burns to nothing");
                        self.report(&file, line, reason);
                        Mat::AIR
                    })
                }
            };
            let mut def = self.set.mats.get(m).clone();
            def.burn = Some(Burn { seconds, catch, leaves });
            self.set.mats.add(def);
        }
    }

    /// A material named in key `key` of a table of pack `pack`.
    fn mat(&self, f: &Fields<'_, '_>, key: &str, pack: &str) -> Read<Mat> {
        let name = f.need(key, f.str(key)?)?;
        self.mat_named(f, key, pack, name)
    }

    fn mat_named(&self, f: &Fields<'_, '_>, key: &str, pack: &str, name: &str) -> Read<Mat> {
        let full = full_name(pack, name);
        self.set
            .mats
            .find(&full)
            .ok_or_else(|| f.bad(key, format!("there is no material \"{full}\"")))
    }

    // ---- items ----

    fn items(&mut self, pack: &Folder<'_>) {
        let id = pack.info.id.clone();
        let Some(&(_, file)) = pack.files.iter().find(|f| f.0 == "items.toml") else { return };
        self.file(file, |l, top| {
            l.each(&file.path, top, "item", |l, f| {
                let key = own_name(f, "key", &id)?;
                let kind = match f.need("kind", f.str("kind")?)? {
                    "thrown" => ItemKind::Thrown,
                    other => return Err(f.bad("kind", format!("\"{other}\" is not \"thrown\""))),
                };
                let fields = l.item_fields(f, &id)?;
                f.finish()?;
                f.need("fuse", fields.fuse)?;
                f.need("effect", fields.radius)?;
                if l.set.item(&key).is_some() {
                    return Err(f.bad("key", format!("{key} is defined twice")));
                }
                let name = fields.name.clone().unwrap_or_else(|| key.clone());
                let mut def = ItemDef { key, name, kind, fuse: 0.0, effect: Effect::default() };
                fields.apply(&mut def);
                l.set.items.push(def);
                Ok(())
            });
            l.each(&file.path, top, "patch", |l, f| {
                let target = full_name(&id, f.need("target", f.str("target")?)?);
                let fields = l.item_fields(f, &id)?;
                f.finish()?;
                let line = f.line_of_key("target");
                let (file, pack) = (file.path.clone(), id.clone());
                l.item_patches.push(Patch { file, line, pack, target, fields });
                Ok(())
            });
        });
    }

    fn item_fields(&self, f: &Fields<'_, '_>, pack: &str) -> Read<ItemFields> {
        let mut out = ItemFields {
            name: f.str("name")?.map(str::to_string),
            fuse: f.num("fuse", 0.05, 60.0)?,
            ..Default::default()
        };
        let Some(e) = f.table("effect")? else { return Ok(out) };
        if let Some(shape) = e.str("shape")?
            && shape != "ball"
        {
            return Err(e.bad("shape", format!("\"{shape}\" is not \"ball\"")));
        }
        out.radius = e.num("radius", 0.0, 16.0)?;
        out.power = e.num("power", 0.0, 65_535.0)?;
        out.sets_fire = e.bool("sets_fire")?;
        out.puts_out_fire = e.bool("puts_out_fire")?;
        let pairs = e.tables("convert")?;
        if !pairs.is_empty() {
            let mut convert = Vec::new();
            for (_, c) in pairs {
                convert.push((self.mat(&c, "from", pack)?, self.mat(&c, "to", pack)?));
                c.finish()?;
            }
            out.convert = Some(convert);
        }
        e.finish()?;
        Ok(out)
    }

    fn patch_items(&mut self) {
        for p in std::mem::take(&mut self.item_patches) {
            match self.set.items.iter_mut().find(|i| i.key == p.target) {
                Some(item) => p.fields.apply(item),
                None => {
                    let reason = format!("patch: there is no item \"{}\"", p.target);
                    self.report(&p.file, p.line, reason);
                }
            }
        }
    }

    // ---- shapes ----

    /// The boxes, balls, cylinders and cones of a table, in the order of the file.
    fn parts(&self, f: &Fields<'_, '_>, pack: &str) -> Read<Vec<PrefabPart>> {
        let mut out: Vec<(usize, PrefabPart)> = Vec::new();
        for shape in ["box", "ball", "cylinder", "cone"] {
            for (at, s) in f.tables(shape)? {
                let center = |s: &Fields<'_, '_>| -> Read<glam::Vec3> {
                    s.need("center", s.vec3("center", -256.0, 256.0)?)
                };
                let radius = |s: &Fields<'_, '_>| -> Read<f32> {
                    s.need("radius", s.num("radius", 0.1, 64.0)?)
                };
                let part = match shape {
                    "box" => PartShape::Box {
                        min: s.need("min", s.ivec3("min", -256, 256)?)?,
                        size: s.need("size", s.ivec3("size", 1, 128)?)?,
                    },
                    "ball" => PartShape::Ball { center: center(&s)?, radius: radius(&s)? },
                    _ => {
                        let base = center(&s)?;
                        let radius = radius(&s)?;
                        let height = s.need("height", s.num("height", 0.1, 128.0)?)?;
                        if shape == "cone" {
                            PartShape::Cone { base, radius, height }
                        } else {
                            PartShape::Cylinder { base, radius, height }
                        }
                    }
                };
                let mat = self.mat(&s, "mat", pack)?;
                let only_empty = s.bool("only_empty")?.unwrap_or(false);
                s.finish()?;
                out.push((at, PrefabPart { shape: part, mat, only_empty }));
            }
        }
        out.sort_by_key(|p| p.0);
        let parts: Vec<PrefabPart> = out.into_iter().map(|p| p.1).collect();
        let bad = |reason: &str| Bad { line: f.line, reason: reason.to_string() };
        match shapes::bounds_all(&parts) {
            None => Err(bad("there is no box, ball, cylinder or cone that adds voxels")),
            Some((lo, hi)) if (hi - lo).max_element() > shapes::MAX_EDGE => {
                Err(bad("the shape is longer than 128 voxels"))
            }
            Some(_) => Ok(parts),
        }
    }

    fn prefabs(&mut self, pack: &Folder<'_>) {
        let id = pack.info.id.clone();
        for &(name, file) in &pack.files {
            let Some(stem) = name.strip_prefix("prefabs/").and_then(|n| n.strip_suffix(".toml"))
            else {
                continue;
            };
            if !simple_name(stem) {
                self.report(&file.path, 0, "the file name must use small letters, digits and _");
                continue;
            }
            let mut def = None;
            let mut failed = false;
            self.file(file, |l, top| {
                let read = || -> Read<PrefabDef> {
                    let anchor = top.ivec3("anchor", -256, 256)?.unwrap_or_default();
                    let parts = l.parts(top, &id)?;
                    Ok(PrefabDef { key: format!("{id}:{stem}"), anchor, parts })
                };
                match read() {
                    Ok(d) => def = Some(d),
                    Err(bad) => {
                        l.bad(&file.path, bad);
                        failed = true;
                    }
                }
            });
            if !failed && let Some(d) = def {
                self.set.prefabs.push(d);
            }
        }
    }

    fn scatter(&mut self, pack: &Folder<'_>) {
        let id = pack.info.id.clone();
        let Some(&(_, file)) = pack.files.iter().find(|f| f.0 == "world.toml") else { return };
        self.file(file, |l, top| {
            l.each(&file.path, top, "scatter", |l, f| {
                let prefab = full_name(&id, f.need("prefab", f.str("prefab")?)?);
                if l.set.prefab(&prefab).is_none() {
                    return Err(f.bad("prefab", format!("there is no prefab \"{prefab}\"")));
                }
                let per_hectare = f.need("per_hectare", f.num("per_hectare", 0.0, 2000.0)?)?;
                let ground = match f.strings("ground")? {
                    None => vec![l.mat_named(f, "ground", "core", "grass")?],
                    Some(names) => names
                        .into_iter()
                        .map(|n| l.mat_named(f, "ground", &id, n))
                        .collect::<Read<_>>()?,
                };
                let def = ScatterDef {
                    prefab,
                    per_hectare,
                    ground,
                    min_height: f.num("min_height", 0.0, 1000.0)?.unwrap_or(0.0),
                    max_height: f.num("max_height", 0.0, 1000.0)?.unwrap_or(1000.0),
                    min_gap: f.num("min_gap", 0.25, 100.0)?.unwrap_or(2.0),
                };
                f.finish()?;
                l.set.scatter.push(def);
                Ok(())
            });
        });
    }

    // ---- creatures ----

    fn creature(&self, f: &Fields<'_, '_>, pack: &str) -> Read<CreatureDef> {
        let key = own_name(f, "key", pack)?;
        let fields = CreatureFields::read(f)?;
        for (i, (name, ..)) in CREATURE_NUMBERS.into_iter().enumerate() {
            f.need(name, fields.numbers[i])?;
        }
        let voxel_m = f.need("voxel_m", f.num("voxel_m", 0.01, 0.25)?)?;
        let mut parts: Vec<CreaturePart> = Vec::new();
        for (_, p) in f.tables("part")? {
            let name = p.need("name", p.str("name")?)?.to_string();
            let joint = p.need("joint", p.vec3("joint", -256.0, 256.0)?)?;
            let shapes_of_part = self.parts(&p, pack)?;
            p.finish()?;
            if parts.iter().any(|o| o.name == name) {
                return Err(p.bad("name", format!("the part \"{name}\" is there twice")));
            }
            let (grid, lo) = shapes::build(&shapes_of_part);
            let pivot = (joint - lo.as_vec3()) * voxel_m;
            parts.push(CreaturePart { name, grid, joint: joint * voxel_m, pivot });
        }
        f.finish()?;
        if parts.is_empty() || parts.len() > 16 {
            return Err(f.bad("part", "a creature needs 1 to 16 [[part]] entries"));
        }
        let mut def = CreatureDef {
            name: key.clone(),
            key,
            voxel_m,
            parts,
            width: 0.0,
            height: 0.0,
            mass: 0.0,
            walk_speed: 0.0,
            charge_speed: 0.0,
            charge_seconds: 0.0,
            curl_seconds: 0.0,
            dizzy_seconds: 0.0,
            alert_radius: 0.0,
            ram_radius_voxels: 0.0,
            ram_power: 0.0,
        };
        fields.apply(&mut def);
        Ok(def)
    }

    fn creatures(&mut self, pack: &Folder<'_>) {
        let id = pack.info.id.clone();
        for &(name, file) in &pack.files {
            if !name.starts_with("creatures/") {
                continue;
            }
            self.file(file, |l, top| {
                // A file holds either one new creature or [[patch]] entries.
                if top.line_of_key("key") != top.line || top.str("key").is_ok_and(|k| k.is_some()) {
                    match l.creature(top, &id) {
                        Ok(def) if l.set.creature(&def.key).is_some() => {
                            let bad = top.bad("key", format!("{} is defined twice", def.key));
                            l.bad(&file.path, bad);
                        }
                        Ok(def) => l.set.creatures.push(def),
                        Err(bad) => {
                            l.bad(&file.path, bad);
                            // One mistake, one message: the rest of the file is not checked.
                            top.ignore_rest();
                        }
                    }
                }
                l.each(&file.path, top, "patch", |l, f| {
                    let target = full_name(&id, f.need("target", f.str("target")?)?);
                    let fields = CreatureFields::read(f)?;
                    f.finish()?;
                    let line = f.line_of_key("target");
                    let (file, pack) = (file.path.clone(), id.clone());
                    l.creature_patches.push(Patch { file, line, pack, target, fields });
                    Ok(())
                });
            });
        }
    }

    fn patch_creatures(&mut self) {
        for p in std::mem::take(&mut self.creature_patches) {
            match self.set.creatures.iter_mut().find(|c| c.key == p.target) {
                Some(c) => p.fields.apply(c),
                None => {
                    let reason =
                        format!("patch: there is no creature \"{}\" (pack {})", p.target, p.pack);
                    self.report(&p.file, p.line, reason);
                }
            }
        }
    }
}

fn read_info(top: &Fields<'_, '_>) -> Read<(PackInfo, u32, Option<String>)> {
    let id = top.need("id", top.str("id")?)?;
    if !simple_name(id) {
        return Err(top.bad("id", format!("\"{id}\" may only use small letters, digits and _")));
    }
    let info = PackInfo {
        id: id.to_string(),
        name: top.str("name")?.unwrap_or(id).to_string(),
        version: top.str("version")?.unwrap_or("0.0.0").to_string(),
        needs: top.strings("needs")?.unwrap_or_default().into_iter().map(str::to_string).collect(),
    };
    let game = top.str("game")?.map(str::to_string);
    Ok((info, top.line_of_key("game"), game))
}
