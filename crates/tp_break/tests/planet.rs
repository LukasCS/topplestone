//! The three rules on the round planet: over the seams, at the eight points where three faces
//! meet, and right through the lowest layer.

use glam::{IVec3, Vec3};
use tp_break::{Budget, Quake, ReachMap, after_edit, blast, crush, split, take_out};
use tp_core::testkit::{self, mat, materials};
use tp_core::{
    Blast, Cause, Crush, Edits, Effect, Mat, MatTable, Piece, PlanetShape, VoxelGrid, WorldShape,
};

const SHAPE: PlanetShape = PlanetShape::TEST;
/// The first free layer of the bare ball.
const GROUND: i32 = 96;

struct Game {
    t: MatTable,
    w: VoxelGrid,
    reach: ReachMap,
}

impl Game {
    fn new(build: impl FnOnce(&mut VoxelGrid, &MatTable)) -> Game {
        let t = materials();
        let mut w = VoxelGrid::planet(SHAPE);
        for face in 0..6 {
            let corner = SHAPE.atlas(face, IVec3::ZERO);
            w.fill_box(corner, corner + IVec3::new(256, GROUND, 256), mat(&t, "stone"));
        }
        build(&mut w, &t);
        let reach = ReachMap::new(&w, &t);
        Game { t, w, reach }
    }

    /// Edits, then ticks until nothing waits. Returns what came loose.
    fn finish(&mut self, mut e: Edits, mood: Quake) -> Vec<(Cause, Piece)> {
        let mut all = Vec::new();
        for _ in 0..1000 {
            let parts = after_edit(&self.w, &self.t, &mut self.reach, &e, Budget::default(), mood);
            e = Edits::new();
            for l in parts {
                all.push((l.cause, take_out(&mut self.w, &l, &mut e)));
            }
            if !self.reach.busy() {
                return all;
            }
        }
        panic!("the rules never come to rest");
    }

    fn cut(&mut self, lo: IVec3, hi: IVec3) -> Vec<(Cause, Piece)> {
        let mut e = Edits::new();
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    e.set(&mut self.w, IVec3::new(x, y, z), Mat::AIR);
                }
            }
        }
        self.finish(e, Quake::Calm)
    }
}

fn at(face: usize, x: i32, y: i32, z: i32) -> IVec3 {
    SHAPE.atlas(face, IVec3::new(x, y, z))
}

/// Where the mass of a piece was, in metres from the middle of the planet.
fn center(p: &Piece) -> Vec3 {
    let WorldShape::Patch(home) = p.grid.info().shape else { panic!("not a piece of the planet") };
    let sum = p.grid.filled().map(|f| home.point_at_home(f.0, f.0.as_dvec3() + 0.5).as_vec3());
    sum.sum::<Vec3>() / p.grid.solid_count() as f32
}

/// A tower on every kind of place: cut through it falls as one part, with a thread it stands.
#[test]
fn planet_cut_everywhere() {
    for face in 0..6 {
        // In the middle, over each of the four seams.
        for (x, z) in [(120, 120), (-2, 100), (254, 100), (100, -2), (100, 254)] {
            let foot = at(face, x, GROUND, z);
            let mut g = Game::new(|w, t| w.fill_box(foot, foot + IVec3::new(4, 40, 4), mat(t, "stone")));
            let parts = g.cut(foot + IVec3::new(0, 5, 0), foot + IVec3::new(4, 6, 4));
            assert_eq!(parts.len(), 1, "face {face} at {x} {z}");
            assert_eq!((parts[0].0, parts[0].1.grid.solid_count()), (Cause::Cut, 34 * 16));
            assert!(!g.w.get(foot + IVec3::Y * 4).is_air() && g.w.get(foot + IVec3::Y * 6).is_air());
            // It lies where it was: 5.75 m above the ground.
            let up = center(&parts[0].1).length() - SHAPE.radius(GROUND) as f32;
            assert!((up - 5.75).abs() < 0.02, "{up}");
        }
    }
}

