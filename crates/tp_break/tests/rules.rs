//! The tests of design chapter 18 for this crate, and the promises of chapters 6 and 7.1.

use glam::{IVec3, UVec3, Vec3};
use tp_break::{Budget, HILL_LEAVES, Loose, Quake, ReachMap, after_edit, blast, crush, split, take_out};
use tp_core::testkit::{self, flat_64, mat, materials, tower};
use tp_core::{
    Blast, Caps, Cause, Change, Crush, Edits, Effect, Mat, MatTable, Piece, SupportView, VoxelGrid,
    voxel_center, voxel_corner,
};

/// Ground of the test world: the lowest free voxel layer.
const GROUND: i32 = 32;

struct Game {
    t: MatTable,
    w: VoxelGrid,
    reach: ReachMap,
}

fn v(x: i32, y: i32, z: i32) -> IVec3 {
    IVec3::new(x, y, z)
}

impl Game {
    fn new(build: impl FnOnce(&mut VoxelGrid, &MatTable)) -> Game {
        let t = materials();
        let mut w = flat_64(&t);
        build(&mut w, &t);
        let reach = ReachMap::new(&w, &t);
        Game { t, w, reach }
    }

    fn fill(&mut self, lo: IVec3, hi: IVec3, m: Mat) -> Edits {
        let mut e = Edits::new();
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    e.set(&mut self.w, v(x, y, z), m);
                }
            }
        }
        e
    }

    fn tick(&mut self, e: &Edits, mood: Quake) -> Vec<Loose> {
        after_edit(&self.w, &self.t, &mut self.reach, e, Budget::default(), mood)
    }

    /// One edit, then ticks until nothing waits. Returns the parts and takes them out.
    fn edit(&mut self, lo: IVec3, hi: IVec3, m: Mat) -> Vec<(Loose, Piece)> {
        let e = self.fill(lo, hi, m);
        self.finish(e, Quake::Calm)
    }

    fn cut(&mut self, lo: IVec3, hi: IVec3) -> Vec<(Loose, Piece)> {
        self.edit(lo, hi, Mat::AIR)
    }

    fn finish(&mut self, mut e: Edits, mood: Quake) -> Vec<(Loose, Piece)> {
        let mut all = Vec::new();
        for _ in 0..1000 {
            let parts = self.tick(&e, mood);
            e = Edits::new();
            for l in parts {
                let p = take_out(&mut self.w, &l, &mut e);
                all.push((l, p));
            }
            if !self.reach.busy() {
                return all;
            }
        }
        panic!("the rules never come to rest");
    }
}

/// Centre of mass of a piece in world voxels.
fn center(t: &MatTable, p: &Piece) -> Vec3 {
    let (mut sum, mut mass) = (Vec3::ZERO, 0.0);
    for (at, m) in p.grid.filled() {
        sum += ((p.origin + at).as_vec3() + 0.5) * t.voxel_mass(m);
        mass += t.voxel_mass(m);
    }
    sum / mass
}

#[test]
fn break_cut_slit() {
    let foot = v(64, GROUND, 64);
    let mut g = Game::new(|w, t| w.fill_box(foot, foot + v(4, 40, 4), mat(t, "stone")));
    let parts = g.cut(foot + v(0, 5, 0), foot + v(4, 6, 4));
    assert_eq!(parts.len(), 1);
    let (l, p) = &parts[0];
    assert_eq!((l.cause, l.count(), p.grid.solid_count()), (Cause::Cut, 34 * 16, 34 * 16));
    assert_eq!(p.origin, foot + v(0, 6, 0));
    assert_eq!(g.w.get(foot + v(0, 4, 0)), mat(&g.t, "stone"));
    assert!(g.w.get(foot + v(0, 6, 0)).is_air());
}

