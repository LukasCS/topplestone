mod common;

use common::{move_box, tumbleback};
use glam::{IVec3, UVec3, Vec3};
use tp_beasts::{Beast, Deed, Mood, Senses, WINDUP_SECONDS};
use tp_core::{Crush, Mat, MatTable, VOXEL_M, VoxelGrid, Walker, testkit, voxel_at, voxel_center};

/// Ground top of `testkit::flat_64` in metres.
const GROUND: f32 = 8.0;

/// What the simulation does with a crush. Returns the number of broken voxels.
fn apply(w: &mut VoxelGrid, t: &MatTable, c: &Crush, want: Mat) -> u32 {
    let r = c.radius_voxels;
    let mid = c.at / VOXEL_M;
    let (lo, hi) = (voxel_at(c.at) - r.ceil() as i32 - 1, voxel_at(c.at) + r.ceil() as i32 + 1);
    let mut n = 0;
    for y in lo.y..=hi.y {
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let v = IVec3::new(x, y, z);
                let m = w.get(v);
                if (voxel_center(v) / VOXEL_M - mid).length() <= r && t.breaks(m, c.power) {
                    w.set(v, Mat::AIR);
                    n += u32::from(m == want);
                }
            }
        }
    }
    n
}

struct Scene {
    w: VoxelGrid,
    t: MatTable,
    beast: Beast,
    steps: u64,
}

impl Scene {
    fn new(w: VoxelGrid, t: MatTable, feet: Vec3) -> Scene {
        let beast = Beast::new(&tumbleback(), 1, feet);
        let mut s = Scene { w, t, beast, steps: 0 };
        // Let it settle on the ground.
        s.run(5, &Senses::default());
        s
    }

    fn step(&mut self, senses: &Senses) -> Deed {
        self.steps += 1;
        self.beast.step(&tumbleback(), &self.w, &self.t, senses, move_box, self.steps, 9)
    }

    fn run(&mut self, steps: u32, senses: &Senses) -> Vec<Deed> {
        (0..steps).map(|_| self.step(senses)).collect()
    }

    /// Runs until the charge is over; returns the crush if it hit something.
    fn charge_out(&mut self) -> Option<Crush> {
        for _ in 0..400 {
            let d = self.step(&Senses::default());
            if d.crush.is_some() {
                return d.crush;
            }
            if !matches!(self.beast.mood, Mood::Charge { .. }) {
                return None;
            }
        }
        panic!("the charge never ended: {:?}", self.beast);
    }
}

fn flat() -> (VoxelGrid, MatTable) {
    let t = testkit::materials();
    (testkit::flat_64(&t), t)
}

/// An old stone tower like a Topplestone, its near wall at z = 30 m.
fn tower_scene() -> Scene {
    let (mut w, t) = flat();
    let old = testkit::mat(&t, "old_stone");
    testkit::tower(&mut w, IVec3::new(112, 32, 120), 20, 96, 4, old);
    Scene::new(w, t, Vec3::new(30.5, GROUND, 24.0))
}

#[test]
fn beast_ram() {
    let mut s = tower_scene();
    let old = testkit::mat(&s.t, "old_stone");
    // The player stands in front of the tower, waves the wool, then steps aside.
    let player = Vec3::new(30.5, GROUND, 29.0);
    let wool = Senses { player, red_wool: true, ..Senses::default() };
    s.run(10, &wool);
    assert!(matches!(s.beast.mood, Mood::Charge { .. }), "{:?}", s.beast.mood);
    let start = s.beast.walker.pos;
    s.run(20, &wool);
    assert_eq!(s.beast.walker.pos, start, "it paws the ground before it runs");
    let crush = s.charge_out().expect("it ran into the wall");
    assert!((crush.at.z - 30.0).abs() < 0.5, "crush at the wall: {:?}", crush.at);
    let broke = apply(&mut s.w, &s.t, &crush, old);
    assert!(broke >= 20, "only {broke} voxels of old stone broke");
    assert!(broke < 200);
    assert_eq!(s.beast.mood, Mood::Dizzy);
    // The floor stays whole.
    let grass = testkit::mat(&s.t, "grass");
    assert_eq!(s.w.get(voxel_at(Vec3::new(crush.at.x, GROUND - 0.1, crush.at.z - 0.2))), grass);
    s.run(179, &Senses::default());
    assert_eq!(s.beast.mood, Mood::Dizzy);
    s.run(2, &Senses::default());
    assert_eq!(s.beast.mood, Mood::Graze);
}

