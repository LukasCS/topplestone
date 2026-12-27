//! Small cubes that fly, fall and vanish. Only for the eye: they change nothing in the world.

use crate::gpu::CrumbMesh;
use crate::layout::{CRUMB_WORDS, MAX_CRUMBS};
use crate::scene::VoxelScene;
use bevy::prelude::*;
use tp_core::{VOXEL_M, hash01};

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum CrumbKind {
    /// Small cubes that fall, bounce and vanish.
    Chips,
    Dust,
    Spark,
    Smoke,
    Drops,
    /// Licks of fire that rise and shrink. The colour of the burst is not used.
    Flame,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Burst {
    pub kind: CrumbKind,
    pub at: Vec3,
    /// Metres around `at` in which they start.
    pub radius: f32,
    pub color: [u8; 3],
    pub count: u32,
    /// Metres per second.
    pub speed: f32,
}

/// A small box that stands or moves where the game says: a bit of a rope, a wheel, a stone in
/// the air. It is drawn like a crumb, but it stays until [`Crumbs::boxes`] changes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SmallBox {
    /// Its middle, in metres.
    pub at: Vec3,
    pub turn: Quat,
    /// Whole edges in metres, at most 4 m each.
    pub size: Vec3,
    pub color: [u8; 3],
    /// 0 = lit by the sun, 1 = shines by itself.
    pub glow: f32,
}

impl SmallBox {
    /// Eight words. The last one tells the shader that this is a box and not a crumb.
    fn words(&self) -> [u32; CRUMB_WORDS as usize] {
        let at = self.at / VOXEL_M;
        let edge = |v: f32| ((v / 4.0 * 1023.0).round() as u32).clamp(1, 1023);
        let q = self.turn.normalize().to_array().map(|v| (v * 127.0).round() as i8 as u8);
        [
            at.x.to_bits(),
            at.y.to_bits(),
            at.z.to_bits(),
            edge(self.size.x) | edge(self.size.y) << 10 | edge(self.size.z) << 20,
            u32::from_le_bytes([self.color[0], self.color[1], self.color[2], 255]),
            u32::from_le_bytes(q),
            self.glow.to_bits(),
            1,
        ]
    }
}

struct Crumb {
    kind: CrumbKind,
    at: Vec3,
    speed: Vec3,
    age: f32,
    life: f32,
    /// Edge in metres at its largest.
    size: f32,
    color: [u8; 3],
    spin: f32,
    angle: f32,
}

/// How one kind behaves.
struct Way {
    life: f32,
    size: f32,
    /// Metres per second squared; negative = rises.
    weight: f32,
    /// Share of the speed that air takes per second.
    drag: f32,
    /// Extra speed upward at the start, as a share of `speed`.
    lift: f32,
    glow: f32,
    bounces: bool,
}

impl CrumbKind {
    fn way(self) -> Way {
        let way = |life, size, weight, drag, lift, glow, bounces| Way { life, size, weight, drag, lift, glow, bounces };
        match self {
            CrumbKind::Chips => way(1.6, 0.11, 14.0, 0.4, 0.7, 0.0, true),
            CrumbKind::Dust => way(1.5, 0.34, -0.3, 3.0, 0.25, 0.0, false),
            CrumbKind::Spark => way(0.8, 0.06, 7.0, 0.8, 0.8, 2.2, true),
            CrumbKind::Smoke => way(2.8, 0.34, -1.3, 1.4, 0.4, 0.0, false),
            CrumbKind::Drops => way(1.1, 0.09, 14.0, 0.2, 1.0, 0.0, false),
            CrumbKind::Flame => way(0.7, 0.22, -5.0, 2.5, 0.5, 0.9, false),
        }
    }
}

