//! Tests of the round planet: it is always the same, it stands still, everything can be
//! reached, and each of its six Topplestones falls in its own way.

use glam::{IVec3, Vec3};
use std::collections::{HashMap, HashSet, VecDeque};
use tp_beasts::Strider;
use tp_break::{Budget, Quake, ReachMap, after_edit, take_out};
use tp_core::*;
use tp_data::{PackFile, PackSet};
use tp_physics::{Bodies, PhysOut, STEP};
use tp_worldgen::{Climate, Landmarks, PlanetSize, Way, WorldKind, climate_at, climate_pack, generate_world};

/// The packs of the game and the pack of the climates.
fn packs() -> PackSet {
    let read = |path: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/");
        PackFile { path: path.into(), text: std::fs::read_to_string(format!("{dir}{path}")).expect(path) }
    };
    let mut files: Vec<PackFile> = [
        "core/pack.toml",
        "core/materials.toml",
        "core/items.toml",
        "core/world.toml",
        "core/prefabs/boulder.toml",
        "core/prefabs/bush.toml",
        "core/prefabs/oak.toml",
        "core/prefabs/oak_small.toml",
        "core/prefabs/oak_tall.toml",
        "core/creatures/tumbleback.toml",
    ]
    .map(read)
    .into();
    files.extend(climate_pack());
    let packs = PackSet::from_files(&files, None);
    assert!(packs.problems.is_empty(), "{:?}", packs.problems);
    packs
}

fn made(seed: u64, size: PlanetSize) -> (PackSet, VoxelGrid, Landmarks) {
    let packs = packs();
    let (w, m) = generate_world(seed, WorldKind::Planet(size), &packs);
    (packs, w, m)
}

const DIRS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

#[test]
fn planet_same() {
    let stored = [(PlanetSize::Test, 3291022834078407562_u64), (PlanetSize::Small, 3670336819833892074)];
    let mut got = Vec::new();
    for (size, _) in stored {
        let (_, a, m) = made(1, size);
        let (_, b, n) = made(1, size);
        assert_eq!(a.hash(), b.hash(), "{size:?}");
        assert!(m == n);
        got.push((size, a.hash()));
    }
    assert_ne!(made(2, PlanetSize::Test).1.hash(), got[0].1, "another seed, another planet");
    assert_eq!(got, stored, "raise GENERATOR_VERSION when a planet changes on purpose");
}

/// Why a new planet could start to move by itself: the first voxel found for each rule.
fn restless(packs: &PackSet, w: &VoxelGrid) -> Vec<String> {
    let t = &packs.mats;
    let info = *w.info();
    let free = |v: IVec3| matches!(t.kind(w.get(v)), MatKind::Air | MatKind::Liquid | MatKind::Sea);
    let mut out = Vec::new();
    let mut seen = [false; 3];
    for (v, m) in moving(packs, w) {
        let open = |d: IVec3| info.step(v, d).is_some_and(|n| w.get(n).is_air());
        let held = DIRS.into_iter().filter(|d| d.y <= 0).any(open);
        let (rule, moves) = match t.kind(m) {
            MatKind::Grain => {
                let below = v - IVec3::Y;
                let beside = |n: i32| below + IVec3::new(n % 3 - 1, 0, n / 3 - 1);
                (0, (0..9).any(|n| info.canon(beside(n)).is_some_and(free)))
            }
            MatKind::Liquid => (1, held),
            _ => (2, held),
        };
        if moves && !seen[rule] {
            seen[rule] = true;
            out.push(format!("{} at {v} would move", t.get(m).key));
        }
    }
    out
}

/// All voxels that could move, without those deep inside of their own kind.
fn moving<'a>(packs: &'a PackSet, w: &'a VoxelGrid) -> impl Iterator<Item = (IVec3, Mat)> + 'a {
    let t = &packs.mats;
    let kinds = |m: &Mat| matches!(t.kind(*m), MatKind::Grain | MatKind::Liquid | MatKind::Sea);
    let bricks = (0..w.chunk_count()).filter(|&c| w.chunk_mask(w.chunk_pos(c)) != 0);
    bricks.filter(|&c| w.info().canon(w.chunk_pos(c) * 32) == Some(w.chunk_pos(c) * 32)).flat_map(move |c| {
        let at = w.chunk_pos(c) * 4;
        (0..64).flat_map(move |n| {
            let b = at + IVec3::new(n & 3, n >> 4, n >> 2 & 3);
            let brick = w.brick_at(b).clone();
            let still = matches!(&brick, Brick::Uniform(m) if !kinds(m));
            (0..if still { 0 } else { 512 }).filter_map(move |i| {
                let p = IVec3::new(i & 7, i >> 6, i >> 3 & 7);
                let m = brick.get(p);
                kinds(&m).then_some((b * 8 + p, m))
            })
        })
    })
}

