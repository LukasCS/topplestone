//! The player made of code on the round planet: he walks around it, brings down each of the six
//! Topplestones in its own way, carries the Hearts home and raises them. For tests, the speed
//! list and pictures. Everything goes through [`Command`], like the real player.

use crate::scenes::Robot;
use crate::{Command, DigTool, Event, HeartState, RAISE_HEIGHT, Target};
use glam::{DVec3, IVec3, Vec3};
use std::collections::BTreeSet;
use tp_adventure::level as level_of;
use tp_core::{BlockShape, Mat, VOXEL_M, sides_of};
use tp_worldgen::{Stone, Way};

/// What a walk around the planet was like.
#[derive(Copy, Clone, Debug, Default)]
pub struct Walked {
    /// Turns around the middle of the planet along the way: 1 = once around.
    pub turns: f32,
    pub meters: f32,
    pub seconds: f32,
    /// How often he had to dig himself free.
    pub dug: u32,
}

impl Robot {
    fn no_move(fly: bool) -> Command {
        Command::Move { dir: Vec3::ZERO, run: false, jump: false, fly }
    }

    /// The place of a voxel address.
    pub fn place(&self, v: IVec3) -> Vec3 {
        self.sim.world().info().center(v)
    }

    /// Flies there around the planet: up, along a great circle, and down.
    pub fn fly_round(&mut self, feet: Vec3) -> bool {
        let info = *self.sim.world().info();
        let carries = self.sim.held().is_some();
        // With something in the hands he keeps well above the trees.
        let above = if carries { 26.0 } else { 14.0 };
        let high = info.height(self.sim.player().pos).max(info.height(feet)) + above;
        let mut risen = false;
        for _ in 0..12_000 {
            let p = self.sim.player().pos;
            let up = info.up_at(p);
            let to = feet - p;
            if to.length() < 0.2 {
                self.act(&[Self::no_move(true)]);
                return true;
            }
            let side = level_of(to, up);
            // On the far side of the planet "level" is short, but the way is long.
            let far = up.angle_between(info.up_at(feet)) * info.point(DVec3::ZERO).length().max(1.0) + side.length();
            let dir = if far < 6.0 || to.length() < 8.0 {
                to.normalize() * (to.length() / 1.5).min(1.0)
            } else {
                let climb = ((high - info.height(p)) * 0.3).clamp(-1.0, 1.0);
                risen |= climb < 0.5;
                let along = side.normalize_or(sides_of(up)[0]) * if risen { 1.0 } else { 0.0 };
                (along + up * climb).normalize_or(up)
            };
            let mut cmds = vec![Command::Move { dir, run: far > 12.0 && !carries, jump: false, fly: true }];
            if carries && far > 8.0 {
                // The view goes around the planet with him, or the thing would hang in the ground.
                let old = level_of(self.sim.look(), up).normalize_or(sides_of(up)[0]);
                let ahead = side.normalize_or(old);
                // Over the head on the way up, so that it fits through a shaft.
                let want = if risen { ahead + up * 0.3 } else { old + up * 2.0 };
                let look = self.sim.look().lerp(want.normalize(), 0.04);
                cmds.push(Command::Look { dir: look.normalize_or(ahead) });
            }
            self.act(&cmds);
        }
        self.act(&[Self::no_move(true)]);
        false
    }