/// Small flying things that are only for the eye. At most 2,048 live at once (1,024 in the
/// browser); new ones then replace the oldest.
#[derive(Resource, Default)]
pub struct Crumbs {
    /// Boxes to draw in every picture. The caller fills the list anew when something moved.
    /// Of too many only the first [`Crumbs::MOST_BOXES`] are drawn.
    pub boxes: Vec<SmallBox>,
    waiting: Vec<Burst>,
    live: Vec<Crumb>,
    made: i32,
    drawn: usize,
}

impl Crumbs {
    pub const MAX: usize = if cfg!(target_arch = "wasm32") { 1_024 } else { MAX_CRUMBS as usize };

    /// The rest is kept free for crumbs that fly.
    pub const MOST_BOXES: usize = Self::MAX / 4 * 3;

    pub fn burst(&mut self, b: Burst) {
        self.waiting.push(b);
        self.waiting.truncate(256);
    }

    /// How many fly now.
    pub fn count(&self) -> usize {
        self.live.len()
    }

    fn start(&mut self, b: Burst, up: Vec3) {
        let way = b.kind.way();
        for _ in 0..b.count.min(400) {
            self.made = self.made.wrapping_add(1);
            let r = |salt| hash01(11, 0, IVec3::new(self.made, 0, 0), salt);
            let ball = |s| {
                let (h, a) = (r(s) * 2.0 - 1.0, r(s + 1) * std::f32::consts::TAU);
                let flat = (1.0 - h * h).sqrt();
                Vec3::new(flat * a.cos(), h, flat * a.sin())
            };
            let out = ball(0);
            let shade = 0.8 + 0.4 * r(4);
            self.live.push(Crumb {
                kind: b.kind,
                at: b.at + ball(2) * b.radius * r(5).cbrt(),
                speed: (out * (0.35 + 0.65 * r(6)) + up * way.lift * r(7)) * b.speed,
                age: 0.0,
                life: way.life * (0.6 + 0.8 * r(8)),
                size: way.size * (0.6 + 0.8 * r(9)),
                color: b.color.map(|c| (c as f32 * shade).min(255.0) as u8),
                spin: (r(10) - 0.5) * if way.bounces { 24.0 } else { 3.0 },
                angle: r(12) * 6.0,
            });
        }
    }

    fn step(&mut self, scene: &VoxelScene, dt: f32) {
        for b in std::mem::take(&mut self.waiting) {
            self.start(b, scene.up(b.at));
        }
        for c in &mut self.live {
            let way = c.kind.way();
            c.age += dt;
            c.speed -= scene.up(c.at) * way.weight * dt;
            c.speed *= (1.0 - way.drag * dt).max(0.0);
            c.angle += c.spin * dt;
            // Started inside something that was not broken: do not show it.
            if scene.filled(c.at) {
                c.age = c.life;
                continue;
            }
            let to = c.at + c.speed * dt;
            if !scene.filled(to) {
                c.at = to;
                continue;
            }
            if c.kind == CrumbKind::Drops {
                c.age = c.life;
                continue;
            }
            // Take the way axis by axis and turn back what leads into the voxel.
            for k in 0..3 {
                let mut probe = c.at;
                probe[k] = to[k];
                if scene.filled(probe) {
                    c.speed[k] *= if way.bounces { -0.35 } else { 0.0 };
                } else {
                    c.at = probe;
                }
            }
            c.speed *= 0.8;
            c.spin *= 0.6;
        }
        self.live.retain(|c| c.age < c.life);
        let room = Self::MAX - self.boxes.len().min(Self::MOST_BOXES);
        let extra = self.live.len().saturating_sub(room);
        self.live.drain(..extra);
    }