/// Solid voxels that are not joined to the lowest block through faces.
fn floating(packs: &PackSet, w: &VoxelGrid) -> (u64, Option<IVec3>) {
    let t = &packs.mats;
    let info = *w.info();
    // A brick of one solid material is seen as a whole, the others voxel by voxel.
    let mut whole: HashSet<u32> = HashSet::new();
    let mut parts: HashMap<u32, [u64; 8]> = HashMap::new();
    let mut todo: VecDeque<IVec3> = VecDeque::new();
    let visit = |v: IVec3, whole: &mut HashSet<u32>, parts: &mut HashMap<u32, [u64; 8]>, todo: &mut VecDeque<IVec3>| {
        if !t.is_solid(w.get(v)) {
            return;
        }
        let Some(i) = w.brick_index_of_voxel(v) else { return };
        if matches!(w.brick(i), Brick::Uniform(_)) {
            if whole.insert(i) {
                todo.push_back(v);
            }
        } else {
            let p = v & 7;
            let seen = &mut parts.entry(i).or_default()[p.y as usize];
            let bit = 1u64 << (p.x + p.z * 8);
            if *seen & bit == 0 {
                *seen |= bit;
                todo.push_back(v);
            }
        }
    };
    for a in info.areas() {
        for n in 0..1024 {
            let v = IVec3::new(a.x * 32 + n % 32, 0, a.z * 32 + n / 32);
            visit(v, &mut whole, &mut parts, &mut todo);
        }
    }
    while let Some(v) = todo.pop_front() {
        let i = w.brick_index_of_voxel(v).expect("inside");
        if whole.contains(&i) {
            let lo = w.brick_pos(i) * 8;
            for d in DIRS {
                for n in 0..64 {
                    let (a, b) = (n & 7, n >> 3);
                    let p = if d.x != 0 {
                        IVec3::new(if d.x > 0 { 7 } else { 0 }, a, b)
                    } else if d.y != 0 {
                        IVec3::new(a, if d.y > 0 { 7 } else { 0 }, b)
                    } else {
                        IVec3::new(a, b, if d.z > 0 { 7 } else { 0 })
                    };
                    if let Some(to) = info.step(lo + p, d) {
                        visit(to, &mut whole, &mut parts, &mut todo);
                    }
                }
            }
        } else {
            for d in DIRS {
                if let Some(to) = info.step(v, d) {
                    visit(to, &mut whole, &mut parts, &mut todo);
                }
            }
        }
    }
    let (mut n, mut first) = (0, None);
    for c in 0..w.chunk_count() {
        let chunk = w.chunk_pos(c);
        if w.chunk_mask(chunk) == 0 || info.canon(chunk * 32) != Some(chunk * 32) {
            continue;
        }
        for k in 0..64 {
            let b = chunk * 4 + IVec3::new(k & 3, k >> 4, k >> 2 & 3);
            let Some(i) = w.brick_index(b) else { continue };
            match w.brick(i) {
                Brick::Uniform(m) => {
                    if t.is_solid(*m) && !whole.contains(&i) {
                        n += 512;
                        first = first.or(Some(b * 8));
                    }
                }
                brick => {
                    let seen = parts.get(&i).copied().unwrap_or_default();
                    for q in 0..512 {
                        let p = IVec3::new(q & 7, q >> 6, q >> 3 & 7);
                        if t.is_solid(brick.get(p)) && seen[p.y as usize] >> (p.x + p.z * 8) & 1 == 0 {
                            n += 1;
                            first = first.or(Some(b * 8 + p));
                        }
                    }
                }
            }
        }
    }
    (n, first)
}

#[test]
fn planet_quiet() {
    let mut cases: Vec<(u64, PlanetSize)> = (1..5).map(|s| (s, PlanetSize::Test)).collect();
    cases.push((1, PlanetSize::Small));
    quiet(&cases);
}

/// The same for many small planets. Takes some minutes.
#[test]
#[ignore = "slow: run it after a change of the generator"]
fn planet_quiet_many() {
    let cases: Vec<_> = (5..100).map(|s| (s, PlanetSize::Test)).collect();
    quiet(&cases);
}

