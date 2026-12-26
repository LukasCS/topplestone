//! The goal (design chapter 11): the Heart, the bell, the quake and the raised Heart.
//! Nothing here ever locks free play: the bell can be rung without a Heart, a broken bell
//! grows back, a lost Heart comes back.

use crate::pieces::heart_voxels;
use crate::{Event, HeartState, STEP, Sim, StepOut};
use glam::{IVec3, Vec3};
use tp_core::{Edits, Mat, MatTable, VOXEL_M, VoxelGrid, hash_u64, hash01, voxel_at, voxel_corner};
use tp_worldgen::Landmarks;

/// Metres above the Hearth floor that a raised Heart needs.
pub const RAISE_HEIGHT: f32 = 12.0;
/// Metres that the Heart must drop from its first place before it wakes.
pub const WAKE_DROP: f32 = 8.0;
pub const QUAKE_SECONDS: f32 = 20.0;
/// Metres around the Hearth that shake.
pub const QUAKE_RADIUS: f32 = 24.0;
const QUAKE_PUSHES: u32 = 6;
/// Metres per second that each push gives to loose things.
const QUAKE_PUSH: f32 = 1.0;
/// The bell can be rung from this far, in metres from the eye.
const BELL_REACH: f32 = 6.0;
/// The Heart lies in the sea for this long before it washes up.
const SEA_SECONDS: f32 = 10.0;
/// Half a voxel of forgiveness: the Heart may lie a little askew.
const FORGIVE_M: f32 = 0.12;
/// Metres per world tick that the wave of colour runs (20 m/s).
const WAVE_SPEED: f32 = 1.0;
const MAX_FLOWERS: usize = 1500;

/// Facts of the round that the window does not need.
#[derive(Default)]
pub(crate) struct Round {
    /// Height of the middle of the Heart in the untouched world, in metres.
    heart_from: f32,
    /// The voxels of the bell and its posts in the untouched world.
    bell: Vec<(IVec3, Mat)>,
    sea_seconds: f32,
    pushes_done: u32,
    /// Radius of the wave in metres.
    pub wave: Option<f32>,
    /// Places for flowers: distance from the Hearth and 1 m column. Nearest last.
    flowers: Vec<(f32, [i32; 2])>,
}

impl Round {
    pub fn new(w: &VoxelGrid, t: &MatTable, marks: &Landmarks, heart: Option<IVec3>) -> Round {
        let mut r = Round::default();
        if let Some(at) = heart {
            let middle = voxel_corner(at) + VOXEL_M;
            r.heart_from = tp_core::down_at(w.info(), middle).height(middle);
        }
        if marks.hearth_radius > 0.0 {
            let down = tp_core::down_at(w.info(), marks.bell);
            let floor = down.height(marks.hearth);
            let c = voxel_at(marks.bell);
            for n in 0..17 * 17 * 17 {
                let v = c + IVec3::new(n % 17, n / 289, n / 17 % 17) - 8;
                let m = w.get(v);
                if t.is_solid(m) && down.height(tp_core::voxel_center(v)) > floor {
                    r.bell.push((v, m));
                }
            }
        }
        r
    }

    /// For loading.
    pub fn set_wave(&mut self, w: Option<f32>) {
        self.wave = w;
    }
}

impl Sim {
    pub(crate) fn goal_step(&mut self, out: &mut StepOut) {
        self.goal.seconds += STEP;
        self.goal.heart_height = 0.0;
        self.goal.in_ring = false;
        match self.goal.heart {
            HeartState::Falling { body, .. } => {
                let Some(at) = self.heart_place().filter(|_| self.bodies.contains(body)) else {
                    return self.lose_heart(out);
                };
                if self.round.heart_from - self.down(at).height(at) >= WAKE_DROP {
                    self.wake_heart(out);
                }
            }
            HeartState::Awake { body } => self.track_heart(body, out),
            HeartState::Lost { seconds_left } => {
                let seconds_left = seconds_left - STEP;
                self.goal.heart = HeartState::Lost { seconds_left };
                if seconds_left <= 0.0 {
                    self.heart_at_beach(out);
                    out.say("The Heart washed up on the beach of the Hearth.");
                }
            }
            HeartState::Asleep { .. } | HeartState::None => {}
        }
        self.quake_step(out);
    }

