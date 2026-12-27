//! A player made of code, and scenes that he prepares. For tests, the speed list and the
//! pictures without a window. Everything goes through [`Command`], like the real player.

use crate::{Command, DigTool, Event, HeartState, PackSet, STEP, Sim, SimConfig, StepOut, Target};
use glam::{IVec3, Vec3};
use tp_core::{BlockShape, Mat, VOXEL_M, voxel_at, voxel_center, voxel_corner};

/// Plays the game by script.
pub struct Robot {
    pub sim: Sim,
    pub out: StepOut,
    /// Everything that happened so far.
    pub events: Vec<Event>,
    /// Longest `Sim::step` so far, in milliseconds. Stays 0 in the browser.
    pub worst_ms: f64,
    /// Which step that was (`Sim::steps`).
    pub worst_step: u64,
    /// Every step so far that took longer than [`Robot::SLOW_MS`]: its number and milliseconds.
    pub slow: Vec<(u64, f64)>,
}

impl Robot {
    pub const SLOW_MS: f64 = 5.0;

    pub fn new(cfg: SimConfig, packs: PackSet) -> Robot {
        Robot::with(Sim::new(cfg, packs))
    }

    pub fn with(sim: Sim) -> Robot {
        Robot { sim, out: StepOut::default(), events: Vec::new(), worst_ms: 0.0, worst_step: 0, slow: Vec::new() }
    }

