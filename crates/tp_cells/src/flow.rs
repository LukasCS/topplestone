//! Grains, fresh water and sea.

use crate::{CellState, Class, level};
use glam::IVec3;
use std::collections::HashMap;
use tp_core::{Brick, Change, ChunkView, Down, Edits, Mat, MatTable, VoxelGrid, hash_u64};

/// How many voxels sideways fresh water can see a drop.
pub const SIGHT: i32 = 8;

const SALT_ORDER: u32 = 0xce11_0001;
const SALT_ROUGH: u32 = 0xce11_0002;

pub(crate) const FACES: [IVec3; 6] =
    [IVec3::NEG_X, IVec3::X, IVec3::NEG_Y, IVec3::Y, IVec3::NEG_Z, IVec3::Z];

/// The 27 places of a 3 x 3 x 3 box around a voxel. Number 13 is the voxel itself.
pub(crate) fn offset(i: i32) -> IVec3 {
    IVec3::new(i % 3 - 1, i / 9 - 1, i / 3 % 3 - 1)
}

/// The 26 neighbours of a voxel.
pub(crate) fn around() -> impl Iterator<Item = IVec3> {
    (0..27).filter(|&i| i != 13).map(offset)
}

/// The filled ones of the 26 neighbours: bit i is the neighbour at `offset(i)`.
fn filled_around(w: &VoxelGrid, v: IVec3) -> u32 {
    let (lo, hi) = (v - 1, v + 1);
    let (first, last): (IVec3, IVec3) = (lo >> 2, hi >> 2);
    let mut out = 0;
    for ly in first.y..=last.y {
        for lz in first.z..=last.z {
            for lx in first.x..=last.x {
                let leaf = IVec3::new(lx, ly, lz);
                let m = w.leaf_mask(leaf);
                if m == 0 {
                    continue;
                }
                let (from, to) = (lo.max(leaf << 2), hi.min((leaf << 2) + 3));
                for y in from.y..=to.y {
                    for z in from.z..=to.z {
                        let line = m >> (4 * (z & 3) + 16 * (y & 3)) & 15;
                        for x in from.x..=to.x {
                            let i = (x - lo.x) + 3 * (z - lo.z) + 9 * (y - lo.y);
                            out |= ((line >> (x & 3) & 1) as u32) << i;
                        }
                    }
                }
            }
        }
    }
    out & !(1 << 13)
}

/// Which voxels of a straight row are filled: bit 8 is `v` itself, bit 8 + k is k steps along
/// the axis (0 = x, 1 = y, 2 = z), bit 8 - k is k steps back. Outside the world counts as empty.
/// Gives the rows of two voxels that lie side by side, across the axis. Reads the fill masks of
/// 3 bricks, or of 6 if the voxels are in different bricks, instead of 34 voxels.
fn rows(w: &VoxelGrid, v: IVec3, beside: IVec3, axis: usize) -> [u32; 2] {
    // Where the row lies inside a brick: number of its first leaf, and its first bit there.
    // Leaves are numbered x + 2 z + 4 y, bits x + 4 z + 16 y.
    let place = |v: IVec3| {
        let (mut l, mut p): (IVec3, IVec3) = ((v >> 2) & 1, v & 3);
        (l[axis], p[axis]) = (0, 0);
        ((l.x + 2 * l.z + 4 * l.y) as usize, p.x + 4 * p.z + 16 * p.y)
    };
    let stride = [1, 4, 2][axis];
    let four = |m: u64, shift: i32| {
        let m = m >> shift;
        (match axis {
            0 => m & 15,
            1 => (m & 1) | (m >> 15 & 2) | (m >> 30 & 4) | (m >> 45 & 8),
            _ => (m & 1) | (m >> 3 & 2) | (m >> 6 & 4) | (m >> 9 & 8),
        }) as u32
    };
    let eight = |brick: &Brick, (leaf, shift): (usize, i32)| match brick {
        Brick::Uniform(Mat::AIR) => 0,
        Brick::Uniform(_) => 255,
        Brick::Dense(d) => {
            four(d.masks()[leaf], shift) | four(d.masks()[leaf + stride], shift) << 4
        }
    };
    let (place1, place2) = (place(v), place(beside));
    let (mut b1, mut b2): (IVec3, IVec3) = (v >> 3, beside >> 3);
    let one_brick = b1 == b2;
    let middle = b1[axis];
    let mut out = [0u32; 2];
    for i in 0..3 {
        b1[axis] = middle + i - 1;
        b2[axis] = b1[axis];
        if is_beside(w, b1) {
            // Over a seam of the planet, where bricks lie turned.
            let (brick, brick2) = (w.brick_copy(b1), w.brick_copy(b2));
            out[0] |= eight(&brick, place1) << (8 * i);
            out[1] |= eight(&brick2, place2) << (8 * i);
            continue;
        }
        let brick = w.brick_at(b1);
        let brick2 = if one_brick { brick } else { w.brick_at(b2) };
        out[0] |= eight(brick, place1) << (8 * i);
        out[1] |= eight(brick2, place2) << (8 * i);
    }
    out.map(|r| r >> (v[axis] & 7) & 0x1ffff)
}

