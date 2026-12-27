//! Draws the round planet into PNG files without a window and without a graphics card, to look
//! at what the generator made. Not used by the game.
//!
//! `cargo run --release -p tp_worldgen --example planetpic -- <out_dir> [big|small|test] [seed] [view...]`
//!
//! A view name matches every picture whose name starts with it. "core" as last word leaves the
//! pack of the climates out.

use glam::{IVec3, Vec3};
use std::path::Path;
use tp_core::*;
use tp_data::PackSet;
use tp_worldgen::{Climate, Landmarks, PlanetSize, WorldKind, climate_pack, generate_world};

const W: usize = 1280;
const H: usize = 720;

struct View {
    name: String,
    eye: Vec3,
    look_at: Vec3,
    up: Vec3,
    degrees: f32,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first() else {
        eprintln!("usage: planetpic <out_dir> [big|small|test] [seed] [view...]");
        return;
    };
    let size = match args.get(1).map(String::as_str) {
        Some("small") => PlanetSize::Small,
        Some("test") => PlanetSize::Test,
        _ => PlanetSize::Big,
    };
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let core = args.last().is_some_and(|a| a == "core");
    let wanted: Vec<&String> = args.iter().skip(3).filter(|a| *a != "core").collect();
    std::fs::create_dir_all(out).expect("output folder");

    let packs = if core { PackSet::builtin() } else { with_climates() };
    for p in &packs.problems {
        eprintln!("{p}");
    }
    let start = std::time::Instant::now();
    let (w, marks) = generate_world(seed, WorldKind::Planet(size), &packs);
    println!(
        "{size:?} seed {seed} made in {:.2} s: {} voxels, {} MB, {} caves, {} ruins, {} creatures, {} fixtures",
        start.elapsed().as_secs_f32(),
        w.solid_count(),
        w.memory() / 1_000_000,
        marks.caves.len(),
        marks.ruins.len(),
        marks.creatures.len(),
        marks.fixtures.len()
    );
    let sun = Vec3::new(0.35, 0.8, 0.5).normalize();
    for v in views(&w, &packs.mats, &marks) {
        if !wanted.is_empty() && !wanted.iter().any(|a| v.name.starts_with(a.as_str())) {
            continue;
        }
        // The sun stands where the place has late morning, so that every side can be seen.
        let light = if v.name.starts_with("space") { sun } else { (v.up * 1.2 + sides_of(v.up)[0] * 0.8 + sides_of(v.up)[1] * 0.5).normalize() };
        let sea = w.info().corner(IVec3::new(200, w.info().sea_level, 200)).length();
        let rgb = draw(&w, &packs.mats, &v, light, sea);
        std::fs::write(Path::new(out).join(format!("{}.png", v.name)), png(&rgb)).expect("picture");
        println!("{}", v.name);
    }
}

/// The built-in packs and the climates.
fn with_climates() -> PackSet {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut files = Vec::new();
    for pack in ["core", "frostwood"] {
        collect(&dir, &dir.join(pack), &mut files);
    }
    files.extend(climate_pack());
    PackSet::from_files(&files, None)
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<tp_data::PackFile>) {
    let mut all: Vec<_> = std::fs::read_dir(dir).expect("packs").flatten().map(|e| e.path()).collect();
    all.sort();
    for p in all {
        if p.is_dir() {
            collect(root, &p, files);
        } else if p.extension().is_some_and(|e| e == "toml") {
            let path = p.strip_prefix(root).expect("below").to_string_lossy().replace('\\', "/");
            files.push(tp_data::PackFile { path, text: std::fs::read_to_string(&p).expect("text") });
        }
    }
}

