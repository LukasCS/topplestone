//! Save files (design chapter 13): the seed plus the changed bricks.
//!
//! A file is `TPS1`, the format version (2 bytes), a check number over the version and the
//! rest (8 bytes), then the [`SaveData`] written with postcard and packed with lz4.
//! This header stays the same in all later versions, so that a newer save is told apart
//! from a damaged one.
//!
//! Saving, in the simulation:
//! - `materials = material_names(table)`, `bricks = changed_bricks(&generated, &world)`,
//!   then [`write_file`].
//!
//! Loading:
//! - [`read_latest`], then [`SaveData::made_by`] with the generator version,
//! - [`match_materials`] with the running table (this renumbers bricks and bodies),
//! - generate the world again and call [`apply_bricks`].
//!
//! `sim_state` must not hold material numbers: this crate cannot renumber what it does not read.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tp_core::{Brick, Mat, MatTable, Piece, VoxelGrid, Walker};

pub const MAGIC: &[u8; 4] = b"TPS1";
/// Version of the file layout. Raise it when [`SaveData`] changes.
pub const FORMAT: u16 = 1;
/// Number of saves that are kept.
pub const KEEP: usize = 3;
/// Magic, version and check number.
const HEADER: usize = 4 + 2 + 8;
/// A file that says it unpacks to more than this is damaged.
const MAX_UNPACKED: usize = 1 << 29;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBody {
    pub piece: Piece,
    pub pos: Vec3,
    pub rot: Quat,
    pub vel: Vec3,
    pub spin: Vec3,
    /// This body is the awake Heart.
    pub is_heart: bool,
}

/// Everything needed to go on. Material numbers inside belong to `materials`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct SaveData {
    pub generator_version: u32,
    pub seed: u64,
    /// World size in bricks.
    pub size: [u32; 3],
    /// Name and version of each pack.
    pub packs: Vec<(String, String)>,
    /// Names of all materials; the place in the list is the number.
    pub materials: Vec<String>,
    pub tick: u64,
    pub player: Option<Walker>,
    pub look: Vec3,
    pub bodies: Vec<SavedBody>,
    /// Bricks that differ from the generated world, in rising order.
    pub bricks: Vec<(u32, Brick)>,
    pub burning: Vec<[i32; 3]>,
    /// Open or shut, in the order of `Landmarks::fixtures`.
    pub fixtures_open: Vec<bool>,
    /// Creatures and goal, packed by `tp_sim` with postcard. This crate does not look inside.
    pub sim_state: Vec<u8>,
    pub best_height: f32,
}