/// Does this brick lie beside a face of the planet, so that it means a brick of another face?
fn is_beside(w: &VoxelGrid, brick: IVec3) -> bool {
    w.info().is_planet()
        && w.chunk_index(brick >> 2).is_some_and(|c| matches!(w.chunk(c), ChunkView::Alias { .. }))
}

/// The true address of a voxel. Everything that is remembered needs it: a place beside a face
/// of the planet has two names. `None` = outside.
#[inline]
pub(crate) fn canon(w: &VoxelGrid, v: IVec3) -> Option<IVec3> {
    if w.info().is_planet() { w.info().canon(v) } else { w.contains(v).then_some(v) }
}

/// Both halves of a row as seen from the middle: bit k - 1 is the voxel k steps away.
/// First the half against the axis, then the half along it.
fn halves(row: u32) -> [u32; 2] {
    [(row as u8).reverse_bits() as u32, row >> 9]
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Act {
    Stay,
    /// Change places with the voxel there.
    Go(IVec3),
    /// Fresh water joined the sea.
    Become(Mat),
}

/// Places, the way down and the sea level around one awake voxel.
struct Spot<'a> {
    w: &'a VoxelGrid,
    s: &'a [Class; 256],
    v: IVec3,
    d: Down,
    sea_level: i32,
    /// 64 random bits.
    luck: u64,
}

