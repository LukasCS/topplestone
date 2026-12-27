//! Rule 2, Balance: things fall toward the side you cut.

use crate::bits::{DIRS, cross, dir_of, each, place_sums, plane, plane_layer, shift, voxel};
use crate::near::Near;
use crate::flood::{End, Flood};
use crate::leafmap::LeafMap;
use crate::reader::Reader;
use crate::spans::Mood;
use glam::{DVec3, IVec3, Vec3};
use std::collections::BTreeMap;
use tp_core::{Down, VOXEL_M, WorldInfo, sides_of};

/// Anything larger is a hill, not a tower, and never tips.
pub const HILL_LEAVES: u32 = 4096;

/// Voxels by which a quake makes the outline of the feet smaller.
const QUAKE_MARGIN: f64 = 2.0;

/// Memory that is used again in the next tick.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    flood: Option<Flood>,
    hill: LeafMap,
    looked: LeafMap,
}

pub struct Balance<'a> {
    r: &'a Reader<'a>,
    mood: Mood,
    flood: Flood,
    hill: LeafMap,
    /// Looked at in the present layer.
    looked: LeafMap,
    layer: i32,
    /// Sets that will tip.
    pub unstable: Vec<Vec<(IVec3, u64)>>,
}

impl<'a> Balance<'a> {
    pub fn new(r: &'a Reader<'a>, mood: Mood, memory: &mut Memory) -> Balance<'a> {
        let size = r.w.size_leaves();
        Balance {
            r,
            mood,
            flood: memory.flood.take().filter(|f| f.size == size).unwrap_or_else(|| Flood::new(size)),
            hill: LeafMap::reuse(&mut memory.hill, size),
            looked: LeafMap::reuse(&mut memory.looked, size),
            layer: i32::MIN,
            unstable: Vec::new(),
        }
    }

    pub fn give_back(self, memory: &mut Memory) {
        *memory = Memory { flood: Some(self.flood), hill: self.hill, looked: self.looked };
    }

    /// Checks everything that is connected to these voxels at or above `layer`. Call it with
    /// falling layers: what was a hill further up stays a hill. Returns the visited leaves, or
    /// `None` if there are more than `most`. Then it has to be asked again another time.
    pub fn check(&mut self, down: Down, layer: i32, starts: &[(IVec3, u64)], gone: &LeafMap, most: u32) -> Option<u32> {
        if layer != self.layer {
            self.looked.clear();
            self.layer = layer;
        }
        let mut cost = 0;
        for &(leaf, mask) in starts {
            let part = crate::bits::at_or_above(leaf, down, layer);
            let mut left = mask & part & self.r.cell(leaf).solid & !gone.get(leaf);
            loop {
                left &= !self.looked.get(leaf);
                if left == 0 {
                    break;
                }
                let seed = left & left.wrapping_neg();
                self.flood.start(leaf, seed, down, Some(layer));
                let mut budget = most.saturating_sub(cost);
                let before = budget;
                let end = self.flood.run(self.r, gone, &self.hill, HILL_LEAVES, &mut budget);
                cost += before - budget;
                if end == End::Unfinished {
                    self.layer = i32::MIN; // what was looked at is not known for the next layer
                    return None;
                }
                self.looked.add_all(&self.flood.seen);
                if end == End::Stopped {
                    self.hill.add_all(&self.flood.seen);
                } else if self.tips(down, layer, gone) {
                    let set: Vec<_> = self.flood.solids(self.r, gone).collect();
                    // A cut further down that also fails takes the upper part along.
                    let seen = &self.flood.seen;
                    self.unstable.retain(|u| seen.get(u[0].0) & u[0].1 & u[0].1.wrapping_neg() == 0);
                    self.unstable.push(set);
                }
            }
        }
        Some(cost)
    }

    /// Is the centre of mass of the set in `flood` outside the outline around its feet?
    fn tips(&self, down: Down, layer: i32, gone: &LeafMap) -> bool {
        if let Near::Bent(info) = &self.r.near {
            return self.tips_bent(info, layer, gone);
        }
        let dn = dir_of(down);
        let [side_a, side_b] = match down.axis() {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        };
        // Lowest and highest foot of every row.
        let mut rows: BTreeMap<i32, (i32, i32)> = BTreeMap::new();
        let mut mass = 0.0f64;
        let mut moment = [0.0f64; 3];
        for (leaf, seen) in self.flood.seen.iter() {
            let cell = self.r.cell(leaf);
            self.r.mats_in(leaf, seen & cell.solid, |m, part| {
                let density = self.r.t.get(m).density as f64;
                let n = part.count_ones() as f64;
                mass += density * n;
                let sums = place_sums(part);
                for axis in 0..3 {
                    let corner = leaf[axis] as f64 * 4.0 + 0.5;
                    moment[axis] += density * (corner * n + sums[axis] as f64);
                }
            });
            for i in 0..4 {
                if plane_layer(leaf, down, i) != layer {
                    continue;
                }
                for b in each(seen & plane(down.axis(), i) & self.ground(dn, leaf, gone)) {
                    let v = voxel(leaf, b);
                    let row = rows.entry(v[side_b]).or_insert((i32::MAX, i32::MIN));
                    *row = (row.0.min(v[side_a]), row.1.max(v[side_a]));
                }
            }
        }
        if rows.is_empty() || mass <= 0.0 {
            return false; // it rests on nothing: that is a matter for rule 1
        }
        let center = moment.map(|m| m / mass);
        let at = Vec3::from(center.map(|c| c as f32 * VOXEL_M));
        let margin = if self.mood.shakes_at(&self.r.near, at) {
            QUAKE_MARGIN
        } else {
            0.0
        };
        inside(&rows, center[side_a], center[side_b]) < margin - 1e-6
    }

    /// The places of a leaf that have something firm directly below them.
    fn ground(&self, dn: usize, leaf: IVec3, gone: &LeafMap) -> u64 {
        let firm = |l: IVec3| {
            let c = self.r.cell(l);
            c.solid & !gone.get(l) | c.grain
        };
        shift(firm(leaf), dn ^ 1) | cross(firm(leaf + DIRS[dn]), dn ^ 1)
    }

    /// The same question on the planet, in metres: does the plumb line from the centre of mass
    /// to the middle of the planet meet the outline around the feet? All voxels weigh the same
    /// as at the sea, also where they are a bit wider or narrower.
    fn tips_bent(&self, info: &WorldInfo, layer: i32, gone: &LeafMap) -> bool {
        let dn = dir_of(Down::NegY);
        let mut feet: Vec<Vec3> = Vec::new();
        let mut mass = 0.0f64;
        let mut moment = DVec3::ZERO;
        for (leaf, seen) in self.flood.seen.iter() {
            let cell = self.r.cell(leaf);
            self.r.mats_in(leaf, seen & cell.solid, |m, part| {
                let n = part.count_ones() as f64;
                let heavy = self.r.t.get(m).density as f64 * n;
                let middle = DVec3::from(place_sums(part).map(|s| s as f64 / n + 0.5));
                mass += heavy;
                moment += info.point((leaf * 4).as_dvec3() + middle).as_dvec3() * heavy;
            });
            if layer >> 2 != leaf.y {
                continue;
            }
            let row_of_feet = seen & plane(1, layer & 3) & self.ground(dn, leaf, gone);
            for z in 0..4 {
                let row = row_of_feet & plane(2, z);
                if row != 0 {
                    let first = voxel(leaf, row.trailing_zeros());
                    let last = voxel(leaf, 63 - row.leading_zeros());
                    feet.extend_from_slice(&info.box_corners(first, last + 1)[..4]);
                }
            }
        }
        if feet.is_empty() || mass <= 0.0 {
            return false;
        }
        let center = (moment / mass).as_vec3();
        let [a, b] = sides_of(info.up_at(center));
        let corners = feet.into_iter().map(|p| {
            let p = p - center;
            [p.dot(b) as f64, p.dot(a) as f64]
        });
        let shaking = self.mood.shakes_at(&self.r.near, center);
        let margin = if shaking { QUAKE_MARGIN * VOXEL_M as f64 } else { 0.0 };
        // Places are exact to about a hundredth of a millimetre here.
        outline(corners.collect(), 0.0, 0.0) < margin - 1e-3
    }
}

