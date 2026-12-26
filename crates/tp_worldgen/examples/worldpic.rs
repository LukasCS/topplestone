//! Draws the island into PNG files without a window and without a graphics card, to look at
//! what the generator made. Not used by the game.
//!
//! `cargo run --release -p tp_worldgen --example worldpic -- <out_dir> [big|small|test] [seed] [view...]`

use glam::{IVec3, Vec2, Vec3};
use std::path::Path;
use tp_core::{Mat, MatKind, MatTable, VOXEL_M, VoxelGrid, voxel_at, voxel_corner};
use tp_data::PackSet;
use tp_worldgen::{Landmarks, WorldSize, generate};

const THREADS: usize = 4;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first() else {
        eprintln!("usage: worldpic <out_dir> [big|small|test] [seed] [view...]");
        return;
    };
    let size = match args.get(1).map(String::as_str) {
        Some("small") => WorldSize::Small,
        Some("test") => WorldSize::Test,
        _ => WorldSize::Big,
    };
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let wanted = &args[args.len().min(3)..];
    let want = |v: &str| wanted.is_empty() || wanted.iter().any(|w| w == v);
    std::fs::create_dir_all(out).expect("output folder");

    let packs = PackSet::builtin();
    for p in &packs.problems {
        eprintln!("{p}");
    }
    let start = std::time::Instant::now();
    let (world, marks) = generate(seed, size, &packs);
    eprintln!(
        "generated {size:?} seed {seed} in {:.2} s: {} filled voxels",
        start.elapsed().as_secs_f32(),
        world.solid_count()
    );
    report(&world, &packs, &marks);

    let t = &packs.mats;
    let tag = format!("{size:?}_{seed}").to_lowercase();
    let save = |name: &str, width: usize, height: usize, pixels: Vec<u8>| {
        let path = Path::new(out).join(format!("{tag}_{name}.png"));
        std::fs::write(&path, png(width, height, &pixels)).expect("write picture");
        eprintln!("{}", path.display());
    };
    let shot = |name: &str, w: &VoxelGrid, eye: Vec3, target: Vec3, fov: f32| {
        save(name, 1280, 720, render(w, t, eye, target, fov, 1280, 720));
    };

    let stone = marks.stones[0];
    let foot = {
        let mid = (voxel_corner(stone.min) + voxel_corner(stone.max)) * 0.5;
        Vec3::new(mid.x, voxel_corner(stone.min).y, mid.z)
    };
    let middle = voxel_corner(world.size_voxels()) * 0.5;
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z).normalize_or(Vec3::X);
    let to_hearth = flat(marks.hearth - foot);
    let up = Vec3::Y;
    // The island radius in metres.
    let radius = world.size_voxels().x as f32 * VOXEL_M * 0.43;

    if want("map") {
        let (width, height, pixels) = map(&world, t, &marks);
        save("map", width, height, pixels);
    }
    if want("island") {
        let eye = middle.with_y(0.0) + (to_hearth + to_hearth.cross(up) * 0.55).normalize() * radius * 1.45
            + up * (radius * 0.85 + 22.0);
        shot("island", &world, eye, middle.with_y(14.0), 0.55);
    }
    if want("start") {
        shot("start", &world, marks.player + up * 1.62, marks.player_look, 0.72);
    }
    if want("hearth") {
        let eye = marks.hearth + (-flat(foot - marks.hearth) + flat(foot - marks.hearth).cross(up) * 0.6) * 11.0 + up * 8.0;
        shot("hearth", &world, eye, marks.hearth + up * 0.5, 0.6);
    }
    if want("tower") {
        let eye = foot + (to_hearth + to_hearth.cross(up) * 0.45).normalize() * 30.0 + up * 9.0;
        shot("tower", &world, eye, foot + up * 12.0, 0.62);
    }
    if want("stairs") {
        let eye = foot + to_hearth * 1.3 + up * 1.62;
        shot("stairs", &world, eye, foot - to_hearth * 0.8 + to_hearth.cross(up) * 1.0 + up * 4.2, 0.9);
    }
    if want("hut") {
        let front = flat(marks.fixtures[0].shut_cells[0].0.as_vec3() * VOXEL_M - marks.hut);
        let front = if front.x.abs() > front.z.abs() { Vec3::X * front.x.signum() } else { Vec3::Z * front.z.signum() };
        let eye = marks.hut + front * 8.5 + front.cross(up) * 4.5 + up * 3.4;
        shot("hut", &world, eye, marks.hut + up * 1.4, 0.55);
        let mut open = world.clone();
        for f in &marks.fixtures[..2] {
            let mut f = f.clone();
            for c in f.plan_use(&open).unwrap_or_default() {
                open.set(c.at, c.new);
            }
            f.open = true;
        }
        let chest = voxel_corner(marks.fixtures[1].shut_cells[0].0);
        shot("hut_open", &open, marks.hut + front * 1.6 + up * 1.9, chest + up * 0.2, 0.9);
    }
    if want("pond") {
        let gate = average(&marks.fixtures[2].shut_cells);
        let out_dir = flat(gate - marks.pond);
        let eye = gate + out_dir * 7.0 + out_dir.cross(up) * 6.0 + up * 5.0;
        shot("pond", &world, eye, gate + (marks.pond - gate) * 0.25 + up * 0.3, 0.6);
        let mut open = world.clone();
        let mut f = marks.fixtures[2].clone();
        for c in f.plan_use(&open).unwrap_or_default() {
            open.set(c.at, c.new);
        }
        f.open = true;
        let lever = marks.fixtures[3].clone();
        for c in lever.plan_use(&open).unwrap_or_default() {
            open.set(c.at, c.new);
        }
        shot("pond_open", &open, eye, gate + (marks.pond - gate) * 0.25 + up * 0.3, 0.6);
    }
    let way = cave_way(&world, t, marks.cave);
    if want("cave") {
        let eye = marks.cave + way * (cave_length(size) + 9.0) + way.cross(up) * 3.0 + up * 3.5;
        shot("cave", &world, eye, marks.cave + way * cave_length(size) + up * 1.5, 0.6);
        shot("cave_in", &world, marks.cave + way * 3.4 + up * 1.9, marks.cave - way * 4.0 + up * 1.2, 0.95);
        // A cut through the crag along the way in.
        let mut cut = world.clone();
        let side = way.cross(up);
        let size_v = cut.size_voxels();
        let at = voxel_at(marks.cave);
        let (lo, hi) = if side.x.abs() > 0.5 {
            if side.x > 0.0 {
                (IVec3::new(at.x, at.y - 8, 0), size_v)
            } else {
                (IVec3::new(0, at.y - 8, 0), IVec3::new(at.x, size_v.y, size_v.z))
            }
        } else if side.z > 0.0 {
            (IVec3::new(0, at.y - 8, at.z), size_v)
        } else {
            (IVec3::new(0, at.y - 8, 0), IVec3::new(size_v.x, size_v.y, at.z))
        };
        cut.fill_box(lo, hi, Mat::AIR);
        let eye = marks.cave + side * 34.0 + way * 7.0 + up * 8.0;
        shot("cave_cut", &cut, eye, marks.cave + way * 7.0 + up * 2.5, 0.55);
    }
    if want("shore") {
        let eye = marks.beach + up * 2.2 + to_hearth.cross(up) * 3.0 - to_hearth * 1.0;
        shot("shore", &world, eye, marks.hearth + up * 1.0, 0.75);
    }
    if want("models") {
        let w = models(&packs);
        let mid = voxel_corner(w.size_voxels()) * 0.5;
        shot("models", &w, Vec3::new(mid.x + 2.0, 24.0, mid.z + 34.0), Vec3::new(mid.x, 6.0, mid.z), 0.5);
        let beast = beast(&packs);
        let mid = voxel_corner(beast.size_voxels()) * 0.5;
        shot("beast", &beast, mid + Vec3::new(9.0, 3.5, 10.0), mid - up * 1.5, 0.5);
    }
}

