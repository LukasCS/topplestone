//! Trees, bushes, boulders, coral and whatever else the packs spread over the planet, and the
//! places of the creatures.
//!
//! `per_hectare` counts hectares of fitting ground here, so a pack that names the ground of
//! one climate fills exactly that climate. Heights are counted as on the island: the sea lies
//! at 16 m. Things grow in the sea only if `max_height` keeps them below it.

use crate::climate::Climate;
use crate::plan::{SEA_M, middle_of};
use crate::round::{Round, START, Shape, Tops};
use glam::{IVec2, IVec3, Vec3};
use std::collections::BTreeMap;
use tp_core::{Mat, VOXEL_M, VoxelGrid, hash01};
use tp_data::{PackSet, ScatterDef};

/// A place that stays free: direction and metres.
pub struct Free {
    pub up: Vec3,
    pub radius: f32,
}

/// Places in space, sorted into cells, so that near ones are found quickly.
struct Near {
    cell: f32,
    all: BTreeMap<[i32; 3], Vec<Vec3>>,
}

impl Near {
    fn key(&self, p: Vec3) -> [i32; 3] {
        (p / self.cell).floor().as_ivec3().to_array()
    }

    fn any_within(&self, p: Vec3, r: f32) -> bool {
        let c = IVec3::from_array(self.key(p));
        (0..27).any(|n| {
            let k = c + IVec3::new(n % 3, n / 3 % 3, n / 9) - 1;
            self.all.get(&k.to_array()).is_some_and(|l| l.iter().any(|q| q.distance_squared(p) < r * r))
        })
    }

    fn add(&mut self, p: Vec3) {
        let k = self.key(p);
        self.all.entry(k).or_default().push(p);
    }
}

fn turned(mut o: IVec3, quarter: i32) -> IVec3 {
    for _ in 0..quarter {
        o = IVec3::new(-o.z - 1, o.y, o.x);
    }
    o
}

/// A random column of the planet. All faces have the same number of columns, and a column at
/// the edge of a face is narrower, so some of the places there are left out.
fn somewhere(r: &Round<'_>, i: i32, salt: u32) -> Option<(IVec3, Vec3)> {
    let q = |k: u32| hash01(r.seed, 2, IVec3::new(i, 0, 0), salt + k);
    let n = r.shape.face;
    let face = (q(0) * 6.0) as usize;
    let (x, z) = ((q(1) * n as f32) as i32, (q(2) * n as f32) as i32);
    let up = r.up(face, x, z);
    // Sizes of columns go from 1 in the middle of a face down to 0.5 at its corners.
    let slope = up.abs().max_element();
    let part = 0.5 + 0.5 * ((slope - 0.577) / 0.423).clamp(0.0, 1.0);
    (q(3) < part).then(|| (r.shape.atlas(face, IVec3::new(x, 0, z)), up))
}

/// Difference of height of the ground within `d` voxels.
fn spread(r: &Round<'_>, tops: &Tops, v: IVec3, d: i32) -> i32 {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for n in 0..9 {
        let at = v + IVec3::new(n % 3 - 1, 0, n / 3 - 1) * d;
        let Some(top) = tops.ground(&r.shape, at) else { return i32::MAX };
        (lo, hi) = (lo.min(top), hi.max(top));
    }
    hi - lo
}

/// Places that nothing may grow on: the sites, and the paths and places of the start country.
fn free(r: &Round<'_>, more: &[Free], up: Vec3, room: f32) -> bool {
    let site = r.sites.iter().all(|s| {
        let keep = match s.shape {
            Shape::Flat => s.flat,
            Shape::Lake { .. } => s.flat + 0.6,
            Shape::Chimney { .. } => s.flat + 2.0,
        };
        r.apart(up, s.up) > keep + room
    });
    site && more.iter().all(|f| r.apart(up, f.up) > f.radius + room)
}

