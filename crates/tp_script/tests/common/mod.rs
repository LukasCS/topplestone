#![allow(dead_code)]

use std::path::PathBuf;
use tp_script::glam::Vec3;
use tp_script::practice::{Ground, Practice, read_mats};
use tp_script::*;

pub const EXAMPLE: &[u8] = include_bytes!("../../../../packs/scripted_example/script.wasm");

pub fn packs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

/// The practice world with the materials of the base game and of the example.
pub fn world(ground: Ground) -> Practice {
    let packs = packs();
    Practice::new(ground, read_mats(&[&packs.join("core"), &packs.join("scripted_example")]))
}

/// A script written as WASM text. `body` runs for every event; `$kind` and `$len` are known.
pub fn script(body: &str) -> Vec<u8> {
    full("(memory (export \"memory\") 2)", 1, body)
}

pub fn full(memory: &str, version: i32, body: &str) -> Vec<u8> {
    let text = format!(
        r#"(module
            (import "topplestone" "event_read" (func $event_read (param i32 i32) (result i32)))
            (import "topplestone" "act" (func $act (param i32 i32) (result i32)))
            (import "topplestone" "ask" (func $ask (param i32 i32 i32 i32) (result i32)))
            (import "topplestone" "log" (func $log (param i32 i32 i32)))
            (import "topplestone" "random" (func $random (result i32)))
            {memory}
            (global $n (mut i32) (i32.const 0))
            (func (export "tp_version") (result i32) i32.const {version})
            (func $event (export "tp_event") (param $kind i32) (param $len i32) (local $i i32) {body}))"#
    );
    wat::parse_str(text).expect("the test script is correct")
}

/// A script that sends the same action `times` times at every tick.
pub fn sender(action: &[u8], times: u32) -> Vec<u8> {
    let data: String = action.iter().map(|b| format!("\\{b:02x}")).collect();
    let n = action.len();
    let memory = format!("(memory (export \"memory\") 4) (data (i32.const 1024) \"{data}\")");
    full(
        &memory,
        1,
        &format!(
            "(if (i32.eq (local.get $kind) (i32.const 1)) (then
                (loop $again
                    (drop (call $act (i32.const 1024) (i32.const {n})))
                    (local.set $i (i32.add (local.get $i) (i32.const 1)))
                    (br_if $again (i32.lt_u (local.get $i) (i32.const {times}))))))"
        ),
    )
}

/// Bytes in the format of the guide.
#[derive(Clone, Default)]
pub struct B(pub Vec<u8>);

impl B {
    pub fn u8(mut self, v: u8) -> B {
        self.0.push(v);
        self
    }
    pub fn u16(mut self, v: u16) -> B {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn u32(mut self, v: u32) -> B {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn f32(mut self, v: f32) -> B {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn f64(mut self, v: f64) -> B {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn vec3(self, x: f32, y: f32, z: f32) -> B {
        self.f32(x).f32(y).f32(z)
    }
    pub fn text(mut self, s: &str) -> B {
        self = self.u16(s.len() as u16);
        self.0.extend(s.as_bytes());
        self
    }
    /// A frame along the grid.
    pub fn frame(self, x: f32, y: f32, z: f32) -> B {
        self.vec3(x, y, z).vec3(1.0, 0.0, 0.0).vec3(0.0, 1.0, 0.0).vec3(0.0, 0.0, 1.0)
    }
}

/// With the limits of the browser, which are the smaller ones.
pub fn browser_host(pack: &str, wasm: &[u8]) -> ScriptHost {
    let mut h = ScriptHost::new(Limits::browser());
    h.add(pack, pack, wasm);
    h.start_world(1, None);
    h
}

pub fn host(pack: &str, wasm: &[u8]) -> ScriptHost {
    let mut h = ScriptHost::default();
    h.add(pack, pack, wasm);
    h.start_world(1, None);
    h
}

/// Runs scripts and world together. Gives all actions and messages.
pub fn play(h: &mut ScriptHost, w: &mut Practice, first: Vec<Event>, ticks: u32) -> (Vec<ModAction>, Vec<Message>) {
    let (mut all, mut said) = (Vec::new(), Vec::new());
    let mut events = first;
    for _ in 0..ticks {
        let wanted = h.tick(&*w, 0.05, &events);
        events = w.step(&wanted, 0.05);
        all.extend(wanted);
        said.extend(h.take_messages());
    }
    (all, said)
}

/// The surface of the practice world in this direction, seen from its middle.
pub fn surface(w: &Practice, dir: Vec3) -> Vec3 {
    let dir = dir.normalize();
    let hit = w.ray(w.middle() + dir * 20.0, -dir, 40.0).expect("there is ground");
    hit.at
}

pub fn state(h: &ScriptHost, pack: &str) -> ScriptState {
    h.scripts().into_iter().find(|s| s.pack == pack).expect("the script is in the list").state
}
