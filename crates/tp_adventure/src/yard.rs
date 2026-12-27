//! A small stand-in world for tests, the balance check and pictures: an island or a ball of
//! voxels, and a simple way to move creatures in it. The game does not use this; it has
//! `tp_core` and `tp_physics`.

use crate::beasts::{Body, BodyPart, Motion, Wish};
use crate::shell::Shell;
use crate::{VOXEL_M, World, level, roll};
use glam::{IVec3, Vec3};
use std::collections::BTreeMap;

/// Name, toughness, kind: 's' solid, 'w' water. The numbers are those of `packs/core`.
const MATERIALS: [(&str, u16, char); 21] = [
    ("core:grass", 10, 's'),
    ("core:dirt", 10, 's'),
    ("core:sand", 8, 's'),
    ("core:clay", 15, 's'),
    ("core:stone", 60, 's'),
    ("core:dark_stone", 80, 's'),
    ("core:oak_log", 30, 's'),
    ("core:planks", 25, 's'),
    ("core:leaves", 3, 's'),
    ("core:thatch", 4, 's'),
    ("core:wool_white", 5, 's'),
    ("core:glass", 8, 's'),
    ("core:brick", 55, 's'),
    ("core:copper", 90, 's'),
    ("core:iron", 120, 's'),
    ("core:charcoal", 6, 's'),
    ("core:lamp", 15, 's'),
    ("core:gravel", 8, 's'),
    ("core:moss", 4, 's'),
    ("core:bedrock", u16::MAX, 's'),
    ("core:sea", u16::MAX, 'w'),
];

pub struct Yard {
    pub size: IVec3,
    voxels: Vec<u8>,
    /// Middle of the ball, or `None` for the island.
    pub center: Option<Vec3>,
}

fn number(name: &str) -> u8 {
    MATERIALS.iter().position(|m| m.0 == name).map_or(0, |i| i as u8 + 1)
}

pub fn toughness(name: &str) -> u16 {
    MATERIALS.iter().find(|m| m.0 == name).map_or(0, |m| m.1)
}

impl World for Yard {
    fn down(&self, at: Vec3) -> Vec3 {
        self.center.map_or(Vec3::NEG_Y, |c| (c - at).normalize_or(Vec3::NEG_Y))
    }
    fn height(&self, at: Vec3) -> f32 {
        self.center.map_or(at.y, |c| at.distance(c))
    }
    fn solid(&self, at: Vec3) -> bool {
        self.def(at).is_some_and(|m| m.2 == 's')
    }
    fn wet(&self, at: Vec3) -> bool {
        self.def(at).is_some_and(|m| m.2 == 'w')
    }
    fn material(&self, at: Vec3) -> Option<&str> {
        self.def(at).map(|m| m.0)
    }
}

/// The voxel at a point.
pub fn voxel(p: Vec3) -> IVec3 {
    (p / VOXEL_M).floor().as_ivec3()
}

pub fn middle(v: IVec3) -> Vec3 {
    (v.as_vec3() + 0.5) * VOXEL_M
}

/// Smooth random hills from 0 to 1.
fn hills(seed: u64, x: f32, z: f32, wide: f32) -> f32 {
    let (x, z) = (x / wide, z / wide);
    let (a, b) = (x.floor(), z.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - a), ease(z - b));
    let at = |i: f32, j: f32| {
        roll(seed ^ wide as u64, (a + i + 5000.0) as u64, (b + j + 5000.0) as u64)
    };
    let low = at(0.0, 0.0) * (1.0 - u) + at(1.0, 0.0) * u;
    let high = at(0.0, 1.0) * (1.0 - u) + at(1.0, 1.0) * u;
    low * (1.0 - v) + high * v
}

impl Yard {
    pub fn empty(size: IVec3) -> Yard {
        Yard { size, voxels: vec![0; size.element_product() as usize], center: None }
    }