impl Spot<'_> {
    fn class(&self, v: IVec3) -> Class {
        self.s[self.w.get(v).0 as usize]
    }

    fn open(&self, v: IVec3) -> bool {
        self.class(v).lets_grains_in() && self.w.contains(v)
    }

    fn touches_sea(&self) -> bool {
        FACES.iter().any(|&f| self.class(self.v + f) == Class::Sea)
    }

    /// Straight down, else down a slope in random order, else sleep.
    fn grain(&self) -> Act {
        let down = self.d.step();
        if self.open(self.v + down) {
            return Act::Go(self.v + down);
        }
        let [a, b] = self.d.sides();
        let (first, turn) = ((self.luck & 3) as usize, if self.luck & 4 == 0 { 1 } else { 3 });
        let order = [0, 1, 2, 3].map(|i| (first + i * turn) & 3);
        let sides = [a, b, -a, -b];
        for i in order {
            let side = self.v + sides[i];
            if self.open(side + down) && self.open(side) {
                return Act::Go(side + down);
            }
        }
        // At half of all places a grain also rolls over the corner. So heaps get round and
        // a little rough, and are not perfect pyramids.
        if hash_u64(0, 0, self.v, SALT_ROUGH) & 1 == 0 {
            for i in order {
                let (p, q) = (self.v + sides[i], self.v + sides[(i + 1) & 3]);
                let corner = p + sides[(i + 1) & 3];
                if self.open(corner + down) && self.open(corner) && (self.open(p) || self.open(q)) {
                    return Act::Go(corner + down);
                }
            }
        }
        Act::Stay
    }

    /// Down, else toward the nearest drop in sight, else sleep.
    fn water(&self) -> Act {
        let (down, layer) = (self.d.step(), self.d.layer(self.v));
        let below = self.v + down;
        if layer < self.sea_level && self.touches_sea() {
            return Act::Become(Mat::SEA);
        }
        match self.class(below) {
            Class::Sea => return Act::Become(Mat::AIR),
            Class::Air if self.w.contains(below) => return Act::Go(below),
            Class::Air => return Act::Stay,
            _ => {}
        }
        let mut best = (SIGHT + 1, 0, IVec3::ZERO);
        for (i, side) in self.d.sides().into_iter().enumerate() {
            let axis = side.max_position();
            let [here, mut under] = rows(self.w, self.v, below, axis);
            if here & (0b101 << 7) == 0b101 << 7 {
                continue; // closed on both sides
            }
            if layer == self.sea_level {
                // The open sea is a drop too.
                for k in -SIGHT..=SIGHT {
                    if self.class(below + side * k) == Class::Sea {
                        under &= !(1 << (SIGHT + k));
                    }
                }
            }
            let place = self.v[axis];
            let room = [place, self.w.size_voxels()[axis] - 1 - place];
            let (here, under) = (halves(here), halves(under));
            for half in 0..2 {
                let free = (here[half].trailing_zeros() as i32).min(room[half]).min(SIGHT);
                let drops = !under[half] & ((1 << free) - 1);
                if drops != 0 {
                    let rank = self.luck >> (8 * (2 * i + half)) & 255;
                    let found = (drops.trailing_zeros() as i32 + 1, rank, side * (2 * half as i32 - 1));
                    if (found.0, found.1) < (best.0, best.1) {
                        best = found;
                    }
                }
            }
        }
        match best {
            (1, _, side) if self.w.get(below + side).is_air() => Act::Go(below + side),
            (k, _, side) if k <= SIGHT => Act::Go(self.v + side),
            _ => Act::Stay,
        }
    }
}

/// Does the same as `Edits::set`, but remembers which bricks are in the list already. With
/// 40,000 edits in a tick, looking them up in the sorted list each time costs too much.
struct Pen {
    noted: [u32; 256],
}

impl Pen {
    fn new() -> Pen {
        Pen { noted: [u32::MAX; 256] }
    }

    fn set(&mut self, w: &mut VoxelGrid, e: &mut Edits, at: IVec3, m: Mat) {
        let Some(at) = canon(w, at) else { return };
        let Some(brick) = w.brick_index(at >> 3) else { return };
        let old = w.set(at, m);
        if old != m {
            e.changes.push(Change { at, old, new: m });
            let noted = &mut self.noted[brick as usize & 255];
            if *noted != brick {
                *noted = brick;
                e.bricks.insert(brick);
            }
        }
    }
}

