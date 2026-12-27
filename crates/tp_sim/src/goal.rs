//! The goal (design chapter 11): the Heart, the bell, the quake and the raised Heart.
//! Nothing here ever locks free play: the bell can be rung without a Heart, a broken bell
//! grows back, a lost Heart comes back.

//!
//! On the planet there are six Hearts. All of them live by the same rules at the same time.
//! [`Goal::heart`] is the one that the player is busy with; [`Sim::hearts`] has all.

use crate::pieces::heart_voxels;
use crate::{Event, HeartState, Power, STEP, Sim, StepOut};
use glam::{IVec3, Vec3};
use tp_core::{Edits, Mat, MatTable, VOXEL_M, VoxelGrid, WorldInfo, hash_u64, hash01, sides_of};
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
/// Places of 1 m x 1 m that are looked at on one world tick.
const FLOWER_COLUMNS: i32 = 16_384;

/// One Heart and what became of it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Heart {
    pub state: HeartState,
    /// It was raised at least once.
    pub raised: bool,
    /// Height of its middle in the untouched world, in metres.
    from: f32,
    sea_seconds: f32,
}

/// Facts of the round that the window does not need.
#[derive(Default)]
pub(crate) struct Round {
    /// The voxels of the bell and its posts in the untouched world.
    bell: Vec<(IVec3, Mat)>,
    pushes_done: u32,
    /// Radius of the wave in metres, and where it stops.
    pub wave: Option<f32>,
    pub wave_end: f32,
    /// Places for flowers: distance from the Hearth and a point of the ground. Nearest last.
    flowers: Vec<(f32, Vec3)>,
    plan: Option<FlowerPlan>,
}

/// The search for places for flowers goes over the whole world, a part of it on each world tick.
/// The wave runs on meanwhile. All at once took 57 ms on the large planet.
struct FlowerPlan {
    /// `Sim::steps` when the Heart was raised.
    steps: u64,
    next: i32,
    found: Vec<(f32, Vec3)>,
}

/// All Hearts of an untouched world.
pub(crate) fn hearts_of(w: &VoxelGrid, marks: &Landmarks) -> Vec<Heart> {
    let heart = |s: &tp_worldgen::Stone| Heart {
        state: HeartState::Asleep { at: s.heart },
        raised: false,
        from: w.info().height(crate::hands::heart_middle(w.info(), s.heart)),
        sea_seconds: 0.0,
    };
    marks.stones.iter().map(heart).collect()
}

impl Round {
    pub fn new(w: &VoxelGrid, t: &MatTable, marks: &Landmarks) -> Round {
        let mut r = Round { wave_end: 1000.0, ..Round::default() };
        if marks.hearth_radius > 0.0 {
            let info = w.info();
            let floor = info.height(marks.hearth);
            let c = info.voxel_at(marks.bell);
            for n in 0..17 * 17 * 17 {
                let v = c + IVec3::new(n % 17, n / 289, n / 17 % 17) - 8;
                let Some(v) = info.canon(v) else { continue };
                let m = w.get(v);
                if t.is_solid(m) && info.height(info.center(v)) > floor {
                    r.bell.push((v, m));
                }
            }
        }
        r
    }
}

/// Metres from the Hearth that the wave runs with this many raised Hearts. The island wakes as a
/// whole. The planet wakes a sixth more with each Heart.
fn wave_end(info: &WorldInfo, raised: usize, all: usize) -> f32 {
    let far = 2.0 * (info.height(Vec3::ZERO).abs() + info.size_voxels.y as f32 * VOXEL_M);
    if info.is_planet() && all > 0 { far * raised as f32 / all as f32 } else { 1000.0 }
}

impl Sim {
    pub(crate) fn goal_step(&mut self, out: &mut StepOut) {
        self.goal.seconds += STEP;
        for i in 0..self.hearts.len() {
            match self.hearts[i].state {
                HeartState::Falling { body, .. } => {
                    let Some(at) = self.heart_at(i).filter(|_| self.bodies.contains(body)) else {
                        self.lose_heart(i, out);
                        continue;
                    };
                    if self.hearts[i].from - self.world.info().height(at) >= WAKE_DROP {
                        self.wake_heart(i, out);
                    }
                }
                HeartState::Awake { body } => self.track_heart(i, body, out),
                HeartState::Lost { seconds_left } => {
                    let seconds_left = seconds_left - STEP;
                    self.hearts[i].state = HeartState::Lost { seconds_left };
                    if seconds_left <= 0.0 {
                        self.heart_at_beach(i, out);
                        out.say("The Heart washed up on the beach of the Hearth.");
                    }
                }
                HeartState::Asleep { .. } | HeartState::None => {}
            }
        }
        self.show_goal();
        self.quake_step(out);
    }

