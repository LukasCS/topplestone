//! The functions that a script can call. There are five of them, all in the module "topplestone":
//!
//! | Function | What it does |
//! |---|---|
//! | `event_read(to, room) -> i32` | copies the bytes of the event that runs now |
//! | `act(from, len) -> i32` | asks for an action; 0 = accepted |
//! | `ask(from, len, to, room) -> i32` | asks the world; gives the number of answer bytes |
//! | `log(level, from, len)` | a line for the message list |
//! | `random() -> i32` | the same numbers in the same world |
//!
//! New events, actions and questions get new numbers, so old scripts keep working.

use crate::limits::{CALL_COST, Limits};
use crate::types::*;
use crate::wire::{self, Reader, Writer};
use crate::world::ScriptWorld;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use wasmi::{Caller, Error, Extern, Linker, Memory, StoreLimits};

pub(crate) const MODULE: &str = "topplestone";
pub(crate) const FUNCTIONS: [&str; 5] = ["event_read", "act", "ask", "log", "random"];

/// Answers of `act` and `ask` that are no success.
pub(crate) const NOT_UNDERSTOOD: i32 = -1;
pub(crate) const OVER_LIMIT: i32 = -2;
pub(crate) const UNKNOWN: i32 = -3;
pub(crate) const NO_ROOM: i32 = -4;

/// A question may be this long. The longest real one is a box.
const QUESTION_BYTES: usize = 1024;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Problem,
}

#[derive(Default)]
struct Used {
    actions: u32,
    read: u32,
    written: u32,
    explosions: u32,
    creatures: u32,
    pieces: u32,
    sounds: u32,
    texts: u32,
    lines: u32,
}

/// What belongs to one running script.
pub(crate) struct Data {
    pub pack: String,
    pub limits: Limits,
    pub store_limits: StoreLimits,
    pub memory: Option<Memory>,
    /// The event that runs now.
    pub event: Arc<[u8]>,
    /// Actions of the event that runs now. They count only when the event ends well.
    pub actions: Vec<Action>,
    pub lines: VecDeque<(Level, String)>,
    /// Warnings of the host are given once each.
    said: BTreeSet<String>,
    /// Names of the values that this script has written.
    pub value_names: BTreeSet<String>,
    pub mat_count: u16,
    /// Text of a panic.
    pub last_words: Option<String>,
    /// Work that did not fit into the fuel of a tick; the next tick pays it.
    pub debt: u64,
    pub random: u64,
    used: Used,
}