#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    /// Not a save file, damaged, or from a newer version. The text can be shown to the player.
    Bad(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Io(e) => write!(f, "the file could not be used: {e}"),
            SaveError::Bad(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

fn bad<T>(text: impl Into<String>) -> Result<T, SaveError> {
    Err(SaveError::Bad(text.into()))
}

impl SaveData {
    /// The changed bricks only fit the world of the same generator.
    pub fn made_by(&self, generator_version: u32) -> Result<(), SaveError> {
        if self.generator_version == generator_version {
            return Ok(());
        }
        bad(format!(
            "this save needs world generator {}, the game has {generator_version}",
            self.generator_version
        ))
    }
}

/// FNV-1a over 8 bytes at a time. It notices damaged files; it is no protection against
/// cheating.
fn check_number(version: u16, packed: &[u8]) -> u64 {
    let mix = |h: u64, n: u64| (h ^ n).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    let start = mix(mix(0xcbf2_9ce4_8422_2325, version as u64), packed.len() as u64);
    let (words, rest) = packed.as_chunks::<8>();
    let h = words.iter().fold(start, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| mix(h, b as u64))
}

/// The bytes of a save file.
pub fn encode(s: &SaveData) -> Vec<u8> {
    // Only plain numbers, texts and lists of known length: this cannot fail.
    let plain = postcard::to_stdvec(s).expect("a save has only plain types");
    let packed = lz4_flex::block::compress_prepend_size(&plain);
    let mut out = Vec::with_capacity(HEADER + packed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&check_number(FORMAT, &packed).to_le_bytes());
    out.extend_from_slice(&packed);
    out
}

/// The format version of an undamaged file, and its packed part.
fn open(bytes: &[u8]) -> Result<(u16, &[u8]), SaveError> {
    let Some(rest) = bytes.strip_prefix(MAGIC) else { return bad("this is not a save file") };
    let damaged = || SaveError::Bad("the save file is damaged".into());
    let (version, rest) = rest.split_first_chunk::<2>().ok_or_else(damaged)?;
    let (check, packed) = rest.split_first_chunk::<8>().ok_or_else(damaged)?;
    let version = u16::from_le_bytes(*version);
    if u64::from_le_bytes(*check) != check_number(version, packed) {
        return Err(damaged());
    }
    Ok((version, packed))
}

/// An undamaged save of a later version of the game.
fn is_newer(bytes: &[u8]) -> bool {
    open(bytes).is_ok_and(|(v, _)| v > FORMAT)
}

pub fn decode(bytes: &[u8]) -> Result<SaveData, SaveError> {
    let (version, packed) = open(bytes)?;
    if version > FORMAT {
        return bad("this save is from a newer version of the game");
    }
    if version < FORMAT || packed.len() < 4 {
        return bad("the save file is damaged");
    }
    let unpacked = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize;
    if unpacked > MAX_UNPACKED {
        return bad("the save file is damaged");
    }
    let Ok(plain) = lz4_flex::block::decompress_size_prepended(packed) else {
        return bad("the save file is damaged");
    };
    let Ok(s) = postcard::from_bytes::<SaveData>(&plain) else {
        return bad("the save file is damaged");
    };
    check(&s)?;
    Ok(s)
}

/// Things that would break the game later.
fn check(s: &SaveData) -> Result<(), SaveError> {
    if s.size.iter().any(|&e| e == 0 || e > VoxelGrid::MAX_EDGE) {
        return bad("the save file has a world of an impossible size");
    }
    let bricks = s.size.iter().map(|&e| e as u64).product::<u64>();
    let rising = s.bricks.windows(2).all(|p| p[0].0 < p[1].0);
    if !rising || s.bricks.last().is_some_and(|b| b.0 as u64 >= bricks) {
        return bad("the save file has bricks outside its world");
    }
    let finite = s.look.is_finite()
        && s.best_height.is_finite()
        && s.player.is_none_or(|p| p.pos.is_finite() && p.vel.is_finite())
        && s.bodies.iter().all(|b| {
            b.pos.is_finite() && b.rot.is_finite() && b.vel.is_finite() && b.spin.is_finite()
        });
    if !finite {
        return bad("the save file has impossible numbers");
    }
    Ok(())
}

/// The bricks of `now` that differ from the freshly generated world.
/// Both grids must have the same size.
pub fn changed_bricks(generated: &VoxelGrid, now: &VoxelGrid) -> Vec<(u32, Brick)> {
    let common = generated.brick_count().min(now.brick_count());
    (0..now.brick_count())
        .filter(|&i| i >= common || generated.brick(i) != now.brick(i))
        .map(|i| (i, now.brick(i).clone()))
        .collect()
}

/// Puts the saved bricks on top of a freshly generated world.
/// Call [`match_materials`] first.
pub fn apply_bricks(s: &SaveData, world: &mut VoxelGrid) -> Result<(), SaveError> {
    if world.size_bricks().as_uvec3().to_array() != s.size {
        return bad("the save is for a world of another size");
    }
    for (i, brick) in &s.bricks {
        if *i >= world.brick_count() {
            return bad("the save file has bricks outside its world");
        }
        world.set_brick(*i, brick.clone());
    }
    Ok(())
}

/// The list for `SaveData::materials`.
pub fn material_names(t: &MatTable) -> Vec<String> {
    t.iter().map(|(_, d)| d.key.clone()).collect()
}

/// Finds or adds the running number of the saved number `old`.
fn number_for(
    old: u8,
    names: &[String],
    map: &mut [Option<u8>; 256],
    t: &mut MatTable,
) -> Result<u8, SaveError> {
    if let Some(n) = map[old as usize] {
        return Ok(n);
    }
    let Some(name) = names.get(old as usize) else {
        return bad("the save file uses a material that it does not name");
    };
    let Some(m) = t.find(name).or_else(|| t.add_missing(name)) else {
        return bad(format!("there is no room for the material {name}"));
    };
    map[old as usize] = Some(m.0);
    Ok(m.0)
}

fn renumber(
    brick: &Brick,
    names: &[String],
    map: &mut [Option<u8>; 256],
    t: &mut MatTable,
) -> Result<Brick, SaveError> {
    Ok(match brick {
        Brick::Uniform(m) => Brick::Uniform(Mat(number_for(m.0, names, map, t)?)),
        Brick::Dense(_) => {
            let mut mats = brick.to_mats();
            for m in &mut mats {
                *m = number_for(*m, names, map, t)?;
            }
            Brick::from_mats(&mats)
        }
    })
}

/// Renumbers all materials of a loaded save to the running table. Names that no pack knows
/// any more are added to `t` as pink stand-ins. Afterwards `s.materials` matches `t`.
pub fn match_materials(s: &mut SaveData, t: &mut MatTable) -> Result<(), SaveError> {
    let names = std::mem::take(&mut s.materials);
    let mut map = [None; 256];
    // Air is always number 0.
    map[0] = Some(0);
    for (_, brick) in &mut s.bricks {
        *brick = renumber(brick, &names, &mut map, t)?;
    }
    for body in &mut s.bodies {
        let grid = &mut body.piece.grid;
        for i in 0..grid.brick_count() {
            if !grid.brick(i).is_empty() {
                let new = renumber(grid.brick(i), &names, &mut map, t)?;
                grid.set_brick(i, new);
            }
        }
    }
    s.materials = material_names(t);
    Ok(())
}

// ---- files ----

/// `save_000012.tps` gives 12. Other names are not ours and are never touched.
fn number_of(path: &Path, ending: &str) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let digits = name.strip_prefix("save_")?.strip_suffix(ending)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Our files of one kind in `dir`, newest first.
fn list(dir: &Path, ending: &str) -> std::io::Result<Vec<(u64, PathBuf)>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if let Some(n) = number_of(&path, ending) {
            out.push((n, path));
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.0));
    Ok(out)
}