/// One tick for all awake voxels, at most `cap` of them.
pub(crate) fn run(w: &mut VoxelGrid, s: &mut CellState, cap: usize, tick: u64, seed: u64, e: &mut Edits) {
    let sea_level = w.info().sea_level;
    let mut list: Vec<(IVec3, Class, u64)> = Vec::with_capacity(s.active());
    let mut order: Vec<u64> = Vec::with_capacity(s.active());
    let mut pen = Pen::new();
    let classes = s.classes;
    s.awake.take(cap.min(1 << 24), |v| {
        let class = classes[w.get(v).0 as usize];
        if class.moves() || class == Class::Air {
            // Lower layers first: a falling column moves as one, and no voxel moves twice.
            // Inside a layer the order is new in each tick, so nothing drifts to one side.
            let layer = (w.down_at(v).layer(v) + 0x4000) as u64;
            let luck = hash_u64(seed, tick, v, SALT_ORDER);
            order.push(layer << 48 | luck >> 40 << 24 | list.len() as u64);
            list.push((v, class, luck));
        }
    });
    order.sort_unstable();
    let mut carried = Vec::new();
    for (v, class, luck) in order.into_iter().map(|key| list[key as usize & 0xff_ffff]) {
        let m = w.get(v);
        if classes[m.0 as usize] != class {
            continue; // somebody else moved in; `wake` will see that edit
        }
        let spot = Spot { w, s: &classes, v, d: w.down_at(v), sea_level, luck };
        let layer = spot.d.layer(v);
        let act = match class {
            Class::Grain => spot.grain(),
            Class::Liquid => spot.water(),
            _ if layer < sea_level && spot.touches_sea() => Act::Become(Mat::SEA),
            _ => Act::Stay,
        };
        match act {
            Act::Stay => {}
            Act::Become(new) => {
                pen.set(w, e, v, new);
            }
            Act::Go(to) => {
                let mut other = w.get(to);
                if classes[other.0 as usize] == Class::Sea && layer >= sea_level {
                    other = Mat::AIR; // the sea never rises
                }
                pen.set(w, e, to, m);
                pen.set(w, e, v, other);
                if s.fire.contains(v) {
                    carried.extend(canon(w, to).map(|to| (v, to)));
                }
            }
        }
    }
    s.fire.carry(w, &carried);
}

/// Wakes grains, water and sea next to changed voxels. Give it all edits of a tick, once.
pub fn wake(s: &mut CellState, w: &VoxelGrid, e: &Edits) {
    let mut fire_hit = false;
    // A tower that lands writes 25,000 voxels in one step, and hardly any of them lies beside
    // something that can move.
    let mut near = (e.changes.len() > 64).then(Movers::default);
    for c in &e.changes {
        fire_hit |= s.fire.contains(c.at);
        let calm = near.as_mut().is_some_and(|n| !n.near(s, w, c.at));
        wake_at(s, w, c.at, c.old, calm);
    }
    if fire_hit {
        s.fire.drop_changed(w);
    }
}

/// Remembers for a long list of changes which bricks hold something that can move.
#[derive(Default)]
struct Movers {
    bricks: HashMap<IVec3, bool>,
    /// The bricks of the last question and its answer. Changes come in rows.
    last: Option<(IVec3, IVec3, bool)>,
}

impl Movers {
    /// False if none of the 26 neighbours of the voxel can move.
    fn near(&mut self, s: &CellState, w: &VoxelGrid, at: IVec3) -> bool {
        let (lo, hi): (IVec3, IVec3) = ((at - 1) >> 3, (at + 1) >> 3);
        if let Some((l, h, any)) = self.last
            && (l, h) == (lo, hi)
        {
            return any;
        }
        let mut any = false;
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let b = IVec3::new(x, y, z);
                    let holds = |brick: &Brick| match brick {
                        Brick::Uniform(m) => s.class(*m).moves(),
                        Brick::Dense(d) => d.mats().iter().any(|&m| s.class(Mat(m)).moves()),
                    };
                    any |= *self.bricks.entry(b).or_insert_with(|| {
                        if is_beside(w, b) { holds(&w.brick_copy(b)) } else { holds(w.brick_at(b)) }
                    });
                }
            }
        }
        self.last = Some((lo, hi, any));
        any
    }
}