fn views(w: &VoxelGrid, t: &MatTable, m: &Landmarks) -> Vec<View> {
    let info = *w.info();
    let mut out = Vec::new();
    // Stands on the ground, or on the sea.
    let stand = |p: Vec3, high: f32| {
        let mut v = testkit::ground_at(w, t, p);
        v.y = v.y.max(info.sea_level);
        info.corner(v) + info.up_at(p) * high
    };
    let up = info.up_at(m.player);
    out.push(View { name: "start_player".into(), eye: m.player + up * 1.62, look_at: m.player_look, up, degrees: 75.0 });
    let back = m.hearth + (m.hearth - m.player_look).normalize() * 24.0;
    out.push(View { name: "start_above".into(), eye: stand(back, 26.0), look_at: m.hearth, up, degrees: 75.0 });
    for r in &m.regions {
        let name = format!("{:?}", r.climate).to_lowercase();
        let s = &m.stones[r.stone];
        let mid = info.center((s.min + s.max) / 2);
        let foot = info.corner(IVec3::new((s.min.x + s.max.x) / 2, s.min.y, (s.min.z + s.max.z) / 2));
        let up = info.up_at(foot);
        let [x, z] = sides_of(up);
        let tall = info.height(info.corner(s.max)) - info.height(foot);
        let far = tall * 1.35 + 8.0;
        let eye = stand(foot + x * far * 0.75 + z * far * 0.65, 7.0);
        out.push(View { name: format!("{name}_stone"), eye, look_at: mid, up, degrees: 70.0 });
        let near = if name == "ashland" { 0.36 } else { 1.0 };
        out.push(View { name: format!("{name}_foot"), eye: foot + (x * 13.0 + z * 9.0) * near + up * 6.0, look_at: foot + up * 4.0, up, degrees: 80.0 });
        out.push(View { name: format!("{name}_above"), eye: foot + up * (tall + 12.0) + x * 16.0, look_at: foot, up: x, degrees: 80.0 });
        let edge = r.middle + x * 45.0 + z * 30.0;
        let up2 = info.up_at(edge);
        out.push(View { name: format!("{name}_land"), eye: stand(edge, 14.0), look_at: stand(edge + z * 40.0 - x * 12.0, 2.0), up: up2, degrees: 75.0 });
        if let Some(lake) = r.lake {
            out.push(View { name: format!("{name}_lake"), eye: stand(lake + x * 15.0 + z * 9.0, 7.0), look_at: lake, up: info.up_at(lake), degrees: 75.0 });
        }
    }
    for (i, &c) in m.caves.iter().enumerate().take(12) {
        let up = info.up_at(c);
        let [x, z] = sides_of(up);
        // From the side where the ground is lowest.
        let side = [x, z, -x, -z].into_iter().min_by(|a, b| stand(c + *a * 6.0, 0.0).length().total_cmp(&stand(c + *b * 6.0, 0.0).length())).unwrap_or(x);
        out.push(View { name: format!("cave_{i}"), eye: stand(c + side * 9.0, 1.7), look_at: c, up, degrees: 80.0 });
        // The hall at the end: the largest open place below the mouth.
        let deep = (0..4000)
            .filter_map(|n| {
                let q = |s| hash01(n, 0, IVec3::ZERO, s) * 2.0 - 1.0;
                let p = c + (x * q(1) + z * q(2)) * 60.0 - up * (6.0 + 12.0 * (q(3) + 1.0));
                let room = [x, -x, z, -z, up, -up].into_iter().map(|d| w.raycast_where(p, d, 9.0, |m| !m.is_air()).map_or(0.0, |h| h.distance)).fold(9.0, f32::min);
                (room > 1.6 && w.get(info.voxel_at(p)).is_air()).then_some((room, p))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, p)) = deep {
            out.push(View { name: format!("hall_{i}"), eye: p + x * 1.6, look_at: p - x * 2.0 - up * 1.2, up: info.up_at(p), degrees: 100.0 });
        }
    }
    for (i, &c) in m.ruins.iter().enumerate() {
        let up = info.up_at(c);
        let [x, z] = sides_of(up);
        out.push(View { name: format!("ruin_{i}"), eye: c + x * 11.0 + z * 9.0 + up * 6.0, look_at: c + up * 1.5, up, degrees: 75.0 });
    }
    for (i, side) in [Vec3::new(1.0, 0.9, 1.3), Vec3::new(-1.2, -0.8, -1.0)].into_iter().enumerate() {
        let far = info.corner(IVec3::new(200, info.sea_level, 200)).length();
        out.push(View { name: format!("space_{i}"), eye: side.normalize() * far * 3.0, look_at: Vec3::ZERO, up: Vec3::Y, degrees: 46.0 });
    }
    let c = Vec3::ONE.normalize();
    out.push(View { name: "corner".into(), eye: stand(c * 40.0 + Vec3::new(30.0, -10.0, 0.0), 12.0), look_at: stand(c * 40.0, 4.0), up: c, degrees: 80.0 });
    let deep = info.corner(IVec3::new(0, 0, 0) + IVec3::new(200, 0, 200)).length();
    out.push(View { name: "inside".into(), eye: Vec3::new(0.1, -0.6, 0.2) * deep, look_at: Vec3::Y * deep, up: Vec3::X, degrees: 95.0 });
    let _ = Climate::ALL;
    out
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
    let sky = Vec3::new(0.32, 0.52, 0.86).lerp(Vec3::new(0.01, 0.01, 0.03), (height - 1.35).clamp(0.0, 1.0));
    let Some(h) = g.raycast_where(eye, dir, 2000.0, |_| true) else { return sky };
    let clear = |m: Mat| m == Mat::SEA || m == Mat::WATER || t.get(m).see_through;
    if !clear(h.mat) {
        return shade(g, t, eye, dir, sun, h);
    }
    // Water and ice: what lies behind, tinted by the way through it.
    let behind = g.raycast_where(eye, dir, 2000.0, |m| !m.is_air() && !clear(m));
    let tint = if h.mat == Mat::SEA || h.mat == Mat::WATER { Vec3::new(0.02, 0.2, 0.34) } else { Vec3::new(0.5, 0.75, 0.9) };
    let (color, depth) = match behind {
        Some(b) => (shade(g, t, eye, dir, sun, b), b.distance - h.distance),
        None => (sky, 30.0),
    };
    let thick = 1.0 - 1.0 / (1.0 + depth * 0.22);
    let top = shade(g, t, eye, dir, sun, h);
    color.lerp(tint, 0.25 + 0.7 * thick).lerp(top, if h.mat == Mat::SEA || h.mat == Mat::WATER { 0.1 } else { 0.45 })
}

fn shade(g: &VoxelGrid, t: &MatTable, eye: Vec3, dir: Vec3, sun: Vec3, h: Hit) -> Vec3 {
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
    let solid = |m: Mat| t.is_solid(m) && !t.get(m).see_through;
    let shadow = lit > 0.0 && g.raycast_where(at, sun, 400.0, solid).is_some();
    let light = if shadow { 0.0 } else { lit };
    // Less light from the sky in holes and under roofs.
    let up = g.info().up_at(at);
    let [x, z] = sides_of(up);
    let mut open = 0.0;
    for (i, d) in [up, up + x, up - x, up + z, up - z].into_iter().enumerate() {
        let d = (d + n * 0.4).normalize();
        let far = g.raycast_where(at, d, 9.0, solid).map_or(9.0, |h| h.distance);
        open += far / 9.0 * if i == 0 { 0.36 } else { 0.16 };
    }
    let glow = d.glow * 1.1;
    base * (Vec3::new(1.0, 0.94, 0.82) * light * 1.35 + Vec3::new(0.36, 0.42, 0.52) * (0.18 + 0.82 * open) + glow)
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
