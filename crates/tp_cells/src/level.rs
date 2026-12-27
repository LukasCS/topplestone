//! Makes ponds flat. The local rule in `flow.rs` lets water see only 8 voxels far in a straight
//! line, which alone would leave steps in a wide pond. Here a whole open water surface is looked
//! at together: water that lies on top of it goes to a lower place in the same surface.
//!
//! A surface is: air voxels in one layer that hang together and have fresh water right below.

use crate::flow::canon;
use crate::{CellState, Class};
use glam::IVec3;
use tp_core::{Edits, Mat, VoxelGrid};

/// Surface voxels that are looked at in one tick, before the rest has to wait.
const LOOKS_PER_TICK: usize = 6_000;
/// The largest surface that is handled as one (about 16 x 16 m).
const LARGEST: usize = 4_096;
/// Voxels that one surface moves in one tick. So a pond sinks visibly and does not jump.
const MOVES: usize = 64;

/// Remembers the surfaces that a change at `at` can touch: at the place itself, beside it, and
/// the same one layer higher.
pub(crate) fn mark(s: &mut CellState, w: &VoxelGrid, at: IVec3) {
    let d = w.down_at(at);
    let ([a, b], down) = (d.sides(), d.step());
    for v in [at, at + a, at - a, at + b, at - b] {
        let surface = match s.class(w.get(v)) {
            Class::Air if s.class(w.get(v + down)) == Class::Liquid => v,
            Class::Liquid if s.class(w.get(v - down)) == Class::Air => v - down,
            _ => continue,
        };
        if w.contains(surface) {
            s.surfaces.insert(w, surface);
        }
    }
}

pub(crate) fn is_surface(s: &CellState, w: &VoxelGrid, v: IVec3) -> bool {
    s.class(w.get(v)) == Class::Air
        && s.class(w.get(v + w.down_at(v).step())) == Class::Liquid
        && w.contains(v)
}

/// Returns how many voxels it moved. They count against the cap of the tick, at most a quarter.
pub(crate) fn run(w: &mut VoxelGrid, s: &mut CellState, e: &mut Edits) -> usize {
    if s.surfaces.is_empty() {
        return 0;
    }
    let most = (s.caps.cells / 4).max(1);
    let mut moved = 0;
    let mut seen = std::mem::take(&mut s.seen);
    let mut looks = LOOKS_PER_TICK.min(s.caps.cells);
    while looks > 0 && moved < most && !s.surfaces.is_empty() {
        let mut start = IVec3::ZERO;
        s.surfaces.take(1, |v| start = v);
        if seen.contains(start) || !is_surface(s, w, start) {
            looks -= 1;
            continue;
        }
        let d = w.down_at(start);
        let [a, b] = d.sides();
        seen.insert(w, start);
        let mut area = vec![start];
        let (mut high, mut drops) = (Vec::new(), Vec::new());
        let mut i = 0;
        while i < area.len() && area.len() < LARGEST {
            let v = area[i];
            i += 1;
            for n in [v + a, v - a, v + b, v - b] {
                let Some(n) = canon(w, n) else { continue };
                if seen.contains(n) {
                    continue;
                }
                match (s.class(w.get(n)), s.class(w.get(n + d.step()))) {
                    (Class::Liquid, _) => high.push(n),
                    (Class::Air, Class::Liquid) => area.push(n),
                    (Class::Air, Class::Air | Class::Sea) if w.contains(n + d.step()) => drops.push(n),
                    _ => continue,
                }
                seen.insert(w, n);
            }
        }
        looks = looks.saturating_sub(area.len());
        for v in &area {
            s.surfaces.remove(*v);
        }
        // Another surface can have the same drop or the same water at its edge.
        for v in high.iter().chain(&drops) {
            seen.remove(*v);
        }
        // The drops nearest to the high water fill first, so a puddle gets round. The high water
        // nearest to these drops goes first, so a pond sinks from its hole outward.
        let moves = high.len().min(drops.len()).min(MOVES).min(most - moved);
        moved += moves;
        if moves == 0 {
            continue;
        }
        nearest_first(w, &mut drops, &high);
        drops.truncate(moves);
        nearest_first(w, &mut high, &drops);
        for (from, to) in high.into_iter().zip(drops) {
            let (m, to) = (w.get(from), to + d.step());
            if w.get(to).is_air() {
                e.set(w, to, m); // otherwise it is the sea, and the water joins it
            }
            e.set(w, from, Mat::AIR);
        }
    }
    seen.clear();
    s.seen = seen;
    moved
}

/// Sorts by the distance to the middle of the other places. Whole numbers only, so that every
/// computer gets the same order.
fn nearest_first(w: &VoxelGrid, list: &mut [IVec3], other: &[IVec3]) {
    // Over a seam of the planet the addresses say nothing about distances. There places count,
    // in millimetres.
    let place = |v: &IVec3| {
        let v = if w.info().is_planet() { (w.info().center(*v) * 1000.0).as_ivec3() } else { *v };
        v.to_array().map(|x| x as i64)
    };
    let n = other.len() as i64;
    let middle = other.iter().map(place).fold([0i64; 3], |s, v| [s[0] + v[0], s[1] + v[1], s[2] + v[2]]);
    list.sort_by_cached_key(|v| {
        let v = place(v);
        (0..3).map(|i| (v[i] * n - middle[i]) as i128).map(|d| d * d).sum::<i128>()
    });
}
