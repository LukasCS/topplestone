//! What the limits mean in time. `cargo run --release -p tp_script --example speed`
//!
//! Every line is a script that uses all of its work units in one tick, each in another way.

use std::hint::black_box;
use std::time::Instant;
use tp_script::practice::{Ground, Practice, fixed_mats};
use tp_script::{Limits, ScriptHost};

fn main() {
    let small = "(i32.const 0) (i32.const 1) (i32.const 4096) (i32.const 60000)";
    let bodies = [
        ("counting", "(global.set $a (i32.add (i32.mul (global.get $a) (i32.const 31)) (i32.const 7)))".to_string()),
        ("reading and writing memory",
         "(i64.store (i32.and (global.get $a) (i32.const 0xffff)) (i64.load (i32.const 512)))
          (global.set $a (i32.add (global.get $a) (i32.const 4099)))".into()),
        ("dividing", "(global.set $a (i32.div_u (i32.const -1) (i32.or (global.get $a) (i32.const 1))))".into()),
        ("roots", "(f64.store (i32.const 0) (f64.sqrt (f64.add (f64.load (i32.const 0)) (f64.const 1.5))))".into()),
        ("filling 64 KB again and again", "(memory.fill (i32.const 0) (i32.const 0) (i32.const 65536))".into()),
        ("random numbers", "(global.set $a (call $random))".into()),
        ("small questions", format!("(i32.store8 (i32.const 0) (i32.const 6)) (drop (call $ask {small}))")),
        // Question 4: 20 x 20 x 20 voxels at (10, 2, 10) along the grid.
        ("reading boxes", "(drop (call $ask (i32.const 100) (i32.const 61) (i32.const 4096) (i32.const 60000)))".into()),
    ];
    let limits = Limits::default();
    println!("{} work units per tick", limits.fuel);
    for (name, body) in bodies {
        let text = format!(
            r#"(module
              (import "topplestone" "ask" (func $ask (param i32 i32 i32 i32) (result i32)))
              (import "topplestone" "random" (func $random (result i32)))
              (memory (export "memory") 4)
              (data (i32.const 100) "\04\00\00\20\41\00\00\00\40\00\00\20\41\00\00\80\3f\00\00\00\00\00\00\00\00\00\00\00\00\00\00\80\3f\00\00\00\00\00\00\00\00\00\00\00\00\00\00\80\3f\14\00\00\00\14\00\00\00\14\00\00\00")
              (global $a (mut i32) (i32.const 1))
              (func (export "tp_version") (result i32) i32.const 1)
              (func (export "tp_event") (param i32 i32) (loop $l {body} (br $l))))"#
        );
        let wasm = wat::parse_str(text).expect("the script is correct");
        // A box can only be read a few times per tick, then the answer is "too much".
        let all = Limits { strikes: 1000, read_voxels: u32::MAX, ..limits.clone() };
        let mut host = ScriptHost::new(all);
        host.add("speed", "Speed", &wasm);
        host.start_world(1, None);
        let world = Practice::new(Ground::Flat, fixed_mats());
        host.tick(&world, 0.05, &[]);
        let mut times: Vec<f64> = (0..60)
            .map(|_| {
                let start = Instant::now();
                black_box(host.tick(&world, 0.05, &[]));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{name:32} {:6.2} ms (middle), {:6.2} ms (worst)", times[30], times[59]);
    }
}
