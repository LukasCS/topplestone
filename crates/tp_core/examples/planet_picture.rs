//! Pictures of the bare planet, made on the processor with `VoxelGrid::raycast`. No window, no
//! graphics card. They show what the addresses mean, for comparison with the real drawing.
//! `cargo run --release -p tp_core --example planet_picture -- <folder> [big|small|test]`

use glam::{IVec3, Vec3};
use std::path::Path;
use tp_core::*;

const W: usize = 1280;
const H: usize = 720;

struct View {
    name: &'static str,
    eye: Vec3,
    look_at: Vec3,
    up: Vec3,
    degrees: f32,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(args.get(1).expect("the folder for the pictures"));
    std::fs::create_dir_all(dir).unwrap();
    let shape = match args.get(2).map(|s| s.as_str()) {
        Some("small") => PlanetShape::SMALL,
        Some("test") => PlanetShape::TEST,
        _ => PlanetShape::BIG,
    };
    let t = testkit::materials();
    let mut g = testkit::planet(&t, shape, 4);
    let sea = shape.radius(shape.natural_sea()) as f32;

    // The same small village at the middle of a face, on the middle of a seam, and beside a
    // point where three faces meet.
    // Nine metres beside the point: a house cannot stand on the point itself, because one of
    // the four quarters around it does not exist, and voxels written there are lost.
    let near_point = Vec3::new(1.0, 1.12, 1.0).normalize();
    let mut views = Vec::new();
    for (name, place) in [
        ("1_middle", Vec3::Y),
        ("2_seam", Vec3::new(0.0, 1.0, 1.0).normalize()),
        ("3_three_faces", near_point),
    ] {
        let site = village(&mut g, &t, place);
        let info = *g.info();
        let up = info.up_at(site);
        let [side, front] = sides_of(up);
        let back = side * 13.0 + front * 12.0;
        views.push(View { name, eye: site + back + up * 3.2, look_at: site + up * 2.5, up, degrees: 65.0 });
        let above = match name {
            "1_middle" => "4_middle_from_above",
            "2_seam" => "5_seam_from_above",
            _ => "6_three_faces_from_above",
        };
        views.push(View { name: above, eye: site + up * 34.0 + back * 0.5, look_at: site, up: side, degrees: 60.0 });
    }
    // The highest of many places, looking a little down.
    let hill = (0..4000)
        .map(|i| {
            let y = 1.0 - (i as f32 + 0.5) / 2000.0;
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let r = (1.0 - y * y).sqrt();
            g.info().corner(testkit::ground_at(&g, &t, Vec3::new(r * c, y, r * s)))
        })
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap();
    let up = hill.normalize();
    let [side, _] = sides_of(up);
    views.push(View { name: "8_hill", eye: hill + up * 1.62, look_at: hill + side * 30.0 - up * 10.0, up, degrees: 80.0 });
    let far = Vec3::new(1.0, 0.9, 1.3).normalize() * sea * 3.0;
    views.push(View { name: "7_space", eye: far, look_at: Vec3::ZERO, up: Vec3::Y, degrees: 50.0 });

    let sun = Vec3::new(0.35, 0.8, 0.5).normalize();
    for v in &views {
        let start = std::time::Instant::now();
        let rgb = draw(&g, &t, v, sun, sea);
        std::fs::write(dir.join(format!("{}.png", v.name)), png(&rgb)).unwrap();
        println!("{} in {:.1?}", v.name, start.elapsed());
    }
}