    /// Flat grass, `ground` metres high.
    pub fn flat(size_m: i32, high_m: i32, ground: i32) -> Yard {
        let mut y = Yard::empty(IVec3::new(size_m, high_m, size_m) * 4);
        let s = y.size;
        y.fill(IVec3::ZERO, IVec3::new(s.x, ground * 4 - 4, s.z), "core:stone");
        y.fill(IVec3::new(0, ground * 4 - 4, 0), IVec3::new(s.x, ground * 4 - 1, s.z), "core:dirt");
        y.fill(IVec3::new(0, ground * 4 - 1, 0), IVec3::new(s.x, ground * 4, s.z), "core:grass");
        y
    }

    /// Hills, trees, clay, copper and iron, with a sea around. Amounts are like on the
    /// island of the game: 28 trees per hectare and two iron seams.
    pub fn island(seed: u64, size_m: i32) -> Yard {
        let mut y = Yard::empty(IVec3::new(size_m, 40, size_m) * 4);
        let s = y.size;
        let sea = 24;
        let half = size_m as f32 * 0.5;
        let mut tops = vec![0i32; (s.x * s.z) as usize];
        for z in 0..s.z {
            for x in 0..s.x {
                let p = Vec3::new(x as f32, 0.0, z as f32) * VOXEL_M;
                let away = (p - Vec3::new(half, 0.0, half)).length() / half;
                let edge = (1.0 - away.powi(4) * 1.15).max(0.0);
                let h = 3.0 + edge * (5.0 + 9.0 * hills(seed, p.x, p.z, 26.0) + 2.0 * hills(seed, p.x, p.z, 9.0));
                let top = (h * 4.0) as i32;
                tops[(z * s.x + x) as usize] = top;
                for v in 0..top.max(sea) {
                    let deep = top - v;
                    let at = IVec3::new(x, v, z);
                    let q = middle(at);
                    let name = if v < 2 {
                        "core:bedrock"
                    } else if v >= top {
                        "core:sea"
                    } else if top <= sea + 3 && deep <= 4 {
                        "core:sand"
                    } else if deep <= 5 && hills(seed ^ 9, p.x, p.z, 14.0) > 0.8 {
                        // Bare clay in some places, as at the pond of the island.
                        "core:clay"
                    } else if deep <= 1 {
                        "core:grass"
                    } else if deep <= 5 {
                        "core:dirt"
                    } else {
                        let seam = hills(seed ^ 77, q.x + q.y * 2.0, q.z, 7.0);
                        let deep_seam = hills(seed ^ 78, q.x, q.z + q.y * 2.0, 7.0);
                        if seam > 0.86 && deep < 14 {
                            "core:copper"
                        } else if deep_seam > 0.87 && deep > 10 {
                            "core:iron"
                        } else if v < 20 {
                            "core:dark_stone"
                        } else {
                            "core:stone"
                        }
                    };
                    y.set(at, name);
                }
            }
        }
        // Rock that looks out of the ground, so stone and ore can be found by walking.
        for i in 0..size_m / 5 {
            let r = |k: u64| roll(seed, i as u64 + 900, k);
            let at = IVec3::new((r(1) * s.x as f32) as i32, 0, (r(2) * s.z as f32) as i32);
            let top = tops[(at.z * s.x + at.x) as usize];
            if top <= sea + 3 {
                continue;
            }
            let ore = r(4);
            let name = if ore > 0.86 {
                "core:iron"
            } else if ore > 0.62 {
                "core:copper"
            } else {
                "core:stone"
            };
            let big = 3 + (r(3) * 5.0) as i32;
            let c = at.with_y(top - 1);
            for d in cube(big) {
                if d.length_squared() <= big * big {
                    // Ore only in the core of the rock.
                    let core = d.length_squared() * 4 <= big * big;
                    y.set(c + d, if core { name } else { "core:stone" });
                }
            }
        }
        for i in 0..(size_m * size_m * 28 / 10_000) {
            let r = |k: u64| roll(seed, i as u64 + 5000, k);
            let (x, z) = ((r(1) * s.x as f32) as i32, (r(2) * s.z as f32) as i32);
            let top = tops[(z.min(s.z - 1) * s.x + x.min(s.x - 1)) as usize];
            if top > sea + 3 {
                y.tree(IVec3::new(x, top, z), 14 + (r(3) * 12.0) as i32);
            }
        }
        y
    }

