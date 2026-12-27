//! Draws a box of voxels into a picture file, slowly and without a graphics chip.
//! The tool `tp_mod` uses it to show what a script did and how a model was read.

use glam::{IVec3, Vec3};

/// Where the picture is taken from. Numbers are voxels.
#[derive(Copy, Clone, Debug)]
pub struct View {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Half the height of the view, as a tangent. 0.4 is about 44 degrees.
    pub zoom: f32,
}

/// Draws the voxels of the box from 0 to `size` as rows of red, green, blue.
pub fn draw(
    view: &View,
    size: IVec3,
    color: impl Fn(IVec3) -> Option<[u8; 3]>,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let front = (view.target - view.eye).normalize_or(Vec3::Z);
    let side = front.cross(view.up).normalize_or(Vec3::X);
    let up = side.cross(front);
    let sun = (view.up * 1.5 + side * 0.8 - front * 0.7).normalize_or(Vec3::Y);
    let solid = |v: IVec3| color(v).is_some();
    let linear = |c: u8| (f32::from(c) / 255.0).powf(2.2);
    let mut out = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = Vec3::ZERO;
            // Four rays for each point make smooth edges.
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let u = (2.0 * (x as f32 + dx) - width as f32) / height as f32 * view.zoom;
                let v = (1.0 - 2.0 * (y as f32 + dy) / height as f32) * view.zoom;
                let dir = (front + side * u + up * v).normalize();
                let Some((cell, normal, t)) = cast(view.eye, dir, size, &solid) else {
                    let t = (dir.dot(view.up) * 0.5 + 0.5).clamp(0.0, 1.0);
                    sum += Vec3::new(0.80, 0.88, 0.94).lerp(Vec3::new(0.42, 0.62, 0.86), t);
                    continue;
                };
                let at = view.eye + dir * t + normal * 0.01;
                let facing = normal.dot(sun).max(0.0);
                let lit = facing > 0.0 && cast(at, sun, size, &solid).is_none();
                let light = (0.35 + 0.2 * normal.dot(view.up)) * open(at, normal, &solid)
                    + if lit { facing * 0.85 } else { 0.0 };
                let base = Vec3::from_array(color(cell).unwrap_or_default().map(linear));
                sum += (base * light).powf(1.0 / 2.2);
            }
            let rgb = (sum * 0.25 * 255.0).clamp(Vec3::ZERO, Vec3::splat(255.0));
            out.extend(rgb.to_array().map(|c| c as u8));
        }
    }
    out
}

/// Corners are darker: looks at the neighbours in front of a face. 1 = open.
fn open(at: Vec3, normal: Vec3, solid: &impl Fn(IVec3) -> bool) -> f32 {
    let cell = at.floor();
    let a = if normal.x.abs() > 0.5 { Vec3::Y } else { Vec3::X };
    let b = normal.cross(a);
    let inside = at - cell - 0.5;
    let (fa, fb) = (inside.dot(a), inside.dot(b));
    let is = |i: f32, j: f32| f32::from(u8::from(solid((cell + a * i + b * j).as_ivec3())));
    let (sa, sb) = (fa.signum(), fb.signum());
    let (na, nb) = ((fa * 2.0).powi(2), (fb * 2.0).powi(2));
    let dark = is(sa, 0.0) * na + is(0.0, sb) * nb + is(sa, sb) * na * nb;
    1.0 - 0.55 * dark.min(1.0)
}

/// Walks along a ray from voxel to voxel. Gives the first solid voxel, the side it was entered
/// through, and the way.
fn cast(
    from: Vec3,
    dir: Vec3,
    size: IVec3,
    solid: &impl Fn(IVec3) -> bool,
) -> Option<(IVec3, Vec3, f32)> {
    let inv = dir.map(|d| if d.abs() < 1e-9 { 1e9 } else { 1.0 / d });
    let (a, b) = (-from * inv, (size.as_vec3() - from) * inv);
    let (near, far) = (a.min(b), a.max(b));
    let start = near.max_element().max(0.0);
    if start >= far.min_element() {
        return None;
    }
    let mut cell = (from + dir * (start + 1e-3)).floor().as_ivec3();
    let step = inv.map(f32::signum).as_ivec3();
    let ahead = inv.map(|d| if d > 0.0 { 1.0 } else { 0.0 });
    let mut next = (cell.as_vec3() + ahead - from) * inv;
    let mut axis = near.max_position();
    let mut t = start;
    while cell.cmpge(IVec3::ZERO).all() && cell.cmplt(size).all() {
        if solid(cell) {
            let mut n = Vec3::ZERO;
            n[axis] = -step[axis] as f32;
            return Some((cell, n, t));
        }
        axis = next.min_position();
        t = next[axis];
        cell[axis] += step[axis];
        next[axis] += inv[axis].abs();
    }
    None
}

/// A PNG file without packing: simple and large.
pub fn png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgb.len() + height as usize);
    for row in rgb.chunks_exact(width as usize * 3) {
        raw.push(0);
        raw.extend(row);
    }
    let mut zip = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).count();
    for (i, part) in raw.chunks(65_535).enumerate() {
        zip.push(u8::from(i + 1 == blocks));
        zip.extend((part.len() as u16).to_le_bytes());
        zip.extend((!(part.len() as u16)).to_le_bytes());
        zip.extend(part);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zip.extend(((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let mut crc = !0_u32;
        for &byte in &out[start..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        out.extend((!crc).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend(width.to_be_bytes());
    head.extend(height.to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &zip);
    chunk(b"IEND", &[]);
    out
}