#[test]
fn break_cut_leaves_a_thread() {
    // One voxel is enough for rule 1. Balance decides here, and the thread is in the middle.
    let foot = v(64, GROUND, 64);
    let mut g = Game::new(|w, t| w.fill_box(foot, foot + v(3, 20, 3), mat(t, "iron")));
    let at = foot.y + 6;
    let mut e = g.fill(foot + v(0, 6, 0), foot + v(3, 7, 3), Mat::AIR);
    let iron = mat(&g.t, "iron");
    e.set(&mut g.w, v(foot.x + 1, at, foot.z + 1), iron);
    assert!(g.finish(e, Quake::Calm).is_empty());
    let parts = g.cut(v(foot.x + 1, at, foot.z + 1), v(foot.x + 2, at + 1, foot.z + 2));
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0.count(), 13 * 9);
}

#[test]
fn break_hill_stands() {
    let mut g = Game::new(|w, t| {
        // A step pyramid, 40 m wide and 16 m high.
        for i in 0..16 {
            w.fill_box(v(i * 4 + 40, GROUND + i * 4, i * 4 + 40), v(216 - i * 4, GROUND + i * 4 + 4, 216 - i * 4), mat(t, "stone"));
        }
    });
    // A tunnel of 3 x 3 m right through, dug metre by metre.
    let small = Budget { leaves: 2 * HILL_LEAVES, spans: 5_000 };
    for x in 0..64 {
        let e = g.fill(v(x * 4, GROUND, 122), v(x * 4 + 4, GROUND + 12, 134), Mat::AIR);
        let parts = after_edit(&g.w, &g.t, &mut g.reach, &e, small, Quake::Calm);
        assert!(parts.is_empty(), "{} voxels came loose at {x}", parts[0].count());
        // 13 voxel layers changed, and the balance rule looks at 12 in one tick.
        let parts = after_edit(&g.w, &g.t, &mut g.reach, &Edits::new(), small, Quake::Calm);
        assert!(parts.is_empty() && !g.reach.busy(), "over the budget at {x}");
    }
}

fn old_tower(g: &mut VoxelGrid, t: &MatTable) -> IVec3 {
    let foot = v(100, GROUND, 100);
    tower(g, foot, 20, 96, 4, mat(t, "old_stone"));
    foot
}

#[test]
fn break_topple_side() {
    // Cut 60 % of each of the four sides: the centre must lie beyond the remaining feet.
    for side in 0..4 {
        let mut foot = IVec3::ZERO;
        let mut g = Game::new(|w, t| foot = old_tower(w, t));
        let (lo, hi) = match side {
            0 => (v(0, 4, 0), v(12, 6, 20)),
            1 => (v(8, 4, 0), v(20, 6, 20)),
            2 => (v(0, 4, 0), v(20, 6, 12)),
            _ => (v(0, 4, 8), v(20, 6, 20)),
        };
        let parts = g.cut(foot + lo, foot + hi);
        assert_eq!(parts.len(), 1, "side {side}");
        let (l, p) = &parts[0];
        assert_eq!(l.cause, Cause::Balance);
        assert!(l.count() > 23_000 && l.count() < Caps::MAX_BODY_VOXELS);
        // The body stands on the rest of the wall like on a hinge, at the bottom of the cut.
        assert_eq!(p.origin.y, foot.y + 4);
        let c = center(&g.t, p);
        let mut feet = Vec::new();
        for (at, _) in p.grid.filled().filter(|f| f.0.y == 0) {
            let at = at + p.origin;
            assert!(!g.w.get(at - IVec3::Y).is_air(), "a foot without ground");
            feet.push(at);
        }
        let past = match side {
            0 => feet.iter().all(|f| c.x < f.x as f32),
            1 => feet.iter().all(|f| c.x > f.x as f32 + 1.0),
            2 => feet.iter().all(|f| c.z < f.z as f32),
            _ => feet.iter().all(|f| c.z > f.z as f32 + 1.0),
        };
        assert!(past, "side {side}: centre {c}");
    }
}