/// A flat square with a pattern of 1 m, a tower, a room and a long wall. Writes with plain
/// counting, also over a seam: up to 32 voxels beside a face this simply works.
fn village(g: &mut VoxelGrid, t: &MatTable, place: Vec3) -> Vec3 {
    let m = |n: &str| testkit::mat(t, n);
    let mut c = g.info().voxel_at(place * 100.0);
    c.y = testkit::ground_at(g, t, place).y.max(g.info().sea_level + 4);
    let info = *g.info();
    let floor = c.y;
    let (lo, hi) = (c + IVec3::new(-30, 0, -26), c + IVec3::new(30, 48, 14));
    assert!(info.fits(lo, hi), "the village at {c} would lose voxels");
    // The square goes from leaf to leaf, so it is round around the place and has no gap.
    for (v, _) in g.ball(info.corner(c), 21.0) {
        if v.y >= floor {
            g.set(v, Mat::AIR);
        } else if v.y >= floor - 24 {
            let light = ((v.x >> 2) + (v.z >> 2)) & 1 == 0;
            g.set(v, if light { m("old_stone") } else { m("stone") });
        }
    }
    let mut fill = |a: IVec3, b: IVec3, m: Mat| g.fill_box(c + a, c + b, m);
    let v = IVec3::new;
    // Tower of 3 x 3 x 12 m.
    fill(v(-28, 0, -26), v(-16, 48, -14), m("old_stone"));
    fill(v(-28, 20, -26), v(-16, 21, -14), m("wool_blue"));
    fill(v(-24, 4, -14), v(-20, 14, -13), Mat::AIR);
    // Room with a door and windows.
    fill(v(2, 0, -24), v(28, 11, -4), m("planks"));
    fill(v(3, 0, -23), v(27, 11, -5), Mat::AIR);
    fill(v(12, 0, -6), v(16, 9, -3), Mat::AIR);
    for x in [5, 20] {
        fill(v(x, 4, -6), v(x + 4, 8, -3), Mat::AIR);
    }
    for (x, z) in [(2, -24), (27, -24), (2, -5), (27, -5)] {
        fill(v(x, 0, z), v(x + 1, 13, z + 1), m("oak_log"));
    }
    // Wall.
    fill(v(-30, 0, 12), v(30, 6, 14), m("brick"));
    info.corner(c)
}

fn draw(g: &VoxelGrid, t: &MatTable, v: &View, sun: Vec3, sea: f32) -> Vec<u8> {
    let forward = (v.look_at - v.eye).normalize();
    let right = forward.cross(v.up).normalize();
    let up = right.cross(forward);
    let zoom = (v.degrees.to_radians() * 0.5).tan();
    let mut out = vec![0u8; W * H * 3];
    let rows = H.div_ceil(6);
    std::thread::scope(|s| {
        for (part, chunk) in out.chunks_mut(rows * W * 3).enumerate() {
            s.spawn(move || {
                for (i, px) in chunk.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let (x, y) = (i % W, i / W + part * rows);
                    let sx = (2.0 * x as f32 + 1.0 - W as f32) / H as f32 * zoom;
                    let sy = (H as f32 - 2.0 * y as f32 - 1.0) / H as f32 * zoom;
                    let c = color(g, t, v.eye, (forward + right * sx + up * sy).normalize(), sun, sea);
                    *px = c.to_array().map(|c| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8);
                }
            });
        }
    });
    out
}

fn color(g: &VoxelGrid, t: &MatTable, eye: Vec3, dir: Vec3, sun: Vec3, sea: f32) -> Vec3 {
    let height = (eye.length() / sea).max(1.0);
    let sky = Vec3::new(0.25, 0.45, 0.8).lerp(Vec3::new(0.01, 0.01, 0.03), (height - 1.0).min(1.0));
    // Everything that is not air: the sea counts too.
    let Some(h) = g.raycast_where(eye, dir, 2000.0, |_| true) else { return sky };
    let d = t.get(h.mat);
    let dice = hash01(1, 0, h.voxel, 3);
    let mix = |i: usize| {
        let (a, b) = (d.color_a[i] as f32, d.color_b[i] as f32);
        ((a + (b - a) * dice) / 255.0).powf(2.2)
    };
    let mut base = Vec3::new(mix(0), mix(1), mix(2));
    if h.mat == Mat::SEA {
        base = Vec3::new(0.02, 0.16, 0.3);
    }
    // The side of the voxel, as it lies in space.
    let f = g.info().frame(h.voxel);
    let n = if h.normal.y != 0 {
        f.y * h.normal.y as f32
    } else if h.normal.x != 0 {
        f.y.cross(f.z) * h.normal.x as f32
    } else {
        f.x.cross(f.y) * h.normal.z as f32
    };
    let n = n.normalize_or(-dir);
    let at = eye + dir * h.distance + n * 0.004;
    let lit = n.dot(sun).max(0.0);
    let shadow = lit > 0.0 && g.raycast(t, at, sun, 400.0).is_some();
    let light = if shadow { 0.0 } else { lit };
    base * (Vec3::new(1.0, 0.95, 0.85) * light * 1.3 + Vec3::new(0.3, 0.36, 0.45))
}

/// A PNG file without packing.
fn png(rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgb.len() + H);
    for row in rgb.chunks(W * 3) {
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
    head.extend_from_slice(&(W as u32).to_be_bytes());
    head.extend_from_slice(&(H as u32).to_be_bytes());
    head.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