/// And for planets of the sizes that are played. Takes some minutes.
#[test]
#[ignore = "slow: run it after a change of the generator"]
fn planet_quiet_large() {
    let mut cases = vec![(1, PlanetSize::Big), (2, PlanetSize::Big)];
    cases.extend((2..9).map(|s| (s, PlanetSize::Small)));
    quiet(&cases);
}

fn quiet(cases: &[(u64, PlanetSize)]) {
    // Three at a time, to keep the memory small.
    let next = std::sync::atomic::AtomicUsize::new(0);
    // All of them are looked at before the test fails, so that one run shows everything.
    let bad = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while let Some(&(seed, size)) = cases.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let (packs, w, _) = made(seed, size);
                    let moving = restless(&packs, &w);
                    let (n, first) = floating(&packs, &w);
                    if n > 0 || !moving.is_empty() {
                        let what = first.map(|v| &packs.mats.get(w.get(v)).key);
                        let text = format!("{size:?} seed {seed}: {moving:?}, {n} floating, first at {first:?} {what:?}");
                        println!("{text}");
                        bad.lock().unwrap().push(text);
                    }
                }
            });
        }
    });
    assert_eq!(bad.into_inner().unwrap(), Vec::<String>::new());
}

/// Shares of land for each climate, with places spread evenly over the ball.
#[test]
fn planet_has_six_climates_and_a_sea() {
    for seed in 1..6 {
        let (packs, w, m) = made(seed, PlanetSize::Small);
        let (mut share, mut sea, mut high) = (HashMap::new(), 0, 0i32);
        let mut own: HashMap<Climate, HashSet<String>> = HashMap::new();
        let n = 6000;
        for i in 0..n {
            let y = 1.0 - (i as f32 + 0.5) * 2.0 / n as f32;
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let r = (1.0 - y * y).sqrt();
            let up = Vec3::new(r * c, y, r * s);
            let climate = climate_at(seed, PlanetSize::Small, up);
            *share.entry(climate).or_insert(0) += 1;
            let top = testkit::ground_at(&w, &packs.mats, up * 100.0);
            sea += (w.get(top) == Mat::SEA) as i32;
            high = high.max(top.y - w.info().sea_level);
            own.entry(climate).or_default().insert(packs.mats.get(w.get(top - IVec3::Y)).key.clone());
        }
        let sea = sea as f32 / n as f32;
        println!("seed {seed}: sea {:.0} %, highest {} m, {share:?}", sea * 100.0, high / 4);
        assert!((0.15..0.55).contains(&sea), "{sea}");
        for c in Climate::ALL {
            assert!(share.get(&c).is_some_and(|&k| k > n / 16), "{c:?} is too small: {share:?}");
            assert!(climate_at(seed, PlanetSize::Small, c.middle()) == c);
        }
        for (c, ground) in [
            (Climate::Dunes, "climates:red_rock"),
            (Climate::Jungle, "climates:lush_grass"),
            (Climate::Meadow, "core:grass"),
            (Climate::Frost, "climates:snow"),
            (Climate::Lagoon, "climates:reef"),
            (Climate::Ashland, "climates:ember"),
        ] {
            assert!(own[&c].contains(ground), "{c:?} has no {ground}: {:?}", own[&c]);
        }
        assert_eq!(m.regions.len(), 6);
        assert!(m.regions.iter().filter(|r| r.lake.is_some()).count() >= 3, "lakes");
        assert!(m.ruins.len() >= 6 && m.caves.len() >= 4, "{} ruins, {} caves", m.ruins.len(), m.caves.len());
    }
}

/// Can a walker (3 voxels wide, 8 high) stand with its middle column here?
fn stands(t: &MatTable, w: &VoxelGrid, v: IVec3) -> bool {
    let at = |x: i32, y: i32, z: i32| t.is_solid(w.get(v + IVec3::new(x, y, z)));
    let mut held = false;
    for n in 0..9 {
        let (x, z) = (n % 3 - 1, n / 3 - 1);
        held |= at(x, -1, z);
        if (0..8).any(|y| at(x, y, z)) {
            return false;
        }
    }
    held
}