    /// Eight words for each crumb, in the layout of the shader.
    fn words(&mut self) -> Vec<u32> {
        let boxes = self.boxes.len().min(Self::MOST_BOXES);
        let all = boxes + self.live.len();
        let count = all.max(self.drawn);
        self.drawn = all;
        let mut out = vec![0u32; count * CRUMB_WORDS as usize];
        let places = out.as_chunks_mut::<{ CRUMB_WORDS as usize }>().0;
        for (b, w) in self.boxes.iter().zip(places[..boxes].iter_mut()) {
            *w = b.words();
        }
        for (c, w) in self.live.iter().zip(places[boxes..].iter_mut()) {
            let way = c.kind.way();
            let x = c.age / c.life;
            // Puffs grow first; all shrink away at the end instead of blinking out.
            let grow = if way.bounces { 1.0 } else { (0.4 + x * 3.0).min(1.0) };
            let size = c.size * grow * (1.0 - x.powi(3));
            let mut color = c.color;
            if c.kind == CrumbKind::Flame {
                color = [255, (205.0 - 130.0 * x) as u8, (70.0 * (1.0 - x)) as u8];
            }
            let at = c.at / VOXEL_M;
            *w = [
                at.x.to_bits(),
                at.y.to_bits(),
                at.z.to_bits(),
                (size / VOXEL_M).to_bits(),
                u32::from_le_bytes([color[0], color[1], color[2], 255]),
                c.angle.to_bits(),
                (way.glow * (1.0 - x)).to_bits(),
                0,
            ];
        }
        out
    }
}

pub(crate) fn fly(
    time: Res<Time>,
    mut crumbs: ResMut<Crumbs>,
    mut scene: ResMut<VoxelScene>,
    mut mesh: Query<&mut Visibility, With<CrumbMesh>>,
) {
    if crumbs.live.is_empty() && crumbs.waiting.is_empty() && crumbs.boxes.is_empty() && crumbs.drawn == 0 {
        return;
    }
    crumbs.step(&scene, time.delta_secs().min(0.05));
    scene.crumbs = crumbs.words();
    let nothing = crumbs.live.is_empty() && crumbs.boxes.is_empty();
    let seen = if nothing { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut mesh {
        v.set_if_neq(seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tp_core::testkit::{flat_64, materials};

    #[test]
    fn render_crumbs_land_and_vanish() {
        let t = materials();
        let mut scene = VoxelScene::default();
        scene.set_materials(&t);
        scene.upload_world(&flat_64(&t));
        let mut crumbs = Crumbs::default();
        let at = Vec3::new(20.0, 9.0, 20.0);
        for _ in 0..20 {
            crumbs.burst(Burst { kind: CrumbKind::Chips, at, radius: 0.5, color: [90; 3], count: 200, speed: 5.0 });
        }
        crumbs.step(&scene, 1.0 / 60.0);
        assert_eq!(crumbs.count(), Crumbs::MAX, "the cap holds");
        for _ in 0..300 {
            crumbs.step(&scene, 1.0 / 60.0);
            assert!(crumbs.live.iter().all(|c| !scene.filled(c.at)), "a crumb is inside the ground");
        }
        assert_eq!(crumbs.count(), 0);
        crumbs.drawn = 5;
        assert!(crumbs.words().iter().all(|&w| w == 0), "the last picture clears the old ones");
        // Boxes stay, and crumbs leave them their places.
        let one = SmallBox { at, turn: Quat::IDENTITY, size: Vec3::splat(0.5), color: [9; 3], glow: 0.0 };
        crumbs.boxes = vec![one; Crumbs::MAX];
        for _ in 0..9 {
            crumbs.burst(Burst { kind: CrumbKind::Dust, at, radius: 0.5, color: [90; 3], count: 400, speed: 1.0 });
        }
        crumbs.step(&scene, 1.0 / 60.0);
        let words = crumbs.words();
        assert_eq!(words.len(), Crumbs::MAX * CRUMB_WORDS as usize);
        assert_eq!(words.chunks(CRUMB_WORDS as usize).filter(|w| w[7] == 1).count(), Crumbs::MOST_BOXES);
        assert_eq!((words[3] & 1023, words[5] >> 24), (128, 127), "edge and turn");
    }
}
