use glam::{IVec3, Quat, Vec3};
use proptest::prelude::*;
use std::fs;
use std::path::PathBuf;
use tp_core::{Cause, Mat, MatDef, MatKind, MatTable, Piece, VoxelGrid, Walker, testkit};
use tp_save::*;

const SIZE: [u32; 3] = [32, 32, 32];

/// The "generator": the same call gives the same world.
fn generate(t: &MatTable) -> VoxelGrid {
    let mut w = testkit::flat_64(t);
    w.set_sea_level(20);
    w
}

/// Materials of the game plus two of a mod.
fn modded() -> (MatTable, Mat, Mat) {
    let mut t = testkit::materials();
    let log = t.add(MatDef::plain("frostwood:frost_log")).unwrap();
    let ice = t.add(MatDef::plain("frostwood:pale_ice")).unwrap();
    (t, log, ice)
}

fn save_of(t: &MatTable, generated: &VoxelGrid, world: &VoxelGrid, bodies: Vec<SavedBody>) -> SaveData {
    SaveData {
        generator_version: 1,
        seed: 42,
        size: SIZE,
        packs: vec![("core".into(), "1.0.0".into())],
        materials: material_names(t),
        tick: 12_345,
        player: Some(Walker::player(Vec3::new(3.0, 8.0, 5.0))),
        look: Vec3::X,
        bodies,
        bricks: changed_bricks(generated, world),
        burning: vec![[1, 2, 3]],
        fixtures_open: vec![true, false],
        sim_state: vec![9, 8, 7, 0, 255],
        best_height: 13.5,
    }
}

fn body(m: Mat) -> SavedBody {
    let mut grid = testkit::block(IVec3::new(4, 12, 4), m);
    grid.set(IVec3::new(1, 1, 1), Mat::HEART);
    SavedBody {
        piece: Piece { grid, origin: IVec3::new(10, 40, 10), burning: vec![IVec3::ONE], cause: Cause::Cut },
        pos: Vec3::new(2.5, 10.0, 2.5),
        rot: Quat::from_rotation_z(0.3),
        vel: Vec3::new(1.0, -2.0, 0.0),
        spin: Vec3::Y,
        is_heart: false,
    }
}

/// Play a bit: dig, build with a mod block, pour water.
fn play(t: &MatTable, w: &mut VoxelGrid, log: Mat) {
    w.fill_box(IVec3::new(40, 24, 40), IVec3::new(52, 32, 52), Mat::AIR);
    w.fill_box(IVec3::new(60, 32, 60), IVec3::new(64, 56, 64), log);
    w.fill_box(IVec3::new(80, 32, 80), IVec3::new(88, 40, 88), testkit::mat(t, "planks"));
    w.set(IVec3::new(41, 24, 41), Mat::WATER);
    w.set(IVec3::new(200, 100, 7), testkit::mat(t, "lamp"));
}

fn load(bytes: &[u8], mut t: MatTable) -> (SaveData, MatTable, VoxelGrid) {
    let mut s = decode(bytes).unwrap();
    s.made_by(1).unwrap();
    match_materials(&mut s, &mut t).unwrap();
    let mut w = generate(&t);
    apply_bricks(&s, &mut w).unwrap();
    (s, t, w)
}

