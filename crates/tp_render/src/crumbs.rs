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
    waiting: Vec<Burst>,
    live: Vec<Crumb>,
    made: i32,
    drawn: usize,
}

impl Crumbs {
    pub const MAX: usize = if cfg!(target_arch = "wasm32") { 1_024 } else { MAX_CRUMBS as usize };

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
            self.start(b, -scene.down(b.at));
        }
        for c in &mut self.live {
            let way = c.kind.way();
            c.age += dt;
            c.speed += scene.down(c.at) * way.weight * dt;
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
        let extra = self.live.len().saturating_sub(Self::MAX);
        self.live.drain(..extra);
    }

    /// Eight words for each crumb, in the layout of the shader.
    fn words(&mut self) -> Vec<u32> {
        let count = self.live.len().max(self.drawn);
        self.drawn = self.live.len();
        let mut out = vec![0u32; count * CRUMB_WORDS as usize];
        for (c, w) in self.live.iter().zip(out.as_chunks_mut::<{ CRUMB_WORDS as usize }>().0) {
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
    if crumbs.live.is_empty() && crumbs.waiting.is_empty() && crumbs.drawn == 0 {
        return;
    }
    crumbs.step(&scene, time.delta_secs().min(0.05));
    scene.crumbs = crumbs.words();
    let seen = if crumbs.live.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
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
    }
}