    /// Walks, runs, jumps, swims and digs around the planet, always straight ahead, until he has
    /// come around once or the time is over. No flying, no jumping from place to place.
    pub fn walk_round(&mut self, most_seconds: f32) -> Walked {
        let info = *self.sim.world().info();
        let start = info.up_at(self.sim.player().pos);
        // The axis of the great circle that he follows.
        let axis = sides_of(start)[0];
        let mut w = Walked::default();
        let mut angle = 0.0f32;
        let mut last = self.sim.player().pos;
        // Best angle so far, and seconds since then.
        let (mut best, mut still) = (0.0f32, 0.0f32);
        while w.seconds < most_seconds && angle < std::f32::consts::TAU {
            let p = self.sim.player().pos;
            let up = info.up_at(p);
            // Back to the circle when something pushed him off it.
            let off = up.dot(axis);
            let ahead = axis.cross(up).normalize_or_zero();
            let mut dir = (ahead - level_of(axis, up) * (off * 6.0).clamp(-0.7, 0.7)).normalize_or(ahead);
            if still > 1.5 {
                // Around it: some time to one side, then to the other, further each time.
                let turn = (still / 3.0) as i32;
                let side = if turn % 2 == 0 { 1.0 } else { -1.0 };
                dir = glam::Quat::from_axis_angle(up, side * (0.6 + 0.25 * turn as f32).min(1.9)) * dir;
            }
            let wet = self.sim.player().wet > 0.4;
            // In water he swims up a little.
            let go = if wet { (dir + up * 0.4).normalize() } else { dir };
            let jump = self.sim.player().bumped > 0.5 || still > 0.5 && self.sim.steps().is_multiple_of(40);
            let mut cmds = vec![Command::Look { dir: ahead }, Command::Move { dir: go, run: true, jump, fly: false }];
            if still > 14.0 && self.sim.steps().is_multiple_of(15) {
                // Then he digs, a player would too.
                let eye = self.sim.player().eye();
                for low in [0.0, 0.9] {
                    if let Some(a) = self.sim.aim_from(eye - up * low, ahead, 3.0) {
                        cmds.push(Command::Dig { target: a.target, normal: a.hit.normal, tool: DigTool::Block });
                        w.dug += 1;
                    }
                }
            }
            self.act(&cmds);
            w.seconds += crate::STEP;
            let now = self.sim.player().pos;
            w.meters += now.distance(last);
            last = now;
            let new = info.up_at(now);
            // The turn around the axis since the last step.
            let (a, b) = (level_of(up, axis), level_of(new, axis));
            angle += a.cross(b).dot(axis).atan2(a.dot(b));
            if angle > best + 0.004 {
                (best, still) = (angle, 0.0);
            } else {
                still += crate::STEP;
            }
        }
        self.act(&[Self::no_move(false)]);
        w.turns = angle / std::f32::consts::TAU;
        w
    }

    /// Voxels around a tower. `p` is counted from the foot of the tower, `wide` voxels more on
    /// each side.
    fn around(&self, s: &Stone, wide: i32, y: std::ops::Range<i32>, f: impl Fn(IVec3, Mat) -> bool) -> Vec<IVec3> {
        let w = self.sim.world();
        let mut all = Vec::new();
        for y in y {
            for z in -wide..20 + wide {
                for x in -wide..20 + wide {
                    let p = IVec3::new(x, y, z);
                    let corner = s.heart.with_y(s.min.y) - IVec3::new(9, 0, 9);
                    let Some(v) = w.info().canon(corner + p) else { continue };
                    let m = w.get(v);
                    if self.sim.mats().is_solid(m) && m != Mat::HEART && f(p, m) {
                        all.push(v);
                    }
                }
            }
        }
        all
    }

    /// Digs these voxels away, 1 m block for 1 m block, and stands near each of them.
    pub fn dig_all(&mut self, voxels: &[IVec3], stop: impl Fn(&Robot) -> bool) {
        let blocks: BTreeSet<[i32; 3]> = voxels.iter().map(|v: &IVec3| [v.x >> 2, v.y >> 2, v.z >> 2]).collect();
        for b in blocks {
            if stop(self) {
                return;
            }
            let leaf = IVec3::from_array(b);
            let corner = leaf * 4;
            let there = |r: &Robot| {
                (0..64)
                    .map(|n| corner + IVec3::new(n & 3, n >> 4, n >> 2 & 3))
                    .find(|&v| r.sim.mats().breaks(r.sim.world().get(v), f32::MAX))
            };
            let Some(v) = there(self) else { continue };
            let at = self.place(v);
            if self.sim.player().eye().distance(at) > 9.0 {
                let up = self.sim.world().info().up_at(at);
                let away = level_of(self.sim.player().pos - at, up).normalize_or(sides_of(up)[0]);
                self.act(&[Command::Teleport { feet: at + away * 6.0 + up * 2.0 }, Self::no_move(true)]);
            }
            let dir = at - self.sim.player().eye();
            self.act(&[
                Command::Look { dir },
                Command::Dig { target: Target::World(v), normal: IVec3::ZERO, tool: DigTool::Block },
            ]);
        }
    }