#[test]
fn save_round() {
    let (t, log, _) = modded();
    let generated = generate(&t);
    let mut world = generated.clone();
    play(&t, &mut world, log);
    let first = save_of(&t, &generated, &world, vec![body(log)]);
    assert!(first.bricks.len() < 40, "only changed bricks: {}", first.bricks.len());
    let bytes = encode(&first);
    assert!(bytes.len() < 4_000, "{} bytes", bytes.len());

    let (second, t2, world2) = load(&bytes, t.clone());
    assert_eq!(second, first);
    assert_eq!(world2.hash(), world.hash());
    let again = save_of(&t2, &generate(&t2), &world2, second.bodies.clone());
    assert_eq!(encode(&again), bytes, "save, load, save gives the same bytes");

    // The mod is removed: its blocks keep their names and turn pink.
    let (gone, t3, world3) = load(&bytes, testkit::materials());
    let missing = world3.get(IVec3::new(60, 40, 60));
    assert_eq!(t3.get(missing).key, "frostwood:frost_log");
    assert_eq!(t3.get(missing).color_a, [255, 0, 200]);
    assert!(t3.find("frostwood:pale_ice").is_none(), "unused names are not added");
    assert_eq!(world3.get(IVec3::new(41, 24, 41)), Mat::WATER);
    assert_eq!(gone.bodies[0].piece.grid.get(IVec3::ZERO), missing);
    assert_eq!(gone.bodies[0].piece.grid.get(IVec3::ONE), Mat::HEART);
    let without = encode(&save_of(&t3, &generate(&t3), &world3, gone.bodies.clone()));

    // The mod returns, this time with other numbers: so do the blocks.
    let mut back = testkit::materials();
    let ice = back.add(MatDef { kind: MatKind::Solid, ..MatDef::plain("frostwood:pale_ice") }).unwrap();
    let new_log = back.add(MatDef::plain("frostwood:frost_log")).unwrap();
    assert!(ice != new_log && new_log != log);
    let (returned, t4, world4) = load(&without, back);
    assert_eq!(world4.get(IVec3::new(60, 40, 60)), new_log);
    assert_eq!(returned.bodies[0].piece.grid.get(IVec3::ZERO), new_log);
    assert_eq!(world4.solid_count(), world.solid_count());
    assert_eq!(t4.len(), testkit::materials().len() + 2);
}

/// A bigger mix of bricks survives byte for byte.
#[test]
fn save_round_many_random_edits() {
    let t = testkit::materials();
    let generated = generate(&t);
    let mut world = generated.clone();
    for i in 0..20_000u64 {
        let r = tp_core::hash_u64(3, i, IVec3::ZERO, 0);
        let at = IVec3::new((r % 256) as i32, ((r >> 8) % 64) as i32, ((r >> 16) % 256) as i32);
        world.set(at, Mat((r >> 40) as u8 % t.len() as u8));
    }
    let first = save_of(&t, &generated, &world, Vec::new());
    let bytes = encode(&first);
    let (second, _, world2) = load(&bytes, t.clone());
    assert_eq!(world2.hash(), world.hash());
    assert_eq!(encode(&second), bytes);
}

#[test]
fn damaged_and_strange_files_give_errors() {
    let (t, log, _) = modded();
    let generated = generate(&t);
    let mut world = generated.clone();
    play(&t, &mut world, log);
    let good = encode(&save_of(&t, &generated, &world, vec![body(log)]));
    assert!(decode(b"").is_err());
    assert!(decode(b"TPS1").is_err());
    assert!(decode(b"hello, this is no save at all").is_err());
    for cut in 0..good.len() {
        assert!(decode(&good[..cut]).is_err(), "cut at {cut}");
    }
    for i in 0..good.len() {
        let mut b = good.clone();
        b[i] ^= 0x40;
        assert!(decode(&b).is_err(), "flipped byte {i}");
    }
    assert!(decode(&as_newer(&good)).unwrap_err().to_string().contains("newer"));
}

#[test]
fn wrong_contents_are_refused() {
    let t = testkit::materials();
    let base = save_of(&t, &generate(&t), &generate(&t), Vec::new());
    let refused = |f: &dyn Fn(&mut SaveData)| {
        let mut s = base.clone();
        f(&mut s);
        decode(&encode(&s)).is_err()
    };
    assert!(!refused(&|_| ()));
    assert!(refused(&|s| s.size = [0, 32, 32]));
    assert!(refused(&|s| s.size = [100_000, 32, 32]));
    assert!(refused(&|s| s.bricks = vec![(32 * 32 * 32, tp_core::Brick::EMPTY)]));
    assert!(refused(&|s| s.bricks = vec![(5, tp_core::Brick::EMPTY), (5, tp_core::Brick::EMPTY)]));
    assert!(refused(&|s| s.look = Vec3::NAN));
    assert!(refused(&|s| s.player = Some(Walker::player(Vec3::INFINITY))));

    // A material number without a name.
    let mut s = base.clone();
    s.bricks = vec![(0, tp_core::Brick::Uniform(Mat(200)))];
    assert!(match_materials(&mut s, &mut testkit::materials()).is_err());
    assert!(base.made_by(2).is_err());
    let mut small = VoxelGrid::new(glam::UVec3::splat(8));
    assert!(apply_bricks(&base, &mut small).is_err());
}

