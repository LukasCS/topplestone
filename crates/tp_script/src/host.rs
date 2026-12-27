//! Loads scripts, gives them events and collects what they want.

use crate::calls::{self, Data, FUNCTIONS, Level, MODULE, NO_ROOM, Question};
use crate::limits::Limits;
use crate::types::{Action, Event, ModAction};
use crate::wire;
use crate::world::ScriptWorld;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use wasmi::{
    CompilationMode, Config, Engine, ExternType, Linker, Memory, Module, Store, TrapCode, TypedFunc,
    TypedResumableCall, TypedResumableCallOutOfFuel, Val,
};

/// Version of the interface between the game and scripts. Scripts that were made for a version
/// from `OLDEST_API` to this one can run.
pub const API: i32 = 1;
pub const OLDEST_API: i32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptState {
    On,
    /// Switched off by the player.
    Off,
    /// Over its time limit too often. Switching it on starts it again.
    Paused(String),
    /// It cannot be loaded, or it failed while running.
    Broken(String),
}

/// For the list of mods.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptInfo {
    pub pack: String,
    pub name: String,
    pub state: ScriptState,
    /// The largest part of its time that it used in one tick since it started: 1 = all of it.
    pub load: f32,
}

/// Something to show: a line that a script wrote, or a mistake in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub pack: String,
    pub level: Level,
    pub text: String,
}

/// What a saved world keeps for scripts. Values of removed packs stay in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptSave {
    pub seconds: f64,
    pub values: BTreeMap<String, f64>,
}

type Call = Result<TypedResumableCall<()>, String>;

struct Running {
    store: Store<Data>,
    on_event: TypedFunc<(i32, i32), ()>,
    memory: Memory,
    /// An event that did not end in its tick. It goes on in the next one.
    unfinished: Option<TypedResumableCallOutOfFuel<()>>,
    waiting: VecDeque<(i32, Arc<[u8]>)>,
    started: bool,
}

struct Script {
    pack: String,
    name: String,
    module: Option<Module>,
    state: ScriptState,
    run: Option<Running>,
    /// Ticks in which it did not end in time.
    strikes: Vec<u64>,
    load: f32,
}

enum TickEnd {
    Done,
    TooLong,
    Broken(String),
}

/// Runs the scripts of all packs. Every script has its own memory. Nothing a script does can
/// stop the game: a mistake or an endless loop only stops that script.
pub struct ScriptHost {
    limits: Limits,
    linker: Linker<Data>,
    scripts: Vec<Script>,
    messages: Vec<Message>,
    save: ScriptSave,
    seed: u64,
    fresh: bool,
    ticks: u64,
}

impl Default for ScriptHost {
    fn default() -> Self {
        ScriptHost::new(Limits::default())
    }
}

impl ScriptHost {
    /// Messages that are kept until somebody takes them.
    const MESSAGES: usize = 200;

