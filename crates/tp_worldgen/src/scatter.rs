//! Creature spots, and the trees, bushes, boulders and whatever else the packs spread over
//! the island.

use crate::plan::{Frame, Plan, cell_of, middle_of};
use crate::terrain::{Heights, Land, along_line, line_length};
use glam::{IVec2, IVec3, Vec2};
use tp_core::{Mat, VOXEL_M, VoxelGrid, hash01};
use tp_data::{PackSet, ScatterDef};

/// Places that stay free, in plan metres.
pub struct Keep {
    circles: Vec<(Vec2, f32)>,
    lines: Vec<(Vec<Vec2>, f32)>,
}

impl Keep {
    pub fn new(land: &Land<'_>) -> Keep {
        let plan = land.plan;
        let out = plan.hearth.normalize_or(Vec2::NEG_X);
        let start = plan.hearth;
        // The view from the start to the Topplestone.
        let toward = (plan.stone - start).normalize_or(Vec2::X);
        let view = vec![start, start + toward * (0.45 * (plan.stone - start).length())];
        Keep {
            circles: vec![
                (plan.hearth, 12.5),
                (plan.stone, plan.stone_flat + 1.0),
                (plan.hut, 5.0),
                (plan.pond, plan.pond_radius + 2.5),
                (plan.hearth + out * (plan.beach - 2.0), 3.0),
                (land.cave_mouth(), 4.0),
                (plan.cave, plan.cave_radius + 1.0),
            ],
            lines: vec![
                // The stream winds up to 3.5 m away from its line.
                (plan.stream.to_vec(), 5.0),
                (vec![land.cave_mouth() - Vec2::new(0.0, 4.0), plan.cave], 2.5),
                (view, 2.5),
            ],
        }
    }

    /// Is the place at least `room` metres away from everything that stays free?
    pub fn free(&self, p: Vec2, room: f32) -> bool {
        self.circles.iter().all(|&(c, r)| (p - c).length() > r + room)
            && self.lines.iter().all(|(l, r)| {
                line_length(l) == 0.0 || along_line(p, l).0 > r + room
            })
    }
}

/// Highest minus lowest column within `r` voxels.
fn spread(heights: &Heights, at: IVec2, r: i32) -> i32 {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for d in [IVec2::ZERO, IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y, IVec2::ONE, IVec2::NEG_ONE] {
        let top = heights.get(at + d * r).top;
        (lo, hi) = (lo.min(top), hi.max(top));
    }
    hi - lo
}

fn random(seed: u64, i: i32, salt: u32) -> f32 {
    hash01(seed, 0, IVec3::new(i, 0, 0), salt)
}

/// A random plan place on the island.
fn somewhere(plan: &Plan, seed: u64, i: i32, salt: u32) -> Vec2 {
    let x = random(seed, i, salt) * 2.0 - 1.0;
    let z = random(seed, i, salt + 1) * 2.0 - 1.0;
    Vec2::new(x, z) * plan.radius * 1.1
}

/// Where the creatures start: the first beside the Topplestone, so that a player can soon
/// let it ram the tower, the others on flat grass. They are added to the free places.
pub fn creature_spots(
    land: &Land<'_>,
    heights: &Heights,
    w: &VoxelGrid,
    grass: Mat,
    keep: &mut Keep,
) -> Vec<(Vec2, i32)> {
    let frame = land.frame;
    let flat = |p: Vec2| -> Option<i32> {
        let at = frame.column(cell_of(p));
        let top = heights.get(at).top;
        let on_grass = w.get(IVec3::new(at.x, top - 1, at.y)) == grass;
        let free = (0..5).all(|y| w.get(IVec3::new(at.x, top + y, at.y)).is_air());
        (on_grass && free && spread(heights, at, 3) <= 3).then_some(top)
    };
    places(land, flat, keep)
}