/// Writes a new file, then renames it, and keeps the last 3 saves. Returns the final path.
pub fn write_file(dir: &Path, s: &SaveData) -> Result<PathBuf, SaveError> {
    fs::create_dir_all(dir)?;
    let old = list(dir, ".tps")?;
    let left = list(dir, ".tmp")?;
    let newest = old.first().into_iter().chain(left.first()).map(|f| f.0).max().unwrap_or(0);
    let number = newest.saturating_add(1);
    let temp = dir.join(format!("save_{number:06}.tmp"));
    let path = dir.join(format!("save_{number:06}.tps"));
    // No forced flush to the disk: it took 0.2 to 0.7 seconds here, in the middle of play.
    // After a power cut the newest file can be damaged; its check number shows that, and
    // `read_latest` takes the one before.
    let written = fs::write(&temp, encode(s)).and_then(|()| fs::rename(&temp, &path));
    if let Err(e) = written {
        // Best effort: the half written file is ours and of no use.
        let _ = fs::remove_file(&temp);
        return Err(e.into());
    }
    // Failing to tidy up must not turn a good save into an error.
    for (_, p) in old.iter().skip(KEEP - 1).chain(&left) {
        let _ = fs::remove_file(p);
    }
    Ok(path)
}

/// Reads the newest save that is not damaged. `Ok(None)` = there is none.
///
/// A save from a newer version of the game is an error: going back to an older one would
/// later delete the newer one.
pub fn read_latest(dir: &Path) -> Result<Option<SaveData>, SaveError> {
    let mut first_error = None;
    for (_, path) in list(dir, ".tps")? {
        match fs::read(&path) {
            Ok(bytes) => match decode(&bytes) {
                Ok(s) => return Ok(Some(s)),
                Err(e) if is_newer(&bytes) => return Err(e),
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            },
            Err(e) => {
                first_error.get_or_insert(e.into());
            }
        }
    }
    first_error.map_or(Ok(None), Err)
}