pub fn scatter(
    w: &mut VoxelGrid,
    r: &Round<'_>,
    tops: &Tops,
    packs: &PackSet,
    keep: &crate::scatter::Keep,
    more: &[Free],
) {
    let hectares = 4.0 * std::f32::consts::PI * r.radius * r.radius / 10_000.0;
    // Large gaps choose first: big trees before the small things that stand between them.
    let mut defs: Vec<&ScatterDef> = packs.scatter.iter().collect();
    defs.sort_by(|a, b| b.min_gap.total_cmp(&a.min_gap));
    let widest = defs.iter().fold(1.0f32, |a, d| a.max(d.min_gap));
    let mut placed = Near { cell: widest, all: BTreeMap::new() };
    for (number, def) in defs.iter().enumerate() {
        let Some(prefab) = packs.prefab(&def.prefab) else { continue };
        let (grid, anchor) = prefab.build();
        let voxels: Vec<(IVec3, Mat)> = grid.filled().map(|(v, m)| (v - anchor, m)).collect();
        let Some((lo, hi)) = grid.bounds() else { continue };
        let (lo, hi) = (lo - anchor, hi - anchor);
        let crown = lo.abs().max(hi.abs()).with_y(0).max_element();
        let base: Vec<IVec3> = voxels.iter().map(|v| v.0).filter(|o| o.y == 0).collect();
        let want = (def.per_hectare * hectares * 1.13 + 0.5) as i32;
        for i in 0..want {
            let salt = 3000 + 8 * number as u32;
            let Some((v, up)) = somewhere(r, i, salt) else { continue };
            let Some(top) = tops.ground(&r.shape, v) else { continue };
            let height = SEA_M + (top - r.sea) as f32 * VOXEL_M;
            if height < def.min_height || height > def.max_height {
                continue;
            }
            // In the start country the same places stay free as on the island.
            let start = r.shape.split(v).is_some_and(|(face, _)| face == START);
            if start && !keep.free(middle_of(r.land.frame.cell(IVec2::new(v.x, v.z))), (crown as f32 * VOXEL_M * 0.7).min(2.0)) {
                continue;
            }
            let (under, above) = (w.get(v.with_y(top - 1)), w.get(v.with_y(top)));
            let wet = above == Mat::SEA && def.max_height < SEA_M;
            if !def.ground.contains(&under) || !(above.is_air() || wet) {
                continue;
            }
            let at = up * (r.radius + height - SEA_M);
            let room = (crown as f32 * VOXEL_M * 0.7).min(3.0);
            if spread(r, tops, v, 4) > 6 || !free(r, more, up, room) || placed.any_within(at, def.min_gap) {
                continue;
            }
            let quarter = (hash01(r.seed, 2, IVec3::new(i, 1, 0), salt + 4) * 4.0) as i32;
            // Nothing may reach into the quarter that does not exist, or over the sky.
            let edge = IVec3::new(crown + 1, 0, crown + 1);
            let high = top + hi.y + 1;
            if high > r.shape.layers || !w.info().fits(v.with_y(0) - edge, v.with_y(1) + edge) {
                continue;
            }
            // It stands on the lowest ground under its foot, so that nothing hovers.
            let ground = base
                .iter()
                .filter_map(|&o| tops.ground(&r.shape, v + turned(o, quarter).with_y(0)))
                .min()
                .unwrap_or(top);
            for &(o, m) in &voxels {
                let o = turned(o, quarter);
                let at = IVec3::new(v.x + o.x, ground + o.y, v.z + o.z);
                let old = w.get(at);
                if old.is_air() || wet && old == Mat::SEA {
                    w.set(at, m);
                }
            }
            placed.add(at);
        }
    }
}

/// Level dry places for creatures in one climate, apart from each other. Feet in metres.
pub fn creatures(w: &VoxelGrid, r: &Round<'_>, tops: &Tops, climate: Climate, count: usize) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    for i in 0..3000 {
        if out.len() >= count {
            break;
        }
        let Some((v, up)) = somewhere(r, i, 3900 + 8 * climate.face() as u32) else { continue };
        if tops.climate(&r.shape, v) != Some(climate) {
            continue;
        }
        let Some(top) = tops.ground(&r.shape, v) else { continue };
        let v = v.with_y(top);
        let open = (0..6).all(|y| w.get(v + IVec3::Y * y).is_air());
        let near_start = r.apart(up, Vec3::Y) < r.start_ends().1;
        if top < r.sea + 3 || !open || near_start || spread(r, tops, v, 3) > 3 || !free(r, &[], up, 1.0) {
            continue;
        }
        // Its body must not stand in a trunk or a rock.
        let clear = (0..25).all(|n| {
            let o = IVec3::new(n % 5 - 2, 3, n / 5 - 2);
            w.get(v + o).is_air() && w.get(v + o + IVec3::Y * 2).is_air()
        });
        let feet = w.info().corner(v) + up * 0.02;
        if clear && out.iter().all(|o| o.distance(feet) > 14.0 * r.wide.max(0.4)) {
            out.push(feet);
        }
    }
    out
}