/// A beam that goes around one of the eight points is held by both ends, and falls when both
/// are cut. It has three parts on three faces.
#[test]
fn planet_beam_at_a_point_where_three_faces_meet() {
    for face in 0..6 {
        for (cx, cz) in [(0, 0), (255, 0), (0, 255), (255, 255)] {
            let (ax, az) = (if cx == 0 { 1 } else { -1 }, if cz == 0 { 1 } else { -1 });
            let (y, iron) = (GROUND + 8, "iron");
            // On this face a bar from the corner along x; over the seam beside z it goes on.
            let bar = |w: &mut VoxelGrid, t: &MatTable| {
                let m = mat(t, iron);
                for h in 0..4 {
                    for i in 0..12 {
                        for k in 0..4 {
                            // Along both edges of the face, and over both seams.
                            w.set(at(face, cx + ax * i, y + h, cz + az * k), m);
                            w.set(at(face, cx - ax * (1 + i), y + h, cz + az * k), m);
                            w.set(at(face, cx + ax * k, y + h, cz - az * (1 + i)), m);
                        }
                    }
                }
                // Two posts: far out behind each seam.
                for h in 0..8 {
                    for i in 8..12 {
                        for k in 0..4 {
                            w.set(at(face, cx - ax * (1 + i), GROUND + h, cz + az * k), m);
                            w.set(at(face, cx + ax * k, GROUND + h, cz - az * (1 + i)), m);
                        }
                    }
                }
            };
            let mut g = Game::new(bar);
            let all = g.w.solid_count();
            let cut = |g: &mut Game, posts: &[bool]| {
                let mut e = Edits::new();
                for &first in posts {
                    for i in 8..12 {
                        for k in 0..4 {
                            let v = if first {
                                at(face, cx - ax * (1 + i), GROUND + 3, cz + az * k)
                            } else {
                                at(face, cx + ax * k, GROUND + 3, cz - az * (1 + i))
                            };
                            assert!(!e.set(&mut g.w, v, Mat::AIR).is_air());
                        }
                    }
                }
                g.finish(e, Quake::Calm)
            };
            let copy = (g.w.clone(), g.reach.clone());
            // With one post it tips. It must never come down because "nothing holds it".
            let parts = cut(&mut g, &[true]);
            assert_eq!(parts.len(), 1, "face {face}, corner {cx} {cz}");
            assert_eq!(parts[0].0, Cause::Balance, "face {face}, corner {cx} {cz}");
            // Without both it hangs together around the point, and it does so as a body too.
            (g.w, g.reach) = copy;
            let parts = cut(&mut g, &[true, false]);
            assert_eq!(parts.len(), 1, "face {face}, corner {cx} {cz}");
            let (cause, p) = &parts[0];
            assert_eq!(*cause, Cause::Cut);
            assert_eq!(p.grid.solid_count(), all - g.w.solid_count() - 32);
            assert_eq!(split(&p.grid).len(), 1);
        }
    }
}

/// Topples toward the side that was cut, wherever that is on the ball.
#[test]
fn planet_topples_to_the_cut() {
    for (face, x, z) in [(0, 120, 120), (1, -10, 60), (3, 246, 30), (4, 60, 250), (5, 120, -10)] {
        for side in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let foot = at(face, x, GROUND, z);
            let stone = |t: &MatTable| mat(t, "stone");
            let mut g = Game::new(|w, t| {
                testkit::tower(w, foot, 20, 60, 4, stone(t));
            });
            // Cut two thirds away from one side.
            let (mut lo, mut hi) = (foot + IVec3::Y * 4, foot + IVec3::new(20, 7, 20));
            if side.max_element() > 0 { lo += side * 7 } else { hi += side * 7 }
            let parts = g.cut(lo, hi);
            assert!(!parts.is_empty() && parts[0].0 == Cause::Balance, "face {face} {x} {z} {side}");
            // Less than half cut away: it stands.
            let mut g = Game::new(|w, t| testkit::tower(w, foot, 20, 60, 4, stone(t)));
            let (mut lo, mut hi) = (foot + IVec3::Y * 4, foot + IVec3::new(20, 7, 20));
            if side.max_element() > 0 { lo += side * 13 } else { hi += side * 13 }
            assert!(g.cut(lo, hi).is_empty(), "face {face} {x} {z} {side} stands");
        }
    }
}

/// A block of wood reaches as far over a seam as anywhere else.
#[test]
fn planet_reach_over_a_seam() {
    for (face, start) in [(2, 236), (2, 100), (0, 236), (5, 236)] {
        let foot = at(face, start, GROUND, 100);
        // A post of 3 m, then planks sideways: they hang out 6 blocks and no further.
        let mut g = Game::new(|w, t| {
            w.fill_box(foot, foot + IVec3::new(4, 16, 4), mat(t, "oak_log"));
            w.fill_box(foot + IVec3::new(4, 12, 0), foot + IVec3::new(4 + 4 * 6, 16, 4), mat(t, "planks"));
        });
        for i in 1..=6 {
            let leaf: IVec3 = (foot + IVec3::new(4 * i, 12, 0)) >> 2;
            assert_eq!(g.reach.span(leaf), Some(i as u8), "face {face} block {i}");
        }
        let mut e = Edits::new();
        let planks = mat(&g.t, "planks");
        let next = foot + IVec3::new(28, 12, 0);
        assert_eq!(g.reach.level_if_placed(&g.w, &g.t, next >> 2, u64::MAX, planks), 255);
        for i in 0..64 {
            e.set(&mut g.w, next + IVec3::new(i & 3, i >> 4, i >> 2 & 3), planks);
        }
        let parts = g.finish(e, Quake::Calm);
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].0, parts[0].1.grid.solid_count()), (Cause::Reach, 64));
    }
}