    /// One step with these commands.
    pub fn act(&mut self, cmds: &[Command]) {
        #[cfg(not(target_arch = "wasm32"))]
        let start = std::time::Instant::now();
        self.sim.step(cmds, &mut self.out);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if ms > self.worst_ms {
                (self.worst_ms, self.worst_step) = (ms, self.sim.steps());
            }
            if ms > Self::SLOW_MS {
                self.slow.push((self.sim.steps(), ms));
            }
        }
        self.events.extend(self.out.events.iter().cloned());
    }

    pub fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds / STEP).round() as u32 {
            self.act(&[]);
        }
    }

    /// Steps until `done` is true. False if that takes longer than `seconds`.
    pub fn wait_for(&mut self, seconds: f32, done: impl Fn(&Robot) -> bool) -> bool {
        for _ in 0..(seconds / STEP).round() as u32 {
            if done(self) {
                return true;
            }
            self.act(&[]);
        }
        done(self)
    }

    pub fn saw(&self, what: impl Fn(&Event) -> bool) -> bool {
        self.events.iter().any(what)
    }

    pub fn mat(&self, name: &str) -> Mat {
        self.sim.mats().find(&format!("core:{name}")).unwrap_or(Mat::RUBBLE)
    }

    pub fn up(&self) -> Vec3 {
        self.sim.player().up
    }

    pub fn look_at(&mut self, p: Vec3) {
        let dir = p - self.sim.player().eye();
        self.act(&[Command::Look { dir }]);
    }

    /// Flies with real movement, around nothing: first up, then over, then down.
    /// Returns whether it got there.
    pub fn fly(&mut self, feet: Vec3) -> bool {
        let up = self.up();
        let high = up * (self.sim.player().pos.dot(up).max(feet.dot(up)) + 3.0).max(48.0);
        let level = |p: Vec3| p - up * p.dot(up);
        let here = self.sim.player().pos;
        let far = level(here).distance(level(feet)) > 8.0;
        let way = if far { vec![level(here) + high, level(feet) + high, feet] } else { vec![feet] };
        for goal in way {
            let mut left = 1200;
            loop {
                let d = goal - self.sim.player().pos;
                if d.length() < 0.15 {
                    break;
                }
                left -= 1;
                if left == 0 {
                    self.stop();
                    return false;
                }
                // Slow down before the goal.
                let dir = d.normalize() * (d.length() / 1.5).min(1.0);
                self.act(&[Command::Move { dir, run: false, jump: false, fly: true }]);
            }
        }
        self.stop();
        true
    }

    /// A place for the camera around `middle` with nothing in the way: tries `offset`, then
    /// turns it further and further to both sides.
    pub fn free_eye(&self, middle: Vec3, offset: Vec3, look: Vec3) -> Vec3 {
        let sees = |eye: Vec3| {
            let to = look - eye;
            let far = (to.length() - 4.0).max(1.0);
            let clear = |t: Vec3| self.sim.world().raycast(self.sim.mats(), eye, t, far).is_none();
            let side = to.cross(self.up()).normalize_or_zero() * (to.length() * 0.25);
            self.sim.world().get(voxel_at(eye)).is_air()
                && clear(to)
                && [side, -side].into_iter().all(|s| {
                    let near = self.sim.world().raycast(self.sim.mats(), eye, to + s, 9.0);
                    near.is_none()
                })
        };
        (0..24)
            .map(|n| (n + 1) / 2 * if n % 2 == 0 { 1 } else { -1 })
            .map(|n| middle + glam::Quat::from_axis_angle(self.up(), n as f32 * 0.13) * offset)
            .find(|&eye| sees(eye))
            .unwrap_or(middle + offset)
    }

    /// Flies there, and jumps if something lies in the way.
    pub fn go(&mut self, feet: Vec3) -> bool {
        if !self.fly(feet) {
            self.act(&[Command::Teleport { feet }]);
        }
        self.sim.player().pos.distance(feet) < 0.5
    }

    pub fn stop(&mut self) {
        self.act(&[Command::Move { dir: Vec3::ZERO, run: false, jump: false, fly: true }]);
    }

    /// Cuts a notch into the first Topplestone with the pick, on the side of the Hearth,
    /// until it comes loose. Then steps aside. Returns whether it fell.
    pub fn fell_tower(&mut self) -> bool {
        let Some(stone) = self.sim.landmarks().stones.first().copied() else { return false };
        let middle = (voxel_corner(stone.min) + voxel_corner(stone.max)) * 0.5;
        let to = self.sim.landmarks().hearth - middle;
        // The side that looks toward the Hearth, as one step.
        let side = if to.x.abs() > to.z.abs() {
            IVec3::X * to.x.signum() as i32
        } else {
            IVec3::Z * to.z.signum() as i32
        };
        let across = IVec3::Y.cross(side).abs();
        let foot = stone.min.y;
        let edge = if side.element_sum() > 0 { stone.max - 1 } else { stone.min };
        let stand = middle.with_y(foot as f32 * VOXEL_M + 1.0) + side.as_vec3() * 5.5;
        self.act(&[Command::Teleport { feet: stand }]);
        self.stop();
        self.look_at(stand.with_y(foot as f32 * VOXEL_M + 0.5) - side.as_vec3() * 5.0);
        let loose = |r: &Robot| r.saw(|e| matches!(e, Event::Loose { voxels, .. } if *voxels > 8_000));
        for _ in 0..400 {
            if loose(self) {
                break;
            }
            // The nearest voxel of the notch that is still there: 60 % of the depth.
            let next = (0..12).flat_map(|d| (0..20).map(move |s| (d, s))).find_map(|(d, s)| {
                let mut v = edge - side * d;
                let a = across.dot(IVec3::ONE * 1);
                v = v - across * across.dot(v) + across * (across.dot(stone.min) + s * a);
                v.y = foot + 1;
                [v, v + IVec3::Y].into_iter().find(|&v| {
                    let m = self.sim.world().get(v);
                    self.sim.mats().breaks(m, f32::MAX)
                })
            });
            let Some(v) = next else { break };
            let dig = Command::Dig {
                target: Target::World(v.with_y(foot + 1)),
                normal: side,
                tool: DigTool::Notch,
            };
            let again = Command::Dig { target: Target::World(v), normal: side, tool: DigTool::Pick };
            let there = !self.sim.world().get(v.with_y(foot + 1)).is_air();
            self.act(&[if there { dig } else { again }]);
        }
        let fell = self.wait_for(3.0, loose);
        let aside = across.as_vec3() * 14.0 + Vec3::Y * 8.0;
        self.act(&[Command::Teleport { feet: middle.with_y(foot as f32 * VOXEL_M) + aside }]);
        fell
    }

    /// Goes to the awake Heart, digs it free if needed, and picks it up.
    pub fn take_heart(&mut self) -> bool {
        // It may still roll, or be out at sea.
        self.wait_for(30.0, |r| match r.sim.goal().heart {
            HeartState::Awake { body } => r.sim.bodies().velocity(body).0.length() < 0.05,
            _ => false,
        });
        let HeartState::Awake { body } = self.sim.goal().heart else { return false };
        for _ in 0..60 {
            let Some(heart) = self.sim.heart_place() else { return false };
            let up = self.up();
            let stand = heart + up * 1.2 + Vec3::X * 1.5;
            if self.sim.player().pos.distance(stand) > 1.5 {
                self.act(&[Command::Teleport { feet: stand }]);
                self.stop();
            }
            self.look_at(heart);
            let Some(aim) = self.sim.aim(8.0) else { continue };
            if matches!(aim.target, Target::Body(id, _) if id == body) {
                self.act(&[Command::Grab]);
                if self.sim.held() == Some(body) {
                    return true;
                }
            } else {
                self.act(&[Command::Dig { target: aim.target, normal: aim.hit.normal, tool: DigTool::Block }]);
                self.wait(0.1);
            }
        }
        false
    }

    /// A solid tower of `edge` x `edge` blocks in the Hearth. Its top is at least `height`
    /// metres above the floor. Returns the middle of the top.
    pub fn build_tower(&mut self, edge: i32, height: f32, mat: Mat) -> Vec3 {
        let hearth = self.sim.landmarks().hearth;
        let lo = voxel_at(hearth + Vec3::Y * 0.1) / 4 - IVec3::new(edge / 2, 0, edge / 2);
        let top = (hearth.y + height).ceil() as i32;
        let hi = IVec3::new(lo.x + edge - 1, top - 1, lo.z + edge - 1);
        self.go(hearth + Vec3::new(-edge as f32 * 0.5 - 4.0, height * 0.5, 0.0));
        self.act(&[Command::Fill { min: lo, max: hi, shape: BlockShape::Cube, turn: 0, mat }]);
        Vec3::new((lo.x + hi.x + 1) as f32 * 0.5, top as f32, (lo.z + hi.z + 1) as f32 * 0.5)
    }

    /// Makes a tower of [`Robot::build_tower`] pretty: posts, balconies, windows, banners, lamps.
    pub fn dress_tower(&mut self, edge: i32, height: f32) {
        let hearth = self.sim.landmarks().hearth;
        let lo = voxel_at(hearth + Vec3::Y * 0.1) / 4 - IVec3::new(edge / 2, 0, edge / 2);
        let top = (hearth.y + height).ceil() as i32 - lo.y;
        let [log, planks, stone, glass, lamp, cloth] =
            ["oak_log", "planks", "dark_stone", "glass", "lamp", "wool_yellow"].map(|m| self.mat(m));
        let mut boxes: Vec<(IVec3, IVec3, BlockShape, u8, Mat)> = Vec::new();
        let mut cube = |a: IVec3, b: IVec3, shape, m| boxes.push((lo + a, lo + b, shape, 0, m));
        // A wide foot, posts at the corners, a balcony every 4 metres.
        cube(IVec3::new(-2, 0, -2), IVec3::new(edge + 1, 0, edge + 1), BlockShape::Slab, stone);
        for (x, z) in [(-1, -1), (-1, edge), (edge, -1), (edge, edge)] {
            cube(IVec3::new(x, 0, z), IVec3::new(x, top - 1, z), BlockShape::Cube, log);
            cube(IVec3::new(x, top, z), IVec3::new(x, top, z), BlockShape::Cube, lamp);
        }
        for y in (4..top).step_by(4) {
            cube(IVec3::new(-1, y, -1), IVec3::new(edge, y, edge), BlockShape::Slab, planks);
        }
        let mut windows = Vec::new();
        for (out, across) in [(IVec3::X, IVec3::Z), (IVec3::NEG_X, IVec3::Z), (IVec3::Z, IVec3::X), (IVec3::NEG_Z, IVec3::X)] {
            let near = IVec3::new(edge / 2, 0, edge / 2) + out * (edge / 2);
            for y in [2, 6, 10] {
                windows.push(lo + near + IVec3::Y * y);
            }
            // Cloth between the balconies, beside the windows.
            for y in [5, 9] {
                for side in [-1, 1] {
                    let at = near + out + across * side;
                    cube(at + IVec3::Y * y, at + IVec3::Y * (y + 2), BlockShape::Post, cloth);
                }
            }
        }
        let middle = Vec3::new(hearth.x, hearth.y, hearth.z);
        for (min, max, shape, turn, mat) in boxes {
            let at = voxel_center((min + max) * 2);
            let away = (at - middle).with_y(0.0).normalize_or(Vec3::X) * 7.0;
            self.act(&[
                Command::Teleport { feet: middle + away + Vec3::Y * (at.y - middle.y).max(1.0) },
                Command::Fill { min, max, shape, turn, mat },
            ]);
        }
        for leaf in windows {
            let at = voxel_center(leaf * 4 + 2);
            let away = (at - middle).with_y(0.0).normalize_or(Vec3::X) * 6.0;
            let target = Target::World(leaf * 4 + 1);
            self.act(&[
                Command::Teleport { feet: at + away },
                Command::Dig { target, normal: IVec3::ZERO, tool: DigTool::Block },
                Command::PlaceBlock { leaf, shape: BlockShape::Cube, turn: 0, mat: glass },
            ]);
        }
    }

    /// Carries what is held to a place and puts it down there. `top` is the ground under it, and
    /// the player stands beside it in the direction `side`.
    pub fn put_down(&mut self, top: Vec3, side: Vec3) -> bool {
        let up = self.up();
        let feet = top + side * 3.0 - up * tp_core::Walker::EYE;
        self.act(&[Command::Look { dir: -side }]);
        // From above, so that it does not get caught at the edge.
        let there = self.go(feet + up * 1.2);
        self.wait(1.0);
        self.fly(feet + up * 0.5);
        self.wait(0.5);
        self.act(&[Command::Drop]);
        self.wait(1.0);
        there
    }

    /// Flies to the bell, rings it and waits for the end of the quake.
    pub fn ring_and_wait(&mut self) -> bool {
        let bell = self.sim.landmarks().bell;
        let away = (self.sim.landmarks().hearth - bell).with_y(0.0).normalize_or(Vec3::X) * 2.5;
        self.go(bell + away - Vec3::Y);
        self.look_at(bell);
        let before = self.events.len();
        self.act(&[Command::RingBell]);
        self.wait_for(crate::QUAKE_SECONDS + 2.0, |r| {
            r.events[before..].iter().any(|e| matches!(e, Event::QuakeEnd { .. }))
        })
    }

    /// The whole round of design chapter 11. Returns the step that failed, if one did.
    pub fn play_round(&mut self) -> Result<(), &'static str> {
        if !self.fell_tower() {
            return Err("the tower did not come loose");
        }
        if !self.wait_for(12.0, |r| matches!(r.sim.goal().heart, HeartState::Awake { .. })) {
            return Err("the Heart did not wake");
        }
        self.wait_for(20.0, |r| r.sim.bodies().len() <= 1);
        if !self.take_heart() {
            return Err("the Heart could not be picked up");
        }
        let brick = self.mat("brick");
        let top = self.build_tower(3, crate::RAISE_HEIGHT + 0.4, brick);
        // On the way it can get caught in a tree and slip out of the hands. Then it is fetched again.
        for _ in 0..3 {
            let there = self.put_down(top, Vec3::NEG_X);
            if self.sim.goal().heart_height >= crate::RAISE_HEIGHT {
                break;
            }
            if !there || !self.take_heart() {
                return Err("the way to the top was blocked");
            }
        }
        if !self.ring_and_wait() {
            return Err("the bell did not start a quake");
        }
        if self.sim.goal().raised { Ok(()) } else { Err("the Heart was not raised") }
    }
}