/// Distance of a point to the edge of the outline around all feet, in voxels.
/// Negative when the point is outside.
fn inside(rows: &BTreeMap<i32, (i32, i32)>, a: f64, b: f64) -> f64 {
    let mut corners: Vec<[f64; 2]> = Vec::with_capacity(rows.len() * 4);
    for (&row, &(lo, hi)) in rows {
        for r in [row, row + 1] {
            corners.push([r as f64, lo as f64]);
            corners.push([r as f64, hi as f64 + 1.0]);
        }
    }
    outline(corners, a, b)
}

/// Distance of the point (b, a) to the edge of the outline around the corners, negative
/// outside.
fn outline(mut corners: Vec<[f64; 2]>, a: f64, b: f64) -> f64 {
    corners.sort_unstable_by(|p, q| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])));
    corners.dedup();
    let turn = |o: [f64; 2], p: [f64; 2], q: [f64; 2]| {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let half = |points: &mut dyn Iterator<Item = [f64; 2]>| {
        let mut h: Vec<[f64; 2]> = Vec::new();
        for p in points {
            while h.len() >= 2 && turn(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
        h
    };
    let mut hull = half(&mut corners.iter().copied());
    hull.extend(half(&mut corners.iter().rev().copied()));
    let mut least = f64::INFINITY;
    for (i, p) in hull.iter().enumerate() {
        let q = hull[(i + 1) % hull.len()];
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let area = dx * (a - p[1]) - dy * (b - p[0]);
        least = least.min(area / (dx * dx + dy * dy).sqrt());
    }
    least
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_outline() {
        // A 4 x 4 foot at a 10..14, b 20..24.
        let square: BTreeMap<i32, (i32, i32)> = (20..24).map(|b| (b, (10, 13))).collect();
        assert_eq!(inside(&square, 12.0, 22.0), 2.0);
        assert_eq!(inside(&square, 10.0, 22.0), 0.0);
        assert_eq!(inside(&square, 9.0, 22.0), -1.0);
        assert_eq!(inside(&square, 12.0, 25.5), -1.5);
        // Two single feet: the outline spans the gap between them.
        let two = BTreeMap::from([(0, (0, 0)), (10, (10, 10))]);
        assert!(inside(&two, 5.5, 5.5) > 0.6);
        assert!(inside(&two, 8.0, 2.0) < -3.0);
    }
}