impl Data {
    pub fn new(pack: &str, limits: &Limits, seed: u64) -> Data {
        let store_limits = wasmi::StoreLimitsBuilder::new()
            .memory_size(limits.memory_bytes)
            .table_elements(20_000)
            .instances(1)
            .memories(1)
            .tables(4)
            .build();
        // Another start number for each pack: FNV-1a.
        let random = pack.bytes().fold(seed ^ 0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        Data {
            pack: pack.into(),
            limits: limits.clone(),
            store_limits,
            memory: None,
            event: Arc::new([]),
            actions: Vec::new(),
            lines: VecDeque::new(),
            said: BTreeSet::new(),
            value_names: BTreeSet::new(),
            mat_count: 0,
            last_words: None,
            debt: 0,
            random,
            used: Used::default(),
        }
    }

    pub fn new_tick(&mut self, mat_count: u16) {
        self.used = Used::default();
        self.mat_count = mat_count;
    }

    /// Tells the person who writes the script what went wrong, once.
    pub fn warn(&mut self, text: String) {
        if self.said.len() < 64 && self.said.insert(text.clone()) {
            self.lines.push_back((Level::Warning, text));
        }
    }

    /// "name" becomes "pack:name".
    fn full_name(&self, name: &str) -> Option<String> {
        let ok = |s: &str| {
            (1..=64).contains(&s.len())
                && s.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        };
        match name.split_once(':') {
            Some((pack, own)) => (ok(pack) && ok(own)).then(|| name.to_string()),
            None => ok(name).then(|| format!("{}:{name}", self.pack)),
        }
    }

    /// Checks an action against all limits and completes its names.
    fn accept(&mut self, bytes: &[u8]) -> i32 {
        let Some(action) = wire::action(bytes) else {
            self.warn("an action was not understood: a number is infinite, a size is not \
                between 1 and 256, or a direction is zero"
                .into());
            return NOT_UNDERSTOOD;
        };
        match self.check(action) {
            Ok(a) => {
                self.actions.push(a);
                0
            }
            Err((code, reason)) => {
                self.warn(reason);
                code
            }
        }
    }

    fn check(&mut self, mut action: Action) -> Result<Action, (i32, String)> {
        /// Counts something and refuses it over the limit.
        fn count(used: &mut u32, n: u32, max: u32, what: &str) -> Result<(), (i32, String)> {
            let sum = used.saturating_add(n);
            if sum > max {
                return Err((OVER_LIMIT, format!("more than {max} {what} in one tick; the rest is ignored")));
            }
            *used = sum;
            Ok(())
        }
        fn range(v: &mut f32, max: f32) {
            *v = v.clamp(0.0, max);
        }
        let name = |d: &Data, n: &str, what: &str| {
            d.full_name(n).ok_or_else(|| (NOT_UNDERSTOOD, format!("\"{}\" is no name for {what}", clean(n, 64))))
        };
        let known = |d: &Data, m: u16| {
            if m < d.mat_count { Ok(()) } else { Err((UNKNOWN, format!("there is no material number {m}"))) }
        };

        count(&mut self.used.actions, 1, self.limits.actions, "actions")?;
        let l = self.limits.clone();
        match &mut action {
            Action::Fill { shape, mat, only } => {
                known(self, *mat)?;
                if let Some(m) = only {
                    known(self, *m)?;
                }
                let n = shape.volume().ceil().max(1.0) as u32;
                // Also a thin, long shape must not reach across the world.
                if shape.bounds().1 > l.max_look {
                    return Err((OVER_LIMIT, format!("a shape is wider than {} m", l.max_look * 2.0)));
                }
                count(&mut self.used.written, n, l.write_voxels, "written voxels")?;
            }
            Action::Paint { block } => {
                for &m in &block.mats {
                    if m != KEEP {
                        known(self, m)?;
                    }
                }
                count(&mut self.used.written, block.mats.len() as u32, l.write_voxels, "written voxels")?;
            }
            Action::Prefab { prefab, .. } => {
                *prefab = name(self, prefab, "a prefab")?;
                count(&mut self.used.pieces, 1, l.pieces, "pieces and prefabs")?;
            }
            Action::Explode { radius, power, .. } => {
                range(radius, l.max_radius);
                range(power, l.max_power);
                count(&mut self.used.explosions, 1, l.explosions, "explosions and fires")?;
            }
            Action::Ignite { radius, .. } => {
                range(radius, l.max_radius);
                count(&mut self.used.explosions, 1, l.explosions, "explosions and fires")?;
            }
            Action::Push { radius, speed, .. } => {
                range(radius, l.max_radius);
                *speed = speed.clamp_length_max(l.max_speed);
            }
            Action::SpawnCreature { creature, .. } => {
                *creature = name(self, creature, "a creature")?;
                count(&mut self.used.creatures, 1, l.creatures, "new creatures")?;
            }
            Action::SpawnPiece { block, speed } => {
                for m in &mut block.mats {
                    if *m == KEEP {
                        *m = AIR;
                    }
                    known(self, *m)?;
                }
                *speed = speed.clamp_length_max(l.max_speed);
                count(&mut self.used.pieces, 1, l.pieces, "pieces and prefabs")?;
                count(&mut self.used.written, block.mats.len() as u32, l.write_voxels, "written voxels")?;
            }
            Action::PlaySound { sound, loudness, .. } => {
                *sound = name(self, sound, "a sound")?;
                range(loudness, 1.0);
                count(&mut self.used.sounds, 1, l.sounds, "sounds")?;
            }
            Action::ShowText { text, seconds, .. } => {
                *text = clean(text, l.text_len);
                range(seconds, 30.0);
                count(&mut self.used.texts, 1, l.texts, "texts")?;
            }
            Action::SetValue { name: n, .. } => {
                *n = name(self, n, "a value")?;
                if n.split(':').next() != Some(&self.pack) {
                    return Err((UNKNOWN, format!("{n} belongs to another pack: it can be read, not written")));
                }
                if !self.value_names.contains(n.as_str()) {
                    if self.value_names.len() >= l.values {
                        return Err((OVER_LIMIT, format!("more than {} values", l.values)));
                    }
                    self.value_names.insert(n.clone());
                }
            }
        }
        Ok(action)
    }
}

/// Text from a script for the screen: no control letters, no endless lines.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let text: String =
        text.chars().take(max).map(|c| if c.is_control() { ' ' } else { c }).collect();
    wire::cut(&text, max).trim().to_string()
}