/// `calm` = none of the neighbours can move, so none has to be woken.
fn wake_at(s: &mut CellState, w: &VoxelGrid, at: IVec3, old: Mat, calm: bool) {
    if !w.contains(at) {
        return;
    }
    let (now, old) = (s.class(w.get(at)), s.class(old));
    let (d, sea_level) = (w.down_at(at), w.info().sea_level);
    let (down, layer) = (d.step(), d.layer(at));
    if now.moves() {
        s.awake.insert(w, at);
    }

    let is_solid = |c| matches!(c, Class::Solid | Class::Unknown);
    if calm {
        // Nothing to wake.
    } else if is_solid(now) || is_solid(old) {
        wake_around(s, w, at, |o, _| o != IVec3::ZERO);
    } else if old == Class::Grain && now.lets_grains_in() {
        // Only grains beside and above can use the new gap.
        wake_around(s, w, at, |o, class| class == Class::Grain && o.dot(down) <= 0);
    }

    if now == Class::Sea {
        for n in FACES.map(|f| at + f) {
            let class = s.class(w.get(n));
            if class == Class::Liquid || (class == Class::Air && w.down_at(n).layer(n) < sea_level) {
                s.awake.insert(w, n);
            }
        }
    } else if now == Class::Air && layer < sea_level {
        if FACES.iter().any(|&f| s.class(w.get(at + f)) == Class::Sea) {
            s.awake.insert(w, at);
        }
    }

    if now == Class::Liquid {
        s.ponds.add(w, at);
        // Falling water is awake anyway. Its place counts when it has arrived.
        if s.class(w.get(at + down)) != Class::Air {
            level::mark(s, w, at);
        }
    } else if now != old && now != Class::Grain && s.ponds.near(w, &s.classes, at) {
        level::mark(s, w, at);
        if now == Class::Air {
            wake_water_in_sight(s, w, at, d);
        }
    }
}

/// Wakes the movable ones of the 26 neighbours for which `want(offset, class)` is true.
fn wake_around(s: &mut CellState, w: &VoxelGrid, at: IVec3, want: impl Fn(IVec3, Class) -> bool) {
    let mut left = filled_around(w, at);
    while left != 0 {
        let o = offset(left.trailing_zeros() as i32);
        left &= left - 1;
        let class = s.class(w.get(at + o));
        if class.moves() && want(o, class) {
            s.awake.insert(w, at + o);
        }
    }
}

/// A new gap: water beside it may see a drop through it, water above may see a drop in it.
fn wake_water_in_sight(s: &mut CellState, w: &VoxelGrid, at: IVec3, d: Down) {
    let above = at - d.step();
    let class_above = s.class(w.get(above));
    if class_above == Class::Liquid {
        s.awake.insert(w, above);
    }
    for side in d.sides() {
        let rows = rows(w, at, above, side.max_position());
        for (from, row) in [at, above].into_iter().zip(rows) {
            if from == above && class_above != Class::Air {
                continue;
            }
            for (half, sign) in halves(row).into_iter().zip([-1, 1]) {
                if half != 0 {
                    let n = from + side * sign * (half.trailing_zeros() as i32 + 1);
                    if s.class(w.get(n)) == Class::Liquid {
                        s.awake.insert(w, n);
                    }
                }
            }
        }
    }
}

