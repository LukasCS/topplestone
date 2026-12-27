//! The six Topplestones of the planet. Each stands in another climate and has to be brought
//! down in another way (design chapter 11, "Full game"). All of it is plain voxels: nothing
//! here is a trick that only works once, and every other way that breaks enough stone works too.

use crate::Stone;
use crate::build::{Build, Tower};
use crate::climate::{Climate, Grounds};
use crate::noise::value3;
use glam::{IVec2, IVec3, Vec3};
use tp_core::{Mat, VOXEL_M};

/// What stands in the way of simply cutting the foot of a Topplestone.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum Way {
    /// Nothing: cut the foot, and it falls. The stone of the island.
    #[default]
    Plain,
    /// Four chains to its neighbours keep it from tipping. Break them, or cut the foot off on all
    /// sides.
    Chained,
    /// It stands on four legs and walks. Cut two legs on the same side.
    Walks,
    /// It rests on roots, high above the ground. Chop or burn them on one side.
    Roots,
    /// Ice lies around its foot and props it up. Melt or break the ice.
    Frozen,
    /// Its foot is at the bottom of the sea, and dry inside. Go in through the door above the
    /// water, or dive.
    Drowned,
    /// It hides in the chimney of a mountain, on a plate over a deep shaft. Break the four
    /// bridges, and it drops.
    Buried,
}

impl Way {
    pub fn of(climate: Climate) -> Way {
        match climate {
            Climate::Meadow => Way::Chained,
            Climate::Dunes => Way::Walks,
            Climate::Jungle => Way::Roots,
            Climate::Frost => Way::Frozen,
            Climate::Lagoon => Way::Drowned,
            Climate::Ashland => Way::Buried,
        }
    }
}

/// Voxels between the ground and the foot of the tower on its legs, and on its roots.
pub const LEGS: i32 = 24;
pub const ROOTS: i32 = 20;
/// Half the width of the chimney, the depth of its shaft and the height of its rim, in voxels.
pub const CHIMNEY: i32 = 24;

/// Numbers that depend on the size of the planet.
#[derive(Copy, Clone, Debug)]
pub struct Scale {
    /// Height of the tower in voxels.
    pub tower: i32,
    /// Depth of the sea around the drowned one.
    pub water: i32,
    /// Depth of the shaft under the buried one, and height of the rim of its mountain.
    pub shaft: i32,
    pub rim: i32,
    /// Width of the slope of that mountain.
    pub slope: i32,
}

impl Scale {
    /// `sky` is the height of the sky above the sea in voxels.
    pub fn of(sky: i32) -> Scale {
        if sky >= 160 {
            Scale { tower: 96, water: 44, shaft: 56, rim: 104, slope: 136 }
        } else {
            Scale { tower: 48, water: 20, shaft: 36, rim: 56, slope: 52 }
        }
    }

    /// The narrow door of the drowned tower: at a corner of its stairs, above the water.
    pub fn dry_door(&self) -> i32 {
        (self.water + 4 + 15) / 16 * 16
    }
}

/// Builds the stone of a climate. The frame of `b` has its middle on the level ground, and
/// layer 0 is the first free one. `c` is the middle of the tower.
pub fn build(b: &mut Build<'_>, g: &Grounds, way: Way, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let b_seed = b.seed;
    let full = Tower { height: scale.tower, door: 0, panes_below: 0 };
    // Each was built from the rock of its own country.
    let own = b.mats;
    (b.mats.old_stone, b.mats.dark_stone) = match way {
        Way::Walks => (g.pale_rock, g.red_rock),
        Way::Frozen => (own.stone, own.dark_stone),
        Way::Buried => (g.basalt, own.old_stone),
        _ => (own.old_stone, own.dark_stone),
    };
    let mut stone = match way {
        Way::Plain => b.stone(c, foot, full),
        Way::Chained => {
            let s = b.stone(c, foot, full);
            chains(b, c, foot, scale);
            s
        }
        Way::Walks => legs(b, c, foot, scale),
        Way::Roots => roots(b, g, c, foot, scale),
        Way::Frozen => frozen(b, g, c, foot, scale),
        Way::Drowned => drowned(b, c, foot, scale),
        Way::Buried => buried(b, g, c, foot, scale),
    };
    match way {
        Way::Roots => weather(b, c, &stone, |p, high| (value3(b_seed, p / 5.0, 2310) > 0.42 + high * 0.4).then_some(g.moss)),
        Way::Drowned => weather(b, c, &stone, |p, high| {
            (high < 0.5 && value3(b_seed, p / 4.0, 2311) > 0.5 + high * 0.5).then_some(g.moss)
        }),
        Way::Frozen => snow(b, g, c, &stone),
        _ => {}
    }
    b.mats = own;
    stone.way = way;
    stone
}