/// A question that stopped the script. The host answers it and lets the script go on.
#[derive(Debug)]
pub(crate) struct Question {
    pub bytes: Vec<u8>,
    pub to: u32,
    pub room: u32,
}

impl std::fmt::Display for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a question to the world")
    }
}

impl wasmi::errors::HostError for Question {}

/// Answer bytes, or one of the codes above.
pub(crate) type Answer = Result<Vec<u8>, i32>;

/// Answers a question. The second value is the work it cost.
pub(crate) fn answer(
    question: &[u8],
    d: &mut Data,
    world: &dyn ScriptWorld,
    values: &BTreeMap<String, f64>,
) -> (Answer, u64) {
    let mut work = d.limits.ask_cost;
    let answer = ask(question, d, world, values, &mut work).unwrap_or_else(|| {
        d.warn("a question to the world was not understood: a number is infinite, a size is not \
            between 1 and 256, or a name has wrong letters"
            .into());
        Err(NOT_UNDERSTOOD)
    });
    (answer, work)
}

fn ask(
    question: &[u8],
    d: &mut Data,
    world: &dyn ScriptWorld,
    values: &BTreeMap<String, f64>,
    work: &mut u64,
) -> Option<Answer> {
    let mut r = Reader(question);
    let mut w = Writer::default();
    match r.u8()? {
        0 => {
            let key = d.full_name(r.text()?)?;
            match world.mat_id(&key) {
                Some(m) => w.u16(m),
                None => {
                    d.warn(format!("there is no material \"{key}\""));
                    return Some(Err(UNKNOWN));
                }
            };
        }
        1 => match world.mat_key(r.u16()?) {
            Some(key) => w.0.extend(key.as_bytes()),
            None => return Some(Err(UNKNOWN)),
        },
        2 => {
            w.frame(&world.frame_at(r.vec3()?));
        }
        3 => {
            w.vec3(world.down_at(r.vec3()?));
        }
        4 => {
            let (frame, size) = (r.frame()?, r.size()?);
            let n = size.iter().product::<u32>();
            let max = d.limits.read_voxels;
            if d.used.read.saturating_add(n) > max {
                d.warn(format!("more than {max} read voxels in one tick; the rest is ignored"));
                return Some(Err(OVER_LIMIT));
            }
            d.used.read += n;
            *work += u64::from(n) * d.limits.voxel_cost;
            let mut mats = Vec::with_capacity(n as usize);
            world.read_box(&frame, size, &mut mats);
            mats.resize(n as usize, AIR);
            w.0.extend(mats.iter().flat_map(|m| m.to_le_bytes()));
        }
        5 => {
            let (from, dir, max) = (r.vec3()?, r.vec3()?.try_normalize()?, r.f32()?);
            let max = max.clamp(0.0, d.limits.max_look);
            *work += max as u64 * d.limits.ray_metre_cost;
            if let Some(hit) = world.ray(from, dir, max) {
                w.vec3(hit.at).vec3(hit.normal).u16(hit.mat);
            }
        }
        6 => {
            if let Some(p) = world.player() {
                w.vec3(p.feet).vec3(p.eyes).vec3(p.look);
            }
        }
        7 => {
            let (at, radius) = (r.vec3()?, r.f32()?.clamp(0.0, d.limits.max_look));
            let found = world.creatures(at, radius);
            let n = found.len().min(32);
            w.u16(n as u16);
            for c in &found[..n] {
                w.creature(c);
            }
        }
        8 => {
            let name = d.full_name(r.text()?)?;
            // What this very event has written counts already.
            let own = d.actions.iter().rev().find_map(|a| match a {
                Action::SetValue { name: n, value } if *n == name => Some(*value),
                _ => None,
            });
            if let Some(v) = own.or_else(|| values.get(&name).copied()) {
                w.f64(v);
            }
        }
        _ => return None,
    }
    Some(Ok(w.0))
}

