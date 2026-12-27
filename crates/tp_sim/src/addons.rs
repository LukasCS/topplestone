//! The parts of the packs that `tp_data` does not read: the adventure rules and their
//! creatures, the contraptions with their stamps, and the scripts of the mods.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use tp_adventure::beasts::Body;
use tp_adventure::defs::Rules;
use tp_adventure::pack::PackText;
use tp_contraption::{Parts, Stamp};
use tp_data::{PackFile, PackSet, Problem};

/// The script of one mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptBytes {
    pub pack: String,
    pub name: String,
    pub wasm: Arc<[u8]>,
}

#[derive(Clone)]
pub struct Addons {
    pub rules: Arc<Rules>,
    /// Voxels of the adventure creatures, for the fights.
    pub bodies: Arc<BTreeMap<String, Body>>,
    /// The same creatures for drawing, with a material table of their own.
    pub models: Arc<PackSet>,
    pub parts: Parts,
    /// Buildings that can be put down whole: "contraptions:windmill".
    pub stamps: Vec<(String, Stamp)>,
    pub scripts: Vec<ScriptBytes>,
    /// Mistakes in all these files.
    pub problems: Vec<Problem>,
}

macro_rules! machine_files {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("contraptions/machines/", $name),
            include_str!(concat!("../../../packs/contraptions/machines/", $name)),
        )),*]
    };
}

const MACHINES: &[(&str, &str)] = machine_files![
    "parts.machine",
    "cart.machine",
    "crane.machine",
    "gate.machine",
    "mine_cart.machine",
    "windmill.machine",
    "wrecking_ball.machine",
];
const EXAMPLE_SCRIPT: &[u8] = include_bytes!("../../../packs/scripted_example/script.wasm");

type Life = (Arc<Rules>, Arc<BTreeMap<String, Body>>, Arc<PackSet>, Vec<Problem>);

fn life(files: &[PackText], core: &[PackFile]) -> Life {
    let rules = tp_adventure::pack::load(files);
    let (models, bodies, mut problems) = tp_adventure::joined::load_bodies(core, files);
    let trouble = |t: &tp_adventure::pack::Trouble| Problem {
        file: t.file.clone(),
        line: t.line,
        reason: t.reason.clone(),
    };
    problems.extend(rules.troubles.iter().map(trouble));
    (Arc::new(rules), Arc::new(bodies), Arc::new(models), problems)
}

/// The files whose materials the creatures are made of.
fn core_files() -> Vec<PackFile> {
    PackSet::builtin_files().into_iter().filter(|f| f.path.starts_with("core/")).collect()
}

impl Addons {
    /// What is compiled into the program.
    pub fn builtin(packs: &PackSet) -> Addons {
        static LIFE: OnceLock<Life> = OnceLock::new();
        let l = LIFE.get_or_init(|| life(&tp_adventure::pack::builtin_files(), &core_files()));
        let machines: Vec<(String, String)> =
            MACHINES.iter().map(|&(p, t)| (p.to_string(), t.to_string())).collect();
        let example = ScriptBytes {
            pack: "scripted_example".into(),
            name: "Scripted example".into(),
            wasm: EXAMPLE_SCRIPT.into(),
        };
        // A script only runs when the rest of its pack is there.
        let scripts = packs.packs.iter().filter(|p| p.id == example.pack).map(|p| ScriptBytes {
            name: p.name.clone(),
            ..example.clone()
        });
        Addons::join(packs, l.clone(), &machines, scripts.collect())
    }

    /// Everything from the pack folders on the disk. A mistake in a file leaves out that entry.
    pub fn read_dir(dir: &std::path::Path, packs: &PackSet) -> Addons {
        let (texts, troubles) = tp_adventure::pack::read_dir(dir);
        let mut l = if texts.is_empty() {
            life(&tp_adventure::pack::builtin_files(), &core_files())
        } else {
            life(&texts, &core_files())
        };
        l.3.extend(troubles.into_iter().map(|t| Problem { file: t.file, line: t.line, reason: t.reason }));
        let mut machines = Vec::new();
        for p in &packs.packs {
            // The folder usually has the name of the pack.
            let folder = dir.join(&p.id).join("machines");
            for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.ends_with(".machine") {
                    match std::fs::read_to_string(f.path()) {
                        Ok(text) => machines.push((format!("{}/machines/{name}", p.id), text)),
                        Err(e) => l.3.push(Problem { file: name, line: 0, reason: e.to_string() }),
                    }
                }
            }
        }
        machines.sort();
        let scripts = tp_script::files::find(dir).into_iter().filter_map(|s| {
            let wasm = std::fs::read(&s.path).ok()?;
            packs.packs.iter().any(|p| p.id == s.pack).then(|| ScriptBytes {
                pack: s.pack,
                name: s.name,
                wasm: wasm.into(),
            })
        });
        let scripts = scripts.collect();
        Addons::join(packs, l, &machines, scripts)
    }

    fn join(packs: &PackSet, l: Life, machines: &[(String, String)], scripts: Vec<ScriptBytes>) -> Addons {
        let (rules, bodies, models, mut problems) = l;
        let mut parts = Parts::default();
        // `x.machine` belongs to the prefab `x` of the same pack. Without one it lists parts.
        let prefab = |path: &str| {
            let (pack, file) = path.split_once("/machines/")?;
            packs.prefab(&format!("{pack}:{}", file.strip_suffix(".machine")?))
        };
        let into = |p: tp_contraption::Problem| Problem { file: p.file, line: p.line, reason: p.reason };
        for (path, text) in machines.iter().filter(|m| prefab(&m.0).is_none()) {
            let pack = path.split('/').next().unwrap_or("core");
            problems.extend(parts.read(pack, path, text, &packs.mats).into_iter().map(into));
        }
        let mut stamps = Vec::new();
        for (path, text) in machines {
            if let Some(def) = prefab(path) {
                let (stamp, bad) = Stamp::read(def, Some((path, text)), &parts);
                problems.extend(bad.into_iter().map(into));
                stamps.push((def.key.clone(), stamp));
            }
        }
        Addons { rules, bodies, models, parts, stamps, scripts, problems }
    }

    pub fn stamp(&self, key: &str) -> Option<&Stamp> {
        self.stamps.iter().find(|s| s.0 == key).map(|s| &s.1)
    }
}