#[test]
fn break_half_cut_stands() {
    let mut foot = IVec3::ZERO;
    let mut g = Game::new(|w, t| foot = old_tower(w, t));
    let count = g.w.solid_count();
    assert!(g.cut(foot + v(0, 4, 0), foot + v(6, 6, 20)).is_empty());
    assert_eq!(g.w.solid_count(), count - 2 * (6 * 20 - 2 * 12));
    // Going on to 60 % brings it down.
    assert_eq!(g.cut(foot + v(6, 4, 0), foot + v(12, 6, 20)).len(), 1);
}

#[test]
fn break_tree_falls_to_the_notch() {
    let foot = v(100, GROUND, 100);
    let mut g = Game::new(|w, t| {
        let mid = foot + v(2, 30, 2);
        for i in 0..24 * 24 * 24 {
            let at = v(i % 24, i / 576, i / 24 % 24) - 12;
            if (at * at).element_sum() < 130 {
                w.set(mid + at, mat(t, "leaves"));
            }
        }
        w.fill_box(foot, foot + v(4, 28, 4), mat(t, "oak_log"));
    });
    assert!(g.cut(foot + v(0, 4, 0), foot + v(1, 6, 4)).is_empty(), "a small notch");
    let parts = g.cut(foot + v(1, 4, 0), foot + v(3, 6, 4));
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0.cause, Cause::Balance);
    assert!(center(&g.t, &parts[0].1).x < foot.x as f32 + 3.0);
}

#[test]
fn break_table_needs_three_legs() {
    let at = v(80, GROUND, 80);
    let legs = [v(0, 0, 0), v(16, 0, 0), v(0, 0, 16), v(16, 0, 16)];
    let mut g = Game::new(|w, t| {
        for l in legs {
            w.fill_box(at + l, at + l + v(4, 12, 4), mat(t, "planks"));
        }
        w.fill_box(at + v(0, 12, 0), at + v(20, 16, 20), mat(t, "planks"));
    });
    assert!(g.cut(at + legs[0], at + legs[0] + v(4, 4, 4)).iter().all(|p| p.0.count() <= 128));
    let parts = g.cut(at + legs[1], at + legs[1] + v(4, 4, 4));
    assert_eq!(parts[0].0.cause, Cause::Balance);
    assert!(parts[0].0.count() > 1600);
}

#[test]
fn break_reach() {
    // A cliff and a beam of single blocks, placed one after the other.
    let wall = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| w.fill_box(wall, wall + v(12, 24, 12), mat(t, "stone")));
    let stone = mat(&g.t, "stone");
    let beam = |i: i32| wall + v(12 + 4 * i, 16, 4);
    for i in 0..6 {
        let level = g.reach.level_if_placed(&g.w, &g.t, beam(i) >> 2, u64::MAX, stone);
        assert_eq!(level, ((i + 1) * 254 / 6) as u8);
        assert!(g.edit(beam(i), beam(i) + 4, stone).is_empty(), "block {i}");
        assert_eq!(g.reach.span(beam(i) >> 2), Some(i as u8 + 1));
    }
    assert_eq!(g.reach.level_if_placed(&g.w, &g.t, beam(6) >> 2, u64::MAX, stone), 255);
    let parts = g.edit(beam(6), beam(6) + 4, stone);
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].0.cause, parts[0].0.count()), (Cause::Reach, 64));
    assert_eq!(parts[0].1.origin, beam(6));

    // Without the first block all others fall, as one piece.
    let parts = g.cut(beam(0), beam(0) + 4);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0.count(), 5 * 64);
}

#[test]
fn break_reach_longer_way_round() {
    // A bridge of 12 blocks holds from both sides. Without one side only 6 stay.
    let a = v(40, GROUND, 80);
    let mut g = Game::new(|w, t| {
        let stone = mat(t, "stone");
        w.fill_box(a, a + v(12, 16, 12), stone);
        w.fill_box(a + v(60, 0, 0), a + v(72, 16, 12), stone);
        w.fill_box(a + v(12, 12, 4), a + v(60, 16, 8), stone);
    });
    let block = |i: i32| (a + v(12 + 4 * i, 12, 4)) >> 2;
    assert_eq!((g.reach.span(block(0)), g.reach.span(block(5))), (Some(1), Some(6)));
    assert_eq!((g.reach.span(block(6)), g.reach.span(block(11))), (Some(6), Some(1)));
    let parts = g.cut(block(11) * 4, block(11) * 4 + 4);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0.count(), 5 * 64);
    assert_eq!(g.reach.span(block(5)), Some(6));
}