    /// Brings down one Topplestone in the way of its climate. True when its Heart is awake.
    pub fn topple(&mut self, i: usize) -> bool {
        let s = self.sim.landmarks().stones[i];
        if s.way == Way::Walks {
            // It gets up when he comes near.
            let foot = self.place(s.heart.with_y(s.min.y));
            let up = self.sim.world().info().up_at(foot);
            self.act(&[Command::Teleport { feet: foot + sides_of(up)[0] * 16.0 + up * 8.0 }, Self::no_move(true)]);
            return self.cut_legs(i);
        }
        for n in 0..5 {
            if self.use_way(i) {
                return true;
            }
            if std::env::var_os("TP_SHOW").is_some() {
                let h = self.sim.heart_at(i).map_or(0.0, |p| self.sim.world().info().height(p));
                println!("  try {n}: the Heart is {h:.1} m high, {:?}", self.sim.hearts()[i]);
            }
        }
        self.dig_out(i)
    }

    /// Once the way of its climate. A tower that sank only a little stands again, and he goes on
    /// where it stands now.
    fn use_way(&mut self, i: usize) -> bool {
        let mut s = self.sim.landmarks().stones[i];
        if let HeartState::Asleep { at } = self.sim.hearts()[i].state {
            let moved = at - s.heart;
            (s.min, s.max, s.heart) = (s.min + moved, s.max + moved, at);
        }
        let info = *self.sim.world().info();
        let foot = info.center(s.heart.with_y(s.min.y));
        let up = info.up_at(foot);
        let side = sides_of(up)[0];
        self.act(&[Command::Teleport { feet: foot + side * 16.0 + up * 8.0 }, Self::no_move(true)]);
        let named = |r: &Robot, names: &[&str]| -> Vec<Mat> {
            names.iter().filter_map(|n| r.sim.mats().find(n)).collect()
        };
        // The Heart alone can also come loose in its niche while the walls crumble. That is not
        // the tower.
        let loose = move |r: &Robot| match r.sim.hearts()[i].state {
            HeartState::Falling { body, .. } => r.sim.bodies().mass(body) > 5000.0,
            HeartState::Asleep { .. } => false,
            _ => true,
        };
        let wedge = |r: &Robot, far: i32| r.around(&s, 0, 2..7, |p, _| p.x < far);
        match s.way {
            Way::Plain | Way::Drowned => {
                let cut = wedge(self, 13);
                self.dig_all(&cut, loose);
            }
            Way::Chained => {
                let metal = named(self, &["core:iron", "core:copper"]);
                let chains = self.around(&s, 14, 20..70, |p, m| metal.contains(&m) && !(0..20).contains(&p.x));
                self.dig_all(&chains, loose);
                let cut = wedge(self, 13);
                self.dig_all(&cut, loose);
            }
            Way::Walks => {}
            Way::Roots => {
                let wood = named(self, &["climates:giant_log"]);
                let one = self.around(&s, 24, -16..-6, |p, m| p.x < 8 && wood.contains(&m));
                self.dig_all(&one, loose);
            }
            Way::Frozen => {
                let ice = named(self, &["core:ice"]);
                let all = self.around(&s, 18, 0..60, |_, m| ice.contains(&m));
                self.dig_all(&all, loose);
                let cut = wedge(self, 13);
                self.dig_all(&cut, loose);
            }
            Way::Buried => {
                let bridges = self.around(&s, 12, -6..0, |p, _| {
                    let c = p - 10;
                    let far = c.x.abs().max(c.z.abs());
                    far > 14 && far < 21
                });
                self.dig_all(&bridges, loose);
            }
        }
        // Still standing: everything of the foot goes, side after side.
        for far in [16, 20] {
            if !self.wait_for(1.0, loose) {
                let cut = wedge(self, far);
                self.dig_all(&cut, loose);
            }
        }
        // Out of the way.
        self.act(&[Command::Teleport { feet: foot + side * 26.0 + up * 16.0 }, Self::no_move(true)]);
        self.is_awake(i, 20.0)
    }

    /// The tower came to rest before its Heart had fallen deep enough. He digs the Heart out of
    /// the wreck and then the ground away from under it.
    fn dig_out(&mut self, i: usize) -> bool {
        let info = *self.sim.world().info();
        for wide in [3, 4, 6, 8, 10] {
            let HeartState::Asleep { at } = self.sim.hearts()[i].state else { break };
            if std::env::var_os("TP_SHOW").is_some() {
                println!("  Heart rests {:.1} m high, digs {wide} around it", self.sim.heart_at(i).map_or(0.0, |p| info.height(p)));
            }
            let mut all = Vec::new();
            for n in 0..(2 * wide + 2) * (2 * wide + 2) * (4 * wide + 2) {
                let e = 2 * wide + 2;
                let p = IVec3::new(n % e - wide, n / (e * e) - 3 * wide, n / e % e - wide);
                let Some(v) = info.canon(at + p) else { continue };
                let m = self.sim.world().get(v);
                if m != Mat::HEART && self.sim.mats().is_solid(m) {
                    all.push(v);
                }
            }
            self.dig_all(&all, move |r| !matches!(r.sim.hearts()[i].state, HeartState::Asleep { .. }));
            if self.is_awake(i, 12.0) {
                return true;
            }
        }
        self.is_awake(i, 1.0)
    }

