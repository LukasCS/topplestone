//! Rule 2, Balance: things fall toward the side you cut.

use crate::bits::{DIRS, cross, dir_of, each, place_sums, plane, plane_layer, shift, voxel};
use crate::flood::{End, Flood};
use crate::leafmap::LeafMap;
use crate::reader::Reader;
use crate::spans::Mood;
use glam::IVec3;
use std::collections::BTreeMap;
use tp_core::Down;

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
    /// falling layers: what was a hill further up stays a hill. Returns the visited leaves.
    pub fn check(&mut self, down: Down, layer: i32, starts: &[(IVec3, u64)], gone: &LeafMap) -> u32 {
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
                let mut budget = u32::MAX;
                let end = self.flood.run(self.r, gone, &self.hill, HILL_LEAVES, &mut budget);
                cost += u32::MAX - budget;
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
        cost
    }

    /// Is the centre of mass of the set in `flood` outside the outline around its feet?
    fn tips(&self, down: Down, layer: i32, gone: &LeafMap) -> bool {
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
                let below = leaf + DIRS[dn];
                let firm = |l: IVec3| {
                    let c = self.r.cell(l);
                    c.solid & !gone.get(l) | c.grain
                };
                let ground = shift(firm(leaf), dn ^ 1) | cross(firm(below), dn ^ 1);
                for b in each(seen & plane(down.axis(), i) & ground) {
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
        let margin = if self.mood.shakes(center.map(|c| c as f32 * 0.25).into(), down) {
            QUAKE_MARGIN
        } else {
            0.0
        };
        inside(&rows, center[side_a], center[side_b]) < margin - 1e-6
    }
}

/// Distance of a point to the edge of the outline around all feet, in voxels.
/// Negative when the point is outside.
fn inside(rows: &BTreeMap<i32, (i32, i32)>, a: f64, b: f64) -> f64 {
    // Corners in rising order of b, then a: ready for the "monotone chain" method.
    let mut corners: Vec<[i64; 2]> = Vec::with_capacity(rows.len() * 4);
    for (&row, &(lo, hi)) in rows {
        for r in [row, row + 1] {
            corners.push([r as i64, lo as i64]);
            corners.push([r as i64, hi as i64 + 1]);
        }
    }
    corners.sort_unstable();
    corners.dedup();
    let turn = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let half = |points: &mut dyn Iterator<Item = [i64; 2]>| {
        let mut h: Vec<[i64; 2]> = Vec::new();
        for p in points {
            while h.len() >= 2 && turn(h[h.len() - 2], h[h.len() - 1], p) <= 0 {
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
        let (dx, dy) = ((q[0] - p[0]) as f64, (q[1] - p[1]) as f64);
        let area = dx * (a - p[1] as f64) - dy * (b - p[0] as f64);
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
