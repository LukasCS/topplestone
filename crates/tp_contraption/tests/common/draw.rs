//! Draws the world, the bodies and the ropes of a [`Lab`] with rays on the processor.
#![allow(dead_code)]

use super::common::Lab;
use glam::{IVec3, Vec3};
use tp_contraption::Block;
use tp_core::*;

const W: usize = 960;
const H: usize = 600;

pub struct View {
    eye: Vec3,
    look_at: Vec3,
    up: Vec3,
    degrees: f32,
}

impl View {
    pub fn new(eye: Vec3, look_at: Vec3, degrees: f32) -> View {
        View { eye, look_at, up: Vec3::Y, degrees }
    }

    pub fn up(self, up: Vec3) -> View {
        View { up, ..self }
    }
}

/// Several drawings in one picture, two beside each other.
pub struct Picture {
    parts: Vec<Vec<u8>>,
    count: usize,
}

struct Seen {
    t: f32,
    normal: Vec3,
    color: Vec3,
}

fn linear(c: [u8; 3]) -> Vec3 {
    Vec3::from(c.map(|c| (c as f32 / 255.0).powf(2.2)))
}

/// Color of a voxel, a little darker at its edges.
fn tint(t: &MatTable, m: Mat, v: IVec3, inside: Vec3, normal: IVec3) -> Vec3 {
    let d = t.get(m);
    let c = linear(d.color_a).lerp(linear(d.color_b), hash01(1, 0, v, 3));
    let edge = (0..3)
        .filter(|&i| normal[i] == 0)
        .map(|i| inside[i].min(1.0 - inside[i]))
        .fold(1.0f32, f32::min);
    if edge < 0.04 { c * 0.78 } else { c }
}

fn hit_block(b: &Block, eye: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
    let back = b.turn.inverse();
    let (o, d) = (back * (eye - b.at), back * dir);
    let half = b.size * 0.5;
    let a = (-half - o) / d;
    let c = (half - o) / d;
    let near = a.min(c);
    let t = near.max_element();
    if t < 0.0 || t > a.max(c).min_element() {
        return None;
    }
    let i = if near.x == t { 0 } else if near.y == t { 1 } else { 2 };
    let mut n = Vec3::ZERO;
    n[i] = -d[i].signum();
    Some((t, b.turn * n))
}

impl Picture {
    pub fn strip(count: usize) -> Picture {
        Picture { parts: Vec::new(), count }
    }