fn cave_length(size: WorldSize) -> f32 {
    match size {
        WorldSize::Big => 20.0,
        WorldSize::Small => 12.0,
        WorldSize::Test => 8.0,
    }
}

/// Which of the four directions leads out of the cave room.
fn cave_way(w: &VoxelGrid, t: &MatTable, room: Vec3) -> Vec3 {
    let from = room + Vec3::Y * 1.2;
    let far = |d: Vec3| w.raycast(t, from, d, 80.0).map_or(80.0, |h| h.distance);
    [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
        .into_iter()
        .max_by(|&a, &b| far(a).total_cmp(&far(b)))
        .unwrap_or(Vec3::X)
}

fn average(cells: &[(IVec3, Mat)]) -> Vec3 {
    cells.iter().map(|c| c.0.as_vec3() + 0.5).sum::<Vec3>() * VOXEL_M / cells.len().max(1) as f32
}

fn report(w: &VoxelGrid, packs: &PackSet, marks: &Landmarks) {
    let mut count = [0u64; 256];
    for i in 0..w.brick_count() {
        for m in w.brick(i).to_mats() {
            count[m as usize] += 1;
        }
    }
    for (m, d) in packs.mats.iter() {
        if count[m.0 as usize] > 0 && !m.is_air() {
            eprintln!("  {:<26} {}", d.key, count[m.0 as usize]);
        }
    }
    let dense = (0..w.brick_count()).filter(|&i| matches!(w.brick(i), tp_core::Brick::Dense(_))).count();
    eprintln!("  dense bricks: {dense}");
    let stone = marks.stones[0];
    let tower: u32 = {
        let mut n = 0;
        for y in stone.min.y..stone.max.y {
            for z in stone.min.z..stone.max.z {
                for x in stone.min.x..stone.max.x {
                    n += !w.get(IVec3::new(x, y, z)).is_air() as u32;
                }
            }
        }
        n
    };
    eprintln!("  tower voxels: {tower}");
    eprintln!("  player {}  hearth {}  stone {}..{}", marks.player, marks.hearth, stone.min, stone.max);
}

/// The island from straight above: the highest voxel of each column.
fn map(w: &VoxelGrid, t: &MatTable, marks: &Landmarks) -> (usize, usize, Vec<u8>) {
    let s = w.size_voxels();
    let step = if s.x > 600 { 1 } else if s.x > 300 { 2 } else { 3 };
    let (width, height) = if s.x > 600 {
        (s.x as usize, s.z as usize)
    } else {
        ((s.x * step) as usize, (s.z * step) as usize)
    };
    let top = |x: i32, z: i32| -> (i32, Mat) {
        (0..s.y).rev().map(|y| (y, w.get(IVec3::new(x, y, z)))).find(|p| !p.1.is_air()).unwrap_or((0, Mat::AIR))
    };
    let tops: Vec<(i32, Mat)> = (0..s.z).flat_map(|z| (0..s.x).map(move |x| top(x, z))).collect();
    let at = |x: i32, z: i32| tops[(x.clamp(0, s.x - 1) + s.x * z.clamp(0, s.z - 1)) as usize];
    let scale = if s.x > 600 { 1 } else { step };
    let mut out = vec![0u8; width * height * 3];
    for py in 0..height {
        for px in 0..width {
            let (x, z) = (px as i32 / scale, py as i32 / scale);
            let (y, m) = at(x, z);
            let d = t.get(m);
            let slope = (at(x - 2, z - 2).0 - at(x + 2, z + 2).0) as f32;
            let light = (1.0 + slope * 0.035).clamp(0.55, 1.35) * (0.78 + (y - 60) as f32 / 420.0);
            let mut c = d.color_a.map(|c| (c as f32 * light).clamp(0.0, 255.0));
            if t.kind(m) == MatKind::Sea || t.kind(m) == MatKind::Liquid {
                let depth = (0..y).rev().take_while(|&v| t.is_liquid(w.get(IVec3::new(x, v, z)))).count();
                let k = 1.0 - (depth as f32 / 24.0).min(1.0) * 0.45;
                c = d.color_a.map(|c| c as f32 * k);
            }
            out[(py * width + px) * 3..][..3].copy_from_slice(&c.map(|v| v as u8));
        }
    }
    let mut dot = |p: Vec3, color: [u8; 3]| {
        let v = voxel_at(p);
        for dz in -4..=4i32 {
            for dx in -4..=4i32 {
                let (x, y) = (v.x * scale + dx, v.z * scale + dz);
                if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height && dx.abs().max(dz.abs()) >= 3 {
                    out[(y as usize * width + x as usize) * 3..][..3].copy_from_slice(&color);
                }
            }
        }
    };
    dot(marks.player, [255, 255, 255]);
    dot(marks.cave, [0, 0, 0]);
    dot(marks.beach, [255, 0, 0]);
    dot(marks.pond, [0, 0, 255]);
    for (_, p) in &marks.creatures {
        dot(*p, [255, 0, 255]);
    }
    (width, height, out)
}

/// Every prefab of the packs in a row on flat ground.
fn models(packs: &PackSet) -> VoxelGrid {
    let t = &packs.mats;
    let mut w = VoxelGrid::for_voxels(IVec3::new(256, 96, 96));
    let grass = t.find("core:grass").unwrap_or(Mat::RUBBLE);
    w.fill_box(IVec3::ZERO, IVec3::new(256, 16, 96), grass);
    let mut x = 24;
    for prefab in &packs.prefabs {
        let (grid, anchor) = prefab.build();
        let Some((lo, hi)) = grid.bounds() else { continue };
        let corner = IVec3::new(x - lo.x, 16 - anchor.y, 48 - anchor.z);
        for (v, m) in grid.filled() {
            if w.get(corner + v).is_air() {
                w.set(corner + v, m);
            }
        }
        x += hi.x - lo.x + 6;
    }
    w
}

/// The first creature, its parts put together, drawn four times as large.
fn beast(packs: &PackSet) -> VoxelGrid {
    let t = &packs.mats;
    let mut w = VoxelGrid::for_voxels(IVec3::new(48, 40, 56));
    w.fill_box(IVec3::ZERO, IVec3::new(48, 4, 56), t.find("core:sand").unwrap_or(Mat::RUBBLE));
    let origin = IVec3::new(24, 4, 26);
    let Some(def) = packs.creatures.first() else { return w };
    for part in &def.parts {
        let corner = ((part.joint - part.pivot) / def.voxel_m).round().as_ivec3();
        for (v, m) in part.grid.filled() {
            w.set(origin + corner + v, m);
        }
    }
    w
}

fn linear(c: [u8; 3]) -> Vec3 {
    let v = Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0;
    v * v
}

fn sky(dir: Vec3) -> Vec3 {
    let k = dir.y.max(0.0).sqrt();
    let sun = dir.dot(sun_dir()).max(0.0);
    Vec3::new(0.66, 0.79, 0.93).lerp(Vec3::new(0.16, 0.36, 0.74), k) + Vec3::new(1.0, 0.9, 0.6) * sun.powi(300)
}

fn sun_dir() -> Vec3 {
    Vec3::new(0.48, 0.72, 0.36).normalize()
}

/// The first voxel along the ray that is not see-through, after water and glass are noted.
fn trace(w: &VoxelGrid, t: &MatTable, from: Vec3, dir: Vec3) -> Vec3 {
    let Some(first) = w.raycast_where(from, dir, 600.0, |m| !m.is_air()) else { return sky(dir) };
    if t.is_liquid(first.mat) {
        // Water seen from inside it is not tinted again.
        let surface = from + dir * first.distance;
        let under = w.raycast_where(surface, dir, 60.0, |m| t.is_solid(m));
        let (color, depth) = match under {
            Some(h) => (shade(w, t, surface + dir * h.distance, dir, h), h.distance),
            None => (sky(dir) * 0.4, 30.0),
        };
        let water = linear(t.get(first.mat).color_a);
        let thick = 1.0 - 1.0 / (1.0 + depth * 0.7);
        let shine = (1.0 - dir.y.abs()).powi(4) * 0.5;
        return color.lerp(water, 0.3 + 0.65 * thick).lerp(sky(dir.with_y(dir.y.abs())), shine);
    }
    let point = from + dir * first.distance;
    if t.get(first.mat).see_through {
        let behind = w.raycast_where(point, dir, 200.0, |m| !m.is_air() && !t.get(m).see_through);
        let color = match behind {
            Some(h) => shade(w, t, point + dir * h.distance, dir, h),
            None => sky(dir),
        };
        return color.lerp(linear(t.get(first.mat).color_a), 0.35);
    }
    let color = shade(w, t, point, dir, first);
    let fog = ((first.distance - 90.0) / 420.0).clamp(0.0, 0.55);
    color.lerp(sky(dir.with_y(0.05)), fog)
}

fn shade(w: &VoxelGrid, t: &MatTable, point: Vec3, dir: Vec3, h: tp_core::Hit) -> Vec3 {
    let d = t.get(h.mat);
    let grain = tp_core::hash01(5, 0, h.voxel, 0);
    let base = linear(d.color_a).lerp(linear(d.color_b), grain);
    let n = if h.normal == IVec3::ZERO { -dir } else { h.normal.as_vec3() };
    let sun = sun_dir();
    let mut lit = n.dot(sun).max(0.0);
    if lit > 0.0 && w.raycast_where(point + n * 0.02, sun, 90.0, |m| t.is_solid(m) && !t.get(m).see_through).is_some() {
        lit = 0.0;
    }
    // Corner darkening from the voxels around the face.
    let mut ao = 1.0;
    if h.normal != IVec3::ZERO {
        let axis = if h.normal.x != 0 { 0 } else if h.normal.y != 0 { 1 } else { 2 };
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let local = point / VOXEL_M - h.voxel.as_vec3();
        let (u, v) = (local[a].clamp(0.0, 1.0), local[b].clamp(0.0, 1.0));
        let front = h.voxel + h.normal;
        let solid = |du: i32, dv: i32| {
            let mut p = front;
            p[a] += du;
            p[b] += dv;
            t.is_solid(w.get(p)) as i32
        };
        let corner = |du: i32, dv: i32| {
            let (s1, s2) = (solid(du, 0), solid(0, dv));
            let c = if s1 + s2 == 2 { 3 } else { s1 + s2 + solid(du, dv) };
            1.0 - c as f32 * 0.17
        };
        let near = corner(-1, -1) * (1.0 - u) + corner(1, -1) * u;
        let far = corner(-1, 1) * (1.0 - u) + corner(1, 1) * u;
        ao = near * (1.0 - v) + far * v;
    }
    // Under a roof the sky does not shine.
    let open = match w.raycast_where(point + n * 0.02, Vec3::Y, 12.0, |m| t.is_solid(m) && m != h.mat) {
        Some(hit) => 0.45 + 0.55 * (hit.distance / 12.0),
        None => 1.0,
    };
    let ambient = Vec3::new(0.34, 0.42, 0.55) * (0.75 + 0.25 * n.y) * open + Vec3::splat(0.06);
    let mut color = base * (ambient * ao * 1.15 + Vec3::new(1.15, 1.05, 0.86) * lit * (0.6 + 0.4 * ao));
    // Lamps and Hearts light their surroundings.
    color += base * d.glow * 0.9;
    color
}

fn render(w: &VoxelGrid, t: &MatTable, eye: Vec3, target: Vec3, fov: f32, width: usize, height: usize) -> Vec<u8> {
    let forward = (target - eye).normalize();
    let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(forward);
    // `fov` is half the picture height at distance 1.
    let aspect = width as f32 / height as f32;
    let mut pixels = vec![0u8; width * height * 3];
    let rows_each = height.div_ceil(THREADS);
    std::thread::scope(|scope| {
        for (part, chunk) in pixels.chunks_mut(rows_each * width * 3).enumerate() {
            scope.spawn(move || {
                for (row, line) in chunk.chunks_mut(width * 3).enumerate() {
                    let py = part * rows_each + row;
                    for (px, out) in line.chunks_mut(3).enumerate() {
                        let mut color = Vec3::ZERO;
                        for offset in [Vec2::new(0.25, 0.25), Vec2::new(0.75, 0.75)] {
                            let x = ((px as f32 + offset.x) / width as f32 * 2.0 - 1.0) * fov * aspect;
                            let y = (1.0 - (py as f32 + offset.y) / height as f32 * 2.0) * fov;
                            let dir = (forward + right * x + up * y).normalize();
                            color += trace(w, t, eye, dir) * 0.5;
                        }
                        // Soft shoulder for bright places, then back to screen values.
                        let c = color / (Vec3::ONE + color * 0.12) * 1.08;
                        for i in 0..3 {
                            out[i] = (c[i].max(0.0).sqrt() * 255.0).min(255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    pixels
}

/// An uncompressed PNG of RGB pixels.
fn png(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let mut crc = !0u32;
        for &b in &out[start..] {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = crc >> 1 ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        out.extend((!crc).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in rgb.chunks(width * 3) {
        raw.push(0);
        raw.extend(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.len().div_ceil(65_535);
    for (i, block) in raw.chunks(65_535).enumerate() {
        z.push((i + 1 == blocks) as u8);
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + v as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend((b << 16 | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}