#[test]
fn break_flat_cut_inside_blocks() {
    // A cut only one voxel high, in the middle of a layer of blocks, separates them for
    // rule 3 as well: the clay above it (reach 3) may not hang out 8 m.
    let lo = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| w.fill_box(lo, lo + v(80, 16, 16), mat(t, "clay")));
    let parts = g.cut(lo + v(0, 5, 0), lo + v(32, 6, 16));
    let lost: u32 = parts.iter().map(|p| p.0.count()).sum();
    assert!(lost >= 5 * 4 * 16 * 10, "{lost} voxels");
    assert!(!g.w.get(lo + v(31, 8, 8)).is_air(), "near the rest it holds");
}

#[test]
fn break_things_may_rest_anywhere() {
    // A carpet of wool (reach 3) and one chiselled voxel at the end of a 6 m deck of planks.
    let wall = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        w.fill_box(wall, wall + v(8, 16, 8), mat(t, "planks"));
        w.fill_box(wall + v(8, 12, 0), wall + v(32, 16, 8), mat(t, "planks"));
    });
    let wool = mat(&g.t, "wool_red");
    assert!(g.edit(wall + v(8, 16, 0), wall + v(32, 17, 8), wool).is_empty());
    let lamp = wall + v(31, 17, 3);
    let m = mat(&g.t, "stone");
    assert_eq!(g.reach.level_if_placed(&g.w, &g.t, lamp >> 2, 1 << 23, m), 254);
    assert!(g.edit(lamp, lamp + 1, m).is_empty());
    // The same voxel in free air falls.
    assert_eq!(g.edit(lamp + v(0, 5, 0), lamp + v(1, 6, 1), m).len(), 1);
}

#[test]
fn break_sand_carries_but_does_not_hold() {
    let at = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        w.fill_box(at, at + v(4, 4, 4), mat(t, "sand"));
        w.fill_box(at + v(0, 4, 0), at + v(4, 8, 4), mat(t, "stone"));
    });
    assert_eq!(g.reach.span((at >> 2) + IVec3::Y), Some(0));
    // Sand holds nothing from the side and nothing from above.
    let stone = mat(&g.t, "stone");
    let sand = mat(&g.t, "sand");
    let high = at + v(0, 8, 0);
    g.edit(high, high + 4, sand);
    assert_eq!(g.edit(high + v(4, 0, 0), high + v(8, 4, 4), stone).len(), 1);
    // Without the sand the stone on it falls.
    let parts = g.cut(at, at + 4);
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].0.cause, parts[0].1.origin), (Cause::Cut, at + v(0, 4, 0)));
    assert_eq!(g.w.get(high), sand, "falling sand is not our business");
}

#[test]
fn break_sand_in_a_box_does_not_hold_the_box() {
    // A closed box full of sand on a post. The sand carries the lid, but not itself.
    let at = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        w.fill_box(at + v(4, 0, 4), at + v(8, 12, 8), mat(t, "planks"));
        w.fill_box(at + v(0, 12, 0), at + v(12, 24, 12), mat(t, "planks"));
        w.fill_box(at + v(2, 14, 2), at + v(10, 22, 10), mat(t, "sand"));
    });
    let parts = g.cut(at + v(4, 8, 4), at + v(8, 9, 8));
    assert_eq!(parts.iter().map(|p| p.0.count()).sum::<u32>(), 12 * 12 * 12 - 512 + 3 * 16);
}