    fn is_awake(&mut self, i: usize, seconds: f32) -> bool {
        self.wait_for(seconds, |r| matches!(r.sim.hearts()[i].state, HeartState::Awake { .. }))
    }

    /// The stone of the Dunes gets up when somebody comes. He cuts the legs on one side: on three
    /// legs it still stands.
    fn cut_legs(&mut self, i: usize) -> bool {
        if !self.wait_for(5.0, |r| r.sim.walking_stone().is_some()) {
            return false;
        }
        for _ in 0..400 {
            let HeartState::Falling { body: id, .. } = self.sim.hearts()[i].state else { break };
            let Some(piece) = self.sim.bodies().piece(id) else { break };
            let info = *piece.grid.info();
            let (pos, rot) = self.sim.bodies().pose(id);
            let middle = self.sim.bodies().center(id);
            let up = self.sim.world().info().up_at(middle);
            let low = |v: IVec3| (pos + rot * info.center(v) - middle).dot(up);
            let least = piece.grid.filled().map(|c| low(c.0)).fold(f32::MAX, f32::min);
            // Shins, on the side of low x of its own grid.
            let leg = piece.grid.filled().map(|c| c.0).filter(|&v| (1.0..2.6).contains(&(low(v) - least)));
            let Some(v) = leg.min_by_key(|v| (v.x, v.z, v.y)) else { break };
            let half = piece.grid.info().size_voxels.x / 2;
            if v.x > half {
                // Both legs of this side are gone. Now it tips.
                break;
            }
            let at = pos + rot * info.center(v);
            let away = level_of(at - middle, up).normalize_or(sides_of(up)[0]);
            self.act(&[Command::Teleport { feet: at + away * 5.0 + up }, Self::no_move(true)]);
            let dir = at - self.sim.player().eye();
            self.act(&[
                Command::Look { dir },
                Command::Dig { target: Target::Body(id, v), normal: IVec3::ZERO, tool: DigTool::Block },
            ]);
        }
        self.is_awake(i, 20.0)
    }

