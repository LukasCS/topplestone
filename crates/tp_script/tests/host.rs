//! Events, questions, values, reload and the list of mods.

mod common;

use common::*;
use glam::Vec3;
use tp_script::practice::Ground;
use tp_script::*;

#[test]
fn host_can_live_in_an_engine() {
    fn check<T: Send + Sync + 'static>() {}
    check::<ScriptHost>();
}

/// Writes the numbers of all events into the log: "k" and the number.
const TELL: &str = "
    (i32.store8 (i32.const 0) (i32.const 107))
    (i32.store8 (i32.const 1) (i32.add (i32.const 48) (local.get $kind)))
    (call $log (i32.const 0) (i32.const 0) (i32.const 2))";

#[test]
fn host_events_come_in_order() {
    let w = world(Ground::Flat);
    let mut h = host("tell", &script(TELL));
    let piece = PieceInfo { id: 1, at: Vec3::ZERO, speed: Vec3::ZERO, voxels: 9, mats: vec![(4, 9)] };
    let events = [
        Event::PieceLoose { piece: piece.clone() },
        Event::PieceLanded { piece, energy: 1.0 },
        // The game must not send these two: they are left out.
        Event::Start { fresh: true, seed: 0 },
        Event::Tick { dt: 1.0, seconds: 1.0 },
        Event::HeartRaised { at: Vec3::ZERO, height: 3.0 },
    ];
    h.tick(&w, 0.05, &events);
    let said: Vec<String> = h.take_messages().into_iter().map(|m| m.text).collect();
    assert_eq!(said, ["k0", "k3", "k4", "k7", "k1"]);
    h.tick(&w, 0.05, &[]);
    assert_eq!(h.take_messages().len(), 1);
}

#[test]
fn host_a_long_event_goes_on_in_the_next_tick() {
    // Counts to a number that needs about one and a half ticks, then shows a text.
    let count = |to: u64| {
        let memory = "(memory (export \"memory\") 1)
            (data (i32.const 0) \"\\09\\02\\00ok\\00\\00\\80\\3f\\00\")";
        full(
            memory,
            1,
            &format!(
                "(if (i32.eq (local.get $kind) (i32.const 7)) (then
                    (loop $l
                        (local.set $i (i32.add (local.get $i) (i32.const 1)))
                        (br_if $l (i32.lt_u (local.get $i) (i32.const {to}))))
                    (drop (call $act (i32.const 0) (i32.const 10)))))"
            ),
        )
    };
    let w = world(Ground::Flat);
    let mut h = host("slow", &count(300_000));
    h.tick(&w, 0.05, &[]);
    let raised = Event::HeartRaised { at: Vec3::ZERO, height: 1.0 };
    let mut ends = Vec::new();
    for i in 0..6 {
        let events = if i == 0 { vec![raised.clone()] } else { vec![] };
        if !h.tick(&w, 0.05, &events).is_empty() {
            ends.push(i);
        }
    }
    assert_eq!(ends.len(), 1, "it ends once, and nothing of it is lost");
    assert!(ends[0] >= 1, "it needed more than one tick");
    assert_eq!(state(&h, "slow"), ScriptState::On);

    // Three times inside of a minute is too often. After a minute the old ones are forgotten.
    let slow_again = |pause: u32| {
        let mut h = host("slow", &count(300_000));
        h.tick(&w, 0.05, &[]);
        for _ in 0..4 {
            h.tick(&w, 0.05, &[raised.clone()]);
            for _ in 0..pause {
                h.tick(&w, 0.05, &[]);
            }
        }
        state(&h, "slow")
    };
    assert!(matches!(slow_again(10), ScriptState::Paused(_)));
    assert_eq!(slow_again(700), ScriptState::On);
}

#[test]
fn host_values_are_kept_and_only_the_owner_writes_them() {
    // Adds 1 to "n" at every start: question 8, action 10.
    let memory = "(memory (export \"memory\") 1)
        (data (i32.const 0) \"\\08\\01\\00n\")
        (data (i32.const 16) \"\\0a\\01\\00n\")";
    let body = "(if (i32.eqz (local.get $kind)) (then
        (drop (call $ask (i32.const 0) (i32.const 4) (i32.const 20) (i32.const 8)))
        (f64.store align=1 (i32.const 20) (f64.add (f64.load align=1 (i32.const 20)) (f64.const 1)))
        (drop (call $act (i32.const 16) (i32.const 12)))))";
    let wasm = full(memory, 1, body);
    let w = world(Ground::Flat);
    let mut h = host("a", &wasm);
    h.add("b", "B", &wasm);
    h.tick(&w, 0.05, &[]);
    let save = h.save();
    assert_eq!(save.values["a:n"], 1.0);
    assert_eq!(save.values["b:n"], 1.0);
    h.start_world(1, Some(save));
    h.tick(&w, 0.05, &[]);
    assert_eq!(h.save().values["a:n"], 2.0);
    // A pack that is gone keeps its values in the world.
    h.remove("b");
    h.start_world(1, Some(h.save()));
    h.tick(&w, 0.05, &[]);
    assert_eq!((h.save().values["a:n"], h.save().values["b:n"]), (3.0, 2.0));
    // A new world begins at nothing.
    h.start_world(1, None);
    h.tick(&w, 0.05, &[]);
    assert_eq!(h.save().values.len(), 1);
}

