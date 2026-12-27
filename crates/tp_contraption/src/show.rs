//! What has to be drawn besides the voxels: ropes, and the wheels of carts on rails. And what
//! can be done to a rope, which has no voxels either.

use crate::defs::Kind;
use crate::machines::{Host, Machines, News, PartId};
use glam::{Mat3, Quat, Vec3};
use tp_core::{MatTable, VOXEL_M};
use tp_physics::Bodies;

/// Metres.
const ROPE_WIDTH: f32 = 0.09;
const ROPE_BIT: f32 = 0.22;

/// One small box to draw.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Block {
    pub at: Vec3,
    pub turn: Quat,
    /// Whole edges in metres.
    pub size: Vec3,
    pub color: [u8; 3],
}

/// The line of a rope that hangs a little when it is longer than the way between its ends.
fn hanging(a: Vec3, b: Vec3, length: f32, down: Vec3) -> Vec<Vec3> {
    let c = a.distance(b);
    let spare = (length - c).max(0.0);
    // The depth of a flat arc of this length.
    let deep = (0.375 * spare * (c + 0.667 * spare)).sqrt().min(length * 0.5);
    let n = ((length.max(c) / ROPE_BIT).ceil() as usize).clamp(1, 320);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            a.lerp(b, t) + down * (deep * 4.0 * t * (1.0 - t))
        })
        .collect()
}

impl Machines {
    /// Points of a rope in world metres.
    pub fn rope_line(&self, bodies: &Bodies, id: PartId, down: Vec3) -> Vec<Vec3> {
        let (Some([a, b]), Some(r)) = (self.rope_ends(bodies, id), self.ropes.get(&id)) else {
            return Vec::new();
        };
        hanging(a, b, r.length, down)
    }

    /// All small boxes. `down` gives the direction of the weight at a place.
    pub fn blocks(&self, bodies: &Bodies, t: &MatTable, down: &dyn Fn(Vec3) -> Vec3) -> Vec<Block> {
        let mut out = Vec::new();
        for a in self.parts.values().filter_map(|p| p.arm.as_ref()) {
            let Host::Body(b) = a.host else { continue };
            let (pos, rot) = bodies.pose(b);
            for &(c, m) in &a.inside {
                // A hair smaller, so that it does not flicker inside the hinge.
                let size = Vec3::splat(VOXEL_M * 0.98);
                out.push(Block { at: pos + rot * c, turn: rot, size, color: t.get(m).color_a });
            }
        }
        for (&id, r) in &self.ropes {
            let Some([a, b]) = self.rope_ends(bodies, id) else { continue };
            let line = hanging(a, b, r.length, down((a + b) * 0.5));
            for (i, w) in line.windows(2).enumerate() {
                let d = w[1] - w[0];
                let long = d.length();
                if long < 1e-4 {
                    continue;
                }
                // Light and dark bits: that looks twisted. Burnt ropes are black.
                let burnt = r.burnt > 0.0;
                let color = match (burnt, i % 2) {
                    (true, _) => [58, 44, 36],
                    (_, 0) => [196, 160, 104],
                    _ => [158, 122, 74],
                };
                let turn = Quat::from_rotation_arc(Vec3::X, d / long)
                    * Quat::from_rotation_x(i as f32 * 0.6);
                let size = Vec3::new(long * 1.08, ROPE_WIDTH, ROPE_WIDTH);
                out.push(Block { at: (w[0] + w[1]) * 0.5, turn, size, color });
            }
        }
        self.small_wheels(bodies, &mut out);
        out
    }

    /// The four wheels below each bogie that moves. While it stands they are voxels.
    fn small_wheels(&self, bodies: &Bodies, out: &mut Vec<Block>) {
        for p in self.parts.values() {
            let (Some(d), Host::Body(b)) = (self.defs.get(&p.key), p.host) else { continue };
            if d.kind != Kind::Bogie {
                continue;
            }
            let (pos, rot) = bodies.pose(b);
            let way = self.bodies.get(&b).and_then(|m| m.rail).map_or(0.0, |r| r.way);
            let radius = VOXEL_M * 0.95;
            let low = p.at - p.out * (d.size[0] as f32 * VOXEL_M - radius);
            let across = p.axis.cross(p.out).normalize_or(Vec3::Z);
            let basis = Quat::from_mat3(&Mat3::from_cols(p.axis, p.out, p.axis.cross(p.out)));
            for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                let hub = pos + rot * (low + p.axis * (x * 0.26) + across * (z * VOXEL_M * 1.5));
                // Three crossed bars look like a round wheel.
                for k in 0..3 {
                    let spin = Quat::from_rotation_z(-way / radius + k as f32 * std::f32::consts::FRAC_PI_3);
                    out.push(Block {
                        at: hub,
                        turn: rot * basis * spin,
                        // Not the same width: sides in one plane would flicker.
                        size: Vec3::new(radius * 1.95, radius * 1.1, VOXEL_M * (0.55 - 0.03 * k as f32)),
                        color: if k == 0 { [88, 86, 92] } else { [70, 68, 74] },
                    });
                }
                out.push(Block {
                    at: hub,
                    turn: rot * basis,
                    size: Vec3::new(0.08, 0.08, VOXEL_M * 0.75),
                    color: [150, 146, 140],
                });
            }
        }
    }

    /// The rope that a ray hits, and how far away. For tools and arrows: ropes are thin, so a
    /// near miss counts too.
    pub fn rope_on_ray(&self, bodies: &Bodies, from: Vec3, dir: Vec3, max: f32, down: Vec3) -> Option<(PartId, f32)> {
        let dir = dir.try_normalize()?;
        let mut best: Option<(PartId, f32)> = None;
        for &id in self.ropes.keys() {
            for p in self.rope_line(bodies, id, down) {
                let t = (p - from).dot(dir);
                let near = (from + dir * t).distance(p) < 0.15 + t * 0.004;
                if near && (0.0..=max).contains(&t) && best.is_none_or(|b| t < b.1) {
                    best = Some((id, t));
                }
            }
        }
        best
    }

    /// Cuts a rope through.
    pub fn cut(&mut self, bodies: &mut Bodies, id: PartId, news: &mut News) {
        self.snap(bodies, id, news);
    }

    /// Ropes near an explosion tear. Parts and what they hold are voxels and break by themselves.
    pub fn blast(&mut self, bodies: &mut Bodies, at: Vec3, radius: f32, down: Vec3, news: &mut News) {
        let near: Vec<PartId> = self
            .ropes
            .keys()
            .copied()
            .filter(|&id| self.rope_line(bodies, id, down).iter().any(|p| p.distance(at) < radius))
            .collect();
        for id in near {
            self.snap(bodies, id, news);
        }
    }

    /// Ropes burn through after two seconds in a fire. `hot` says whether a place burns.
    pub fn burn(&mut self, bodies: &mut Bodies, hot: &dyn Fn(Vec3) -> bool, seconds: f32, down: Vec3, news: &mut News) {
        const HOLDS: f32 = 2.0;
        let mut gone = Vec::new();
        for id in self.ropes.keys().copied().collect::<Vec<_>>() {
            if self.rope_line(bodies, id, down).iter().any(|&p| hot(p))
                && let Some(r) = self.ropes.get_mut(&id)
            {
                r.burnt += seconds;
                if r.burnt > HOLDS {
                    gone.push(id);
                }
            }
        }
        for id in gone {
            self.snap(bodies, id, news);
        }
    }
}
