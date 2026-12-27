//! Caves and ore. A cave is a chain of balls that starts on a slope, winds down into the
//! rock and ends in a hall with crystals. It keeps away from the sea, from loose sand and
//! from everything that was built.

use crate::climate::Climate;
use crate::noise::value3;
use crate::round::{Round, Tops};
use glam::{IVec3, Vec3};
use std::collections::BTreeSet;
use tp_core::{Mat, VOXEL_M, VoxelGrid, hash01, sides_of};

/// Rock that must stay between a cave and the open sky, in metres.
const COVER: f32 = 3.0;

struct Ball {
    at: Vec3,
    radius: f32,
}

fn random(r: &Round<'_>, i: i32, k: i32, salt: u32) -> f32 {
    hash01(r.seed, 0, IVec3::new(i, k, 0), salt)
}

/// A direction anywhere in the climate of this face.
fn somewhere(r: &Round<'_>, face: usize, i: i32, salt: u32) -> Vec3 {
    let at = |k: i32| ((0.06 + 0.88 * random(r, i, k, salt)) * r.shape.face as f32) as i32;
    r.up(face, at(face as i32 * 2), at(face as i32 * 2 + 1))
}

/// Metres above the sea of the ground around a place: the lowest one, and whether it is
/// firm land everywhere.
fn around(r: &Round<'_>, tops: &Tops, at: Vec3, wide: f32) -> (f32, bool) {
    let up = at.normalize_or(Vec3::Y);
    let [x, z] = sides_of(up);
    let (mut low, mut land) = (f32::MAX, true);
    for i in 0..9 {
        let side = x * ((i % 3 - 1) as f32 * wide) + z * ((i / 3 - 1) as f32 * wide);
        let v = r.shape.voxel_at(((up * r.radius + side).normalize() * r.radius).as_dvec3());
        let (Some(top), Some(level)) = (tops.top(&r.shape, v), tops.level(&r.shape, v)) else { return (0.0, false) };
        low = low.min((top - r.sea) as f32 * VOXEL_M);
        // Sand would run into an open cave.
        let sandy = matches!(tops.climate(&r.shape, v), Some(Climate::Dunes | Climate::Lagoon));
        land &= top > r.sea + 6 && level == top && !sandy;
    }
    (low, land)
}

/// Is this place far enough from all sites and from the start country?
fn free(r: &Round<'_>, at: Vec3, room: f32) -> bool {
    let up = at.normalize_or(Vec3::Y);
    r.sites.iter().all(|s| r.apart(up, s.up) > s.flat + s.fade * 0.5 + room)
        && r.apart(up, Vec3::Y) > r.start_ends().1 + room
}

/// Plans one cave. `None` if the place is not good for one.
fn plan(r: &Round<'_>, tops: &Tops, face: usize, i: i32) -> Option<Vec<Ball>> {
    let up = somewhere(r, face, i, 2500);
    let (low, land) = around(r, tops, up, 2.0);
    let v = r.shape.voxel_at((up * r.radius).as_dvec3());
    let climate = tops.climate(&r.shape, v)?;
    // Sand would run into the mouth.
    let here = tops.top(&r.shape, v)?;
    // A mouth in a slope looks like a cave, one in a meadow like a well.
    let slope = here - r.sea - (low / VOXEL_M) as i32;
    if !land || low < 2.0 || slope < 6 - i / 400 || !matches!(climate, Climate::Meadow | Climate::Jungle | Climate::Ashland | Climate::Frost) {
        return None;
    }
    let top = tops.top(&r.shape, v)?;
    let mut at = up * (r.shape.radius(top) as f32 + 0.6);
    let turn = random(r, i, face as i32, 2510) * 8.0;
    let [x, z] = sides_of(up);
    // A direction on the ground without sine and cosine.
    let side = Vec3::new(turn - 4.0, 0.0, (turn * 3.7) % 8.0 - 4.0);
    let mut way = (x * side.x + z * side.z).normalize_or(x);
    let long = (r.wide * 70.0).clamp(26.0, 70.0);
    let mut balls: Vec<Ball> = Vec::new();
    let mut gone = 0.0;
    while gone < long {
        let k = balls.len() as i32;
        let up = at.normalize();
        // It winds, first steeply down, then slowly deeper.
        let p = at / 9.0;
        let bend = Vec3::new(
            value3(r.seed, p, 2520 + i as u32 * 4),
            value3(r.seed, p, 2521 + i as u32 * 4),
            value3(r.seed, p, 2522 + i as u32 * 4),
        ) - 0.5;
        let level = way - up * way.dot(up) + (bend - up * bend.dot(up)) * 0.55;
        let steep = if gone < 14.0 { -0.62 } else { bend.dot(up) * 0.8 - 0.1 };
        way = (level.normalize_or(x) + up * steep).normalize();
        let last = gone + 1.0 >= long;
        let radius = if last {
            3.6
        } else if gone < 4.0 {
            1.9
        } else {
            1.35 + 1.1 * value3(r.seed, at / 6.0, 2530)
        };
        let (low, land) = around(r, tops, at, radius + 1.0);
        let top = (at.length() - r.radius) + radius;
        let deep = low - top;
        // Near the mouth it may be open, but only over firm land. Later it stays closed.
        let ok = free(r, at, radius) && if gone < 7.0 { land } else { deep > COVER };
        let bottom = at.length() - radius - r.shape.radius(0) as f32;
        if !ok || bottom < 6.0 {
            break;
        }
        balls.push(Ball { at, radius });
        at += way;
        gone += 1.0;
        if k > 200 {
            break;
        }
    }
    // Shorter than 16 m is a hole, not a cave.
    (balls.len() >= 16).then_some(balls)
}