#[test]
fn host_switches_and_reload() {
    let w = world(Ground::Flat);
    let mut h = host("m", &script(TELL));
    h.set_on("m", false);
    h.tick(&w, 0.05, &[]);
    assert_eq!((state(&h, "m"), h.take_messages().len()), (ScriptState::Off, 0));
    // A new file does not switch it on, a new world neither.
    h.add("m", "M", &script(TELL));
    h.start_world(2, None);
    assert_eq!(state(&h, "m"), ScriptState::Off);
    h.set_on("m", true);
    h.tick(&w, 0.05, &[]);
    assert_eq!(h.take_messages().len(), 2, "start and tick");
    // A broken new version shows the reason, a repaired one runs again from the start.
    assert!(!h.add("m", "M", b"no"));
    assert!(matches!(state(&h, "m"), ScriptState::Broken(_)));
    h.tick(&w, 0.05, &[]);
    assert!(h.add("m", "M", &script(TELL)));
    h.take_messages();
    h.tick(&w, 0.05, &[]);
    assert_eq!(h.take_messages()[0].text, "k0");
    // Paused scripts start again when they are switched on.
    h.add("m", "M", &script("(loop $l (br $l))"));
    for _ in 0..3 {
        h.tick(&w, 0.05, &[]);
    }
    assert!(matches!(state(&h, "m"), ScriptState::Paused(_)));
    h.set_on("m", true);
    assert_eq!(state(&h, "m"), ScriptState::On);
}

#[test]
fn host_a_failed_event_leaves_nothing_behind() {
    // Sends a correct action and then fails: the action must not happen.
    let memory = "(memory (export \"memory\") 1)
        (data (i32.const 0) \"\\09\\02\\00ok\\00\\00\\80\\3f\\00\")";
    let body = "(drop (call $act (i32.const 0) (i32.const 10))) unreachable";
    let mut h = host("half", &full(memory, 1, body));
    assert_eq!(h.tick(&world(Ground::Flat), 0.05, &[]), []);
}

#[test]
fn host_watches_the_pack_folder() {
    let dir = std::env::temp_dir().join(format!("tp_script_watch_{}", std::process::id()));
    let pack = |id: &str| {
        let folder = dir.join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("pack.toml"), format!("id = \"{id}\"\nname = \"The {id}\"\n")).unwrap();
        folder
    };
    let (a, b) = (pack("a"), pack("b"));
    pack("no_script");
    std::fs::write(a.join("script.wasm"), script(TELL)).unwrap();
    std::fs::write(b.join("script.wasm"), script(TELL)).unwrap();
    let mut h = ScriptHost::default();
    let mut watch = files::Watcher::new(&dir);
    // `b` loads before `a`: this is the order of the packs.
    let order = ["b", "a", "no_script"].map(String::from);
    assert_eq!(watch.update(&order, &mut h), ["b", "a"]);
    assert_eq!(h.scripts()[1].name, "The a");
    assert!(watch.update(&order, &mut h).is_empty(), "nothing changed");
    std::fs::write(a.join("script.wasm"), script("nop")).unwrap();
    assert_eq!(watch.update(&order, &mut h), ["a"]);
    std::fs::remove_file(b.join("script.wasm")).unwrap();
    assert!(watch.update(&order, &mut h).is_empty());
    assert_eq!(h.scripts().len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn host_shapes_agree_with_their_bounds_and_volume() {
    let tilted = Frame::new(Vec3::new(3.0, 4.0, 5.0), Vec3::new(1.0, 2.0, 0.5), Vec3::Z).unwrap();
    let shapes = [
        Shape::Ball { center: Vec3::splat(4.0), radius: 1.5 },
        Shape::Box { frame: tilted, size: [8, 12, 5] },
        Shape::Cylinder { base: Vec3::splat(4.0), up: tilted.up, radius: 1.0, height: 3.0 },
    ];
    for s in shapes {
        let (middle, radius) = s.bounds();
        let mut n = 0;
        for i in 0..64 * 64 * 64 {
            let v = Vec3::new((i % 64) as f32, (i / 64 % 64) as f32, (i / 4096) as f32);
            let p = (v + 0.5) * VOXEL_M;
            if s.contains(p) {
                n += 1;
                assert!(p.distance(middle) <= radius + 1e-4);
            }
        }
        let want = s.volume();
        assert!((n as f32 - want).abs() < want * 0.12, "{s:?}: {n} voxels, expected {want}");
    }
    let p = Vec3::new(2.0, 7.0, 1.0);
    assert!(tilted.point(tilted.voxels(p)).distance(p) < 1e-4);
    assert!((tilted.side.cross(tilted.up) - tilted.front).length() < 1e-5);
}