/// Every place within `far` metres that can be walked or swum to: 0.5 m up, 1 m down.
fn walk(t: &MatTable, w: &VoxelGrid, from: IVec3, far: f32) -> HashSet<IVec3> {
    let info = *w.info();
    let from = info.canon(from).expect("a place on the planet");
    let start = (-2..6).map(|y| from + IVec3::Y * y).find(|&v| stands(t, w, v));
    let start = start.unwrap_or_else(|| panic!("nobody can stand at {from}"));
    let middle = info.center(start);
    let mut seen = HashSet::from([start]);
    let mut todo = VecDeque::from([start]);
    while let Some(v) = todo.pop_front() {
        for d in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let Some(side) = info.step(v, d) else { continue };
            for dy in [2, 1, 0, -1, -2, -3, -4] {
                let n = side + IVec3::Y * dy;
                if n.y < 1 || n.y > w.size_voxels().y - 9 || !stands(t, w, n) {
                    continue;
                }
                if info.center(n).distance(middle) < far && seen.insert(n) {
                    todo.push_back(n);
                }
                break;
            }
        }
    }
    seen
}

fn near(info: &WorldInfo, places: &HashSet<IVec3>, goal: Vec3, within: f32) -> bool {
    places.iter().any(|&p| info.center(p).distance(goal) <= within)
}

#[test]
fn planet_walk() {
    for (seed, size) in [(1, PlanetSize::Small), (2, PlanetSize::Small), (3, PlanetSize::Test)] {
        let (packs, w, m) = made(seed, size);
        let info = *w.info();
        let t = &packs.mats;
        let places = walk(t, &w, info.voxel_at(m.player + info.up_at(m.player) * 0.1), 90.0);
        // The door of the hut is shut.
        let door = info.center(m.fixtures[0].shut_cells[0].0);
        for (name, goal, within) in [("hut", door, 1.5), ("beach", m.beach, 1.5), ("cave", m.cave, 2.0)] {
            assert!(near(&info, &places, goal, within), "{size:?} {seed}: no way to the {name}");
        }
        for s in &m.stones {
            // Every tower can be entered and climbed, up to the Heart.
            let heart = info.center(s.heart);
            let up = info.up_at(heart);
            let roof = from_roof(&w, t, s);
            let foot = s.min.y;
            let low = roof.iter().map(|v| v.y).min().unwrap();
            println!("{size:?} {seed} {:?}: from the roof down to {} voxels above the foot", s.way, low - foot);
            let outside = roof.iter().any(|&v| {
                let side = info.center(v) - heart;
                (side - up * side.dot(up)).length() > 5.0
            });
            // The one on legs has its door high above the ground, and ice shuts the frozen one.
            assert!(outside || matches!(s.way, Way::Walks | Way::Frozen), "{size:?} {seed}: nobody gets into or out of the tower that is {:?}", s.way);
            assert!(low < heart_layer(s) - 20, "the stairs lead down to the door");
            if s.way == Way::Buried {
                assert!(low < foot - 30, "the bottom of the shaft can be reached and left");
                let far = roof.iter().map(|&v| info.center(v).distance(heart)).fold(0.0, f32::max);
                assert!(far > 45.0 || size == PlanetSize::Test && far > 25.0, "the way through the mountain is open: {far}");
            }
        }
    }
}

fn heart_layer(s: &tp_worldgen::Stone) -> i32 {
    s.heart.y
}

/// All places that can be reached from the roof of a tower. A gap in the battlements can be cut
/// off by the hole of the stairs, so the largest region counts.
fn from_roof(w: &VoxelGrid, t: &MatTable, s: &tp_worldgen::Stone) -> HashSet<IVec3> {
    let c = s.heart - IVec3::Y * 4;
    let mut best = HashSet::new();
    for n in 0..13 * 13 * 2 {
        let v = c + IVec3::new(n % 13 - 6, n / 169, n / 13 % 13 - 6);
        if stands(t, w, v) && !best.contains(&v) {
            let set = walk(t, w, v, 60.0);
            if set.len() > best.len() {
                best = set;
            }
        }
        if best.len() > 5000 {
            break;
        }
    }
    best
}