/// Digs the caves of all climates. Returns their mouths.
pub fn dig(w: &mut VoxelGrid, r: &Round<'_>, tops: &Tops, each: usize) -> Vec<Vec3> {
    let mut mouths: Vec<Vec3> = Vec::new();
    let mut dug: Vec<(Vec<Ball>, i32)> = Vec::new();
    for face in 0..6 {
        let mut count = 0;
        for i in 0..each as i32 * 1200 {
            if count >= each {
                break;
            }
            let Some(balls) = plan(r, tops, face, i) else { continue };
            if mouths.iter().any(|m| m.distance(balls[0].at) < 18.0 * r.wide.max(0.5)) {
                continue;
            }
            for b in &balls {
                for (v, _) in w.ball(b.at, b.radius) {
                    if !matches!(w.get(v), Mat::SEA | Mat::WATER) {
                        w.set(v, Mat::AIR);
                    }
                }
            }
            mouths.push(balls[0].at);
            dug.push((balls, i));
            count += 1;
        }
    }
    let mut edge = Vec::new();
    for b in dug.iter().flat_map(|d| &d.0) {
        edge.extend(w.ball(b.at, b.radius + 0.45).into_iter().map(|v| v.0).filter(|&v| !w.get(v).is_air()));
    }
    crumbs(w, &edge);
    // Afterwards, so that no cave cuts the crystals of another one.
    for (balls, i) in &dug {
        hall(w, r, balls, *i);
    }
    mouths
}

/// Turns the loose sand and the water among these voxels that lies beside or over a gap into
/// clay. A way through a lake gets banks like that.
pub fn firm(w: &mut VoxelGrid, voxels: &[IVec3], sand: Mat, clay: Mat) {
    let info = *w.info();
    for &v in voxels {
        let gap = |o: IVec3| info.canon(v + o).is_some_and(|n| w.get(n).is_air());
        let open = (0..18).any(|n| gap(IVec3::new(n % 3 - 1, n / 9 - 1, n / 3 % 3 - 1)));
        if [sand, Mat::WATER].contains(&w.get(v)) && open {
            w.set(v, clay);
        }
    }
}

/// Takes away small pieces that a cave or a way cut off on all sides. `edge` are the voxels to look at.
pub fn crumbs(w: &mut VoxelGrid, edge: &[IVec3]) {
    const MOST: usize = 300;
    let info = *w.info();
    let mut held: BTreeSet<[i32; 3]> = BTreeSet::new();
    for &from in edge {
        if held.contains(&from.to_array()) || !solid(w.get(from)) {
            continue;
        }
        let mut part = vec![from];
        let mut seen = BTreeSet::from([from.to_array()]);
        let mut next = 0;
        let mut hangs = true;
        while let Some(&v) = part.get(next) {
            next += 1;
            for d in [IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y] {
                let Some(to) = info.step(v, d) else { continue };
                if held.contains(&to.to_array()) || part.len() > MOST {
                    hangs = false;
                } else if solid(w.get(to)) && seen.insert(to.to_array()) {
                    part.push(to);
                }
            }
            if !hangs {
                break;
            }
        }
        if hangs {
            for v in part {
                w.set(v, Mat::AIR);
            }
        } else {
            held.extend(seen);
        }
    }
}