/// Takes fuel for work of the game. What is missing becomes debt.
pub(crate) fn charge(fuel: u64, work: u64, debt: &mut u64) -> u64 {
    *debt += work.saturating_sub(fuel);
    fuel.saturating_sub(work)
}

fn pay(c: &mut Caller<'_, Data>, work: u64) {
    if let Ok(fuel) = c.get_fuel() {
        let left = charge(fuel, work, &mut c.data_mut().debt);
        let _ = c.set_fuel(left);
    }
}

fn memory(c: &Caller<'_, Data>) -> Result<Memory, Error> {
    c.data()
        .memory
        .or_else(|| c.get_export("memory").and_then(Extern::into_memory))
        .ok_or_else(|| Error::new("it has no memory"))
}

/// Copies bytes out of the memory of the script. Wrong addresses stop the script.
fn bytes(c: &Caller<'_, Data>, from: u32, len: u32) -> Result<Vec<u8>, Error> {
    let from = from as usize;
    let all = memory(c)?.data(c);
    from.checked_add(len as usize)
        .and_then(|end| all.get(from..end))
        .map(<[u8]>::to_vec)
        .ok_or_else(|| Error::new("it gave the game an address outside of its memory"))
}

/// Everything a script can link to.
pub(crate) fn link(linker: &mut Linker<Data>) -> Result<(), wasmi::errors::LinkerError> {
    linker.func_wrap(MODULE, "event_read", |mut c: Caller<'_, Data>, to: u32, room: u32| -> Result<i32, Error> {
        let event = c.data().event.clone();
        pay(&mut c, CALL_COST + event.len() as u64 / 8);
        let n = event.len().min(room as usize);
        memory(&c)?
            .write(&mut c, to as usize, &event[..n])
            .map_err(|_| Error::new("it gave the game an address outside of its memory"))?;
        Ok(n as i32)
    })?;
    linker.func_wrap(MODULE, "act", |mut c: Caller<'_, Data>, from: u32, len: u32| -> Result<i32, Error> {
        pay(&mut c, CALL_COST + u64::from(len) / 8);
        if len as usize > c.data().limits.write_voxels as usize * 2 + 256 {
            let max = c.data().limits.write_voxels;
            c.data_mut().warn(format!("more than {max} written voxels in one tick; the rest is ignored"));
            return Ok(OVER_LIMIT);
        }
        let bytes = bytes(&c, from, len)?;
        Ok(c.data_mut().accept(&bytes))
    })?;
    linker.func_wrap(
        MODULE,
        "ask",
        |c: Caller<'_, Data>, from: u32, len: u32, to: u32, room: u32| -> Result<i32, Error> {
            if len as usize > QUESTION_BYTES {
                return Ok(NOT_UNDERSTOOD);
            }
            Err(Error::host(Question { bytes: bytes(&c, from, len)?, to, room }))
        },
    )?;
    linker.func_wrap(MODULE, "log", |mut c: Caller<'_, Data>, level: i32, from: u32, len: u32| -> Result<(), Error> {
        pay(&mut c, CALL_COST + u64::from(len.min(1024)));
        let max = c.data().limits.text_len;
        let text = String::from_utf8_lossy(&bytes(&c, from, len.min(1024))?).into_owned();
        let d = c.data_mut();
        let text = clean(&text, max);
        if level == 3 {
            d.last_words = Some(text);
            return Ok(());
        }
        d.used.lines += 1;
        if d.used.lines <= d.limits.log_lines {
            let level = [Level::Info, Level::Warning, Level::Problem][level.clamp(0, 2) as usize];
            d.lines.push_back((level, text));
        }
        Ok(())
    })?;
    linker.func_wrap(MODULE, "random", |mut c: Caller<'_, Data>| -> i32 {
        pay(&mut c, CALL_COST);
        // SplitMix64
        let d = c.data_mut();
        d.random = d.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = d.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 32) as i32
    })?;
    Ok(())
}