    /// A trunk of 4 x 4 voxels with a crown, as in the game.
    pub fn tree(&mut self, foot: IVec3, trunk: i32) {
        self.fill(foot, foot + IVec3::new(4, trunk, 4), "core:oak_log");
        let c = foot + IVec3::new(2, trunk + 3, 2);
        for d in cube(9) {
            if d.length_squared() <= 81 && self.get(c + d) == 0 {
                self.set(c + d, "core:leaves");
            }
        }
    }

    /// A round planet of stone with a skin of grass.
    pub fn ball(radius_m: f32) -> Yard {
        let edge = ((radius_m + 14.0) * 2.0 / VOXEL_M) as i32;
        let mut y = Yard::empty(IVec3::splat(edge));
        let c = Vec3::splat(edge as f32 * VOXEL_M * 0.5);
        y.center = Some(c);
        for v in grid(IVec3::ZERO, IVec3::splat(edge)) {
            let d = middle(v).distance(c);
            if d < radius_m {
                y.set(v, if d > radius_m - 0.3 { "core:grass" } else if d > radius_m - 1.5 { "core:dirt" } else { "core:stone" });
            }
        }
        y
    }

    fn index(&self, v: IVec3) -> Option<usize> {
        let inside = v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size).all();
        inside.then(|| ((v.y * self.size.z + v.z) * self.size.x + v.x) as usize)
    }

    fn get(&self, v: IVec3) -> u8 {
        self.index(v).map_or(0, |i| self.voxels[i])
    }

    fn def(&self, at: Vec3) -> Option<&'static (&'static str, u16, char)> {
        MATERIALS.get(self.get(voxel(at)).checked_sub(1)? as usize)
    }

    /// `""` = air.
    pub fn set(&mut self, v: IVec3, name: &str) {
        if let Some(i) = self.index(v) {
            self.voxels[i] = number(name);
        }
    }

    pub fn fill(&mut self, lo: IVec3, hi: IVec3, name: &str) {
        for v in grid(lo, hi) {
            self.set(v, name);
        }
    }

    pub fn name_of(&self, v: IVec3) -> Option<&'static str> {
        MATERIALS.get(self.get(v).checked_sub(1)? as usize).map(|m| m.0)
    }

    /// Breaks a ball. `power` gives the power on each material. Returns what came off.
    pub fn bite(&mut self, at: Vec3, radius: f32, power: impl Fn(&str, u16) -> f32) -> Vec<(&'static str, u32)> {
        let mut out: BTreeMap<&'static str, u32> = BTreeMap::new();
        let r = (radius / VOXEL_M).ceil() as i32;
        let c = voxel(at);
        for d in cube(r) {
            let v = c + d;
            let in_ball = middle(v).distance(at) <= radius || d == IVec3::ZERO;
            let Some(m) = in_ball.then(|| self.name_of(v)).flatten() else { continue };
            let t = toughness(m);
            if t != u16::MAX && power(m, t) > t as f32 {
                self.set(v, "");
                *out.entry(m).or_default() += 1;
            }
        }
        out.into_iter().collect()
    }

    /// Top of the ground under a point of the island.
    pub fn top(&self, x: f32, z: f32) -> Vec3 {
        let v = voxel(Vec3::new(x, 0.0, z));
        let y = (0..self.size.y).rev().find(|y| {
            // Trees are not ground.
            self.name_of(IVec3::new(v.x, *y, v.z)).is_some_and(|m| m != "core:leaves" && m != "core:oak_log")
        });
        Vec3::new(x, (y.unwrap_or(0) + 1) as f32 * VOXEL_M, z)
    }
}

fn grid(lo: IVec3, hi: IVec3) -> impl Iterator<Item = IVec3> {
    (lo.y..hi.y).flat_map(move |y| {
        (lo.z..hi.z).flat_map(move |z| (lo.x..hi.x).map(move |x| IVec3::new(x, y, z)))
    })
}

fn cube(r: i32) -> impl Iterator<Item = IVec3> {
    grid(IVec3::splat(-r), IVec3::splat(r + 1))
}

/// Size and strength of something that walks.
#[derive(Copy, Clone, Debug)]
pub struct Legs {
    pub width: f32,
    pub height: f32,
    pub step: f32,
}