#[test]
fn planet_stones_have_room() {
    for (seed, size) in [(1, PlanetSize::Small), (4, PlanetSize::Small), (2, PlanetSize::Test), (1, PlanetSize::Big)] {
        let (_, w, m) = made(seed, size);
        let info = *w.info();
        assert_eq!(m.stones.len(), 6);
        let ways: HashSet<Way> = m.stones.iter().map(|s| s.way).collect();
        assert_eq!(ways.len(), 6, "each one stands in another way");
        for r in &m.regions {
            let s = &m.stones[r.stone];
            assert_eq!(s.way, Way::of(r.climate));
            assert!(info.fits(s.min - 16, (s.max + 16).with_y(s.max.y)), "{:?}", s.way);
            for n in 0..8 {
                assert_eq!(w.get(s.heart + IVec3::new(n & 1, n >> 1 & 1, n >> 2)), Mat::HEART);
            }
            assert_eq!(s.heart.y + 2, s.max.y, "the Heart is the highest part");
            assert!(s.max.y + 4 < w.size_voxels().y, "sky above the Heart");
            // High enough to wake: it has to fall 8 m.
            let place = info.center(s.heart);
            for n in 0..8 {
                let side = |b: i32| if n >> b & 1 == 0 { 1.0 } else { -1.0 };
                let point = Vec3::new(side(0), side(1), side(2)).normalize() * place.length();
                let far = if size == PlanetSize::Test { 24.0 } else { 40.0 };
                assert!(point.distance(place) > far, "{size:?} {:?} beside a point where three faces meet", s.way);
            }
        }
        for &p in &m.ruins {
            let v = info.voxel_at(p);
            assert!(info.height(p) > 0.0 && info.fits(v - 30, v + 30), "a ruin beside the missing quarter");
        }
    }
}

struct Game {
    packs: PackSet,
    w: VoxelGrid,
    m: Landmarks,
    reach: ReachMap,
}

impl Game {
    fn new(seed: u64, size: PlanetSize) -> Game {
        let (packs, w, m) = made(seed, size);
        let start = std::time::Instant::now();
        let reach = ReachMap::new(&w, &packs.mats);
        println!("{size:?}: the reach map took {:.2} s", start.elapsed().as_secs_f32());
        Game { packs, w, m, reach }
    }

    /// Removes the voxels and lets the rules work until they rest. Returns what came loose.
    fn cut(&mut self, what: &[IVec3]) -> Vec<Piece> {
        let mut e = Edits::new();
        for &v in what {
            e.set(&mut self.w, v, Mat::AIR);
        }
        let mut all = Vec::new();
        for _ in 0..4000 {
            let parts = after_edit(&self.w, &self.packs.mats, &mut self.reach, &e, Budget::default(), Quake::Calm);
            e = Edits::new();
            for l in parts {
                all.push(take_out(&mut self.w, &l, &mut e));
            }
            if !self.reach.busy() && e.changes.is_empty() {
                return all;
            }
        }
        panic!("the rules never come to rest");
    }

    /// Solid voxels around a tower, by place inside its box: x, layer above its foot, z.
    fn pick(&self, s: &tp_worldgen::Stone, wide: i32, y: std::ops::Range<i32>, f: impl Fn(IVec3, Mat) -> bool) -> Vec<IVec3> {
        let mut out = Vec::new();
        for y in y {
            for z in -wide..20 + wide {
                for x in -wide..20 + wide {
                    let p = IVec3::new(x, y, z);
                    // The box of the one on legs and of the others is 20 wide.
                    let v = s.heart.with_y(s.min.y) + IVec3::new(x - 9, y, z - 9);
                    let m = self.w.get(v);
                    if self.packs.mats.is_solid(m) && f(p, m) {
                        out.push(v);
                    }
                }
            }
        }
        out
    }

    /// Lets the part with the Heart fall. Returns how deep the Heart fell, in metres.
    fn fall(&mut self, parts: Vec<Piece>, heart: IVec3, seconds: u32) -> f32 {
        let t = &self.packs.mats;
        let from = self.w.info().corner(heart + 1);
        let mut b = Bodies::new(Caps::DESKTOP);
        let mut mine = None;
        for p in parts {
            let has = p.grid.filled().any(|(_, m)| m == Mat::HEART);
            assert!(p.grid.solid_count() <= Caps::MAX_BODY_VOXELS);
            if has {
                let at = from - p.home_point();
                println!("  {} voxels with the Heart", p.grid.solid_count());
                mine = b.add(t, p, Vec3::ZERO, Vec3::ZERO).map(|id| (id, at));
            }
        }
        let (id, at) = mine.expect("a part with the Heart");
        let (mut out, none) = (PhysOut::default(), Edits::new());
        let mut low = from.length();
        let mut times = Vec::new();
        for _ in 0..seconds * 60 {
            let begin = std::time::Instant::now();
            b.step(&self.w, t, &none, &mut out);
            times.push(begin.elapsed().as_secs_f64() * 1e3);
            let (pos, turn) = b.pose(id);
            low = low.min((pos + turn * at).length());
            if from.length() - low > 9.0 {
                break;
            }
        }
        let slow = (0..times.len()).max_by(|&a, &b| times[a].total_cmp(&times[b])).unwrap();
        times.sort_by(f64::total_cmp);
        let n = times.len();
        println!("  {:.1} s, steps take {:.2} ms, 1 of 10 more than {:.2}, worst {:.2} (step {slow})", n as f32 * STEP, times[n / 2], times[n * 9 / 10], times[n - 1]);
        from.length() - low
    }
}