    pub fn new(limits: Limits) -> ScriptHost {
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .compilation_mode(CompilationMode::Eager)
            .enforced_limits(wasmi::EnforcedLimits::strict())
            .ignore_custom_sections(true)
            .set_max_recursion_depth(1_000)
            .set_max_stack_height(1 << 20);
        let engine = Engine::new(&config);
        let mut linker = Linker::new(&engine);
        calls::link(&mut linker).expect("the five names are different");
        ScriptHost {
            limits,
            linker,
            scripts: Vec::new(),
            messages: Vec::new(),
            save: ScriptSave::default(),
            seed: 0,
            fresh: true,
            ticks: 0,
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Adds the script of a pack, or replaces it (hot reload). Add packs in load order: scripts
    /// run in this order. A script that cannot be loaded stays in the list as `Broken`.
    /// A pack that the player has switched off stays off.
    pub fn add(&mut self, pack: &str, name: &str, wasm: &[u8]) -> bool {
        let loaded = self.load(wasm);
        let ok = loaded.is_ok();
        let (module, state) = match loaded {
            Ok(m) => (Some(m), ScriptState::On),
            Err(e) => {
                self.say(pack, Level::Problem, format!("script.wasm: {e}"));
                (None, ScriptState::Broken(e))
            }
        };
        let mut new =
            Script { pack: pack.into(), name: name.into(), module, state, run: None, strikes: vec![], load: 0.0 };
        match self.scripts.iter_mut().find(|s| s.pack == pack) {
            Some(old) => {
                if old.state == ScriptState::Off && ok {
                    new.state = ScriptState::Off;
                }
                *old = new;
            }
            None => self.scripts.push(new),
        }
        ok
    }

    pub fn remove(&mut self, pack: &str) {
        self.scripts.retain(|s| s.pack != pack);
    }

    /// Switches a script on or off. Switching on starts it from the beginning.
    pub fn set_on(&mut self, pack: &str, on: bool) {
        if let Some(s) = self.scripts.iter_mut().find(|s| s.pack == pack && s.module.is_some()) {
            if on && s.state == ScriptState::On {
                return;
            }
            s.state = if on { ScriptState::On } else { ScriptState::Off };
            s.run = None;
            s.strikes.clear();
        }
    }

    pub fn scripts(&self) -> Vec<ScriptInfo> {
        let info = |s: &Script| ScriptInfo {
            pack: s.pack.clone(),
            name: s.name.clone(),
            state: s.state.clone(),
            load: s.load,
        };
        self.scripts.iter().map(info).collect()
    }

    /// Call this for every new or loaded world. All scripts start again; paused and broken ones
    /// get another chance. `None`: a new world.
    pub fn start_world(&mut self, seed: u64, save: Option<ScriptSave>) {
        self.seed = seed;
        self.fresh = save.is_none();
        self.save = save.unwrap_or_default();
        self.save.values.retain(|_, v| v.is_finite());
        for s in &mut self.scripts {
            s.run = None;
            s.strikes.clear();
            if s.module.is_some() && s.state != ScriptState::Off {
                s.state = ScriptState::On;
            }
        }
    }

    /// What must be saved with the world.
    pub fn save(&self) -> ScriptSave {
        self.save.clone()
    }

    /// Messages since the last call.
    pub fn take_messages(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.messages)
    }

    fn say(&mut self, pack: &str, level: Level, text: String) {
        if self.messages.len() < Self::MESSAGES {
            self.messages.push(Message { pack: pack.into(), level, text });
        }
    }

    /// One world tick: 20 per second. Gives all events to all scripts and returns what they want,
    /// in the order in which it must be done. Scripts see the world as it is now; their own
    /// changes are in it at the next tick.
    pub fn tick(&mut self, world: &dyn ScriptWorld, dt: f32, events: &[Event]) -> Vec<ModAction> {
        self.ticks += 1;
        self.save.seconds += f64::from(dt);
        let mut out = Vec::new();
        let on = self.scripts.iter().filter(|s| s.state == ScriptState::On).count() as u64;
        if on == 0 {
            return out;
        }
        let share = |fuel: u64| fuel * self.limits.full_speed_scripts.min(on) / on;
        let (fuel, start_fuel) = (share(self.limits.fuel), share(self.limits.start_fuel));
        let tick = Event::Tick { dt, seconds: self.save.seconds };
        let own = |e: &&Event| !matches!(e, Event::Start { .. } | Event::Tick { .. });
        let encoded: Vec<(i32, Arc<[u8]>)> = events
            .iter()
            .filter(own)
            .chain([&tick])
            .map(|e| {
                let (kind, bytes) = wire::event(e);
                (kind, bytes.into())
            })
            .collect();

        for i in 0..self.scripts.len() {
            if self.scripts[i].state != ScriptState::On {
                continue;
            }
            if self.scripts[i].run.is_none()
                && let Err(e) = self.start(i, start_fuel, world.mat_count())
            {
                self.stop(i, ScriptState::Broken(e));
                continue;
            }
            let s = &mut self.scripts[i];
            let Some(run) = &mut s.run else { continue };
            let mut dropped = false;
            for e in &encoded {
                if run.waiting.len() < self.limits.waiting_events {
                    run.waiting.push_back(e.clone());
                } else {
                    dropped = true;
                }
            }
            if dropped {
                run.store.data_mut().warn("too many events wait for this script; some are lost".into());
            }
            let fuel = if run.started { fuel } else { start_fuel };
            run.started = true;
            let pack = s.pack.clone();
            let end = run.tick(fuel, world, &mut self.save.values, |action| {
                out.push(ModAction { pack: pack.clone(), action });
            });
            let left = run.store.get_fuel().unwrap_or(0);
            s.load = s.load.max(1.0 - left as f32 / fuel.max(1) as f32);
            let lines = std::mem::take(&mut run.store.data_mut().lines);
            for (level, text) in lines {
                self.say(&pack, level, text);
            }
            match end {
                TickEnd::Done => {}
                TickEnd::Broken(e) => self.stop(i, ScriptState::Broken(e)),
                TickEnd::TooLong => {
                    let (now, l) = (self.ticks, &self.limits);
                    let s = &mut self.scripts[i];
                    s.strikes.retain(|t| now - t < l.strike_window);
                    s.strikes.push(now);
                    if s.strikes.len() >= l.strikes {
                        let e = format!("it needed too much time {} times and was paused", l.strikes);
                        self.stop(i, ScriptState::Paused(e));
                    }
                }
            }
        }
        out
    }

    fn stop(&mut self, i: usize, state: ScriptState) {
        let s = &mut self.scripts[i];
        s.run = None;
        s.strikes.clear();
        s.state = state.clone();
        let pack = s.pack.clone();
        if let ScriptState::Paused(e) | ScriptState::Broken(e) = state {
            self.say(&pack, Level::Problem, e);
        }
    }

    /// Reads and checks a file, without running anything of it.
    fn load(&self, wasm: &[u8]) -> Result<Module, String> {
        if wasm.len() > self.limits.file_bytes {
            return Err(format!("the file is larger than {} KB", self.limits.file_bytes >> 10));
        }
        if !wasm.starts_with(b"\0asm") {
            return Err("this is no WASM file".into());
        }
        let engine = self.linker.engine();
        let module = catch_unwind(AssertUnwindSafe(|| Module::new(engine, wasm)))
            .map_err(|_| "the script engine cannot read this file".to_string())?
            .map_err(|e| format!("not a correct WASM file: {}", calls::clean(&e.to_string(), 200)))?;
        for import in module.imports() {
            let (from, name) = (import.module(), import.name());
            if from != MODULE {
                return Err(format!(
                    "it needs \"{}\" from \"{}\", which scripts do not get (no files, no network, \
                     no clock); build it for wasm32-unknown-unknown",
                    calls::clean(name, 60),
                    calls::clean(from, 60)
                ));
            }
            let known = FUNCTIONS.contains(&name) && matches!(import.ty(), ExternType::Func(_));
            if !known {
                return Err(format!(
                    "it needs \"{}\", which this version of the game does not have",
                    calls::clean(name, 60)
                ));
            }
        }
        if !matches!(module.get_export("memory"), Some(ExternType::Memory(_))) {
            return Err("it does not export its \"memory\"".into());
        }
        for name in ["tp_version", "tp_event"] {
            if !matches!(module.get_export(name), Some(ExternType::Func(_))) {
                return Err(format!("it does not export the function \"{name}\""));
            }
        }
        Ok(module)
    }

    fn start(&mut self, i: usize, fuel: u64, mat_count: u16) -> Result<(), String> {
        let s = &mut self.scripts[i];
        let Some(module) = &s.module else { return Err("it is not loaded".into()) };
        let mut data = Data::new(&s.pack, &self.limits, self.seed);
        let prefix = format!("{}:", s.pack);
        data.value_names = self.save.values.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        data.new_tick(mat_count);
        let mut store = Store::new(self.linker.engine(), data);
        store.limiter(|d| &mut d.store_limits);
        store.set_fuel(fuel).map_err(|e| e.to_string())?;
        let linker = &self.linker;
        let started = guard(|| {
            let instance = linker.instantiate_and_start(&mut store, module)?;
            let version = instance.get_typed_func::<(), i32>(&store, "tp_version")?.call(&mut store, ())?;
            let on_event = instance.get_typed_func::<(i32, i32), ()>(&store, "tp_event")?;
            let memory = instance
                .get_memory(&store, "memory")
                .ok_or_else(|| wasmi::Error::new("it does not export its memory"))?;
            Ok((version, on_event, memory))
        });
        let (version, on_event, memory) = started.map_err(|e| match e {
            Stopped::Error(e) => explain(&e, store.data()),
            Stopped::Panic => ENGINE_FAILED.into(),
        })?;
        if !(OLDEST_API..=API).contains(&version) {
            let who = if version > API { "update the game" } else { "build the script again" };
            return Err(format!("made for script interface {version}, this game has {API}: {who}"));
        }
        let d = store.data_mut();
        d.memory = Some(memory);
        // Actions while loading have no event to belong to.
        d.actions.clear();
        let (kind, bytes) = wire::event(&Event::Start { fresh: self.fresh, seed: self.seed });
        s.load = 0.0;
        s.run = Some(Running {
            store,
            on_event,
            memory,
            unfinished: None,
            waiting: VecDeque::from([(kind, bytes.into())]),
            started: false,
        });
        Ok(())
    }
}

impl Running {
    fn tick(
        &mut self,
        fuel: u64,
        world: &dyn ScriptWorld,
        values: &mut BTreeMap<String, f64>,
        mut wants: impl FnMut(Action),
    ) -> TickEnd {
        let d = self.store.data_mut();
        d.new_tick(world.mat_count());
        let debt = std::mem::take(&mut d.debt);
        let left = calls::charge(fuel, debt, &mut d.debt);
        if let Err(e) = self.store.set_fuel(left) {
            return TickEnd::Broken(e.to_string());
        }
        loop {
            let mut call = if let Some(unfinished) = self.unfinished.take() {
                run(&mut self.store, |store| unfinished.resume(store))

            } else {
                let Some((kind, bytes)) = self.waiting.pop_front() else { return TickEnd::Done };
                let len = bytes.len() as i32;
                self.store.data_mut().event = bytes;
                let f = self.on_event;
                run(&mut self.store, |store| f.call_resumable(store, (kind, len)))
            };
            // Answer questions until the event ends.
            loop {
                match call {
                    Ok(TypedResumableCall::Finished(())) => break,
                    Ok(TypedResumableCall::OutOfFuel(rest)) => {
                        self.unfinished = Some(rest);
                        return TickEnd::TooLong;
                    }
                    Ok(TypedResumableCall::HostTrap(stopped)) => {
                        let Some(q) = stopped.host_error().downcast_ref::<Question>() else {
                            return TickEnd::Broken(calls::clean(&stopped.host_error().to_string(), 200));
                        };
                        let code = match self.answer(q, world, values) {
                            Ok(code) => code,
                            Err(e) => return TickEnd::Broken(e),
                        };
                        call = run(&mut self.store, |store| stopped.resume(store, &[Val::I32(code)]));
                    }
                    Err(e) => return TickEnd::Broken(e),
                }
            }
            for action in std::mem::take(&mut self.store.data_mut().actions) {
                match action {
                    Action::SetValue { name, value } => {
                        values.insert(name, value);
                    }
                    a => wants(a),
                }
            }
        }
    }

