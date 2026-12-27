//! Remembers what players built, in boxes of one metre: for the bird that nests on the
//! highest point, for the walking hill that goes around houses, and for the height of a tower.

use crate::{World, up_at};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// More boxes than this are not remembered; the lowest ones are forgotten first.
const MAX_CELLS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Built {
    /// The highest built point in each box, and its height.
    cells: BTreeMap<[i32; 3], (Vec3, f32)>,
}

fn cell(p: Vec3) -> [i32; 3] {
    p.floor().as_ivec3().to_array()
}

impl Built {
    /// A voxel or a block was placed. `top` is the middle of its highest voxel.
    pub fn add(&mut self, w: &dyn World, top: Vec3) {
        if !top.is_finite() {
            return;
        }
        let h = w.height(top);
        let e = self.cells.entry(cell(top)).or_insert((top, h));
        if h > e.1 {
            *e = (top, h);
        }
        if self.cells.len() > MAX_CELLS {
            let lowest = self.cells.iter().min_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|(k, _)| *k);
            if let Some(k) = lowest {
                self.cells.remove(&k);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The highest points that still stand, best first, at most `many`. Boxes whose voxel is
    /// gone are looked at again and forgotten if nothing solid is left in them. So nobody
    /// has to report what broke or fell.
    pub fn highest(&mut self, w: &dyn World, many: usize) -> Vec<(Vec3, f32)> {
        let mut by_height: Vec<([i32; 3], f32)> = self.cells.iter().map(|(k, v)| (*k, v.1)).collect();
        by_height.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<(Vec3, f32)> = Vec::new();
        for (k, _) in by_height {
            // A corrected box can be lower than it was; one more look keeps the order right
            // enough: boxes are one metre high.
            if out.len() >= many {
                break;
            }
            let (at, h) = self.cells[&k];
            if w.solid(at) {
                out.push((at, h));
                continue;
            }
            match top_in(w, k) {
                Some(p) => {
                    let h = w.height(p);
                    self.cells.insert(k, (p, h));
                    out.push((p, h));
                }
                None => {
                    self.cells.remove(&k);
                }
            }
        }
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// Is something built within this distance?
    pub fn near(&self, at: Vec3, radius: f32) -> bool {
        let lo = (at - radius).floor().as_ivec3();
        let hi = (at + radius).floor().as_ivec3();
        let boxes = (hi - lo + 1).as_vec3().element_product();
        if boxes > self.cells.len() as f32 {
            return self.cells.values().any(|(p, _)| p.distance_squared(at) <= radius * radius);
        }
        (lo.x..=hi.x).any(|x| {
            (lo.y..=hi.y).any(|y| {
                (lo.z..=hi.z).any(|z| {
                    let there = self.cells.get(&[x, y, z]);
                    there.is_some_and(|(p, _)| p.distance_squared(at) <= radius * radius)
                })
            })
        })
    }

    /// Metres of a built point above the natural ground beside it: eight looks at some
    /// distance around, and the second lowest counts.
    pub fn above_land(w: &dyn World, at: Vec3) -> f32 {
        let up = up_at(w, at);
        let (x, z) = crate::sides(up);
        let mut heights: Vec<f32> = (0..8)
            .filter_map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let p = at + (x * a.cos() + z * a.sin()) * 9.0;
                // Water counts as ground here: a lighthouse in the sea is high as well.
                let down = w.down(p);
                (0..256)
                    .map(|i| p + down * (i as f32 * crate::VOXEL_M))
                    .skip_while(|q| w.solid(*q))
                    .find(|q| w.solid(*q) || w.wet(*q))
                    .map(|q| w.height(q))
            })
            .collect();
        heights.sort_by(f32::total_cmp);
        heights.get(1).or(heights.first()).map_or(0.0, |h| w.height(at) - h)
    }
}

/// The highest solid voxel middle in a box of one metre.
fn top_in(w: &dyn World, k: [i32; 3]) -> Option<Vec3> {
    let lo = IVec3::from_array(k).as_vec3();
    let mut best: Option<(f32, Vec3)> = None;
    for i in 0..64 {
        let v = Vec3::new((i % 4) as f32, (i / 16) as f32, (i / 4 % 4) as f32);
        let p = lo + (v + 0.5) * crate::VOXEL_M;
        if w.solid(p) {
            let h = w.height(p);
            if best.is_none_or(|b| h > b.0) {
                best = Some((h, p));
            }
        }
    }
    best.map(|b| b.1)
}