    fn track_heart(&mut self, body: tp_core::BodyId, out: &mut StepOut) {
        let Some((lo, hi)) = self.bodies.bounds(body) else { return self.lose_heart(out) };
        let at = self.bodies.center(body);
        let down = self.down(at);
        let lowest = down.height(lo).min(down.height(hi));
        self.goal.heart_height = lowest - down.height(self.marks.hearth);
        let side = at - self.marks.hearth;
        let side = side - down.up() * side.dot(down.up());
        let held = self.held() == Some(body);
        self.goal.in_ring = !held && side.length() <= self.marks.hearth_radius;

        let sea = |p: Vec3| self.world.get(voxel_at(p)) == Mat::SEA;
        if !held && (sea(at) || sea(at + down.dir() * 0.35)) {
            self.round.sea_seconds += STEP;
        } else {
            self.round.sea_seconds = 0.0;
        }
        if self.round.sea_seconds >= SEA_SECONDS {
            self.round.sea_seconds = 0.0;
            let place = self.beach_corner();
            self.bodies.set_pose(body, place, glam::Quat::IDENTITY);
            self.bodies.set_velocity(body, Vec3::ZERO, Vec3::ZERO);
            out.say("The Heart washed up on the beach of the Hearth.");
        }
    }

    pub(crate) fn lose_heart(&mut self, out: &mut StepOut) {
        self.goal.heart = HeartState::Lost { seconds_left: SEA_SECONDS };
        out.say("The Heart is gone. The sea will bring it back.");
    }

    // ---- bell and quake ----

    pub(crate) fn ring_bell(&mut self, out: &mut StepOut) {
        if self.round.bell.is_empty() || self.marks.bell.distance(self.player.eye()) > BELL_REACH {
            return out.say("The bell of the Hearth is too far away.");
        }
        if self.goal.quake_left.is_some() {
            return;
        }
        let copper = self.packs.mats.find("core:copper");
        let metal = || self.round.bell.iter().filter(|b| Some(b.1) == copper);
        let there = metal().filter(|b| self.world.get(b.0) == b.1).count();
        if there * 2 < metal().count() {
            return self.mend_bell(out);
        }
        self.goal.quake_left = Some(QUAKE_SECONDS);
        self.round.pushes_done = 0;
        self.noises.push(self.marks.bell);
        out.events.push(Event::QuakeStart);
    }

    /// Does this loose part contain an untouched voxel of the bell or its frame?
    pub(crate) fn has_bell(&self, part: &tp_break::Loose) -> bool {
        self.round.bell.iter().any(|&(v, m)| {
            let bit = 1 << tp_core::leaf_bit(v.x & 3, v.y & 3, v.z & 3);
            self.world.get(v) == m
                && part.leaves.iter().any(|l| l.0 == tp_core::leaf_of_voxel(v) && l.1 & bit != 0)
        })
    }

    /// The round must never become impossible, so a broken bell grows back.
    fn mend_bell(&mut self, out: &mut StepOut) {
        let mut e = Edits::new();
        for &(v, m) in &self.round.bell {
            if !self.packs.mats.is_solid(self.world.get(v)) {
                e.set(&mut self.world, v, m);
            }
        }
        // It hangs there by itself, like something that has landed.
        self.reach.settle(&self.world, &self.packs.mats, &e.changes);
        self.log.not_rules(&e);
        out.say("The bell grows back. Ring it again.");
    }

    fn quake_step(&mut self, out: &mut StepOut) {
        let Some(left) = self.goal.quake_left else { return };
        let left = left - STEP;
        self.goal.quake_left = Some(left);
        let every = QUAKE_SECONDS / (QUAKE_PUSHES + 1) as f32;
        if self.round.pushes_done < QUAKE_PUSHES
            && QUAKE_SECONDS - left >= every * (self.round.pushes_done + 1) as f32
        {
            self.quake_push();
            self.round.pushes_done += 1;
        }
        if left > 0.0 {
            return;
        }
        self.goal.quake_left = None;
        let height = self.goal.heart_height;
        let held = self.goal.in_ring && height >= RAISE_HEIGHT - FORGIVE_M;
        out.events.push(Event::QuakeEnd { held });
        if held {
            self.raise(height, out);
        }
    }