/// Chooses the places. `flat` says how high the ground is if a creature can stand there.
pub fn places(land: &Land<'_>, flat: impl Fn(Vec2) -> Option<i32>, keep: &mut Keep) -> Vec<(Vec2, i32)> {
    let (plan, seed) = (land.plan, land.seed);
    let mut spots: Vec<(Vec2, i32)> = Vec::new();
    let gap = (plan.radius * 0.22).min(16.0);
    let toward_hearth = (plan.hearth - plan.stone).normalize_or(Vec2::NEG_X);
    let beside = plan.stone + (toward_hearth + toward_hearth.perp() * 0.7).normalize_or_zero() * (plan.stone_flat + 2.0);

    for i in 0..4000 {
        if spots.len() >= plan.creatures {
            break;
        }
        let p = if spots.is_empty() {
            beside + (somewhere(plan, seed, i, 940) / plan.radius) * (1.0 + i as f32 * 0.05)
        } else {
            somewhere(plan, seed, i, 940)
        };
        let apart = spots.iter().all(|&(s, _)| (s - p).length() > gap);
        let away = (p - plan.hearth).length() > 14.0 && (p - plan.stone).length() > plan.stone_flat + 1.0;
        if apart && away && keep.free(p, 0.0) || spots.is_empty() {
            if let Some(top) = flat(p) {
                spots.push((p, top));
            }
        }
    }
    keep.circles.extend(spots.iter().map(|&(p, _)| (p, 2.5)));
    spots
}

/// Turns a voxel offset by quarter turns around the upright line through the anchor.
fn turned(o: IVec3, quarter: i32) -> IVec3 {
    let mut o = o;
    for _ in 0..quarter {
        o = IVec3::new(-o.z - 1, o.y, o.x);
    }
    o
}

pub fn scatter(
    w: &mut VoxelGrid,
    land: &Land<'_>,
    heights: &Heights,
    packs: &PackSet,
    keep: &Keep,
) {
    let (plan, frame, seed): (&Plan, Frame, u64) = (land.plan, land.frame, land.seed);
    // What may only stand high up chooses first.
    // The climates belong to the round planet. Without them the island is the same as before
    // that pack existed, so old saves fit.
    let island = |d: &&ScatterDef| !d.prefab.starts_with("climates:");
    let mut defs: Vec<&ScatterDef> = packs.scatter.iter().filter(island).collect();
    defs.sort_by(|a, b| b.min_height.total_cmp(&a.min_height));

    let mut placed: Vec<Vec2> = Vec::new();
    for (number, def) in defs.iter().enumerate() {
        let Some(prefab) = packs.prefab(&def.prefab) else { continue };
        let (grid, anchor) = prefab.build();
        let voxels: Vec<(IVec3, Mat)> = grid.filled().map(|(v, m)| (v - anchor, m)).collect();
        let crown = voxels
            .iter()
            .map(|(o, _)| o.x.abs().max(o.z.abs()))
            .max()
            .unwrap_or(0) as f32
            * VOXEL_M;
        let base: Vec<IVec3> = voxels.iter().map(|v| v.0).filter(|o| o.y == 0).collect();
        let want = (def.per_hectare * plan.hectares() + 0.5) as usize;
        let salt = 1000 + 8 * number as u32;
        let mut count = 0;
        // High places are rare, so they are looked for longer.
        let tries = want as i32 * if def.min_height > 0.0 { 400 } else { 60 };
        for i in 0..tries {
            if count >= want {
                break;
            }
            let p = somewhere(plan, seed, i, salt);
            let column = frame.column(cell_of(p));
            let top = heights.get(column).top;
            let height = top as f32 * VOXEL_M;
            if height < def.min_height || height > def.max_height {
                continue;
            }
            let under = w.get(IVec3::new(column.x, top - 1, column.y));
            if !def.ground.contains(&under) || !w.get(IVec3::new(column.x, top, column.y)).is_air() {
                continue;
            }
            if spread(heights, column, 4) > 6
                || !keep.free(p, (crown * 0.7).min(2.0))
                || placed.iter().any(|&o| (o - p).length() < def.min_gap)
            {
                continue;
            }
            let quarter = (random(seed, i, salt + 2) * 4.0) as i32;
            // Stand on the lowest ground under the foot, so that nothing hovers.
            let ground = base
                .iter()
                .map(|&o| {
                    let o = turned(o, quarter);
                    heights.get(column + IVec2::new(o.x, o.z)).top
                })
                .min()
                .unwrap_or(top);
            for &(o, m) in &voxels {
                let o = turned(o, quarter);
                let at = IVec3::new(column.x + o.x, ground + o.y, column.y + o.z);
                if w.get(at).is_air() {
                    w.set(at, m);
                }
            }
            placed.push(middle_of(cell_of(p)));
            count += 1;
        }
    }
}