fn solid(m: Mat) -> bool {
    !m.is_air() && m != Mat::SEA && m != Mat::WATER
}

/// Crystals and lamps: light at the walls along the way, and a group of crystals at the end.
fn hall(w: &mut VoxelGrid, r: &Round<'_>, balls: &[Ball], i: i32) {
    let info = *w.info();
    let stick = |w: &mut VoxelGrid, from: Vec3, dir: Vec3, long: i32, thick: f32| {
        // Goes to the wall and grows back from it.
        let mut at = from;
        for _ in 0..60 {
            if !w.get(info.voxel_at(at)).is_air() {
                break;
            }
            at += dir * 0.12;
        }
        for k in 0..long * 2 {
            let p = at - dir * (k as f32 * 0.125 - 0.25);
            let size = thick * (1.0 - k as f32 / (long * 2) as f32) + 0.13;
            let mut left: Vec<IVec3> = w.ball(p, size).into_iter().map(|b| b.0).collect();
            left.retain(|&v| w.get(v).is_air() || k < 2 && w.get(v) == r.mats.stone);
            // Only what touches the wall or the crystal with a whole side, or it would hover.
            while let Some(n) = left.iter().position(|&v| {
                let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
                sides.into_iter().filter_map(|d| info.step(v, d)).any(|b| solid(w.get(b)))
            }) {
                w.set(left.swap_remove(n), r.grounds.crystal);
            }
        }
    };
    for (k, b) in balls.iter().enumerate().skip(5) {
        let k = k as i32;
        let up = b.at.normalize();
        let [x, z] = sides_of(up);
        let side = Vec3::new(random(r, i, k, 2540) - 0.5, 0.0, random(r, i, k, 2541) - 0.5);
        let side = (x * side.x + z * side.z).normalize_or(x);
        if k as usize == balls.len() - 1 {
            for n in 0..9 {
                let q = |s| random(r, i * 16 + n, k, s) - 0.5;
                let dir = (x * q(2542) + z * q(2543) - up * (0.35 + q(2544) * 0.5)).normalize_or(-up);
                stick(w, b.at, dir, 3 + n % 4, 0.34);
            }
        } else if k % 11 == 0 {
            stick(w, b.at, (side - up * 0.7).normalize(), 3, 0.22);
        }
    }
}

/// Short veins of iron and copper in the rock.
pub fn ore(w: &mut VoxelGrid, r: &Round<'_>, tops: &Tops, each: i32) {
    let rocks = [r.mats.stone, r.mats.dark_stone, r.grounds.red_rock, r.grounds.pale_rock, r.grounds.basalt];
    for face in 0..6usize {
        for i in 0..each {
            let up = somewhere(r, face, i, 2600);
            let v = r.shape.voxel_at((up * r.radius).as_dvec3());
            let Some(top) = tops.top(&r.shape, v) else { continue };
            let what = if random(r, i, face as i32, 2601) < 0.6 { r.mats.iron } else { r.mats.copper };
            // Most of them lie near the surface, some look out of a cliff.
            let deep = 0.8 + random(r, i, face as i32, 2602) * random(r, i, face as i32, 2603) * 22.0;
            let mut at = up * (r.shape.radius(top) as f32 - deep);
            let q = |s: u32| random(r, i, face as i32, s) - 0.5;
            let way = Vec3::new(q(2604), q(2605), q(2606)).normalize_or(Vec3::X) * 0.45;
            for k in 0..9 {
                let size = 0.32 + 0.42 * random(r, i, k, 2607);
                for (v, _) in w.ball(at, size) {
                    if rocks.contains(&w.get(v)) {
                        w.set(v, what);
                    }
                }
                at += way;
            }
        }
    }
}