/// The scenes of design chapter 18, for pictures without a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Scene {
    Start,
    Tower,
    Falling,
    Landed,
    Fire,
    Water,
    Frostwood,
    Hearth,
}

impl Scene {
    pub const ALL: [Scene; 8] = [
        Scene::Start,
        Scene::Tower,
        Scene::Falling,
        Scene::Landed,
        Scene::Fire,
        Scene::Water,
        Scene::Frostwood,
        Scene::Hearth,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Scene::Start => "start",
            Scene::Tower => "tower",
            Scene::Falling => "falling",
            Scene::Landed => "landed",
            Scene::Fire => "fire",
            Scene::Water => "water",
            Scene::Frostwood => "frostwood",
            Scene::Hearth => "hearth",
        }
    }

    pub fn find(name: &str) -> Option<Scene> {
        Scene::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Plays up to the interesting moment. Returns the player of code, the eye and the point
    /// to look at, in metres.
    pub fn prepare(self, cfg: SimConfig, packs: PackSet) -> (Robot, Vec3, Vec3) {
        let mut r = Robot::new(cfg, packs);
        let m = r.sim.landmarks().clone();
        let up = r.up();
        let stone = m.stones.first().map_or(m.hearth, |s| voxel_center((s.min + s.max) / 2));
        let foot = m.stones.first().map_or(m.hearth, |s| stone.with_y(voxel_corner(s.min).y));
        let to_hearth = (m.hearth - foot).with_y(0.0).normalize_or(Vec3::X);
        let beside = up.cross(to_hearth);
        let beside_tower = foot + beside * 30.0 + to_hearth * 14.0 + up * 9.0;
        match self {
            Scene::Start => {
                r.wait(0.5);
                let eye = r.sim.player().eye();
                (r, eye, m.player_look)
            }
            Scene::Tower => {
                r.wait(0.1);
                let eye = r.free_eye(foot, to_hearth * 26.0 + up * 5.0, stone);
                (r, eye, stone)
            }
            Scene::Falling => {
                r.fell_tower();
                // Halfway down: the Heart is 8 m lower than before.
                r.wait_for(12.0, |r| r.saw(|e| matches!(e, Event::HeartAwake { .. })));
                (r, beside_tower, foot + to_hearth * 9.0 + up * 8.0)
            }
            Scene::Landed => {
                r.fell_tower();
                r.wait_for(12.0, |r| r.saw(|e| matches!(e, Event::HeartAwake { .. })));
                r.wait_for(15.0, |r| r.sim.bodies().len() <= 1);
                (r, beside_tower, foot + to_hearth * 12.0)
            }
            Scene::Fire => {
                let door = m.fixtures.first().and_then(|f| f.shut_cells.first()).map_or(m.hut, |c| voxel_center(c.0));
                let front = (door - m.hut).with_y(0.0).normalize_or(Vec3::Z);
                let eye = m.hut + front * 9.0 + up.cross(front) * 6.0 + up * 4.0;
                r.act(&[Command::Teleport { feet: m.hut + front * 5.0 + up * 5.0 }]);
                r.stop();
                r.look_at(m.hut + up * 3.6);
                if let Some(aim) = r.sim.aim(10.0) {
                    r.act(&[Command::Ignite { target: aim.target }]);
                }
                r.wait(7.0);
                (r, eye, m.hut + up * 1.8)
            }
            Scene::Water => {
                let gate = m.fixtures.get(2).and_then(|f| f.shut_cells.first()).map_or(m.pond, |c| voxel_center(c.0));
                let out = (gate - m.pond).with_y(0.0).normalize_or(Vec3::X);
                if let Some(lever) = m.fixtures.get(3).and_then(|f| f.shut_cells.first()) {
                    r.act(&[Command::Teleport { feet: voxel_center(lever.0) + out * 2.0 + up }]);
                    r.stop();
                    r.act(&[Command::Use { at: lever.0 }]);
                }
                r.wait(4.0);
                (r, gate + out * 9.0 + up.cross(out) * 5.0 + up * 4.5, gate - up * 0.8)
            }
            Scene::Frostwood => {
                // Frost jars turn the pond and what stands around it.
                r.act(&[Command::Teleport { feet: m.pond + up * 4.0 }]);
                r.stop();
                for d in [Vec3::ZERO, Vec3::X * 3.0, Vec3::Z * 3.0] {
                    r.act(&[Command::UseItem { item: "frostwood:frost_jar".into(), at: Some(m.pond + d) }]);
                }
                r.wait(2.5);
                let (mut trees, mut n) = (Vec3::ZERO, 0.0);
                for (v, mat) in r.sim.world().filled() {
                    if r.sim.mats().get(mat).key.starts_with("frostwood:") {
                        trees += voxel_center(v);
                        n += 1.0;
                    }
                }
                let trees = trees / f32::max(n, 1.0);
                let from = (m.pond - trees).with_y(0.0).normalize_or(Vec3::X);
                // The frozen pond below, the wood above.
                let look = (m.pond + trees) * 0.5;
                let eye = r.free_eye(m.pond, from * 13.0 + up * 9.0, look);
                (r, eye, look)
            }
            Scene::Hearth => {
                // Errors are fine here: the picture then shows how far it got.
                let _ = r.play_round();
                r.dress_tower(3, crate::RAISE_HEIGHT + 0.4);
                r.wait(3.0);
                (r, m.hearth + to_hearth * 17.0 + beside * 10.0 + up * 9.0, m.hearth + up * 6.5)
            }
        }
    }
}