/// Changes the outer voxels of the four walls. `what` gets the place in voxels and the height
/// from 0 at the foot to 1 at the top.
fn weather(b: &mut Build<'_>, c: IVec2, s: &Stone, what: impl Fn(Vec3, f32) -> Option<Mat>) {
    let (lo, hi) = (s.min.y - b.frame.lift, s.max.y - b.frame.lift);
    for y in lo..hi {
        for i in -10..10 {
            for (x, z) in [(i, -10), (i, 9), (-10, i), (9, i)] {
                let (x, z) = (c.x + x, c.y + z);
                let high = (y - lo) as f32 / (hi - lo) as f32;
                if b.get(x, y, z) == b.mats.old_stone
                    && let Some(m) = what(Vec3::new(x as f32, y as f32, z as f32), high)
                {
                    b.set(x, y, z, m);
                }
            }
        }
    }
}

/// Snow on everything at the top that looks at the sky.
fn snow(b: &mut Build<'_>, g: &Grounds, c: IVec2, s: &Stone) {
    let top = s.max.y - b.frame.lift - 2;
    for x in c.x - 10..c.x + 10 {
        for z in c.y - 10..c.y + 10 {
            let on = (top - 5..top).rev().find(|&y| !b.get(x, y, z).is_air());
            if let Some(y) = on.filter(|&y| b.get(x, y, z) == b.mats.old_stone && b.get(x, y + 1, z).is_air()) {
                b.set(x, y + 1, z, g.snow);
            }
        }
    }
}

/// Puts cubes of `size` voxels along a line, so close that each one touches the next with a
/// whole side.
fn rope(b: &mut Build<'_>, from: Vec3, to: Vec3, sag: f32, size: i32, mat: impl Fn(i32) -> Mat) {
    let way = to - from;
    let n = (way.abs().max_element() * 1.5 + sag * 4.0).ceil().max(1.0) as i32;
    let mut last = None;
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let p = from + way * t - Vec3::Y * (sag * 4.0 * t * (1.0 - t));
        let v = (p + 0.5).floor().as_ivec3();
        if last != Some(v) {
            b.fill(v.to_array(), (v + size).to_array(), mat(i));
            last = Some(v);
        }
    }
}

/// Four old pillars around the tower, and an iron chain from each of them to a copper ring.
fn chains(b: &mut Build<'_>, c: IVec2, foot: i32, scale: &Scale) {
    let (old, dark, iron, copper) = (b.mats.old_stone, b.mats.dark_stone, b.mats.iron, b.mats.copper);
    let ring = foot + scale.tower * 5 / 8;
    for (lo, hi) in [
        ([c.x - 11, c.y - 11], [c.x + 11, c.y - 10]),
        ([c.x - 11, c.y + 10], [c.x + 11, c.y + 11]),
        ([c.x - 11, c.y - 10], [c.x - 10, c.y + 10]),
        ([c.x + 10, c.y - 10], [c.x + 11, c.y + 10]),
    ] {
        b.fill([lo[0], ring, lo[1]], [hi[0], ring + 3, hi[1]], copper);
    }
    let far = if scale.tower >= 96 { 30 } else { 25 };
    let tall = scale.tower * 5 / 8 - 12;
    for (sx, sz) in [(1, 1), (-1, 1), (-1, -1), (1, -1)] {
        // The pillar, 1.5 m wide, reaches 2 m into the hill.
        let p = IVec2::new(c.x + sx * far, c.y + sz * far);
        b.fill([p.x - 4, foot - 14, p.y - 4], [p.x + 4, foot + 3, p.y + 4], dark);
        b.fill([p.x - 3, foot + 3, p.y - 3], [p.x + 3, foot + tall, p.y + 3], old);
        b.fill([p.x - 4, foot + tall, p.y - 4], [p.x + 4, foot + tall + 3, p.y + 4], dark);
        let from = Vec3::new((c.x + sx * 11 - 1) as f32, (ring + 1) as f32, (c.y + sz * 11 - 1) as f32);
        let to = Vec3::new((p.x - 1) as f32, (foot + tall + 3) as f32, (p.y - 1) as f32);
        rope(b, from, to, 3.0, 2, |i| if i / 4 % 3 == 2 { copper } else { iron });
        // The hook on top of the pillar.
        b.fill([p.x - 1, foot + tall + 3, p.y - 1], [p.x + 1, foot + tall + 6, p.y + 1], iron);
    }
}