#[test]
fn break_new_world_is_quiet() {
    // Impossible overhangs stay until somebody edits next to them.
    let at = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        w.fill_box(at, at + v(4, 20, 4), mat(t, "dirt"));
        w.fill_box(at + v(4, 16, 0), at + v(44, 20, 4), mat(t, "dirt"));
    });
    assert!(g.tick(&Edits::new(), Quake::Calm).is_empty());
    // Digging somewhere else, and building next to it, changes nothing.
    assert!(g.cut(at + v(0, -4, 20), at + v(8, 0, 28)).is_empty());
    let dirt = mat(&g.t, "dirt");
    assert!(g.edit(at + v(24, 20, 0), at + v(28, 24, 4), dirt).is_empty());
    // One voxel out of its far end: it breaks off, up to the 2 m that dirt can hang out.
    let parts = g.cut(at + v(43, 16, 0), at + v(44, 17, 1));
    assert!(!parts.is_empty());
    assert_eq!(g.reach.span((at + v(8, 16, 0)) >> 2), Some(2));
    assert!(g.w.get(at + v(12, 16, 0)).is_air());
}

#[test]
fn break_landed_piece_stays() {
    let mut g = Game::new(|_, _| {});
    let stone = mat(&g.t, "stone");
    // A long plate that stands on one voxel, far out of balance.
    let mut e = Edits::new();
    e.set(&mut g.w, v(80, GROUND, 80), stone);
    for i in 0..400 {
        e.set(&mut g.w, v(80 + i % 100, GROUND + 1, 80 + i / 100), stone);
    }
    g.reach.settle(&g.w, &g.t, &e.changes);
    for _ in 0..5 {
        assert!(g.tick(&Edits::new(), Quake::Calm).is_empty());
    }
    // Handing over the same edits by mistake does no harm either.
    g.reach.settle(&g.w, &g.t, &e.changes);
    assert!(g.tick(&e, Quake::Calm).is_empty());
    // The next edit next to it wakes the rules.
    let parts = g.cut(v(120, GROUND + 1, 80), v(121, GROUND + 2, 81));
    assert!(!parts.is_empty());
}

#[test]
fn break_support_added_in_time() {
    // A large plate loses its only post. The search needs several ticks. If the post comes
    // back before it ends, nothing falls. If it does not, the whole plate falls at once.
    for back in [true, false] {
        let at = v(60, GROUND, 60);
        let mut g = Game::new(|w, t| {
            w.fill_box(at + v(0, 20, 0), at + v(120, 24, 120), mat(t, "iron"));
            w.fill_box(at + v(60, 0, 60), at + v(64, 20, 64), mat(t, "iron"));
        });
        let small = Budget { leaves: 100, spans: 50 };
        let iron = mat(&g.t, "iron");
        let (lo, hi) = (at + v(60, 0, 60), at + v(64, 20, 64));
        let mut e = g.fill(lo, hi, Mat::AIR);
        let mut parts = Vec::new();
        for tick in 0..400 {
            parts.extend(after_edit(&g.w, &g.t, &mut g.reach, &e, small, Quake::Calm));
            assert!(tick > 4 || parts.is_empty() && g.reach.busy());
            e = if tick == 4 && back { g.fill(lo, hi, iron) } else { Edits::new() };
            if !parts.is_empty() {
                break;
            }
        }
        let count: u32 = parts.iter().map(Loose::count).sum();
        assert_eq!(count, if back { 0 } else { 120 * 120 * 4 });
        assert!(!back || !g.reach.busy());
    }
}

#[test]
fn break_large_part_is_cut() {
    // 24 x 24 x 100 voxels = 57,600 voxels, higher than 8 m chunks.
    let at = v(68, GROUND, 68);
    let mut g = Game::new(|w, t| w.fill_box(at, at + v(24, 100, 24), mat(t, "stone")));
    let parts = g.cut(at, at + v(24, 2, 24));
    assert!(parts.len() > 2);
    assert_eq!(parts.iter().map(|p| p.0.count()).sum::<u32>(), 24 * 24 * 98);
    assert!(parts.iter().all(|p| p.0.count() <= Caps::MAX_BODY_VOXELS));
    // A thin pole, 150 voxels high, becomes two.
    let at = v(160, GROUND, 160);
    let mut g = Game::new(|w, t| w.fill_box(at, at + v(4, 151, 4), mat(t, "iron")));
    let parts = g.cut(at, at + v(4, 1, 4));
    assert_eq!(parts.iter().map(|p| p.0.count()).collect::<Vec<_>>(), [75 * 16, 75 * 16]);
}

