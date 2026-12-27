//! Nothing that a script does can stop the game, and no script can disturb another one.

mod common;

use common::*;
use std::time::Instant;
use tp_script::practice::Ground;
use tp_script::*;

/// Runs a bad script next to the example. The bad one must stop with this word in its reason,
/// the good one must go on.
fn bad(wasm: &[u8], word: &str) {
    let mut w = world(Ground::Flat);
    let mut h = ScriptHost::default();
    h.add("bad", "Bad", wasm);
    h.add("scripted_example", "Beanstalks", EXAMPLE);
    h.start_world(1, None);
    let (_, said) = play(&mut h, &mut w, vec![], 6);
    let reason = match state(&h, "bad") {
        ScriptState::Paused(e) | ScriptState::Broken(e) => e,
        other => panic!("{word}: the bad script is {other:?}"),
    };
    assert!(reason.contains(word), "\"{reason}\" does not contain \"{word}\"");
    assert!(said.iter().any(|m| m.pack == "bad" && m.level == Level::Problem && m.text.contains(word)));
    assert_eq!(state(&h, "scripted_example"), ScriptState::On);
}

#[test]
fn hostile_endless_loops_are_paused() {
    bad(&script("(loop $l (br $l))"), "too much time 3 times");
    // The same inside of a start function: it never gets to run.
    let start = "(memory (export \"memory\") 1) (func $s (loop $l (br $l))) (start $s)";
    bad(&full(start, 1, ""), "too much time to load");
    // An endless loop of questions, and one of large copies.
    let ask = "(loop $l
        (i32.store8 (i32.const 0) (i32.const 6))
        (drop (call $ask (i32.const 0) (i32.const 1) (i32.const 64) (i32.const 64)))
        (br $l))";
    bad(&script(ask), "too much time");
    let fill = "(loop $l (memory.fill (i32.const 0) (i32.const 1) (i32.const 131072)) (br $l))";
    bad(&script(fill), "too much time");
    let log = "(loop $l (call $log (i32.const 0) (i32.const 0) (i32.const 1000)) (br $l))";
    bad(&script(log), "too much time");
}

#[test]
fn hostile_traps_stop_only_the_script() {
    bad(&script("unreachable"), "stopped itself");
    bad(&script("(drop (i32.load (i32.const 0x7ffffff0)))"), "outside of its memory");
    bad(&script("(drop (i32.div_u (i32.const 1) (global.get $n)))"), "divided by zero");
    bad(&script("(call $event (i32.const 0) (i32.const 0))"), "called itself too often");
    // Addresses for the game that are not in its memory.
    for call in [
        "(drop (call $act (i32.const -8) (i32.const 100)))",
        "(drop (call $act (i32.const 131070) (i32.const 100)))",
        "(drop (call $event_read (i32.const -1) (i32.const -1)))",
        "(drop (call $ask (i32.const -4) (i32.const 8) (i32.const 0) (i32.const 0)))",
        "(call $log (i32.const 1) (i32.const -2) (i32.const -1))",
        // A correct question with a wrong place for the answer.
        "(i32.store8 (i32.const 0) (i32.const 6))
         (drop (call $ask (i32.const 0) (i32.const 1) (i32.const 131060) (i32.const 64)))",
    ] {
        bad(&script(call), "outside of its memory");
    }
}

#[test]
fn hostile_memory_is_limited() {
    bad(&full("(memory (export \"memory\") 300)", 1, ""), "16 MB");
    // Growing: 256 pages are 16 MB. More is refused, and the script goes on.
    let grow = "(global.set $n (memory.grow (i32.const 250)))
        (if (i32.eq (global.get $n) (i32.const -1)) (then unreachable))
        (if (i32.ne (memory.grow (i32.const 10)) (i32.const -1)) (then unreachable))";
    let mut h = host("big", &script(&format!("(if (i32.eqz (local.get $kind)) (then {grow}))")));
    let mut w = world(Ground::Flat);
    play(&mut h, &mut w, vec![], 5);
    assert_eq!(state(&h, "big"), ScriptState::On);
}