    /// Goes to an awake Heart, digs it free if needed, and picks it up.
    pub fn take_heart_of(&mut self, i: usize) -> bool {
        self.wait_for(30.0, |r| match r.sim.hearts()[i].state {
            HeartState::Awake { body } => r.sim.bodies().velocity(body).0.length() < 0.05,
            _ => false,
        });
        for n in 0..90 {
            let HeartState::Awake { body } = self.sim.hearts()[i].state else { return false };
            let Some(heart) = self.sim.heart_at(i) else { return false };
            let up = self.sim.world().info().up_at(heart);
            let [a, b] = sides_of(up);
            // From another side each time that he sees only stone.
            let turn = (n / 10) as f32 * 1.1;
            let stand = heart + up * 1.2 + (a * turn.cos() + b * turn.sin()) * 1.5;
            if self.sim.player().pos.distance(stand) > 1.5 {
                self.act(&[Command::Teleport { feet: stand }, Self::no_move(true)]);
            }
            self.look_at(heart);
            let Some(aim) = self.sim.aim(8.0) else {
                self.wait(0.1);
                continue;
            };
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

    /// Digs away what hangs over a Heart, like a player who has to get out of a mountain with it.
    fn open_the_sky(&mut self, i: usize) {
        for _ in 0..3 {
            let Some(heart) = self.sim.heart_at(i) else { return };
            let info = *self.sim.world().info();
            let up = info.up_at(heart);
            let [a, b] = sides_of(up);
            let mut roof = BTreeSet::new();
            // Room for the Heart, his arm and himself.
            for n in 0..81 {
                let from = heart + (a * (n % 9 - 4) as f32 + b * (n / 9 - 4) as f32) * 0.5 + up;
                let w = self.sim.world();
                if w.raycast(self.sim.mats(), from, up, 60.0).is_none() {
                    continue;
                }
                for h in 0..240 {
                    let v = info.voxel_at(from + up * (h as f32 * VOXEL_M));
                    let m = w.get(v);
                    if m != Mat::HEART && self.sim.mats().is_solid(m) {
                        roof.insert(v.to_array());
                    }
                }
            }
            if roof.is_empty() {
                return;
            }
            let roof: Vec<IVec3> = roof.into_iter().map(IVec3::from_array).collect();
            self.dig_all(&roof, |_| false);
            self.wait_for(20.0, |r| r.sim.calm());
        }
    }

    /// A tower of 3 x 3 blocks in the Hearth of the planet, `beside` blocks from its middle.
    /// Returns the middle of its top.
    pub fn build_round_tower(&mut self, beside: IVec3, height: f32, mat: Mat) -> Vec3 {
        let info = *self.sim.world().info();
        let hearth = self.sim.landmarks().hearth;
        let up = info.up_at(hearth);
        let foot = info.voxel_at(hearth + up * 0.1) / 4;
        let lo = foot + beside - IVec3::new(1, 0, 1);
        let high = height.ceil() as i32;
        let side = sides_of(up)[0];
        self.act(&[Command::Teleport { feet: hearth + side * 7.0 + up * height * 0.5 }, Self::no_move(true)]);
        for y in (0..high).step_by(4) {
            let max = lo + IVec3::new(2, (y + 3).min(high - 1), 2);
            let min = lo + IVec3::Y * y;
            self.act(&[Command::Fill { min, max, shape: BlockShape::Cube, turn: 0, mat }]);
        }
        info.point(DVec3::new(lo.x as f64 * 4.0 + 6.0, (lo.y + high) as f64 * 4.0, lo.z as f64 * 4.0 + 6.0))
    }

    /// Brings one Heart from its Topplestone to the top of the tower in the Hearth and rings the
    /// bell. Returns the step that failed, if one did.
    pub fn raise_heart(&mut self, i: usize, top: Vec3) -> Result<(), &'static str> {
        if !self.topple(i) {
            return Err("the Heart did not wake");
        }
        self.wait_for(25.0, |r| r.sim.bodies().len() <= 2);
        let up = self.sim.world().info().up_at(top);
        let [a, b] = sides_of(up);
        for n in 0..4 {
            self.open_the_sky(i);
            if !self.take_heart_of(i) {
                return Err("the Heart could not be picked up");
            }
            let side = [a, b, -a, -b][n];
            let feet = top + side * 3.0 - up * tp_core::Walker::EYE;
            self.act(&[Command::Look { dir: -side }]);
            // From above, so that it does not get caught at the edge.
            if !self.fly_round(feet + up * 1.4) {
                self.act(&[Command::Teleport { feet: feet + up * 1.4 }]);
            }
            self.act(&[Command::Look { dir: -side }]);
            self.wait(1.0);
            self.fly_round(feet + up * 0.5);
            self.wait(0.5);
            self.act(&[Command::Drop]);
            self.wait(1.0);
            // Mountains are high too, so it must also be near the tower.
            let info = *self.sim.world().info();
            let hearth = info.height(self.sim.landmarks().hearth);
            if self.sim.heart_at(i).is_some_and(|p| p.distance(top) < 4.0 && info.height(p) - hearth >= RAISE_HEIGHT) {
                break;
            }
        }
        if std::env::var_os("TP_SHOW").is_some() {
            let g = self.sim.goal();
            let h = self.sim.landmarks().hearth;
            println!("before the bell: {g:?}, Heart {:?}, top {top}, hearth {h}, radius {}", self.sim.heart_at(i), self.sim.landmarks().hearth_radius);
            let said = self.events.iter().filter(|e| matches!(e, Event::Message(_))).collect::<Vec<_>>();
            println!("{said:?}");
        }
        let bell = self.sim.landmarks().bell;
        let up = self.sim.world().info().up_at(bell);
        let away = level_of(self.sim.landmarks().hearth - bell, up).normalize_or(a) * 2.5;
        self.act(&[Command::Teleport { feet: bell + away - up }, Self::no_move(true)]);
        let before = self.events.len();
        self.act(&[Command::RingBell]);
        self.wait_for(crate::QUAKE_SECONDS + 2.0, |r| {
            r.events[before..].iter().any(|e| matches!(e, Event::QuakeEnd { .. }))
        });
        if self.sim.hearts()[i].raised { Ok(()) } else { Err("the Heart was not raised") }
    }
}