/// A post of 1 m width with an arm: allowed by rule 3, but only in balance when the arm
/// has a counterweight.
fn arm(g: &mut Game, at: IVec3, left: i32, right: i32) {
    let stone = mat(&g.t, "stone");
    assert!(g.edit(at, at + v(4, 32, 4), stone).is_empty());
    if left + right > 0 {
        let lo = at + v(-4 * left, 28, 0);
        assert!(g.edit(lo, at + v(4 + 4 * right, 32, 4), stone).is_empty(), "building never tips");
    }
}

#[test]
fn break_quake_picks_the_greedy() {
    let mut g = Game::new(|_, _| {});
    let (good, bad, far) = (v(100, GROUND, 100), v(140, GROUND, 140), v(240, GROUND, 240));
    arm(&mut g, good, 3, 3);
    arm(&mut g, bad, 0, 2);
    arm(&mut g, far, 0, 2);
    // 5 blocks out: fine for stone (6), too far in a quake (4).
    let long = v(100, GROUND, 160);
    arm(&mut g, long, 5, 5);
    // A wide tower.
    let safe = v(140, GROUND, 90);
    let brick = mat(&g.t, "brick");
    assert!(g.edit(safe, safe + v(16, 48, 16), brick).is_empty());

    let quake = Quake::Shaking { center: voxel_corner(v(128, GROUND, 128)), radius: 24.0 };
    let parts = g.finish(Edits::new(), quake);
    let has = |g: &Game, at: IVec3| !g.w.get(at).is_air();
    assert!(has(&g, good + v(14, 30, 0)) && has(&g, good + v(-10, 30, 0)), "in balance");
    assert!(!has(&g, bad + v(10, 30, 0)), "out of balance");
    assert!(has(&g, far + v(10, 30, 0)), "outside the quake");
    assert!(!has(&g, long + v(22, 30, 0)) && !has(&g, long + v(-18, 30, 0)), "too long");
    assert!(has(&g, safe + v(8, 46, 8)), "a sensible tower stands");
    assert!(parts.iter().any(|p| p.0.cause == Cause::Balance));
    assert!(parts.iter().any(|p| p.0.cause == Cause::Reach));
    // Afterwards the old limits count again.
    assert!(g.finish(Edits::new(), Quake::Calm).is_empty());
    let stone = mat(&g.t, "stone");
    assert_ne!(g.reach.level_if_placed(&g.w, &g.t, (long + v(20, 28, 0)) >> 2, u64::MAX, stone), 255);
}

#[test]
fn break_burning_house_collapses() {
    // Planks vanish one by one, as in a fire. In the end nothing may hang in the air.
    let at = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        tower(w, at, 24, 16, 2, mat(t, "planks"));
        w.fill_box(at + v(0, 16, 0), at + v(24, 18, 24), mat(t, "thatch"));
    });
    let planks = mat(&g.t, "planks");
    let mut all: Vec<IVec3> = g.w.filled().filter(|f| f.1 == planks).map(|f| f.0).collect();
    all.sort_by_key(|&v| (tp_core::hash_u64(5, 0, v, 0), v.to_array()));
    let mut fallen = 0;
    let mut e = Edits::new();
    for burnt in all.chunks(8) {
        for &at in burnt {
            if g.w.get(at) == planks {
                e.set(&mut g.w, at, Mat::AIR);
            }
        }
        let parts = g.tick(&e, Quake::Calm);
        e = Edits::new();
        for l in &parts {
            fallen += l.count();
            take_out(&mut g.w, l, &mut e);
        }
    }
    g.finish(e, Quake::Calm);
    assert!(fallen > 500, "{fallen}");
    assert!(g.w.filled().all(|f| f.0.y < GROUND), "something is left in the air");
}