fn has_heart(parts: &[Piece]) -> bool {
    parts.iter().any(|p| p.grid.filled().any(|(_, m)| m == Mat::HEART))
}

/// 60 % of the foot, from one side.
fn wedge(g: &Game, s: &tp_worldgen::Stone) -> Vec<IVec3> {
    g.pick(s, 0, 2..7, |p, _| p.x < 13)
}

#[test]
fn planet_each_stone_falls_in_its_own_way() {
    let mut g = Game::new(1, PlanetSize::Small);
    let named = |g: &Game, names: &[&str]| -> Vec<Mat> { names.iter().filter_map(|n| g.packs.mats.find(n)).collect() };
    for s in g.m.stones.clone() {
        println!("{:?}", s.way);
        let parts = match s.way {
            Way::Plain => unreachable!("only on the island"),
            Way::Chained => {
                // Cut from one side it does not tip: the chains hold it upright.
                let cut = wedge(&g, &s);
                let parts = g.cut(&cut);
                assert!(!has_heart(&parts), "the chains hold it");
                let metal = named(&g, &["core:iron", "core:copper"]);
                let chains = g.pick(&s, 14, 20..70, |p, m| metal.contains(&m) && !(0..20).contains(&p.x));
                assert!(chains.len() > 100);
                g.cut(&chains)
            }
            Way::Walks => {
                let legs = g.pick(&s, 4, 4..9, |p, _| p.x < 10);
                g.cut(&legs)
            }
            Way::Roots => {
                let wood = named(&g, &["climates:giant_log"]);
                let one = g.pick(&s, 24, -16..-6, |p, m| p.x < 8 && wood.contains(&m));
                g.cut(&one)
            }
            Way::Frozen => {
                let cut = wedge(&g, &s);
                let parts = g.cut(&cut);
                assert!(!has_heart(&parts), "the ice props it up");
                let ice = named(&g, &["core:ice"]);
                let all = g.pick(&s, 18, 0..60, |_, m| ice.contains(&m));
                g.cut(&all)
            }
            Way::Drowned => {
                let cut = wedge(&g, &s);
                g.cut(&cut)
            }
            Way::Buried => {
                let bridges = g.pick(&s, 12, -6..0, |p, _| {
                    let c = p - 10;
                    c.x.abs().max(c.z.abs()) > 14 && c.x.abs().max(c.z.abs()) < 21
                });
                g.cut(&bridges)
            }
        };
        // Balance is asked again when the foot loses something more: one last bite.
        let mut parts = parts;
        if !has_heart(&parts) {
            println!("  one more bite");
            let bite = g.pick(&s, 0, 2..7, |p, _| p.x == 13);
            parts = g.cut(&bite);
        }
        assert!(has_heart(&parts), "{:?} stands although its way was used", s.way);
        let deep = g.fall(parts, s.heart, 14);
        println!("  the Heart fell {deep:.1} m");
        assert!(deep > 8.0, "{:?}: the Heart fell only {deep} m and does not wake", s.way);
    }
}

/// A bite anywhere at the things that were built, and at the mouths of the caves, brings
/// nothing down by surprise.
#[test]
fn planet_stands_when_touched() {
    for (seed, size) in [(1, PlanetSize::Small), (2, PlanetSize::Test)] {
        let mut g = Game::new(seed, size);
        let info = *g.w.info();
        let mut places: Vec<Vec3> = g.m.ruins.clone();
        places.extend(&g.m.caves);
        places.extend([g.m.hut, g.m.bell, g.m.cave, g.m.pond, g.m.hearth]);
        for s in &g.m.stones {
            let foot = info.center(s.heart.with_y(s.min.y));
            let up = info.up_at(foot);
            places.extend((0..5).map(|n| foot + up * (n as f32 * 5.0 + 1.0)));
        }
        for p in places {
            let up = info.up_at(p);
            let [x, z] = sides_of(up);
            for k in 0..12 {
                // The nearest solid voxel in many directions, one voxel at a time.
                let a = k as f32 * 0.52;
                let dir = x * a.cos() + z * a.sin() + up * (k as f32 * 0.7).sin() * 0.6;
                let Some(hit) = g.w.raycast(&g.packs.mats, p + up * 1.2, dir.normalize(), 12.0) else { continue };
                if hit.mat == Mat::HEART {
                    continue;
                }
                let parts = g.cut(&[hit.voxel]);
                let n: u32 = parts.iter().map(|p| p.grid.solid_count()).sum();
                // A chain that is cut may fall.
                let most = if ["core:iron", "core:copper"].contains(&g.packs.mats.get(hit.mat).key.as_str()) { 400 } else { 150 };
                assert!(n < most, "{size:?} {seed}: {n} voxels fell after one bite at {} ({})", hit.voxel, g.packs.mats.get(hit.mat).key);
            }
        }
    }
}