    /// Answers a question into the memory of the script.
    fn answer(
        &mut self,
        q: &Question,
        world: &dyn ScriptWorld,
        values: &BTreeMap<String, f64>,
    ) -> Result<i32, String> {
        let (answer, work) = calls::answer(&q.bytes, self.store.data_mut(), world, values);
        let fuel = self.store.get_fuel().unwrap_or(0);
        let left = calls::charge(fuel, work, &mut self.store.data_mut().debt);
        self.store.set_fuel(left).map_err(|e| e.to_string())?;
        Ok(match answer {
            Ok(bytes) if bytes.len() > q.room as usize => NO_ROOM,
            Ok(bytes) => {
                self.memory
                    .write(&mut self.store, q.to as usize, &bytes)
                    .map_err(|_| "it gave the game an address outside of its memory".to_string())?;
                bytes.len() as i32
            }
            Err(code) => code,
        })
    }
}

const ENGINE_FAILED: &str = "the script engine failed while running it";

enum Stopped {
    Error(wasmi::Error),
    Panic,
}

/// A fault inside of the script engine must not reach the game. (In the browser a panic ends
/// the program, so there this helps nothing.)
fn guard<T>(f: impl FnOnce() -> Result<T, wasmi::Error>) -> Result<T, Stopped> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(Stopped::Error(e)),
        Err(_) => Err(Stopped::Panic),
    }
}