#[test]
fn break_support_view() {
    let wall = v(80, GROUND, 80);
    let mut g = Game::new(|w, t| {
        w.fill_box(wall, wall + v(4, 16, 4), mat(t, "stone"));
        w.fill_box(wall + v(4, 12, 0), wall + v(28, 16, 4), mat(t, "stone"));
    });
    let min = (wall >> 2) - 1;
    let view = g.reach.view(&g.w, &g.t, min, UVec3::new(10, 6, 3));
    assert_eq!(view.levels.len(), 180);
    let leaf = wall >> 2;
    assert_eq!(view.level(leaf), 0);
    assert_eq!(view.level(leaf + v(1, 3, 0)), 42);
    assert_eq!(view.level(leaf + v(6, 3, 0)), SupportView::LIMIT);
    assert_eq!(view.level(leaf + v(1, 0, 0)), SupportView::NOTHING);
    // While the ground shakes, the same view warns.
    let quake = Quake::Shaking { center: voxel_corner(wall), radius: 24.0 };
    g.tick(&Edits::new(), quake);
    assert_eq!(g.reach.view(&g.w, &g.t, min, UVec3::new(10, 6, 3)).level(leaf + v(2, 3, 0)), 127);
}

#[test]
fn blast_shape() {
    let t = materials();
    let reach_in = |name: &str| {
        let mut w = VoxelGrid::for_voxels(IVec3::splat(48));
        w.fill_box(IVec3::ZERO, w.size_voxels(), mat(&t, name));
        w.fill_box(v(0, 0, 0), v(48, 20, 48), Mat::BEDROCK);
        let at = voxel_center(v(24, 24, 24));
        let b = Blast { at, effect: Effect { radius: 3.0, power: 100.0, ..Effect::default() } };
        let plan = blast(&w, &t, &b);
        assert!(plan.iter().all(|c| c.old == mat(&t, name) && c.new == Mat::AIR && c.at.y >= 20));
        let far = plan.iter().map(|c| voxel_center(c.at).distance(at)).fold(0.0, f32::max);
        let limit = 3.0 * (1.0 - t.toughness(mat(&t, name)) as f32 / 100.0);
        assert!(far < limit && far > limit - 0.25, "{name}: {far} of {limit}");
        far
    };
    let (wood, stone) = (reach_in("planks"), reach_in("stone"));
    assert!(wood > stone + 0.5);
    let mut w = VoxelGrid::for_voxels(IVec3::splat(16));
    w.fill_box(IVec3::ZERO, IVec3::splat(16), mat(&t, "iron"));
    let b = Blast { at: Vec3::splat(2.0), effect: Effect { radius: 3.0, power: 100.0, ..Effect::default() } };
    assert!(blast(&w, &t, &b).is_empty(), "iron is too tough");
}

#[test]
fn blast_converts() {
    let t = materials();
    let (ice, glass) = (mat(&t, "ice"), mat(&t, "glass"));
    let mut w = VoxelGrid::for_voxels(IVec3::splat(16));
    w.fill_box(v(0, 0, 0), v(16, 4, 16), Mat::BEDROCK);
    w.fill_box(v(0, 4, 0), v(16, 8, 16), Mat::WATER);
    w.fill_box(v(0, 8, 0), v(16, 16, 16), glass);
    let effect = Effect {
        radius: 1.5,
        convert: vec![(Mat::WATER, ice), (Mat::BEDROCK, ice)],
        ..Effect::default()
    };
    let plan = blast(&w, &t, &Blast { at: Vec3::new(2.0, 1.0, 2.0), effect });
    assert!(!plan.is_empty());
    assert!(plan.iter().all(|c| c.old == Mat::WATER && c.new == ice));
    // Bad numbers from a pack do nothing.
    for radius in [0.0, -1.0, f32::NAN] {
        let effect = Effect { radius, power: 9.0, ..Effect::default() };
        assert!(blast(&w, &t, &Blast { at: Vec3::ONE, effect }).is_empty());
    }
}

