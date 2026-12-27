//! Beanstalks: the example of a mod with a script.
//!
//! * Throw a magic bean on grass or dirt: a beanstalk grows, with leaves to walk up.
//! * Press "use" on a pod: it begins to glow, or stops.
//! * Cut the stalk while it grows: it stops growing.
//! * Let a beanstalk fall: young sprouts come up where it lands.
//! * A creature that comes near a beanstalk smells it. A raised Heart gets fireworks of pods.
//!
//! Build it with `build.ps1` (Windows) or `build.sh`. Then the game takes the new
//! `script.wasm` by itself, also while it runs.

mod topplestone;
use topplestone::*;

/// Layers of a full-grown stalk: 15 m.
const HEIGHT: i32 = 60;
/// The leaves go once around the stalk in so many layers.
const TURN: i32 = 24;
/// Voxels from the middle of the stalk to the edge of the box that is read and written.
const HALF: i32 = 8;
const WIDE: u32 = HALF as u32 * 2 + 1;
/// No more stalks than this grow at the same time.
const GROWING: usize = 3;

/// Material numbers. We ask for them once, at the start.
#[derive(Default)]
struct Mats {
    stalk: Mat,
    leaf: Mat,
    pod: Mat,
    glow_pod: Mat,
}

/// A stalk that still grows.
struct Stalk {
    /// The corner of its box, on the ground. The stalk stands in the middle.
    frame: Frame,
    /// Layers that are done.
    height: i32,
    /// Where the leaves begin, so that not all stalks look the same.
    start: f32,
}

#[derive(Default)]
struct Beanstalks {
    mats: Mats,
    growing: Vec<Stalk>,
    /// Places of all stalks since the start.
    planted: Vec<Vec3>,
    ticks: u32,
    last_sniff: f64,
    age: f64,
}

start_mod!(Beanstalks);

/// Dirt and every kind of grass: the planet has other grass than the island.
fn is_soil(mat: Mat) -> bool {
    let name = mat_name(mat);
    name == "core:dirt" || name.ends_with("grass")
}

impl Mod for Beanstalks {
    fn on_start(&mut self, fresh: bool) {
        self.mats = Mats {
            stalk: mat("stalk"),
            leaf: mat("leaf"),
            pod: mat("pod"),
            glow_pod: mat("glow_pod"),
        };
        self.last_sniff = -100.0;
        // Values are saved with the world.
        if !fresh {
            let n = value("planted").unwrap_or(0.0);
            log(&format!("this world has seen {n} beanstalks"));
        }
    }

    fn on_item_used(&mut self, used: &ItemUsed) {
        if used.item != "scripted_example:bean" {
            return;
        }
        // Look for the ground from a little above the bean. "Up" is different on a planet.
        let above = used.at + up(used.at) * 0.5;
        let Some(ground) = ground_below(above, 3.0) else { return };
        if !is_soil(ground.mat) {
            show_text("A magic bean needs grass or dirt.");
            return;
        }
        if self.growing.len() >= GROWING {
            show_text("Too many beans at once. Wait until a beanstalk is done.");
            return;
        }
        let first = ground.at + ground.normal * (VOXEL * 0.5);
        self.growing.push(Stalk {
            frame: frame(first).moved(-HALF, 0, -HALF),
            height: 0,
            start: random_between(0.0, TURN as f32),
        });
        self.planted.push(first);
        set_value("planted", value("planted").unwrap_or(0.0) + 1.0);
        play_sound("core:crack_wood", first, 0.6);
    }

    fn on_tick(&mut self, _dt: f32, age: f64) {
        self.age = age;
        self.ticks += 1;
        // One layer in one tick, never more: this keeps the work small. The stalks take turns, so
        // one alone grows 2.5 m per second and three of them are slower.
        if self.growing.is_empty() || (self.growing.len() == 1 && self.ticks % 2 == 0) {
            return;
        }
        let mut stalk = self.growing.remove(0);
        if stalk.grow(&self.mats) {
            self.growing.push(stalk);
        }
    }

    fn on_voxel_used(&mut self, at: Vec3, _normal: Vec3, mat: Mat) {
        let (pod, glow) = (self.mats.pod, self.mats.glow_pod);
        if mat == pod {
            convert_ball(at, 0.8, pod, glow);
            play_sound("core:heart_ping", at, 0.3);
        } else if mat == glow {
            convert_ball(at, 0.8, glow, pod);
            play_sound("core:click", at, 0.5);
        }
    }

    fn on_piece_landed(&mut self, piece: &Piece, _energy: f32) {
        if piece.count(self.mats.stalk) < 150 {
            return;
        }
        show_text("The beanstalk is down. Something small wakes up in the ground.");
        // Sprouts around the place, each on the ground below it.
        let f = frame(piece.at);
        for _ in 0..12 {
            let (side, front) = (random_between(-24.0, 24.0), random_between(-24.0, 24.0));
            let from = f.point(side, 16.0, front);
            let Some(ground) = ground_below(from, 12.0) else { continue };
            if is_soil(ground.mat) {
                let foot = frame(ground.at + ground.normal * (VOXEL * 0.5));
                convert_box(&foot, [1, 3, 1], Mat::AIR, self.mats.stalk);
                convert_box(&foot.moved(-1, 3, -1), [3, 1, 3], Mat::AIR, self.mats.leaf);
                convert_box(&foot.moved(0, 4, 0), [1, 1, 1], Mat::AIR, self.mats.pod);
            }
        }
    }