fn run(
    store: &mut Store<Data>,
    f: impl FnOnce(&mut Store<Data>) -> Result<TypedResumableCall<()>, wasmi::Error>,
) -> Call {
    guard(|| f(&mut *store)).map_err(|e| match e {
        Stopped::Error(e) => explain(&e, store.data()),
        Stopped::Panic => ENGINE_FAILED.into(),
    })
}

/// A trap in plain words.
fn explain(e: &wasmi::Error, d: &Data) -> String {
    if let Some(words) = &d.last_words {
        return format!("it stopped with a mistake: {words}");
    }
    if e.downcast_ref::<Question>().is_some() {
        return "it asked the world while it was loading; wait for the first event".into();
    }
    let text = match e.as_trap_code() {
        Some(TrapCode::UnreachableCodeReached) => "it stopped itself (a panic)",
        Some(TrapCode::MemoryOutOfBounds) => "it used an address outside of its memory",
        Some(TrapCode::TableOutOfBounds | TrapCode::IndirectCallToNull) => "it called a function that does not exist",
        Some(TrapCode::IntegerDivisionByZero) => "it divided by zero",
        Some(TrapCode::StackOverflow) => "it called itself too often (no room on the stack)",
        Some(TrapCode::OutOfFuel) => "it needed too much time to load",
        Some(TrapCode::GrowthOperationLimited | TrapCode::OutOfSystemMemory) => "it used too much memory",
        _ => {
            let text = calls::clean(&e.to_string(), 200);
            if text.contains("memory") && text.contains("limit") {
                return format!("it wants more than {} MB of memory", d.limits.memory_bytes >> 20);
            }
            return text;
        }
    };
    text.into()
}