    /// All loose things near the Hearth get a small push. The direction turns from push to
    /// push, so what stands firm ends about where it was.
    fn quake_push(&mut self) {
        let c = self.marks.hearth;
        let down = self.down(c);
        let [a, b] = down.sides().map(IVec3::as_vec3);
        let r = hash01(self.cfg.seed, self.steps, IVec3::ZERO, 31);
        let angle = (self.round.pushes_done as f32 / QUAKE_PUSHES as f32 + r * 0.1) * std::f32::consts::TAU;
        let way = (a * angle.cos() + b * angle.sin()) * QUAKE_PUSH;
        let near = |p: Vec3| {
            let d = p - c;
            (d - down.up() * d.dot(down.up())).length() < QUAKE_RADIUS
        };
        let ids: Vec<_> = self.bodies.ids().filter(|&id| near(self.bodies.center(id))).collect();
        for id in ids {
            if self.held() != Some(id) && !self.is_sleeping_heart(id) {
                self.bodies.push(id, self.bodies.center(id), way * self.bodies.mass(id));
            }
        }
        for j in self.items.iter_mut().filter(|j| near(j.pos)) {
            j.vel += way * 2.0;
        }
        if near(self.player.pos) && self.player.on_ground {
            self.player.vel += way * 1.5;
        }
        self.noises.push(c);
    }

    fn raise(&mut self, height: f32, out: &mut StepOut) {
        self.goal.raised = true;
        self.goal.best_height = self.goal.best_height.max(height);
        out.events.push(Event::HeartRaised {
            height,
            seconds: self.goal.seconds,
            toppled: self.goal.toppled,
        });
        self.round.wave = Some(0.0);
        self.plan_flowers();
    }

    // ---- the land wakes ----

    fn plan_flowers(&mut self) {
        let c = self.marks.hearth;
        let [a, b] = self.down(c).sides();
        let (size, cell) = (self.world.size_leaves(), |x: i32, z: i32| (a * x + b * z).as_vec3());
        let middle = c * (a + b).as_vec3();
        let mut all = Vec::new();
        for z in 0..size.dot(b) {
            for x in 0..size.dot(a) {
                // Loose groups instead of an even spread.
                let patch = hash01(self.cfg.seed, 0, IVec3::new(x >> 3, 0, z >> 3), 40);
                let here = hash01(self.cfg.seed, self.steps, IVec3::new(x, 0, z), 41);
                if here < patch * patch * 0.25 {
                    all.push((cell(x, z).distance(middle), [x, z]));
                }
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let extra = all.len().saturating_sub(MAX_FLOWERS);
        all.drain(..extra);
        self.round.flowers = all;
    }

    /// On every world tick: the wave runs on, and flowers come up behind it.
    pub(crate) fn grow_flowers(&mut self) {
        let Some(r) = self.round.wave else { return };
        let r = (r + WAVE_SPEED).min(1000.0);
        self.round.wave = Some(r);
        let mats = &self.packs.mats;
        let (Some(grass), Some(stem)) = (mats.find("core:grass"), mats.find("core:leaves")) else { return };
        let colors: Vec<Mat> = ["yellow", "red", "white", "purple", "blue"]
            .iter()
            .filter_map(|c| mats.find(&format!("core:wool_{c}")))
            .collect();
        let down = self.down(self.marks.hearth);
        let ([a, b], up) = (down.sides(), -down.step());
        let size = self.world.size_voxels();
        let top = up.max(IVec3::ZERO) * (size - 1);
        let mut e = Edits::new();
        while let Some(&(d, [x, z])) = self.round.flowers.last()
            && d <= r
        {
            self.round.flowers.pop();
            let pick = hash_u64(self.cfg.seed, 7, IVec3::new(x, 0, z), 42);
            let column = a * (x * 4 + (pick & 3) as i32) + b * (z * 4 + (pick >> 2 & 3) as i32);
            let from = tp_core::voxel_center(column + top);
            let deep = size.dot(up.abs()) as f32 * VOXEL_M;
            let Some(hit) = self.world.raycast(mats, from, down.dir(), deep) else { continue };
            let foot = hit.voxel + up;
            let free = self.world.get(foot).is_air() && self.world.get(foot + up).is_air();
            if hit.mat != grass || !free || colors.is_empty() {
                continue;
            }
            // Neighbours in one patch have the same colour.
            let patch = hash_u64(self.cfg.seed, 8, IVec3::new(x >> 2, 0, z >> 2), 43);
            e.set(&mut self.world, foot, stem);
            e.set(&mut self.world, foot + up, colors[patch as usize % colors.len()]);
        }
        self.log.all(&e);
    }

    /// The sleeping Heart is where the goal says. For tests and after loading.
    pub(crate) fn heart_is_whole(&self) -> bool {
        match self.goal.heart {
            HeartState::Asleep { at } => heart_voxels(at).all(|v| self.world.get(v) == Mat::HEART),
            _ => true,
        }
    }
}