/// Down through the start country, through the hollow middle and out on the other side.
#[test]
fn planet_can_be_dug_through() {
    dig_through(3, PlanetSize::Test);
}

/// The planets that people play on. `cargo test --release -p tp_worldgen -- --ignored dug`
#[test]
#[ignore = "slow: run it after a change of the generator or of the break rules"]
fn planet_large_can_be_dug_through() {
    dig_through(1, PlanetSize::Small);
    dig_through(1, PlanetSize::Big);
}

fn dig_through(seed: u64, size: PlanetSize) {
    let mut g = Game::new(seed, size);
    let info = *g.w.info();
    let up = info.up_at(g.m.player);
    let far = info.corner(IVec3::new(150, info.size_voxels.y - 1, 150)).length();
    let mut n = 0;
    for side in [up, -up] {
        let mut r = far;
        while r > info.corner(IVec3::new(150, 0, 150)).length() - 0.5 {
            // One bite of the pick after the other, and the rules after each of them.
            let hole: Vec<IVec3> = g.w.ball(side * r, 1.3).into_iter().map(|b| b.0).filter(|&v| g.w.get(v) != Mat::SEA).collect();
            let parts = g.cut(&hole);
            let loose: u32 = parts.iter().map(|p| p.grid.solid_count()).sum();
            assert!(loose < 3000, "{loose} voxels came loose at {r}");
            n += hole.len();
            r -= 0.8;
        }
    }
    println!("{size:?}: {n} voxels dug");
    // A free view from one side to the other.
    let hit = g.w.raycast(&g.packs.mats, up * (far + 1.0), -up, far * 3.0);
    assert!(hit.is_none(), "{hit:?}");
}

#[test]
fn planet_fixtures() {
    for (seed, size) in [(1, PlanetSize::Small), (2, PlanetSize::Test)] {
        let (packs, mut w, m) = made(seed, size);
        use FixtureKind::{Chest, Door, Lever};
        let kinds: Vec<FixtureKind> = m.fixtures.iter().map(|f| f.kind).collect();
        assert_eq!(kinds[..5], [Door, Chest, Door, Lever, Chest]);
        assert_eq!(m.fixtures[3].links, [2]);
        assert!(m.fixtures.len() >= 5 + m.ruins.len(), "every ruin hides a chest");
        for (i, f) in m.fixtures.iter().enumerate() {
            assert!(f.works(&w), "{size:?} fixture {i}");
            let mut f = f.clone();
            for open in [true, false] {
                let plan = f.plan_use(&w).unwrap_or_else(|| panic!("{size:?}: fixture {i} is stuck"));
                for c in &plan {
                    w.set(c.at, c.new);
                }
                f.open = open;
            }
        }
        assert!(packs.creature("core:tumbleback").is_some());
        assert!(m.creatures.len() >= 4, "{}", m.creatures.len());
        for (name, feet) in &m.creatures {
            let info = w.info();
            let up = info.up_at(*feet);
            assert_eq!(name, "core:tumbleback");
            let solid = |h: f32| packs.mats.is_solid(w.get(info.voxel_at(*feet + up * h)));
            assert!(solid(-0.15) && !solid(0.3) && !solid(1.2), "a creature stands on the ground");
        }
    }
}

/// Without the pack of the climates, and without any pack, a planet can still be made.
#[test]
fn planet_without_packs() {
    for packs in [PackSet::builtin(), PackSet::default()] {
        let (w, m) = generate_world(1, WorldKind::Planet(PlanetSize::Test), &packs);
        assert!(w.solid_count() > 1_000_000 && m.stones.len() == 6);
    }
}