    pub fn add(&mut self, l: &Lab, v: &View) {
        let info = *l.w.info();
        let blocks = l.m.blocks(&l.bodies, &l.t, &|p| -info.up_at(p));
        let forward = (v.look_at - v.eye).normalize();
        let right = forward.cross(v.up).normalize();
        let up = right.cross(forward);
        let zoom = (v.degrees.to_radians() * 0.5).tan();
        // Which blocks can be seen in which stripe of the picture.
        const STRIPES: usize = 60;
        let mut stripes: Vec<Vec<&Block>> = vec![Vec::new(); STRIPES];
        for b in &blocks {
            let d = b.at - v.eye;
            let deep = d.dot(forward);
            if deep < 0.05 {
                continue;
            }
            let r = b.size.length() * 0.6;
            let y = |s: f32| ((1.0 - (d.dot(up) + s * r) / deep / zoom) * 0.5 * STRIPES as f32) as i32;
            for i in (y(1.0) - 1).max(0)..=(y(-1.0) + 1).min(STRIPES as i32 - 1) {
                stripes[i as usize].push(b);
            }
        }
        let sun = Vec3::new(0.45, 0.75, 0.55).normalize();
        let mut out = vec![0u8; W * H * 3];
        let rows = H / STRIPES;
        std::thread::scope(|s| {
            let mut jobs: Vec<Vec<(usize, &mut [u8])>> = (0..6).map(|_| Vec::new()).collect();
            for (i, c) in out.chunks_mut(rows * W * 3).enumerate() {
                jobs[i % 6].push((i, c));
            }
            for job in jobs {
                let stripes = &stripes;
                let blocks = &blocks;
                s.spawn(move || {
                    for (n, chunk) in job {
                        for (i, px) in chunk.chunks_mut(3).enumerate() {
                            let (x, y) = (i % W, i / W + n * rows);
                            let sx = (2.0 * x as f32 + 1.0 - W as f32) / H as f32 * zoom;
                            let sy = (H as f32 - 2.0 * y as f32 - 1.0) / H as f32 * zoom;
                            let dir = (forward + right * sx + up * sy).normalize();
                            let c = color(l, &stripes[n], blocks, v.eye, dir, sun);
                            for k in 0..3 {
                                px[k] = (c[k].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                            }
                        }
                    }
                });
            }
        });
        self.parts.push(out);
    }

    /// The finished file.
    pub fn png(&self) -> Vec<u8> {
        let wide = if self.count > 1 { 2 } else { 1 };
        let high = self.parts.len().div_ceil(wide);
        let gap = 6;
        let (tw, th) = (W * wide + gap * (wide - 1), H * high + gap * (high - 1));
        let mut all = vec![255u8; tw * th * 3];
        for (i, p) in self.parts.iter().enumerate() {
            let (ox, oy) = ((i % wide) * (W + gap), (i / wide) * (H + gap));
            for y in 0..H {
                let to = ((oy + y) * tw + ox) * 3;
                all[to..to + W * 3].copy_from_slice(&p[y * W * 3..(y + 1) * W * 3]);
            }
        }
        png(&all, tw, th)
    }
}

fn look(l: &Lab, blocks: &[&Block], eye: Vec3, dir: Vec3) -> Option<Seen> {
    let mut best: Option<Seen> = None;
    let mut take = |t: f32, normal: Vec3, color: Vec3| {
        if best.as_ref().is_none_or(|b| t < b.t) {
            best = Some(Seen { t, normal, color });
        }
    };
    if let Some(h) = l.w.raycast(&l.t, eye, dir, 200.0) {
        let info = l.w.info();
        let f = info.frame(h.voxel);
        let n = f.x * h.normal.x as f32 + f.y * h.normal.y as f32 + f.z * h.normal.z as f32;
        let a = info.address(eye + dir * h.distance);
        let inside = (a - h.voxel.as_dvec3()).as_vec3().clamp(Vec3::ZERO, Vec3::ONE);
        take(h.distance, n.normalize_or(-dir), tint(&l.t, h.mat, h.voxel, inside, h.normal));
    }
    if let Some((b, h)) = l.bodies.raycast(&l.t, eye, dir, 200.0) {
        let (pos, rot) = l.bodies.pose(b);
        let info = l.bodies.piece(b).map(|p| *p.grid.info());
        if let Some(info) = info {
            let a = info.address(rot.inverse() * (eye + dir * h.distance - pos));
            let inside = (a - h.voxel.as_dvec3()).as_vec3().clamp(Vec3::ZERO, Vec3::ONE);
            let f = info.frame(h.voxel);
            let n = f.x * h.normal.x as f32 + f.y * h.normal.y as f32 + f.z * h.normal.z as f32;
            take(h.distance, rot * n.normalize_or(Vec3::Y), tint(&l.t, h.mat, h.voxel, inside, h.normal));
        }
    }
    for b in blocks {
        if let Some((t, n)) = hit_block(b, eye, dir) {
            take(t, n, linear(b.color));
        }
    }
    best
}

fn color(l: &Lab, stripe: &[&Block], blocks: &[Block], eye: Vec3, dir: Vec3, sun: Vec3) -> Vec3 {
    let sky = Vec3::new(0.55, 0.72, 0.9).lerp(Vec3::new(0.2, 0.42, 0.78), dir.dot(l.w.info().up_at(eye)).clamp(0.0, 1.0));
    let Some(h) = look(l, stripe, eye, dir) else { return sky };
    let at = eye + dir * h.t + h.normal * 0.006;
    let lit = h.normal.dot(sun).max(0.0);
    let dark = lit > 0.0
        && (l.w.raycast(&l.t, at, sun, 80.0).is_some()
            || l.bodies.raycast(&l.t, at, sun, 80.0).is_some()
            || blocks.iter().any(|b| {
                let d = b.at - at;
                let t = d.dot(sun);
                t > 0.0 && (d - sun * t).length_squared() < b.size.length_squared() && hit_block(b, at, sun).is_some()
            }));
    let light = if dark { 0.0 } else { lit };
    let above = h.normal.dot(l.w.info().up_at(at)) * 0.5 + 0.5;
    let c = h.color * (Vec3::new(1.0, 0.93, 0.8) * light * 1.35 + Vec3::new(0.28, 0.34, 0.44) * (0.55 + 0.6 * above));
    let fog = 1.0 - (-h.t * 0.006).exp();
    c.lerp(Vec3::new(0.62, 0.76, 0.9), fog)
}

/// A PNG file without packing.
pub fn png(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgb.len() + h);
    for row in rgb.chunks(w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 1];
    let mut parts = raw.chunks(65_535).peekable();
    while let Some(p) = parts.next() {
        z.push(parts.peek().is_none() as u8);
        z.extend_from_slice(&(p.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(p.len() as u16)).to_le_bytes());
        z.extend_from_slice(p);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut chunk = |name: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        let mut crc = !0u32;
        for &x in &out[from..] {
            crc ^= x as u32;
            for _ in 0..8 {
                crc = crc >> 1 ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&(w as u32).to_be_bytes());
    head.extend_from_slice(&(h as u32).to_be_bytes());
    head.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