/// Four legs with knees under a heavy plate. The tower itself is a little lower, so that the
/// whole thing can be one body.
fn legs(b: &mut Build<'_>, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let (old, dark, iron) = (b.mats.old_stone, b.mats.dark_stone, b.mats.iron);
    let up = foot + LEGS;
    for (sx, sz) in [(1, 1), (-1, 1), (-1, -1), (1, -1)] {
        let p = IVec2::new(c.x + sx * 9, c.y + sz * 9);
        // The thigh stands a little wider than the shin, the knee is iron, the foot broad.
        b.fill([p.x - 3, foot + 13, p.y - 3], [p.x + 3, up, p.y + 3], old);
        b.fill([p.x - 4 + sx, foot + 10, p.y - 4 + sz], [p.x + 4 + sx, foot + 14, p.y + 4 + sz], dark);
        b.fill([p.x - 2 + sx, foot + 11, p.y - 5 + sz], [p.x + 2 + sx, foot + 13, p.y + 5 + sz], iron);
        b.fill([p.x - 3 + sx, foot + 3, p.y - 3 + sz], [p.x + 3 + sx, foot + 10, p.y + 3 + sz], old);
        b.fill([p.x - 4 + sx, foot, p.y - 4 + sz], [p.x + 4 + sx, foot + 3, p.y + 4 + sz], dark);
    }
    b.fill([c.x - 12, up, c.y - 12], [c.x + 12, up + 3, c.y + 12], dark);
    let height = if scale.tower >= 96 { 72 } else { 40 };
    let mut s = b.stone(c, up + 3, Tower { height, door: 0, panes_below: 0 });
    // The stone begins at its feet.
    s.min.y -= LEGS + 3;
    s
}

/// A plate of giant wood on eight roots that reach far out and into the ground.
fn roots(b: &mut Build<'_>, g: &Grounds, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let wood = g.root;
    let up = foot + if scale.tower >= 96 { ROOTS } else { 12 };
    b.fill([c.x - 10, up - 3, c.y - 10], [c.x + 10, up, c.y + 10], wood);
    let s = b.stone(c, up, Tower { height: scale.tower, door: 0, panes_below: 0 });
    // `stone` paves the ground under itself. Here that is the top of the plate.
    let high = (up - foot) as f32;
    let far = if scale.tower >= 96 { 27.0 } else { 20.0 };
    for (n, (sx, sz)) in [(1.0, 0.45), (0.45, 1.0), (-0.45, 1.0), (0.45, -1.0), (-0.45, -1.0), (1.0, -0.45)]
        .into_iter()
        .enumerate()
    {
        let long = far + (n as f32 * 1.7) % 4.0;
        let side = Vec3::new(sx, 0.0, sz);
        let at = |out: f32, y: f32| {
            Vec3::new(c.x as f32 - 1.5, foot as f32, c.y as f32 - 1.5) + side * out + Vec3::Y * y
        };
        // Out from under the plate, over a bend, then steeply into the ground.
        rope(b, at(6.0, high - 4.0), at(long * 0.62, high - 5.0), 0.0, 4, |_| wood);
        rope(b, at(long * 0.62, high - 5.0), at(long * 0.9, high * 0.42), 0.0, 4, |_| wood);
        rope(b, at(long * 0.9, high * 0.42), at(long, -9.0), 0.0, 4, |_| wood);
        // Moss hangs where the root bends.
        let v = at(long * 0.62, high - 1.0).floor().as_ivec3();
        b.fill(v.to_array(), (v + IVec3::new(4, 1, 4)).to_array(), g.leaves);
    }
    // The widest root is the way up to the door (-x): steps of one voxel.
    let up_h = up - foot;
    for i in 0..up_h + 8 {
        let (x, y) = (c.x - 11 - i, up - 1 - i);
        b.fill([x, y - 3, c.y - 3], [x + 1, y + 1, c.y + 3], wood);
        // Head room, or the way would be blocked by what grows there.
        b.fill([x, y + 1, c.y - 3], [x + 1, y + 11, c.y + 3], Mat::AIR);
    }
    s
}