/// Wakes everything in these bricks that could move. Use it after loading a saved world, with
/// the numbers of the saved bricks: sand and water that were on their way then go on.
/// What cannot move falls asleep again in the next tick.
pub fn wake_bricks(
    s: &mut CellState,
    w: &VoxelGrid,
    t: &MatTable,
    bricks: impl IntoIterator<Item = u32>,
) {
    s.learn(t);
    s.ponds.clear();
    let sea_level = w.info().sea_level;
    for b in bricks.into_iter().filter(|&b| b < w.brick_count()) {
        let brick = w.brick(b);
        for (i, &m) in brick.to_mats().iter().enumerate() {
            let i = i as i32;
            let v = w.brick_pos(b) * tp_core::BRICK_V + IVec3::new(i & 7, i >> 6, i >> 3 & 7);
            let class = s.class(Mat(m));
            let shore = class == Class::Air
                && w.down_at(v).layer(v) < sea_level
                && FACES.iter().any(|&f| s.class(w.get(v + f)) == Class::Sea);
            if class.moves() || shore {
                s.awake.insert(w, v);
            }
            if class == Class::Air && level::is_surface(s, w, v) {
                s.surfaces.insert(w, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(edge: i32) -> VoxelGrid {
        VoxelGrid::for_voxels(IVec3::splat(edge))
    }

    #[test]
    fn row_equals_slow_check() {
        let mut g = grid(40);
        for i in 0..40 * 40 * 40 {
            let v = IVec3::new(i % 40, i / 1600, i / 40 % 40);
            if hash_u64(1, 0, v, 0) & 3 == 0 {
                g.set(v, Mat(1));
            }
        }
        for n in 0..3000 {
            let r = hash_u64(2, n, IVec3::ZERO, 0);
            let v = IVec3::new((r % 44) as i32 - 2, (r >> 8) as i32 % 40, (r >> 40) as i32 % 40);
            for axis in 0..3 {
                let mut slow = 0;
                for k in -8..=8 {
                    let mut p = v;
                    p[axis] += k;
                    slow |= (!g.get(p).is_air() as u32) << (k + 8);
                }
                let beside = v + FACES[(2 * axis + 2) % 6];
                assert_eq!(rows(&g, v, beside, axis)[0], slow, "at {v} axis {axis}");
                assert_eq!(rows(&g, beside, v, axis)[1], slow, "at {v} axis {axis}");
            }
            let slow = (0..27).filter(|&i| i != 13 && !g.get(v + offset(i)).is_air());
            assert_eq!(filled_around(&g, v), slow.fold(0, |m, i| m | 1 << i), "around {v}");
        }
    }

    /// The rules must work for all six directions, because the world may become a planet.
    #[test]
    fn all_six_directions() {
        let classes = {
            let t = MatTable::new();
            std::array::from_fn(|i| Class::of(t.kind(Mat(i as u8))))
        };
        for d in Down::ALL {
            let (down, [a, b]) = (d.step(), d.sides());
            let mid = IVec3::splat(20);
            let mut g = grid(40);
            // A floor of 19 x 19 with one hole 5 steps along `a`.
            for x in -9..=9 {
                for z in -9..=9 {
                    g.set(mid + down + a * x + b * z, Mat::BEDROCK);
                }
            }
            let look = |g: &VoxelGrid, v, sea_level, class: Class| {
                let spot = Spot { w: g, s: &classes, v, d, sea_level, luck: 77 };
                if class == Class::Grain { spot.grain() } else { spot.water() }
            };
            let dry = i32::MIN;
            g.set(mid + down + a * 5, Mat::AIR);
            assert_eq!(look(&g, mid, dry, Class::Liquid), Act::Go(mid + a), "{d:?}");
            assert_eq!(look(&g, mid + a * 4, dry, Class::Liquid), Act::Go(mid + a * 5 + down));
            assert_eq!(look(&g, mid + a * 5, dry, Class::Liquid), Act::Go(mid + a * 5 + down));
            assert_eq!(look(&g, mid, dry, Class::Grain), Act::Stay);
            assert_eq!(look(&g, mid + a * 4, dry, Class::Grain), Act::Go(mid + a * 5 + down));
            // A wall in the way: no sight, no move.
            g.set(mid + a * 2, Mat::BEDROCK);
            assert_eq!(look(&g, mid, dry, Class::Liquid), Act::Stay);
            // Beside the sea and on top of the sea.
            let level = d.layer(mid);
            g.set(mid + down + b, Mat::SEA);
            assert_eq!(look(&g, mid + b, level, Class::Liquid), Act::Become(Mat::AIR));
            assert_eq!(look(&g, mid, level, Class::Liquid), Act::Go(mid + b));
            g.set(mid + b, Mat::SEA);
            assert_eq!(look(&g, mid, level + 1, Class::Liquid), Act::Become(Mat::SEA));
        }
    }
}