/// Every plant of the pack hangs together, or a part of it would fall at the first touch.
#[test]
fn planet_plants_hang_together() {
    let packs = packs();
    for p in &packs.prefabs {
        let (grid, _) = p.build();
        let parts = tp_break::split(&grid);
        assert_eq!(parts.len(), 1, "{} has {} parts", p.key, parts.len());
    }
    assert!(packs.scatter.iter().all(|s| packs.prefab(&s.prefab).is_some()));
}

/// The stone of the dunes walks around its place, upright. Without two of its legs it falls.
#[test]
fn planet_stone_walks() {
    for (seed, size, round) in [(1, PlanetSize::Small, 6.0), (2, PlanetSize::Test, 4.0)] {
        let (packs, mut w, m) = made(seed, size);
        let t = &packs.mats;
        let s = m.stones.iter().find(|s| s.way == Way::Walks).unwrap();
        let (mut walker, leaves) = Strider::wake(&w, t, s.heart, s.min.y).expect("it has four legs");
        walker.round = round;
        let mut e = Edits::new();
        let piece = take_out(&mut w, &tp_break::Loose { leaves, cause: Cause::Cut }, &mut e);
        assert!(piece.grid.solid_count() <= Caps::MAX_BODY_VOXELS);
        walker.born(piece.home_point());
        assert!(walker.has_legs(&piece.grid));
        let mut b = Bodies::new(Caps::DESKTOP);
        let id = b.add(t, piece, Vec3::ZERO, Vec3::ZERO).unwrap();
        b.set_keep(id, true);
        let info = *w.info();
        let start = walker.place();
        let axis = info.up_at(start);
        let (mut out, mut way, mut last) = (PhysOut::default(), 0.0f32, start);
        let (mut upright, mut far, mut times) = (1.0f32, 0.0f32, Vec::new());
        let none = Edits::new();
        for n in 0..60 * 60 {
            let (vel, spin) = walker.step(&w, t, b.pose(id), b.center(id));
            b.lead(id, vel, spin);
            let begin = std::time::Instant::now();
            b.step(&w, t, if n == 0 { &e } else { &none }, &mut out);
            times.push(begin.elapsed().as_secs_f64() * 1e3);
            assert!(out.lost.is_empty() && out.rested.is_empty());
            let up = info.up_at(walker.place());
            upright = upright.min((b.pose(id).1 * axis).dot(up));
            if n % 60 == 0 {
                way += walker.place().distance(last);
                last = walker.place();
                far = far.max(last.distance(start));
            }
        }
        times.sort_by(f64::total_cmp);
        // The body really is where the walker thinks it is.
        let (pos, turn) = b.pose(id);
        let there = pos + turn * (start - b.piece(id).unwrap().home_point());
        println!("{size:?}: {way:.1} m in a minute, {far:.1} m from its place, upright {upright:.3}, steps take {:.2} ms, 1 of 100 more than {:.2}, worst {:.2}", times[1800], times[3564], times[3599]);
        assert!(there.distance(walker.place()) < 1.0, "{there} {}", walker.place());
        assert!(way > 12.0 && far > 2.0 && far < 14.0, "it walks: {way} m, {far} m away");
        assert!(upright > 0.97, "it does not fall over: {upright}");

        if size == PlanetSize::Test {
            continue; // so small and steep that it can lean on a hill
        }
        // Two legs on the same side are cut off.
        let mut grid = b.piece(id).unwrap().grid.clone();
        let foot = start - b.piece(id).unwrap().home_point();
        let [x, z] = sides_of(axis);
        for side in [z, -z] {
            for (v, _) in grid.ball(foot + (x + side) * 2.5 + axis * 1.0, 1.7) {
                grid.set(v, Mat::AIR);
            }
        }
        assert!(!walker.has_legs(&grid));
        assert!(b.set_grid(t, id, grid));
        b.release(id, Vec3::ZERO);
        let heart = info.corner(s.heart + 1) - b.piece(id).unwrap().home_point();
        let height = |b: &Bodies| {
            let (pos, turn) = b.pose(id);
            info.height(pos + turn * heart)
        };
        let from = height(&b);
        let mut low = from;
        let mut slow = 0.0f64;
        for _ in 0..60 * 12 {
            let begin = std::time::Instant::now();
            b.step(&w, t, &none, &mut out);
            let ms = begin.elapsed().as_secs_f64() * 1e3;
            slow = slow.max(ms);
            low = low.min(height(&b));
        }
        println!("  without two legs the Heart falls {:.1} m, worst step {slow:.2} ms", from - low);
        assert!(from - low > 8.0);
    }
}
