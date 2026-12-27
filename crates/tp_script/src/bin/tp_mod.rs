//! A tool for people who make mods. It works without the game. `docs/MODDING.md` explains it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use tp_script::practice::{Ground, Practice, read_mats};
use tp_script::vox::{self, Colors, Paint};
use tp_script::{Event, Limits, ModAction, ScriptHost, ScriptState, ScriptWorld, VOXEL_M, files, picture};

const HELP: &str = "\
tp_mod new <folder>                 makes a new pack with a small script
tp_mod try <pack folder>            runs the script in a small practice world
    --round                         a small planet instead of flat ground
    --seconds <n>                   how long, 1 to 600 (default 20)
    --use <x> <y> <z>               presses \"use\" at this place at half time
    --picture <file.png>            draws the practice world at the end
tp_mod vox <model.vox> <pack folder>  turns a MagicaVoxel model into a prefab of the pack
    --name <name>                   name of the prefab (default: the file name)
    --colors <n>                    makes up to n new materials (default 16)
    --core                          uses the materials of the base game instead
    --picture <file.png>            draws the model";

const PACK_TOML: &str = "id = \"ID\"\nname = \"ID\"\nversion = \"1.0.0\"\ngame = \"0.1\"\nneeds = [\"core\"]\n";
const FIRST_SCRIPT: &str = r#"//! My first mod: grass around the player turns into flowers of wool while he walks.

mod topplestone;
use topplestone::*;

#[derive(Default)]
struct MyMod {
    ticks: u32,
}

start_mod!(MyMod);

impl Mod for MyMod {
    fn on_start(&mut self, _fresh: bool) {
        show_text("My mod is running.");
    }