#[test]
fn beast_ram_three_times_opens_the_wall() {
    let mut s = tower_scene();
    let old = testkit::mat(&s.t, "old_stone");
    let mut total = 0;
    for ram in 0..3 {
        let from = s.beast.walker.pos;
        let hit = Senses { hurt_from: Some(from + Vec3::Z * 3.0), ..Senses::default() };
        // Wait until it is calm again, walk it back and hit it from the wall side.
        s.beast.mood = Mood::Graze;
        s.beast.carry(Vec3::new(30.5, GROUND, 25.0));
        s.run(3, &Senses::default());
        s.step(&hit);
        s.beast.mood = Mood::Charge { toward: Vec3::new(30.5, GROUND, 33.0) };
        let crush = s.charge_out().expect("wall");
        let broke = apply(&mut s.w, &s.t, &crush, old);
        // Also after a hole is there, every ram takes more of the wall.
        assert!(broke >= 8, "ram {ram} broke only {broke}");
        total += broke;
    }
    assert!(total >= 80, "three rams broke only {total}");
    // There is a way through the near wall (voxels z 120 to 123) at body height.
    let open = (120..124).all(|z| s.w.get(IVec3::new(122, 35, z)).is_air());
    assert!(open, "the wall is not pierced");
}

#[test]
fn a_charge_without_a_wall_ends_after_four_seconds() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(10.0, GROUND, 10.0));
    let hit = Senses { hurt_from: Some(Vec3::new(14.0, GROUND, 10.0)), ..Senses::default() };
    s.step(&hit);
    let start = s.beast.walker.pos;
    let steps = ((WINDUP_SECONDS + 4.0) * 60.0) as u32;
    let deeds = s.run(steps + 2, &Senses::default());
    assert!(deeds.iter().all(|d| d.crush.is_none()));
    assert_eq!(s.beast.mood, Mood::Dizzy);
    let gone = s.beast.walker.pos - start;
    assert!(gone.x > 28.0 && gone.x < 34.0 && gone.z.abs() < 0.5, "it ran {gone}");
}

#[test]
fn it_curls_up_at_a_near_noise_only() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(20.0, GROUND, 20.0));
    let at = s.beast.walker.pos;
    let far = Senses { noise: Some(at + Vec3::X * 17.0), ..Senses::default() };
    s.step(&far);
    assert_eq!(s.beast.mood, Mood::Graze);
    let near = Senses { noise: Some(at + Vec3::X * 15.0), ..Senses::default() };
    assert!(s.step(&near).mood_changed);
    assert_eq!(s.beast.mood, Mood::Alert);
    // More noise does not make the curl longer.
    s.run(121, &near);
    assert!(s.beast.time < 0.1 || s.beast.mood == Mood::Alert);
    s.run(5, &Senses::default());
    assert_ne!(s.beast.mood, Mood::Dizzy);
}

#[test]
fn red_wool_counts_only_within_ten_metres() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(20.0, GROUND, 20.0));
    let at = s.beast.walker.pos;
    s.step(&Senses { player: at + Vec3::X * 11.0, red_wool: true, ..Senses::default() });
    assert_eq!(s.beast.mood, Mood::Graze);
    s.step(&Senses { player: at + Vec3::X * 9.0, red_wool: false, ..Senses::default() });
    assert_eq!(s.beast.mood, Mood::Graze);
    s.step(&Senses { player: at + Vec3::X * 9.0, red_wool: true, ..Senses::default() });
    assert!(matches!(s.beast.mood, Mood::Charge { .. }));
    assert!(!s.beast.hold(), "a charging beast cannot be picked up");
}