/// Blasts are round everywhere, also in a loose piece, and the lowest layer can be broken.
#[test]
fn planet_blast_and_the_lowest_layer() {
    let mut g = Game::new(|_, _| {});
    let effect = Effect { radius: 3.0, power: 500.0, ..Effect::default() };
    let mut sizes = Vec::new();
    for v in [at(0, 128, GROUND, 128), at(1, 0, GROUND, 40), at(2, 0, GROUND, 0), at(4, 255, GROUND, 255)] {
        let place = g.w.info().corner(v);
        let plan = blast(&g.w, &g.t, &Blast { at: place, effect: effect.clone() });
        for c in &plan {
            assert!(g.w.info().center(c.at).distance(place) < 3.0);
            assert_eq!(g.w.info().canon(c.at), Some(c.at));
        }
        sizes.push(plan.len());
    }
    // Half a ball of 2.64 m, where the power is still enough, has 2466 voxels of 25 cm. Near the
    // seams voxels are narrower, so there are more of them.
    assert!((2400..2550).contains(&sizes[0]), "{sizes:?}");
    assert!(sizes.iter().all(|&s| (2400..3700).contains(&s)), "{sizes:?}");
    let plan = crush(&g.w, &g.t, &Crush { at: g.w.info().corner(at(3, 40, GROUND, 0)), power: 500.0, radius_voxels: 3.0 });
    assert!(plan.len() > 30);

    // A shaft of 2 x 2 m right through the crust: nothing else falls.
    let shaft = at(2, 60, 0, 60);
    let parts = g.cut(shaft, shaft + IVec3::new(8, GROUND, 8));
    assert!(parts.is_empty(), "{} parts", parts.len());
    assert!((0..GROUND).all(|y| g.w.get(shaft + IVec3::Y * y).is_air()));
    // A block that loses its foot in the lowest layer: cut free around it, it falls inward.
    let ring = at(2, 120, 0, 120);
    let mut e = Edits::new();
    for y in 0..12 {
        for i in 0..144 {
            let (x, z) = (i % 12, i / 12);
            let inside = (2..10).contains(&x) && (2..10).contains(&z);
            if !inside || y >= 10 || y < 4 {
                e.set(&mut g.w, ring + IVec3::new(x, y, z), Mat::AIR);
            }
        }
    }
    let parts = g.finish(e, Quake::Calm);
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].0, parts[0].1.grid.solid_count()), (Cause::Cut, 8 * 8 * 6));
}

/// A quake shakes an area around a place, also over a seam, and nothing on the other side.
#[test]
fn planet_quake_over_a_seam() {
    let near = at(0, 250, GROUND, 90);
    let far = at(1, 128, GROUND, 128);
    let mut g = Game::new(|w, t| {
        for foot in [near, far] {
            // A greedy tower: 2 x 2 m, 12 m high, cut half through.
            w.fill_box(foot, foot + IVec3::new(10, 48, 8), mat(t, "stone"));
            w.fill_box(foot + IVec3::Y * 8, foot + IVec3::new(4, 10, 8), Mat::AIR);
        }
    });
    let mood = Quake::Shaking { center: g.w.info().corner(at(0, 240, GROUND, 90)), radius: 10.0 };
    assert!(g.finish(Edits::new(), Quake::Calm).is_empty());
    let parts = g.finish(Edits::new(), mood);
    assert_eq!(parts.len(), 1, "only the near one falls");
    let there = g.w.info().center(near);
    assert!(center(&parts[0].1).normalize().distance(there.normalize()) < 0.1);
    assert!(!g.w.get(far + IVec3::Y * 40).is_air());
}

/// Reading a whole planet, and quiet afterwards.
#[test]
fn planet_new_world_is_quiet() {
    let t = materials();
    let w = testkit::planet(&t, SHAPE, 3);
    let start = std::time::Instant::now();
    let mut reach = ReachMap::new(&w, &t);
    println!("reading the test planet: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    assert!(!reach.busy());
    let parts = after_edit(&w, &t, &mut reach, &Edits::new(), Budget::default(), Quake::Calm);
    assert!(parts.is_empty() && !reach.busy());
    let v = testkit::ground_at(&w, &t, Vec3::Y * 40.0);
    assert_eq!(reach.span((v - IVec3::Y) >> 2), Some(0));
}