    /// Writes the Heart that the player is busy with into the goal.
    pub(crate) fn show_goal(&mut self) {
        let Some(i) = self.busy_heart() else {
            self.goal.heart = HeartState::None;
            (self.goal.heart_height, self.goal.in_ring) = (0.0, false);
            return;
        };
        self.goal.heart = self.hearts[i].state;
        (self.goal.heart_height, self.goal.in_ring) = match self.goal.heart {
            HeartState::Awake { body } => self.heart_stand(body).unwrap_or_default(),
            _ => (0.0, false),
        };
    }

    /// The Heart in the hand, then one that is awake and not raised yet, then a falling one, a
    /// lost one, and at last the nearest sleeping one.
    pub fn busy_heart(&self) -> Option<usize> {
        let far = |i: usize| self.heart_at(i).map_or(0.0, |p| p.distance(self.player.pos));
        let rank = |i: usize| {
            let h = &self.hearts[i];
            let first = match h.state {
                HeartState::Awake { body } if self.held() == Some(body) => 0,
                HeartState::Awake { .. } if !h.raised => 1,
                HeartState::Falling { .. } => 2,
                HeartState::Lost { .. } if !h.raised => 3,
                HeartState::Asleep { .. } => 4,
                HeartState::Awake { .. } | HeartState::Lost { .. } => 5,
                HeartState::None => 6,
            };
            (first, far(i))
        };
        (0..self.hearts.len()).min_by(|&a, &b| {
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// Height of the lowest point of an awake Heart above the Hearth floor, and whether it lies in
    /// the ring and nobody holds it.
    fn heart_stand(&self, body: tp_core::BodyId) -> Option<(f32, bool)> {
        let (lo, hi) = self.bodies.bounds(body)?;
        let info = self.world.info();
        let at = self.bodies.center(body);
        // The bounds are upright boxes of the world axes. On a round world a corner of such a box
        // hangs lower than the Heart, so the size along "up" is taken from the turned cube.
        let lowest = if info.is_planet() {
            let (_, rot) = self.bodies.pose(body);
            let up = info.up_at(at);
            let half = VOXEL_M * [Vec3::X, Vec3::Y, Vec3::Z].map(|a| (rot * a).dot(up).abs()).iter().sum::<f32>();
            info.height(at) - half
        } else {
            lo.y.min(hi.y)
        };
        let up = info.up_at(self.marks.hearth);
        let side = at - self.marks.hearth;
        let side = side - up * side.dot(up);
        let ring = self.held() != Some(body) && side.length() <= self.marks.hearth_radius;
        Some((lowest - info.height(self.marks.hearth), ring))
    }

    fn track_heart(&mut self, i: usize, body: tp_core::BodyId, out: &mut StepOut) {
        if !self.bodies.contains(body) {
            return self.lose_heart(i, out);
        }
        let at = self.bodies.center(body);
        let info = self.world.info();
        let up = info.up_at(at);
        let sea = |p: Vec3| self.world.get(info.voxel_at(p)) == Mat::SEA;
        // The hollow middle of the planet has no beach either.
        let deep = info.is_planet() && info.height(at) < 0.0;
        if self.held() != Some(body) && (deep || sea(at) || sea(at - up * 0.35)) {
            self.hearts[i].sea_seconds += STEP;
        } else {
            self.hearts[i].sea_seconds = 0.0;
        }
        if self.hearts[i].sea_seconds >= SEA_SECONDS {
            self.hearts[i].sea_seconds = 0.0;
            let (place, rot) = self.beach_corner();
            self.bodies.set_pose(body, place, rot);
            self.bodies.set_velocity(body, Vec3::ZERO, Vec3::ZERO);
            out.say("The Heart washed up on the beach of the Hearth.");
        }
    }

    pub(crate) fn lose_heart(&mut self, i: usize, out: &mut StepOut) {
        self.hearts[i].state = HeartState::Lost { seconds_left: SEA_SECONDS };
        out.say("The Heart is gone. The sea will bring it back.");
    }

    // ---- reading ----

    /// All Hearts, in the order of `Landmarks::stones`.
    pub fn hearts(&self) -> &[Heart] {
        &self.hearts
    }

    /// The powers of the raised Hearts. The island has one Heart and no powers.
    pub fn powers(&self) -> Vec<Power> {
        Power::ALL.into_iter().filter(|p| self.has_power(*p)).collect()
    }

    pub fn has_power(&self, p: Power) -> bool {
        let mine = |r: &&tp_worldgen::Region| Power::of(r.climate) == p;
        let stone = self.marks.regions.iter().find(mine).map(|r| r.stone);
        stone.and_then(|s| self.hearts.get(s)).is_some_and(|h| h.raised)
    }

    /// All Hearts were raised, on a world that has more than one.
    pub fn core_is_awake(&self) -> bool {
        self.hearts.len() > 1 && self.hearts.iter().all(|h| h.raised)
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
        let mut high: Vec<(usize, f32)> = Vec::new();
        for (i, h) in self.hearts.iter().enumerate() {
            if let HeartState::Awake { body } = h.state
                && let Some((height, true)) = self.heart_stand(body)
                && height >= RAISE_HEIGHT - FORGIVE_M
            {
                high.push((i, height));
            }
        }
        out.events.push(Event::QuakeEnd { held: !high.is_empty() });
        for (i, height) in high {
            self.raise(i, height, out);
        }
        self.show_goal();
    }

    /// All loose things near the Hearth get a small push. The direction turns from push to
    /// push, so what stands firm ends about where it was.
    fn quake_push(&mut self) {
        let c = self.marks.hearth;
        let up = self.world.info().up_at(c);
        let [a, b] = sides_of(up);
        let r = hash01(self.cfg.seed, self.steps, IVec3::ZERO, 31);
        let angle = (self.round.pushes_done as f32 / QUAKE_PUSHES as f32 + r * 0.1) * std::f32::consts::TAU;
        let way = (a * angle.cos() + b * angle.sin()) * QUAKE_PUSH;
        let near = |p: Vec3| {
            let d = p - c;
            (d - up * d.dot(up)).length() < QUAKE_RADIUS && d.length() < QUAKE_RADIUS * 3.0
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

    fn raise(&mut self, i: usize, height: f32, out: &mut StepOut) {
        let first = !std::mem::replace(&mut self.hearts[i].raised, true);
        self.goal.raised = true;
        self.goal.best_height = self.goal.best_height.max(height);
        out.events.push(Event::HeartRaised {
            stone: i,
            height,
            seconds: self.goal.seconds,
            toppled: self.goal.toppled,
        });
        if first && let Some(r) = self.marks.regions.iter().find(|r| r.stone == i).cloned() {
            out.events.push(Event::PowerGained { power: Power::of(r.climate) });
            self.wake_land(&r);
            if self.core_is_awake() {
                out.events.push(Event::CoreAwake);
            }
        }
        let raised = self.hearts.iter().filter(|h| h.raised).count();
        self.round.wave_end = wave_end(self.world.info(), raised, self.hearts.len());
        self.round.wave = Some(0.0);
        self.round.flowers.clear();
        self.round.plan = Some(FlowerPlan { steps: self.steps, next: 0, found: Vec::new() });
    }

    /// For loading.
    pub(crate) fn set_wave(&mut self, w: Option<f32>) {
        let raised = self.hearts.iter().filter(|h| h.raised).count();
        self.round.wave_end = wave_end(self.world.info(), raised.max(1), self.hearts.len());
        self.round.wave = w;
    }

    /// Creatures come back to the country of a raised Heart, if there is room for them.
    fn wake_land(&mut self, r: &tp_worldgen::Region) {
        let info = *self.world.info();
        let [a, b] = sides_of(info.up_at(r.middle));
        for n in 0..12u32 {
            let angle = n as f32 * 2.4;
            let p = r.middle + (a * angle.cos() + b * angle.sin()) * (6.0 + n as f32 * 2.0);
            let up = info.up_at(p);
            let Some(hit) = self.world.raycast(&self.packs.mats, p + up * 40.0, -up, 80.0) else { continue };
            let feet = p + up * (40.0 - hit.distance + 0.05);
            if self.add_beast("core:tumbleback", feet) {
                return;
            }
        }
    }

    // ---- the land wakes ----

    fn plan_flowers(&mut self) {
        let Some(mut plan) = self.round.plan.take() else { return };
        let c = self.marks.hearth;
        let info = *self.world.info();
        let sea = info.sea_level.max(0);
        let size = self.world.size_leaves();
        let end = plan.next + (FLOWER_COLUMNS / size.x).max(1);
        for z in plan.next..end.min(size.z) {
            for x in 0..size.x {
                // Loose groups instead of an even spread.
                let patch = hash01(self.cfg.seed, 0, IVec3::new(x >> 3, 0, z >> 3), 40);
                let here = hash01(self.cfg.seed, plan.steps, IVec3::new(x, 0, z), 41);
                if here >= patch * patch * 0.25 {
                    continue;
                }
                let pick = hash_u64(self.cfg.seed, 7, IVec3::new(x, 0, z), 42);
                let v = IVec3::new(x * 4 + (pick & 3) as i32, sea, z * 4 + (pick >> 2 & 3) as i32);
                // On the planet some addresses are only the edge of another face.
                if info.canon(v) != Some(v) {
                    continue;
                }
                let p = info.center(v);
                let far = if info.is_planet() {
                    p.distance(c)
                } else {
                    (Vec3::new(x as f32, 0.0, z as f32)).distance(c.with_y(0.0))
                };
                if far <= self.round.wave_end {
                    plan.found.push((far, p));
                }
            }
        }
        plan.next = end;
        if end < size.z {
            self.round.plan = Some(plan);
            return;
        }
        let mut all = plan.found;
        all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        // The nearest ones on the island. On the planet they are spread over the woken part.
        if info.is_planet() {
            let every = all.len().div_ceil(MAX_FLOWERS * 2).max(1);
            all = all.into_iter().step_by(every).collect();
        } else {
            let extra = all.len().saturating_sub(MAX_FLOWERS);
            all.drain(..extra);
        }
        self.round.flowers = all;
    }

    /// On every world tick: the wave runs on, and flowers come up behind it.
    pub(crate) fn grow_flowers(&mut self) {
        let Some(r) = self.round.wave else { return };
        self.plan_flowers();
        let r = (r + WAVE_SPEED).min(self.round.wave_end);
        self.round.wave = Some(r);
        let mats = &self.packs.mats;
        let (Some(grass), Some(stem)) = (mats.find("core:grass"), mats.find("core:leaves")) else { return };
        let colors: Vec<Mat> = ["yellow", "red", "white", "purple", "blue"]
            .iter()
            .filter_map(|c| mats.find(&format!("core:wool_{c}")))
            .collect();
        let lush = mats.find("climates:lush_grass");
        let info = *self.world.info();
        let deep = self.world.size_voxels().y as f32 * VOXEL_M;
        let mut e = Edits::new();
        while let Some(&(d, p)) = self.round.flowers.last()
            && d <= r
        {
            self.round.flowers.pop();
            let up = info.up_at(p);
            let from = p + up * (deep - info.height(p) - VOXEL_M * 0.5);
            let Some(hit) = self.world.raycast(mats, from, -up, deep) else { continue };
            let foot = hit.voxel + IVec3::Y;
            let free = self.world.get(foot).is_air() && self.world.get(foot + IVec3::Y).is_air();
            if hit.mat != grass && Some(hit.mat) != lush || !free || colors.is_empty() {
                continue;
            }
            // Neighbours in one patch have the same colour.
            let patch = hash_u64(self.cfg.seed, 8, IVec3::new(foot.x >> 4, 0, foot.z >> 4), 43);
            e.set(&mut self.world, foot, stem);
            e.set(&mut self.world, foot + IVec3::Y, colors[patch as usize % colors.len()]);
        }
        self.log.all(&e);
    }

    /// The sleeping Heart is where the goal says. For tests and after loading.
    pub(crate) fn heart_is_whole(&self, i: usize) -> bool {
        match self.hearts[i].state {
            HeartState::Asleep { at } => heart_voxels(at).all(|v| self.world.get(v) == Mat::HEART),
            _ => true,
        }
    }
}