/// The check number of the header, written out again so that the test can forge files.
fn check_number(version: u16, packed: &[u8]) -> u64 {
    let mix = |h: u64, n: u64| (h ^ n).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    let start = mix(mix(0xcbf2_9ce4_8422_2325, version as u64), packed.len() as u64);
    let (words, rest) = packed.as_chunks::<8>();
    let h = words.iter().fold(start, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| mix(h, b as u64))
}

/// The same file as a later version of the game would mark it.
fn as_newer(bytes: &[u8]) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[4] = 9;
    let check = check_number(9, &b[14..]);
    b[6..14].copy_from_slice(&check.to_le_bytes());
    b
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]
    #[test]
    fn any_bytes_are_safe_to_open(mut bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = decode(&bytes);
        // Also with a correct header and check number around random contents.
        let mut head = b"TPS1\x01\x00".to_vec();
        head.extend_from_slice(&check_number(1, &bytes).to_le_bytes());
        head.append(&mut bytes);
        let _ = decode(&head);
    }
}

/// A folder of this test inside the build folder.
fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn names(dir: &PathBuf) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    out.sort();
    out
}

#[test]
fn files_keep_the_last_three() {
    let t = testkit::materials();
    let mut s = save_of(&t, &generate(&t), &generate(&t), Vec::new());
    let dir = folder("keep");
    assert!(read_latest(&dir).unwrap().is_none(), "no folder is no save");
    fs::create_dir_all(&dir).unwrap();
    assert!(read_latest(&dir).unwrap().is_none());
    // Files of the player are not ours.
    fs::write(dir.join("notes.txt"), "mine").unwrap();
    fs::write(dir.join("save_house.tps"), "mine too").unwrap();
    for tick in 1..=5 {
        s.tick = tick;
        let path = write_file(&dir, &s).unwrap();
        assert!(path.ends_with(format!("save_{tick:06}.tps")));
    }
    assert_eq!(
        names(&dir),
        ["notes.txt", "save_000003.tps", "save_000004.tps", "save_000005.tps", "save_house.tps"]
    );
    assert_eq!(read_latest(&dir).unwrap().unwrap().tick, 5);

    // A damaged newest save and a left over half file: the one before is read.
    fs::write(dir.join("save_000005.tps"), b"TPS1 broken").unwrap();
    fs::write(dir.join("save_000006.tmp"), b"half").unwrap();
    assert_eq!(read_latest(&dir).unwrap().unwrap().tick, 4);
    s.tick = 7;
    assert!(write_file(&dir, &s).unwrap().ends_with("save_000007.tps"));
    assert!(!names(&dir).contains(&"save_000006.tmp".to_string()));
    assert_eq!(read_latest(&dir).unwrap().unwrap().tick, 7);

    // A save of a newer version is not skipped over.
    fs::write(dir.join("save_000008.tps"), as_newer(&encode(&s))).unwrap();
    assert!(read_latest(&dir).unwrap_err().to_string().contains("newer"));

    // Only damaged saves: an error, not "no save".
    for n in names(&dir) {
        if n.starts_with("save_0") {
            fs::write(dir.join(n), b"rubbish").unwrap();
        }
    }
    assert!(read_latest(&dir).is_err());
    fs::remove_dir_all(&dir).unwrap();
}