/// Ice on the walls, ice in the door, and eight frozen falls that prop it up.
fn frozen(b: &mut Build<'_>, g: &Grounds, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let small = scale.tower < 96;
    let tower = Tower { height: if small { 48 } else { 84 }, door: 0, panes_below: 0 };
    let s = b.stone(c, foot, tower);
    let ice = g.ice;
    // The way in is frozen shut.
    for x in c.x - 9..c.x - 6 {
        for z in c.y - 3..c.y + 3 {
            for y in foot..foot + 9 {
                if b.get(x, y, z).is_air() {
                    b.set(x, y, z, ice);
                }
            }
        }
    }
    // Icicles of different length on all four walls, down to the ground.
    for i in -11..11 {
        let seed = b.seed;
        let tall = |n: i32| 7 + (tp_core::hash_u64(seed, 0, IVec3::new(i, n, 0), 2300) % 12) as i32;
        b.fill([c.x + i, foot, c.y - 11], [c.x + i + 1, foot + tall(0), c.y - 10], ice);
        b.fill([c.x + i, foot, c.y + 10], [c.x + i + 1, foot + tall(1), c.y + 11], ice);
        if (-10..10).contains(&i) {
            b.fill([c.x - 11, foot, c.y + i], [c.x - 10, foot + tall(2), c.y + i + 1], ice);
            b.fill([c.x + 10, foot, c.y + i], [c.x + 11, foot + tall(3), c.y + i + 1], ice);
        }
    }
    // Two frozen falls on each side.
    let (high, out) = if small { (24.0, 11.0) } else { (40.0, 15.0) };
    for (sx, sz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        for k in [-7.0, 5.0] {
            let at = |far: f32, y: f32| {
                let shift = if sx + sz > 0.0 { 0.0 } else { -3.0 };
                Vec3::new(
                    c.x as f32 + sx * far + if sx != 0.0 { shift } else { k },
                    foot as f32 + y,
                    c.y as f32 + sz * far + if sz != 0.0 { shift } else { k },
                )
            };
            rope(b, at(9.0, high), at(10.0 + out, -3.0), 0.0, 3, |_| ice);
            // Broken ice at the foot of the fall.
            let v = at(10.0 + out, 0.0).as_ivec3();
            b.fill([v.x - 1, foot - 1, v.z - 1], [v.x + 4, foot + 2, v.z + 4], ice);
        }
    }
    s
}

/// The foot lies `scale.water` below the sea. A jetty leads to the door above the water.
fn drowned(b: &mut Build<'_>, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let door = scale.dry_door();
    let s = b.stone(c, foot, Tower { height: scale.tower, door, panes_below: scale.water + 8 });
    let (log, planks) = (b.mats.oak_log, b.mats.planks);
    let y = foot + door;
    let (x1, z0) = (c.x - 10, c.y - 8);
    // The jetty: posts down to the floor of the sea, planks, and steps into the water.
    b.fill([x1 - 14, y - 1, z0], [x1, y, z0 + 8], planks);
    for (x, z) in [(x1 - 14, z0), (x1 - 14, z0 + 6), (x1 - 4, z0), (x1 - 4, z0 + 6)] {
        b.fill([x, foot - 2, z], [x + 2, y - 1, z + 2], log);
        b.fill([x, y, z], [x + 1, y + 4, z + 1], log);
    }
    b.set(x1 - 14, y + 4, z0, b.mats.lamp);
    for i in 0..(door - scale.water + 3) {
        let x = x1 - 15 - i;
        b.fill([x, y - 2 - i, z0 + 2], [x + 1, y - i, z0 + 6], planks);
    }
    s
}

/// Replaces a voxel of a wall. Where there is no wall, nothing would hold it.
fn into_wall(b: &mut Build<'_>, x: i32, y: i32, z: i32, m: Mat) {
    if !b.get(x, y, z).is_air() {
        b.set(x, y, z, m);
    }
}