#[test]
fn blast_under_a_tower() {
    let mut foot = IVec3::ZERO;
    let mut g = Game::new(|w, t| foot = old_tower(w, t));
    // Two jars on one side: the tower comes down and the ground stays.
    let ground = g.w.solid_count();
    let mut e = Edits::new();
    for z in [5, 15] {
        let effect = Effect { radius: 3.0, power: 100.0, ..Effect::default() };
        let b = Blast { at: voxel_corner(foot + v(4, 4, z)), effect };
        let plan = blast(&g.w, &g.t, &b);
        assert!(plan.len() > 100);
        e.apply(&mut g.w, &plan);
    }
    let parts = g.finish(e, Quake::Calm);
    let toppled: u32 = parts.iter().map(|p| p.0.count()).sum();
    println!("{} parts, {toppled} voxels", parts.len());
    assert!(g.w.solid_count() < ground);
    assert!(parts.iter().map(|p| p.0.count()).max().unwrap_or(0) < Caps::MAX_BODY_VOXELS);
}

#[test]
fn break_crush() {
    let t = materials();
    let mut w = VoxelGrid::for_voxels(IVec3::splat(16));
    w.fill_box(IVec3::ZERO, v(16, 8, 16), mat(&t, "old_stone"));
    w.fill_box(IVec3::ZERO, v(16, 2, 16), Mat::BEDROCK);
    // 24 tons at 5 m/s: 300,000 J, radius 2.47 voxels, power 49: just not enough for stone 50.
    let weak = Crush::from_energy(voxel_corner(v(8, 8, 8)), 300_000.0).unwrap();
    assert!(crush(&w, &t, &weak).is_empty());
    let hard = Crush::from_energy(voxel_corner(v(8, 8, 8)), 700_000.0).unwrap();
    let plan = crush(&w, &t, &hard);
    assert!(plan.len() > 30 && plan.iter().all(|c| c.old == mat(&t, "old_stone")));
    assert!(plan.iter().all(|c: &Change| (c.at.as_vec3() + 0.5).distance(Vec3::splat(8.0)) <= 3.3));
}

#[test]
fn break_split() {
    let t = materials();
    let mut g = testkit::block(v(30, 4, 4), mat(&t, "planks"));
    let whole = split(&g);
    assert_eq!(whole.len(), 1);
    assert_eq!((whole[0].origin, whole[0].grid.hash()), (IVec3::ZERO, g.hash()));
    g.fill_box(v(10, 0, 0), v(11, 4, 4), Mat::AIR);
    let parts = split(&g);
    assert_eq!(parts.iter().map(|p| p.grid.solid_count()).collect::<Vec<_>>(), [19 * 16, 160]);
    assert_eq!(parts[0].origin, v(11, 0, 0));
    assert!(parts.iter().all(|p| p.cause == Cause::Impact));
    // Corners do not connect.
    let mut two = VoxelGrid::for_voxels(IVec3::splat(8));
    two.set(v(3, 3, 3), Mat(6));
    two.set(v(4, 4, 3), Mat(6));
    assert_eq!(split(&two).len(), 2);
    assert!(split(&VoxelGrid::for_voxels(IVec3::splat(8))).is_empty());
}

#[test]
fn break_heart_rests_on_the_roof() {
    let mut foot = IVec3::ZERO;
    let mut g = Game::new(|w, t| {
        foot = old_tower(w, t);
        w.fill_box(foot + v(0, 92, 0), foot + v(20, 96, 20), mat(t, "old_stone"));
        w.fill_box(foot + v(9, 96, 9), foot + v(11, 98, 11), Mat::HEART);
    });
    // Scratching the roof next to it does not shake it off.
    assert!(g.cut(foot + v(12, 95, 9), foot + v(14, 96, 11)).is_empty());
    // The tower takes it along.
    let parts = g.cut(foot + v(0, 4, 0), foot + v(12, 6, 20));
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].1.grid.filled().filter(|f| f.1 == Mat::HEART).count(), 8);
}