    fn on_creature_near(&mut self, creature: &Creature, _distance: f32) {
        let smells = self.planted.iter().any(|p| p.distance(creature.at) < 12.0);
        if smells && self.age - self.last_sniff > 30.0 {
            self.last_sniff = self.age;
            show_sign("sniff, sniff ...", creature.at + up(creature.at) * 2.0, 4.0);
        }
    }

    fn on_heart_raised(&mut self, at: Vec3, _height: f32) {
        // Six glowing pods fly up in a circle.
        let above = frame(at + up(at) * 2.0);
        for i in 0..6 {
            let turn = i as f32 / 6.0 * std::f32::consts::TAU;
            let away = above.side * turn.cos() + above.front * turn.sin();
            let mut pod = Cells::new(frame(at + up(at) * 2.0 + away * 1.5), [2, 2, 2]);
            pod.mats.fill(self.mats.glow_pod);
            spawn_piece(&pod, above.up * 11.0 + away * 3.0);
        }
    }
}

impl Stalk {
    /// Grows by one layer. `false`: it is done.
    fn grow(&mut self, m: &Mats) -> bool {
        let y = self.height;
        // Read the layer below and the new one in one go. The first layer stands on the ground.
        let Some(old) = read_box(&self.frame.moved(0, y - 1, 0), [WIDE, 2, WIDE]) else { return true };
        // Count the stalk voxels below. On a round world single ones can be missing.
        let below = (HALF - 1..=HALF + 1)
            .flat_map(|z| (HALF - 1..=HALF + 1).map(move |x| (x, z)))
            .filter(|&(x, z)| old.get(x, 0, z) == m.stalk)
            .count();
        if y > 0 && below < 4 {
            return false; // somebody cut it
        }
        let above = old.get(HALF, 1, HALF);
        if !above.is_air() && above != m.stalk {
            return false; // it hit a roof
        }
        let last = y + 1 == HEIGHT;
        let mut new = Cells::new(self.frame.moved(0, y, 0), [WIDE, 1, WIDE]);
        for z in 0..=2 * HALF {
            for x in 0..=2 * HALF {
                // Only grow into the air. Everything else stays: `Cells::new` keeps it.
                if old.get(x, 1, z).is_air()
                    && let Some(mat) = self.part(x - HALF, y, z - HALF, m)
                {
                    new.set(x, 0, z, mat);
                }
            }
        }
        if !paint(&new) {
            return true; // too much in this tick: try again in the next one
        }
        self.height += 1;
        if last {
            play_sound("core:place_wood", self.frame.point(HALF as f32, y as f32, HALF as f32), 0.8);
        }
        !last
    }

    /// What stands here? `x` and `z` are measured from the middle of the stalk.
    fn part(&self, x: i32, y: i32, z: i32, m: &Mats) -> Option<Mat> {
        let far = ((x * x + z * z) as f32).sqrt();
        // The stalk: thick roots, then slowly thinner.
        let thick = if y < 3 { 3.6 - y as f32 * 0.5 } else { 2.3 - 0.8 * y as f32 / HEIGHT as f32 };
        if far <= thick {
            return Some(m.stalk);
        }
        let from_top = HEIGHT - 1 - y;
        if from_top >= 3 && far > 6.6 {
            return None; // most voxels end here, before the slower part
        }
        // The angle of this voxel, counted in layers: 0 to TURN.
        let turn = TURN as f32;
        let angle = (z as f32).atan2(x as f32) / std::f32::consts::TAU * turn;
        let behind = (self.start + y as f32 - angle).rem_euclid(turn);
        if from_top < 3 {
            // A round leaf on top, to stand on, with a rim. The stairs come up through a hole.
            if (3.0..15.0).contains(&behind) {
                return None;
            }
            let wide = [HALF as f32 + 0.4, 6.5, 4.0][from_top as usize];
            let rim = from_top == 0 && far > 7.4 && behind > 15.0;
            return (far <= wide).then_some(if rim { m.pod } else { m.leaf });
        }
        // The stairs: every leaf reaches over the next two layers, so there is no hole.
        if behind < 3.0 {
            return Some(m.leaf);
        }
        // A second vine under the leaves, high enough to walk below, with a pod in every half turn.
        let vine = (behind - turn * 0.8).abs();
        if vine < 1.6 && far <= 3.6 {
            return Some(m.stalk);
        }
        let pod = (y + self.start as i32) % (TURN / 2);
        (y > 6 && pod < 3 && vine < 2.2 && far <= 5.4).then_some(m.pod)
    }
}