#[test]
fn it_can_be_picked_up_and_thrown() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(20.0, GROUND, 20.0));
    assert!(s.beast.hold());
    s.beast.carry(Vec3::new(20.0, GROUND + 2.0, 20.0));
    s.run(60, &Senses::default());
    assert_eq!(s.beast.walker.pos.y, GROUND + 2.0, "a held beast does not fall");
    s.beast.release(Vec3::new(6.0, 4.0, 0.0));
    assert_eq!(s.beast.mood, Mood::Thrown);
    for _ in 0..300 {
        s.step(&Senses::default());
        if s.beast.mood != Mood::Thrown {
            break;
        }
    }
    assert_eq!(s.beast.mood, Mood::Dizzy);
    let p = s.beast.walker.pos;
    assert!(p.x > 23.0 && (p.y - GROUND).abs() < 0.3, "it landed at {p}");
    s.run(100, &Senses::default());
    assert_eq!(s.beast.mood, Mood::Graze);
}

#[test]
fn a_beast_that_leaves_the_world_comes_home() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(3.0, GROUND, 10.0));
    let home = s.beast.home;
    // Hit from inside: it charges over the edge of the world.
    s.step(&Senses { hurt_from: Some(Vec3::new(-20.0, GROUND, 10.0)), ..Senses::default() });
    let mut lowest = f32::MAX;
    for _ in 0..900 {
        s.step(&Senses::default());
        lowest = lowest.min(s.beast.walker.pos.y);
    }
    assert!(lowest < 0.0, "it never left the world, lowest {lowest}");
    assert!(s.beast.walker.pos.distance(home) < 8.0, "it is at {}", s.beast.walker.pos);
    assert_eq!(s.beast.mood, Mood::Graze);
}

#[test]
fn a_beast_thrown_into_the_sea_gets_back() {
    let (w, t) = small_island();
    let mut s = Scene::new(w, t, Vec3::new(11.0, GROUND, 11.0));
    let home = s.beast.home;
    assert!(s.beast.hold());
    s.beast.carry(Vec3::new(5.0, GROUND, 11.0));
    s.beast.release(Vec3::ZERO);
    let mut wet = false;
    for _ in 0..60 * 30 {
        s.step(&Senses::default());
        wet |= s.beast.walker.wet > 0.5;
    }
    assert!(wet, "it never touched the sea");
    let p = s.beast.walker.pos;
    assert!(s.beast.walker.wet == 0.0 && p.distance(home) < 10.0 && p.y > GROUND - 0.3, "at {p}");
}

#[test]
fn runs_into_only_while_running() {
    let (w, t) = flat();
    let mut s = Scene::new(w, t, Vec3::new(20.0, GROUND, 20.0));
    let player = Walker::player(s.beast.walker.pos + Vec3::X * 0.5);
    assert!(!s.beast.runs_into(&player));
    s.step(&Senses { hurt_from: Some(player.pos), ..Senses::default() });
    assert!(!s.beast.runs_into(&player), "not during the wind-up");
    s.run((WINDUP_SECONDS * 60.0) as u32 + 2, &Senses::default());
    let player = Walker::player(s.beast.walker.pos);
    assert!(s.beast.runs_into(&player));
    s.beast.stun(&tumbleback());
    assert_eq!(s.beast.mood, Mood::Dizzy);
}