#[test]
fn hostile_files_are_refused_with_a_reason() {
    let ok = "(func (export \"tp_version\") (result i32) i32.const 1)
              (func (export \"tp_event\") (param i32 i32))";
    let module = |t: &str| wat::parse_str(format!("(module {t})")).unwrap();
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (vec![], "no WASM file"),
        (b"hello".to_vec(), "no WASM file"),
        (b"\0asm\x01\0\0\0garbage".to_vec(), "not a correct WASM file"),
        (module(ok), "\"memory\""),
        (module("(memory (export \"memory\") 1)"), "tp_version"),
        (
            module(&format!(
                "(import \"wasi_snapshot_preview1\" \"fd_write\" (func (param i32))) (memory (export \"memory\") 1) {ok}"
            )),
            "no files, no network",
        ),
        (
            module(&format!(
                "(import \"topplestone\" \"fly\" (func)) (memory (export \"memory\") 1) {ok}"
            )),
            "does not have",
        ),
        ([b"\0asm".to_vec(), vec![0; 3 << 20]].concat(), "larger than"),
    ];
    for (wasm, word) in cases {
        bad(&wasm, word);
    }
    bad(&full("(memory (export \"memory\") 1)", 2, ""), "update the game");
    bad(&full("(memory (export \"memory\") 1)", 0, ""), "build the script again");
    // The right names with the wrong kind of function.
    let wrong = "(memory (export \"memory\") 1)
        (func (export \"tp_version\") (param f64)) (func (export \"tp_event\"))";
    let mut h = host("wrong", &module(wrong));
    play(&mut h, &mut world(Ground::Flat), vec![], 2);
    assert!(matches!(state(&h, "wrong"), ScriptState::Broken(_)));
}

fn fill_ball(radius: f32, mat: u16) -> Vec<u8> {
    B::default().u8(0).u8(0).vec3(24.0, 6.0, 24.0).f32(radius).u16(mat).u16(KEEP).0
}

#[test]
fn hostile_floods_are_cut() {
    let l = Limits::default();
    let at = B::default().u8(3).vec3(24.0, 6.0, 24.0);
    let cases: Vec<(Vec<u8>, u32)> = vec![
        (fill_ball(0.2, 4), l.actions),
        // 268 voxels each: the voxel limit comes first.
        (fill_ball(1.0, 4), l.write_voxels / 268),
        (at.clone().f32(1e9).f32(1e9).u8(0).u8(0).0, l.explosions),
        (B::default().u8(6).text("core:tumbleback").vec3(24.0, 7.0, 24.0).0, l.creatures),
        (B::default().u8(8).text("core:bell").vec3(0.0, 0.0, 0.0).f32(9.0).0, l.sounds),
        (B::default().u8(9).text("hello").f32(1e9).u8(0).0, l.texts),
    ];
    for (action, most) in cases {
        let mut h = host("flood", &sender(&action, 600));
        let w = world(Ground::Flat);
        let first = h.tick(&w, 0.05, &[]);
        assert!(!first.is_empty() && first.len() <= most as usize, "{} of {most}", first.len());
        // The limits are per tick, so the next tick has room again.
        assert_eq!(h.tick(&w, 0.05, &[]).len(), first.len());
        assert_eq!(state(&h, "flood"), ScriptState::On);
        let said = h.take_messages();
        assert!(matches!(said.len(), 1 | 2), "each warning once, not 600 times: {said:?}");
        for a in first {
            match a.action {
                Action::Explode { radius, power, .. } => assert!(radius <= 8.0 && power <= 200.0),
                Action::PlaySound { loudness, .. } => assert_eq!(loudness, 1.0),
                Action::ShowText { seconds, .. } => assert_eq!(seconds, 30.0),
                _ => {}
            }
        }
    }
}

#[test]
fn hostile_actions_with_wrong_content_are_refused() {
    let frame = B::default().u8(0).u8(1).frame(24.0, 6.0, 24.0);
    let cases: Vec<Vec<u8>> = vec![
        vec![],
        vec![200],
        vec![0],
        // not finite, or outside of every world
        B::default().u8(0).u8(0).vec3(f32::NAN, 0.0, 0.0).f32(1.0).u16(4).u16(KEEP).0,
        B::default().u8(0).u8(0).vec3(0.0, f32::INFINITY, 0.0).f32(1.0).u16(4).u16(KEEP).0,
        B::default().u8(0).u8(0).vec3(1e30, 0.0, 0.0).f32(1.0).u16(4).u16(KEEP).0,
        B::default().u8(10).text("x").f64(f64::NAN).0,
        // too large, unknown material, no size, a size that overflows
        fill_ball(1e20, 4),
        fill_ball(1.0, 60_000),
        frame.clone().u32(0).u32(1).u32(1).u16(4).u16(KEEP).0,
        frame.clone().u32(u32::MAX).u32(u32::MAX).u32(2).u16(4).u16(KEEP).0,
        // a direction of zero
        B::default().u8(0).u8(2).vec3(1.0, 1.0, 1.0).vec3(0.0, 0.0, 0.0).f32(1.0).f32(1.0).u16(4).u16(KEEP).0,
        // a block without its voxels, bytes that are left over
        B::default().u8(1).frame(24.0, 6.0, 24.0).u32(9).u32(9).u32(9).u16(1).0,
        [fill_ball(1.0, 4), vec![0]].concat(),
        // names with wrong letters; a value of another pack
        B::default().u8(6).text("../../secret").vec3(1.0, 1.0, 1.0).0,
        B::default().u8(8).text("").vec3(1.0, 1.0, 1.0).f32(1.0).0,
        B::default().u8(10).text("other:score").f64(1.0).0,
        // text that is no text
        B::default().u8(9).u16(3).u8(0xff).u8(0xfe).u8(0xff).f32(1.0).u8(0).0,
    ];
    let w = world(Ground::Flat);
    for action in cases {
        let mut h = host("wrong", &sender(&action, 2));
        assert_eq!(h.tick(&w, 0.05, &[]), [], "{action:?}");
        assert_eq!(state(&h, "wrong"), ScriptState::On);
        assert_eq!(h.save().values.len(), 0);
        assert_eq!(h.take_messages().len(), 1, "{action:?}");
    }
}

/// A small generator, so that the test does the same every time.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn hostile_random_actions_and_questions() {
    // The script reads random numbers of the game as actions and questions.
    let body = "
        (loop $fill
            (i32.store (i32.add (i32.const 1024) (i32.mul (local.get $i) (i32.const 4))) (call $random))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br_if $fill (i32.lt_u (local.get $i) (i32.const 100))))
        (i32.store8 (i32.const 1024) (i32.rem_u (call $random) (i32.const 12)))
        (i32.store8 (i32.const 1025) (i32.rem_u (call $random) (i32.const 3)))
        (drop (call $act (i32.const 1024) (i32.rem_u (call $random) (i32.const 400))))
        (drop (call $ask (i32.const 1024) (i32.rem_u (call $random) (i32.const 100))
            (i32.const 4096) (i32.const 60000)))";
    let mut w = world(Ground::Flat);
    let mut h = host("noise", &script(body));
    play(&mut h, &mut w, vec![], 3000);
    assert_eq!(state(&h, "noise"), ScriptState::On);
}

#[test]
fn hostile_damaged_files_never_crash() {
    let w = world(Ground::Flat);
    let bean = Event::ItemUsed {
        item: "scripted_example:bean".into(),
        at: w.middle(),
        dir: glam::Vec3::NEG_Y,
    };
    let mut seed = 0x1234_5678_9abc_def1;
    let mut ran = 0;
    for _ in 0..250 {
        let mut wasm = EXAMPLE.to_vec();
        // Most damage goes into the code, where a wrong number still makes a correct file.
        for _ in 0..1 + next(&mut seed) % 3 {
            let at = next(&mut seed) as usize % wasm.len();
            wasm[at] = next(&mut seed) as u8;
        }
        if next(&mut seed).is_multiple_of(10) {
            wasm.truncate(next(&mut seed) as usize % wasm.len());
        }
        let mut h = host("scripted_example", &wasm);
        for i in 0..6 {
            let events = if i == 1 { vec![bean.clone()] } else { vec![] };
            h.tick(&w, 0.05, &events);
        }
        ran += u32::from(state(&h, "scripted_example") == ScriptState::On);
    }
    println!("{ran} of 250 damaged scripts still ran");
    assert!(ran > 10, "the damage should not always be found while loading");
}

#[test]
fn hostile_many_bad_scripts_do_not_freeze_the_game() {
    let w = world(Ground::Flat);
    let mut h = ScriptHost::default();
    for i in 0..20 {
        h.add(&format!("loop_{i}"), "Loop", &script("(loop $l (br $l))"));
    }
    h.start_world(1, None);
    // The first tick has more room, and all of them use it to the end.
    for _ in 0..4 {
        let start = Instant::now();
        h.tick(&w, 0.05, &[]);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("a tick with 20 endless loops: {ms:.1} ms");
        // Very wide, because other programs run on this computer and tests are not optimized.
        assert!(ms < 1500.0);
    }
    assert!(h.scripts().iter().all(|s| matches!(s.state, ScriptState::Paused(_))));
}