/// The tower stands on a plate that four bridges hold over the shaft of a mountain. Layer
/// `foot` is the floor of the bridges; the shaft and the mountain are part of the ground.
fn buried(b: &mut Build<'_>, g: &Grounds, c: IVec2, foot: i32, scale: &Scale) -> Stone {
    let (dark, lamp) = (b.mats.dark_stone, b.mats.lamp);
    let r = CHIMNEY;
    b.fill([c.x - 12, foot - 5, c.y - 12], [c.x + 12, foot, c.y + 12], dark);
    for (lo, hi) in [
        ([c.x - r - 2, c.y - 4], [c.x - 12, c.y + 4]),
        ([c.x + 12, c.y - 4], [c.x + r + 2, c.y + 4]),
        ([c.x - 4, c.y - r - 2], [c.x + 4, c.y - 12]),
        ([c.x - 4, c.y + 12], [c.x + 4, c.y + r + 2]),
    ] {
        b.fill([lo[0], foot - 4, lo[1]], [hi[0], foot, hi[1]], dark);
    }
    let s = b.stone(c, foot, Tower { height: scale.tower, door: 0, panes_below: 0 });

    // The way in, on the side of the door: straight through the mountain.
    // It begins inside of the chimney, whose wall is not quite even.
    let far = c.x - r + 4;
    // A frame only reaches as far as the voxels beside its face. On the smallest planet that is
    // less than the way could need.
    let info = *b.w.info();
    let place = |x: i32, z: i32| info.canon(b.frame.voxel(x, foot, c.y + z)).map(|v| info.center(v));
    let joined = |x: i32| {
        let near = |z| place(x + 1, z).zip(place(x, z)).is_some_and(|(a, n)| a.distance(n) < 2.0 * VOXEL_M);
        [-6, 0, 5].into_iter().all(near)
    };
    let last = (c.x - r - scale.slope - 80..far).rev().take_while(|&x| joined(x)).last().unwrap_or(far);
    let sky = |x: i32, y: i32| (0..12).all(|k| b.get(x, y + k, c.y).is_air());
    // Behind the mountain it climbs until it comes out of the ground. If it would not come out
    // in time, it begins to climb inside of the mountain.
    let rise = |from: i32, x: i32| foot + (from - x).max(0) / 2;
    let comes_out = |from: i32| (last..c.x - r - 12).rev().any(|x| (0..4).all(|k| sky(x + k, rise(from, x + k))));
    let behind = c.x - r - scale.slope;
    let from = (behind..c.x - r - 8).step_by(8).find(|&f| comes_out(f)).unwrap_or(behind);
    let climb = |x: i32| rise(from, x);
    let (mut open, mut end) = (0, far);
    for x in (last..far).rev() {
        let y = climb(x);
        end = x;
        // It ends where three steps in a row lie under the open sky.
        let free = (0..12).all(|k| b.get(x, y + k, c.y).is_air());
        open = if free && x < c.x - r - 12 { open + 1 } else { 0 };
        if open > 3 {
            break;
        }
        for k in 0..12 {
            let half = 5 - (k - 8).max(0);
            b.fill([x, y + k, c.y - half], [x + 1, y + k + 1, c.y + half], Mat::AIR);
        }
        // The floor of the way, also where the mountain has a gap.
        // Two layers, so that each one touches the next where it climbs.
        if x < c.x - r - 1 && open < 2 {
            b.fill([x, y - 2, c.y - 5], [x + 1, y, c.y + 5], dark);
        }
        if (far - x) % 20 == 10 {
            into_wall(b, x, y + 7, c.y - 6, lamp);
        }
    }

    // Steps from the bottom of the shaft up to the way in, in the rock beside the shaft: nothing
    // stops the plate when it falls.
    let bottom = foot - scale.shaft;
    let z = c.y + 17;
    for i in 0..scale.shaft {
        let (x, y) = (c.x + 8 - i, bottom + i);
        if x < c.x - r - 2 || y > bottom {
            for k in 0..12 {
                b.fill([x, y + k, z], [x + 1, y + k + 1, z + 5], Mat::AIR);
            }
        }
        b.fill([x, (y - 3).max(bottom - 1), z], [x + 1, y, z + 5], g.basalt);
        if i % 16 == 8 {
            into_wall(b, x, y + 6, z + 5, lamp);
        }
    }
    // The last piece joins the way in.
    let x = c.x + 8 - scale.shaft;
    for k in 0..12 {
        b.fill([x - 5, foot + k, c.y - 4], [x + 1, foot + k + 1, z + 5], Mat::AIR);
    }
    b.fill([x - 5, foot - 1, c.y - 4], [x + 1, foot, z + 5], dark);

    // Where a way comes near the uneven ground outside, single voxels can be left in the air.
    let mut edge = Vec::new();
    for x in end - 2..far {
        let y = climb(x);
        edge.extend((-6..6).flat_map(|z| (-1..14).map(move |k| (x, y + k, c.y + z))));
    }
    for i in 0..scale.shaft {
        edge.extend((-1..6).flat_map(|k| (-1..14).map(move |y| (c.x + 8 - i, bottom + i + y, z + k))));
    }
    let edge: Vec<IVec3> = edge.into_iter().map(|(x, y, z)| b.frame.voxel(x, y, z)).collect();
    // And sand or water beside a new way would run into it.
    crate::caves::firm(b.w, &edge, b.mats.sand, b.mats.clay);
    crate::caves::crumbs(b.w, &edge);
    s
}