/// An island of grass, 12 x 12 m, 3 m above a sea on two sides and cliffs on the others,
/// with a stone wall in the middle.
fn small_island() -> (VoxelGrid, MatTable) {
    let t = testkit::materials();
    let mut w = VoxelGrid::new(UVec3::splat(16));
    let grass = testkit::mat(&t, "grass");
    w.fill_box(IVec3::ZERO, IVec3::new(128, 4, 128), Mat::BEDROCK);
    w.set_sea_level(20);
    w.fill_box(IVec3::new(0, 4, 0), IVec3::new(64, 20, 128), Mat::SEA);
    w.fill_box(IVec3::new(32, 4, 32), IVec3::new(80, 32, 80), grass);
    let stone = testkit::mat(&t, "stone");
    w.fill_box(IVec3::new(48, 32, 52), IVec3::new(64, 40, 56), stone);
    (w, t)
}

#[test]
fn it_grazes_without_falling_or_swimming() {
    let (w, t) = small_island();
    let def = tumbleback();
    let mut walked = 0.0;
    for number in 0..6 {
        let feet = Vec3::new(11.0 + number as f32, GROUND, 11.0);
        let mut beast = Beast::new(&def, number, feet);
        for step in 0..60 * 120 {
            beast.step(&def, &w, &t, &Senses::default(), move_box, step, 5);
            let p = beast.walker.pos;
            assert!(p.y > GROUND - 0.3, "beast {number} fell to {p} at step {step}");
            assert_eq!(beast.walker.wet, 0.0);
        }
        walked += beast.walked;
    }
    assert!(walked > 6.0 * 30.0, "they hardly moved: {walked} m in all");
}

#[test]
fn the_same_start_gives_the_same_walk() {
    let (w, t) = flat();
    let def = tumbleback();
    let run = || {
        let mut b = Beast::new(&def, 3, Vec3::new(20.0, GROUND, 20.0));
        for step in 0..2000 {
            b.step(&def, &w, &t, &Senses::default(), move_box, step, 11);
        }
        b
    };
    assert_eq!(run(), run());
}

#[test]
fn poses_stay_upright_and_attached() {
    let def = tumbleback();
    let feet = Vec3::new(5.0, 8.0, 5.0);
    let mut b = Beast::new(&def, 1, feet);
    // Facing minus z is where a shortest-arc turn would roll the creature over.
    for facing in [Vec3::Z, Vec3::NEG_Z, Vec3::X, Vec3::NEG_X] {
        b.facing = facing;
        b.wait = 0.0;
        let poses = b.poses(&def);
        assert_eq!(poses.len(), def.parts.len());
        let (pos, rot) = poses[0];
        assert!((rot * Vec3::Y - Vec3::Y).length() < 1e-4, "facing {facing}: {}", rot * Vec3::Y);
        assert!((rot * Vec3::Z - facing).length() < 1e-4);
        assert!((pos + rot * def.parts[0].pivot - (feet + rot * def.parts[0].joint)).length() < 1e-4);
    }
    let moods = [
        Mood::Graze,
        Mood::Alert,
        Mood::Charge { toward: Vec3::ZERO },
        Mood::Dizzy,
        Mood::Held,
        Mood::Thrown,
    ];
    for mood in moods {
        b.mood = mood;
        for i in 0..120 {
            b.time = i as f32 / 30.0;
            b.walked = i as f32 * 0.07;
            for (part, (pos, rot)) in def.parts.iter().zip(b.poses(&def)) {
                assert!(pos.is_finite() && rot.is_normalized(), "{mood:?} {pos} {rot}");
                // Every joint stays near its creature.
                let joint = pos + rot * part.pivot;
                assert!(joint.distance(feet) < 1.5, "{mood:?} {} at {joint}", part.name);
            }
        }
    }
}

#[test]
fn legs_move_when_it_walks() {
    let def = tumbleback();
    let mut b = Beast::new(&def, 1, Vec3::ZERO);
    b.wait = 0.0;
    b.walker.vel = Vec3::Z;
    let still = b.poses(&def);
    b.walked = 0.22;
    let later = b.poses(&def);
    assert!(still[2].1.angle_between(later[2].1) > 0.3);
}