    fn on_tick(&mut self, _dt: f32, _age: f64) {
        self.ticks += 1;
        // Once per second.
        if self.ticks % 20 == 0 {
            if let Some(p) = player() {
                convert_ball(p.feet, 1.0, mat("core:grass"), mat("core:wool_yellow"));
            }
        }
    }
}
"#;
// The same files as in the example mod.
const KIT: &str = include_str!("../../../../packs/scripted_example/script/topplestone.rs");
const BUILD_PS1: &str = include_str!("../../../../packs/scripted_example/script/build.ps1");
const BUILD_SH: &str = include_str!("../../../../packs/scripted_example/script/build.sh");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args = Args(args);
    let command = if args.0.is_empty() { String::new() } else { args.0.remove(0) };
    let result = match command.as_str() {
        "new" => new(&mut args),
        "try" => try_script(&mut args),
        "vox" => import(&mut args),
        _ => Err(HELP.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

struct Args(Vec<String>);

impl Args {
    fn flag(&mut self, name: &str) -> bool {
        let at = self.0.iter().position(|a| a == name);
        at.map(|i| self.0.remove(i)).is_some()
    }
    fn values<const N: usize>(&mut self, name: &str) -> Result<Option<[String; N]>, String> {
        let Some(i) = self.0.iter().position(|a| a == name) else { return Ok(None) };
        if self.0.len() <= i + N {
            return Err(format!("{name} needs {N} value(s)"));
        }
        let all: Vec<String> = self.0.drain(i..=i + N).skip(1).collect();
        Ok(all.try_into().ok())
    }
    fn number(&mut self, name: &str, low: u32, high: u32, normal: u32) -> Result<u32, String> {
        let Some([v]) = self.values(name)? else { return Ok(normal) };
        let v = v.parse().ok().filter(|n| (low..=high).contains(n));
        v.ok_or_else(|| format!("{name} must be a number from {low} to {high}"))
    }
    /// The rest: exactly so many words.
    fn rest<const N: usize>(&mut self) -> Result<[String; N], String> {
        std::mem::take(&mut self.0).try_into().map_err(|_| HELP.to_string())
    }
}

fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn new(args: &mut Args) -> Result<(), String> {
    let [folder] = args.rest()?;
    let folder = PathBuf::from(folder);
    let id = folder.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let simple = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_');
    if id.is_empty() || id.len() > 32 || !id.bytes().all(simple) {
        return Err("the name of the folder must have 1 to 32 small letters, digits or _".into());
    }
    if folder.exists() {
        return Err(format!("{} exists already; nothing was changed", folder.display()));
    }
    write(&folder.join("pack.toml"), PACK_TOML.replace("ID", &id))?;
    let script = folder.join("script");
    write(&script.join("script.rs"), FIRST_SCRIPT)?;
    write(&script.join("topplestone.rs"), KIT)?;
    write(&script.join("build.ps1"), BUILD_PS1)?;
    write(&script.join("build.sh"), BUILD_SH)?;
    println!("made {}\nnext: change script/script.rs, then start script/build.ps1 or build.sh", folder.display());
    Ok(())
}

/// The id of a pack folder, and the folders whose materials it can use.
fn pack(folder: &Path) -> Result<(files::Meta, Vec<PathBuf>), String> {
    let meta = files::meta(folder)
        .ok_or_else(|| format!("{} is no pack: pack.toml is missing or wrong", folder.display()))?;
    let packs = std::path::absolute(folder).ok().and_then(|f| f.parent().map(Path::to_path_buf));
    let mut out: Vec<PathBuf> = Vec::new();
    // The base game lies next to the pack, or below the folder where the tool was started.
    let near = packs.map(|p| p.join("core")).into_iter().chain([PathBuf::from("packs/core")]);
    out.extend(near.filter(|p| p.join("materials.toml").is_file()).take(1));
    if meta.id != "core" {
        out.push(folder.to_path_buf());
    }
    Ok((meta, out))
}

fn mats(folders: &[PathBuf]) -> Vec<tp_script::practice::PracticeMat> {
    read_mats(&folders.iter().map(PathBuf::as_path).collect::<Vec<_>>())
}

fn items(folder: &Path, id: &str) -> Vec<String> {
    let text = std::fs::read_to_string(folder.join("items.toml")).unwrap_or_default();
    let table: toml::Table = toml::from_str(&text).unwrap_or_default();
    let list = table.get("item").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    list.iter()
        .filter_map(|i| i.get("key")?.as_str())
        .map(|k| if k.contains(':') { k.into() } else { format!("{id}:{k}") })
        .collect()
}

fn try_script(args: &mut Args) -> Result<(), String> {
    let round = args.flag("--round");
    let ticks = args.number("--seconds", 1, 600, 20)? * 20;
    let shot = args.values::<1>("--picture")?;
    let press = args.values::<3>("--use")?;
    let [folder] = args.rest()?;
    let folder = PathBuf::from(folder);
    let (meta, folders) = pack(&folder)?;
    let file = folder.join(files::SCRIPT);
    let wasm = std::fs::read(&file).map_err(|e| format!("{}: {e} (build the script first)", file.display()))?;

    let ground = if round { Ground::Round } else { Ground::Flat };
    let mut world = Practice::new(ground, mats(&folders));
    // The browser allows less work than the desktop. What runs here runs everywhere.
    let mut host = ScriptHost::new(Limits::browser());
    let name = meta.name.clone().unwrap_or_else(|| meta.id.clone());
    host.add(&meta.id, &name, &wasm);
    host.start_world(1, None);

    let top = world.middle() + tp_script::glam::Vec3::Y * 14.0;
    let place = world.ray(top, world.down_at(top), 60.0).map_or(world.middle(), |h| h.at);
    // Everything happens once: the items of the pack, a creature, a raised Heart.
    let mut plan: Vec<(u32, Event)> = Vec::new();
    for (i, item) in items(&folder, &meta.id).into_iter().enumerate() {
        println!("second {}: the item {item} is thrown", i + 1);
        plan.push((20 * (i as u32 + 1), Event::ItemUsed { item, at: place, dir: world.down_at(place) }));
    }
    let up = -world.down_at(place);
    plan.push((ticks / 2, Event::HeartRaised { at: place + up * 5.0, height: 5.0 }));
    if let Some(at) = press {
        let n: Vec<f32> = at.iter().filter_map(|v| v.parse().ok()).collect();
        let &[x, y, z] = &n[..] else { return Err("--use needs three numbers".into()) };
        let at = tp_script::glam::Vec3::new(x, y, z);
        let mat = world.mat_at(at);
        plan.push((ticks / 2, Event::VoxelUsed { at, normal: up, mat }));
    }

    let mut events = Vec::new();
    let (mut worst, mut total, mut actions) = (Duration::ZERO, Duration::ZERO, 0);
    for tick in 0..ticks {
        events.extend(plan.iter().filter(|p| p.0 == tick).map(|p| p.1.clone()));
        let start = Instant::now();
        let wanted: Vec<ModAction> = host.tick(&world, 0.05, &events);
        let time = start.elapsed();
        if tick > 0 {
            worst = worst.max(time);
        }
        total += time;
        actions += wanted.len();
        events = world.step(&wanted, 0.05);
        for m in host.take_messages() {
            println!("second {:.1}: [{:?}] {}", f64::from(tick) / 20.0, m.level, m.text);
        }
        for line in world.log.drain(..) {
            println!("second {:.1}: {line}", f64::from(tick) / 20.0);
        }
    }
    println!(
        "{actions} actions, {} voxels changed; a tick took {:.3} ms on average, {:.2} ms at most",
        world.changed,
        total.as_secs_f64() * 1000.0 / f64::from(ticks),
        worst.as_secs_f64() * 1000.0
    );
    println!("the script used at most {:.0} % of its work units in one tick (limits of the browser)", host.scripts()[0].load * 100.0);
    for (name, v) in host.save().values {
        println!("value {name} = {v}");
    }
    if let Some([path]) = shot {
        let (w, h) = (960, 720);
        let target = place + up * 6.0;
        write(Path::new(&path), picture::png(w, h, &world.picture(target, 100.0 * VOXEL_M, w, h)))?;
        println!("picture: {path}");
    }
    match &host.scripts()[0].state {
        ScriptState::On => Ok(()),
        ScriptState::Paused(e) | ScriptState::Broken(e) => Err(format!("{name} does not run: {e}")),
        ScriptState::Off => Ok(()),
    }
}

fn import(args: &mut Args) -> Result<(), String> {
    let core = args.flag("--core");
    let most = args.number("--colors", 1, 200, 16)? as usize;
    let shot = args.values::<1>("--picture")?;
    let name = args.values::<1>("--name")?;
    let [file, folder] = args.rest()?;
    let (file, folder) = (PathBuf::from(file), PathBuf::from(folder));
    let name = name.map_or_else(
        || {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_lowercase();
            stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(32).collect()
        },
        |[n]| n,
    );
    let (_, folders) = pack(&folder)?;
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let model = vox::read(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let colors = if core {
        // Without the materials of the engine: no sea, no bedrock, no Hearts.
        let own = tp_script::practice::fixed_mats().len();
        // Not the materials of the pack itself: they can be from an earlier model.
        let list = mats(&folders).into_iter().skip(own).filter(|m| m.key.starts_with("core:"));
        Colors::Nearest(list.map(|m| Paint { key: m.key, color: m.color }).collect())
    } else {
        Colors::New { most }
    };
    let out = vox::to_pack(&model, &name, &colors)?;

    let prefabs = folder.join("prefabs");
    if let Some(old) = out.prefabs.iter().map(|p| prefabs.join(&p.0)).find(|p| p.exists()) {
        return Err(format!("{} exists already; use another --name", old.display()));
    }
    let list = folder.join("materials.toml");
    let mut text = std::fs::read_to_string(&list).unwrap_or_default();
    if text.contains(&format!("\"{name}_1\"")) {
        return Err(format!("{} has materials of \"{name}\" already; use another --name", list.display()));
    }
    for (file, text) in &out.prefabs {
        write(&prefabs.join(file), text)?;
        println!("wrote prefabs/{file}");
    }
    if !out.materials.is_empty() {
        text += &format!("\n# Colours of the model {name}.{}", out.materials);
        write(&list, text)?;
        println!("added {} materials to materials.toml", out.materials.matches("[[material]]").count());
    }
    println!(
        "{} voxels, size {} (25 cm each), {} boxes",
        model.voxels.len(),
        model.size,
        out.boxes
    );
    if let Some([path]) = shot {
        let (w, h) = (800, 600);
        write(Path::new(&path), picture::png(w, h, &model.picture(w, h)))?;
        println!("picture: {path}");
    }
    Ok(())
}