/// Room for a round body? Looked at with points on its outside and in its middle.
pub fn has_room(w: &dyn World, l: &Legs, feet: Vec3) -> bool {
    let up = crate::up_at(w, feet);
    let (x, z) = crate::sides(up);
    let half = l.width * 0.5;
    let rows = (l.height / VOXEL_M).ceil().max(1.0) as i32;
    (0..rows).all(|i| {
        let h = (0.04 + i as f32 * VOXEL_M).min(l.height - 0.02);
        let p = feet + up * h;
        !w.solid(p)
            && [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7), (-0.7, -0.7)]
                .iter()
                .all(|(a, b): &(f32, f32)| !w.solid(p + (x * *a + z * *b) * half))
    })
}

/// Moves something for one step, with "down" in any direction.
pub fn walk(w: &dyn World, l: &Legs, m: &mut Motion, wish: &Wish, dt: f32) {
    let up = crate::up_at(w, m.pos);
    m.bumped = 0.0;
    m.wet = if w.wet(m.pos + up * (l.height * 0.5)) { 1.0 } else { 0.0 };
    if wish.flying {
        let next = m.pos + wish.go * dt;
        if has_room(w, l, next) {
            m.pos = next;
            m.vel = wish.go;
        } else {
            m.bumped = wish.go.length();
            m.vel = Vec3::ZERO;
        }
        m.on_ground = false;
        return;
    }
    let mut fall = m.vel.dot(up) - 20.0 * dt;
    if m.wet > 0.0 {
        // It swims.
        fall = 1.0;
    }
    if wish.jump && m.on_ground {
        fall = 7.07;
    }
    let old = level(m.vel, up);
    let want = level(wish.go, up);
    // A push needs some time to go away.
    let side = old + (want - old).clamp_length_max(if m.on_ground { 60.0 } else { 18.0 } * dt);
    let start = m.pos;
    let step = side * dt;
    let (x, z) = crate::sides(up);
    if step.length_squared() > 0.0 {
        let ways = [step, x * step.dot(x), z * step.dot(z)];
        for (i, way) in ways.into_iter().enumerate() {
            let next = m.pos + way;
            if has_room(w, l, next) {
                m.pos = next;
                break;
            }
            let high = (1..).map(|k| k as f32 * 0.125).take_while(|h| *h <= l.step + 0.01);
            let climbed = m.on_ground.then(|| high.map(|h| next + up * h).find(|p| has_room(w, l, *p)));
            if let Some(Some(p)) = climbed {
                m.pos = p;
                fall = fall.max(0.0);
                break;
            }
            if i == 2 {
                break;
            }
        }
        let gone = level(m.pos - start, up).length();
        m.bumped = ((step.length() - gone) / dt).max(0.0);
    }
    m.on_ground = false;
    let mut left = fall * dt;
    while left.abs() > 1e-6 {
        let part = left.clamp(-0.05, 0.05);
        let next = m.pos + up * part;
        if !has_room(w, l, next) {
            m.on_ground = part < 0.0;
            fall = 0.0;
            break;
        }
        m.pos = next;
        left -= part;
    }
    let side = level(m.pos - start, up) / dt;
    m.vel = side + up * fall;
}

/// A simple Gloamer: a soft body with a hard shell on its back, and legs. The real one is in
/// `packs/adventure/bodies/gloamer.adv`.
pub fn gloamer_body() -> Body {
    let part = |name: &str, size: IVec3, joint: Vec3, tough: &dyn Fn(IVec3) -> u16| BodyPart {
        name: name.into(),
        joint,
        pivot: Vec3::new(size.x as f32 * 0.5, 0.0, size.z as f32 * 0.5) * 0.0625,
        shell: Shell::new(size, 0.0625, tough),
    };
    let body = |v: IVec3| if v.z < 4 { 80 } else { 5 };
    Body {
        parts: vec![
            part("body", IVec3::new(12, 18, 10), Vec3::Y * 0.75, &body),
            part("leg_l", IVec3::new(4, 12, 4), Vec3::new(0.2, 0.0, 0.0), &|_| 5),
            part("leg_r", IVec3::new(4, 12, 4), Vec3::new(-0.2, 0.0, 0.0), &|_| 5),
        ],
    }
}
