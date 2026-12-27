//! The made things: Topplestone, Hearth and bell, hut, sluice gate and lever, cave,
//! iron. All are plain voxels, so all of them break. Coordinates are plan cells (x, z) and
//! world layers (y).
//!
//! Each structure is built so that no part hangs further than its material reaches, to
//! avoid surprises after the first edit nearby.

use crate::noise::value;
use crate::plan::{Frame, Plan, cell_of};
use crate::terrain::{BANK, GATE_HALF, Land, Mats, POND_DEPTH};
use crate::Stone;
use glam::{IVec2, IVec3, Vec2};
use tp_core::{Fixture, FixtureKind, Mat, VOXEL_M, VoxelGrid, hash01};

pub struct Build<'a> {
    pub w: &'a mut VoxelGrid,
    pub mats: Mats,
    pub frame: Frame,
    pub plan: &'a Plan,
    pub seed: u64,
}

/// What differs between the towers. Numbers are voxels above the foot.
#[derive(Copy, Clone, Debug)]
pub struct Tower {
    pub height: i32,
    /// 0 = a wide way in on the ground (or none at all: -1). A multiple of 16 = a narrow door
    /// high up, at a corner of the stairs.
    pub door: i32,
    /// Windows below this height are closed with glass.
    pub panes_below: i32,
}

impl Tower {
    /// The first one, 24 m high.
    pub const FIRST: Tower = Tower { height: 96, door: 0, panes_below: 0 };
}

impl Build<'_> {
    pub fn set(&mut self, x: i32, y: i32, z: i32, m: Mat) {
        let at = self.frame.voxel(x, y, z);
        self.w.set(at, m);
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> Mat {
        self.w.get(self.frame.voxel(x, y, z))
    }

    pub fn fill(&mut self, lo: [i32; 3], hi: [i32; 3], m: Mat) {
        self.frame.fill(self.w, IVec3::from_array(lo), IVec3::from_array(hi), m);
    }

    /// A fixture from plan cells; its shut voxels are written into the world.
    fn fixture(
        &mut self,
        kind: FixtureKind,
        shut: &[(IVec3, Mat)],
        open: &[(IVec3, Mat)],
        links: Vec<u32>,
        gives: Vec<String>,
    ) -> Fixture {
        let to_world = |cells: &[(IVec3, Mat)]| -> Vec<(IVec3, Mat)> {
            cells.iter().map(|&(v, m)| (self.frame.voxel(v.x, v.y, v.z), m)).collect()
        };
        let (shut_cells, open_cells) = (to_world(shut), to_world(open));
        for &(at, m) in &shut_cells {
            self.w.set(at, m);
        }
        Fixture { kind, open: false, shut_cells, open_cells, links, gives }
    }

    /// A chest 1 m wide, 0.75 m deep. `back` is the z step from its front to its hinge.
    /// Open, the lid stands up along the back.
    pub fn chest(&mut self, x: i32, y: i32, z: i32, back: i32, gives: Vec<String>) -> Fixture {
        let (planks, copper) = (self.mats.planks, self.mats.copper);
        let front = z;
        let hinge = z + 2 * back;
        let mut base = Vec::new();
        for dx in 0..4 {
            for dz in 0..3 {
                for dy in 0..2 {
                    let corner = (dx == 0 || dx == 3) && dz == 0;
                    let m = if corner { copper } else { planks };
                    base.push((IVec3::new(x + dx, y + dy, front + dz * back), m));
                }
            }
        }
        let mut shut = base.clone();
        let mut open = base;
        for dx in 0..4 {
            for dz in 0..3 {
                let m = if dz == 0 && (dx == 1 || dx == 2) { copper } else { planks };
                shut.push((IVec3::new(x + dx, y + 2, front + dz * back), m));
            }
            for dy in 0..3 {
                open.push((IVec3::new(x + dx, y + 2 + dy, hinge), planks));
            }
        }
        self.fixture(FixtureKind::Chest, &shut, &open, vec![], gives)
    }

    // ---- the Topplestone ----

    /// 5 x 5 m, 24 m of wall, hollow, stairs inside, the Heart on a plinth on top. `c` is its
    /// middle in plan cells.
    pub fn stone(&mut self, c: IVec2, foot: i32, tower: Tower) -> Stone {
        let (x0, z0) = (c.x - 10, c.y - 10);
        let (old, dark) = (self.mats.old_stone, self.mats.dark_stone);
        let top = foot + tower.height;

        // A paved floor in the ground, then the walls.
        self.fill([x0, foot - 1, z0], [x0 + 20, foot, z0 + 20], old);
        self.fill([x0, foot, z0], [x0 + 20, top, z0 + 20], old);
        for band in [30, 62].into_iter().filter(|b| b + 10 < tower.height) {
            self.fill([x0, foot + band, z0], [x0 + 20, foot + band + 2, z0 + 20], dark);
        }
        self.fill([x0 + 4, foot, z0 + 4], [x0 + 16, top, z0 + 16], Mat::AIR);

        // The way in faces the Hearth (-x), with a rounded top.
        if tower.door == 0 {
            self.fill([x0, foot, c.y - 3], [x0 + 4, foot + 8, c.y + 3], Mat::AIR);
            self.fill([x0, foot + 8, c.y - 2], [x0 + 4, foot + 9, c.y + 2], Mat::AIR);
        }

        // Narrow windows, the same on two opposite sides so that the tower stands true.
        for (level, along_x) in [(20, false), (36, true), (52, false), (70, true), (82, false)] {
            if level + 14 > tower.height {
                break;
            }
            let (lo, hi) = (foot + level, foot + level + 6);
            let pane = level < tower.panes_below;
            for side in [0, 16] {
                if along_x {
                    self.fill([c.x - 1, lo, z0 + side], [c.x + 1, hi, z0 + side + 4], Mat::AIR);
                } else {
                    self.fill([x0 + side, lo, c.y - 1], [x0 + side + 4, hi, c.y + 1], Mat::AIR);
                }
                if pane {
                    // Glass at the outer side of the wall, so that no dry pocket lies in the sea.
                    let out = if side == 0 { 0 } else { 3 };
                    let (a, b) = if along_x {
                        ([c.x - 1, lo, z0 + side + out], [c.x + 1, hi, z0 + side + out + 1])
                    } else {
                        ([x0 + side + out, lo, c.y - 1], [x0 + side + out + 1, hi, c.y + 1])
                    };
                    self.fill(a, b, self.mats.glass);
                }
            }
        }

        // Battlements.
        for i in (0..20).filter(|i| (i / 4) % 2 == 0) {
            let (lo, hi) = (top, top + 4);
            self.fill([x0 + i, lo, z0], [x0 + i + 1, hi, z0 + 4], old);
            self.fill([x0 + i, lo, z0 + 16], [x0 + i + 1, hi, z0 + 20], old);
            self.fill([x0, lo, z0 + i], [x0 + 4, hi, z0 + i + 1], old);
            self.fill([x0 + 16, lo, z0 + i], [x0 + 20, hi, z0 + i + 1], old);
        }

        // The roof floor, then stairs that wind up to it and cut their own way through.
        self.fill([x0 + 4, top - 2, z0 + 4], [x0 + 16, top, z0 + 16], old);
        self.stairs(x0 + 4, z0 + 4, foot, top);
        if tower.door > 0 {
            let y = foot + tower.door;
            self.fill([x0, y, z0 + 4], [x0 + 4, y + 9, z0 + 8], Mat::AIR);
        }

        // The plinth in the middle of the roof, above the battlements, and the Heart.
        self.fill([x0 + 8, top, z0 + 8], [x0 + 12, top + 4, z0 + 12], old);
        self.fill([x0 + 9, top + 4, z0 + 9], [x0 + 11, top + 6, z0 + 11], Mat::HEART);

        let a = self.frame.voxel(x0, foot, z0);
        let b = self.frame.voxel(x0 + 19, top + 5, z0 + 19);
        let h0 = self.frame.voxel(x0 + 9, top + 4, z0 + 9);
        let h1 = self.frame.voxel(x0 + 10, top + 5, z0 + 10);
        Stone { min: a.min(b), max: a.max(b) + 1, heart: h0.min(h1), way: crate::Way::Plain }
    }

    /// The inside is 3 x 3 m: eight 1 m places around an empty middle. Four flat corners and
    /// four flights that rise 1 m each, so one turn climbs 4 m.
    fn stairs(&mut self, x: i32, z: i32, foot: i32, top: i32) {
        // Places (in metres), in walking order, with the direction of travel of each flight.
        const WAY: [(i32, i32, i32, i32); 8] = [
            (1, 0, 1, 0),
            (2, 0, 0, 0),
            (2, 1, 0, 1),
            (2, 2, 0, 0),
            (1, 2, -1, 0),
            (0, 2, 0, 0),
            (0, 1, 0, -1),
            (0, 0, 0, 0),
        ];
        let old = self.mats.old_stone;
        let rise = top - foot;
        let mut height = 0;
        for i in 0.. {
            if height >= rise {
                break;
            }
            let (px, pz, dx, dz) = WAY[i % 8];
            let flight = dx != 0 || dz != 0;
            for step in 0..4 {
                let h = if flight { height + step + 1 } else { height };
                for side in 0..4 {
                    // The voxel row of this step, counted in the direction of travel.
                    let (sx, sz) = match (dx, dz) {
                        (1, _) => (step, side),
                        (-1, _) => (3 - step, side),
                        (_, 1) => (side, step),
                        (_, -1) => (side, 3 - step),
                        _ => (step, side),
                    };
                    let (vx, vz) = (x + px * 4 + sx, z + pz * 4 + sz);
                    let y = foot + h;
                    // Head room, also through the roof floor. On a slope a walker stands on
                    // the highest step under its feet, so this is more than its height.
                    self.fill([vx, y, vz], [vx + 1, (y + 12).min(top), vz + 1], Mat::AIR);
                    self.fill([vx, (y - 2).max(foot), vz], [vx + 1, y, vz + 1], old);
                }
            }
            if flight {
                height += 4;
            } else if foot + height + 6 < top - 2 {
                // A lamp in the wall at every corner, or the stairs would be dark.
                let wall = if px == 0 { -1 } else { 4 };
                self.set(x + px * 4 + wall, foot + height + 6, z + pz * 4 + 1, self.mats.lamp);
            }
        }
    }

    /// Blocks that once fell from the builders' work, half sunk into the hill.
    /// `top` is the first free layer of a plan cell.
    pub fn fallen_blocks(&mut self, top: &dyn Fn(IVec2) -> i32) {
        let c = cell_of(self.plan.stone);
        let far = (self.plan.stone_flat / VOXEL_M) as i32;
        for (i, (dx, dz)) in [(-5, 4), (3, 6), (6, -3), (-2, -6), (-6, -1)].into_iter().enumerate() {
            let (x, z) = (c.x + dx * far / 6, c.y + dz * far / 6);
            // Not inside the tower, also on the smallest hill.
            if (x - c.x).abs() < 13 && (z - c.y).abs() < 13 {
                continue;
            }
            let top = top(IVec2::new(x, z));
            let sunk = 1 + i as i32 % 3;
            self.fill([x, top - sunk, z], [x + 4, top - sunk + 4, z + 4], self.mats.old_stone);
        }
    }

    // ---- the Hearth ----

    /// A paved ring of 10 m radius with standing stones. Returns the middle of the bell.
    pub fn hearth(&mut self, floor: i32) -> IVec3 {
        let c = cell_of(self.plan.hearth);
        let (old, dark, brick) = (self.mats.old_stone, self.mats.dark_stone, self.mats.brick);
        for dz in -42..42 {
            for dx in -42..42 {
                let r = Vec2::new(dx as f32 + 0.5, dz as f32 + 0.5).length();
                let check = ((dx >> 2) + (dz >> 2)) & 1 == 0;
                let m = if (36.0..=41.0).contains(&r) {
                    if check { old } else { dark }
                } else if r <= 7.0 {
                    if r > 4.5 { old } else { brick }
                } else {
                    continue;
                };
                self.set(c.x + dx, floor - 1, c.y + dz, m);
            }
        }
        // Standing stones, open toward the Topplestone (+x).
        for (dx, dz) in [(0, 44), (31, 31), (-31, 31), (-44, 0), (-31, -31), (0, -44), (31, -31)] {
            let (x, z) = (c.x + dx, c.y + dz);
            self.fill([x - 1, floor, z - 1], [x + 1, floor + 5, z + 1], dark);
            self.set(x - 1, floor + 5, z - 1, dark);
            self.set(x, floor + 5, z, dark);
        }
        self.bell(IVec3::new(c.x + 20, floor, c.y + 26))
    }

    /// A copper bell that hangs between two stone posts. Returns its middle in plan cells.
    fn bell(&mut self, at: IVec3) -> IVec3 {
        let (x, f, z) = (at.x, at.y, at.z);
        let (old, beam, copper) = (self.mats.old_stone, self.mats.oak_log, self.mats.copper);
        for post in [z - 7, z + 5] {
            self.fill([x - 1, f, post], [x + 1, f + 13, post + 2], old);
        }
        self.fill([x - 1, f + 13, z - 7], [x + 1, f + 15, z + 7], beam);
        // Rim, mouth, body, crown and the strap it hangs from.
        self.fill([x - 3, f + 5, z - 3], [x + 3, f + 7, z + 3], copper);
        self.fill([x - 2, f + 5, z - 2], [x + 2, f + 6, z + 2], Mat::AIR);
        self.fill([x - 1, f + 6, z - 1], [x + 1, f + 7, z + 1], Mat::AIR);
        self.fill([x - 2, f + 7, z - 2], [x + 2, f + 10, z + 2], copper);
        self.fill([x - 1, f + 7, z - 1], [x + 1, f + 8, z + 1], Mat::AIR);
        self.fill([x - 1, f + 10, z - 1], [x + 1, f + 13, z + 1], copper);
        IVec3::new(x, f + 7, z)
    }

    // ---- the hut ----

    /// A ruined hut of planks and thatch, 6 x 5 m, with a door and a chest. Returns both.
    pub fn hut(&mut self, c: IVec2, floor: i32, gives: Vec<String>) -> [Fixture; 2] {
        let (x0, x1, z0, z1) = (c.x - 12, c.x + 11, c.y - 10, c.y + 9);
        let f = floor;
        let (planks, log, thatch) = (self.mats.planks, self.mats.oak_log, self.mats.thatch);
        let glass = self.mats.glass;

        self.fill([x0, f - 1, z0], [x1 + 1, f, z1 + 1], planks);
        // Walls 2.5 m high. East of x = broken the wall is a ruin.
        let broken = c.x + 4;
        for x in x0..=x1 {
            for z in [z0, z1] {
                let h = self.wall_height(x, z, broken);
                self.fill([x, f, z], [x + 1, f + h, z + 1], planks);
            }
        }
        for z in z0..=z1 {
            self.fill([x0, f, z], [x0 + 1, f + 10, z + 1], planks);
            let h = self.wall_height(x1, z, broken);
            self.fill([x1, f, z], [x1 + 1, f + h, z + 1], planks);
        }
        for (x, z, h) in [(x0, z0, 11), (x0, z1 - 1, 11), (x1 - 1, z0, 7), (x1 - 1, z1 - 1, 5)] {
            self.fill([x, f, z], [x + 2, f + h, z + 2], log);
        }

        // A window with glass, and one that lost its pane.
        self.fill([c.x + 1, f + 4, z1], [c.x + 5, f + 7, z1 + 1], glass);
        self.fill([x0, f + 4, c.y - 2], [x0 + 1, f + 7, c.y + 2], glass);
        self.fill([c.x - 4, f + 4, z0], [c.x, f + 7, z0 + 1], Mat::AIR);

        // The thatched roof over the sound half, on two gables and a ridge beam.
        for k in 0..10 {
            for z in [z1 + 1 - k, z0 - 1 + k] {
                let (lo, hi) = (f + 9 + k, f + 11 + k);
                for x in [x0, broken] {
                    if k >= 2 {
                        self.fill([x, f + 10, z], [x + 1, lo, z + 1], planks);
                    }
                }
                self.fill([x0 - 2, lo, z], [broken + 2, hi, z + 1], thatch);
            }
        }
        self.fill([x0, f + 17, c.y - 1], [broken + 1, f + 18, c.y + 1], log);
        // Holes, so that it reads as a ruin.
        for x in broken - 2..broken + 2 {
            let torn = 1 + (hash01(self.seed, 0, IVec3::new(x, 0, 0), 910) * 5.0) as i32;
            for k in 0..torn {
                let z = z1 + 1 - k;
                self.fill([x, f + 10 + k, z], [x + 1, f + 11 + k, z + 1], Mat::AIR);
            }
        }
        // A lamp that is still burning.
        self.set(c.x - 2, f + 8, z0, self.mats.lamp);

        // The door faces the Hearth (+z) and swings inward.
        let hinge = IVec3::new(c.x - 7, f, z1);
        self.fill([hinge.x, f, z1], [hinge.x + 4, f + 8, z1 + 1], Mat::AIR);
        let panel = |step: IVec3| -> Vec<(IVec3, Mat)> {
            (0..32).map(|i| (hinge + step * (i % 4) + IVec3::Y * (i / 4), log)).collect()
        };
        let door = self.fixture(FixtureKind::Door, &panel(IVec3::X), &panel(IVec3::NEG_Z), vec![], vec![]);
        let chest = self.chest(x0 + 2, f, z0 + 3, -1, gives);
        [door, chest]
    }


    fn wall_height(&self, x: i32, z: i32, broken: i32) -> i32 {
        if x <= broken + 1 {
            10
        } else {
            let part = IVec3::new(x >> 1, 0, z >> 2);
            3 + (hash01(self.seed, 0, part, 911) * 6.0) as i32
        }
    }

    // ---- the pond ----

    /// The sluice gate in the pond bank and the lever that lifts it.
    pub fn sluice(&mut self, land: &Land<'_>, gate_number: u32) -> [Fixture; 2] {
        let pond = land.pond;
        let (p, r) = (pond.middle, pond.radius);
        let floor = pond.level - POND_DEPTH;
        let (planks, log, iron) = (self.mats.planks, self.mats.oak_log, self.mats.iron);
        let outer = p.x - r - 2;

        // Posts and a beam that the lifted gate hangs between.
        for z in [p.y - GATE_HALF - 2, p.y + GATE_HALF] {
            self.fill([outer, floor, z], [outer + 2, pond.level + 13, z + 2], log);
        }
        let (a, b) = (p.y - GATE_HALF - 2, p.y + GATE_HALF + 2);
        self.fill([outer, pond.level + 11, a], [outer + 2, pond.level + 13, b], log);

        // The gate closes every opening of the bank that touches the water.
        let mut shut = Vec::new();
        let mut open = Vec::new();
        for z in p.y - GATE_HALF..p.y + GATE_HALF {
            for x in outer..p.x {
                if !pond.notch(IVec2::new(x, z)) {
                    continue;
                }
                for y in floor..pond.level + 2 {
                    shut.push((IVec3::new(x, y, z), planks));
                    open.push((IVec3::new(x, y + 9, z), planks));
                }
            }
        }
        let gate = self.fixture(FixtureKind::Door, &shut, &open, vec![], vec![]);

        // The lever stands on the bank, 2 m beside the gate.
        let dz = GATE_HALF + 4;
        let reach = (r + BANK / 2) as f32;
        let dx = (reach * reach - (dz as f32 + 1.0) * (dz as f32 + 1.0)).max(0.0).sqrt() as i32;
        let (x, y, z) = (p.x - dx, pond.level + 2, p.y + dz);
        self.fill([x, y, z], [x + 2, y + 1, z + 2], self.mats.stone);
        let red = self.mats.wool_red;
        let foot = |dx: i32, dy: i32| IVec3::new(x + dx, y + 1 + dy, z);
        let up = [(foot(0, 0), iron), (foot(0, 1), iron), (foot(0, 2), iron), (foot(0, 3), iron), (foot(0, 4), red)];
        let down = [(foot(0, 0), iron), (foot(0, 1), iron), (foot(-1, 1), iron), (foot(-1, 2), iron), (foot(-2, 2), red)];
        let lever = self.fixture(FixtureKind::Lever, &up, &down, vec![gate_number], vec![]);
        [gate, lever]
    }

    // ---- the cave ----

    /// A way into the crag and a room with a chest. Above the ceiling lies a pocket of sand
    /// on a thin skin of clay: break it and the sand comes down. Returns the chest and the
    /// layer of the room floor.
    pub fn cave(&mut self, land: &Land<'_>, gives: Vec<String>) -> (Fixture, i32) {
        let plan = self.plan;
        let c = cell_of(plan.cave);
        let floor = (land.cave_floor_m() / VOXEL_M).round() as i32;
        let height = plan.cave_height;
        let rx = plan.cave_radius / VOXEL_M;
        let rz = rx * 0.85;

        // The room: an uneven oval that draws in toward the ceiling.
        for z in c.y - rz as i32 - 3..=c.y + rz as i32 + 3 {
            for x in c.x - rx as i32 - 3..=c.x + rx as i32 + 3 {
                let d = Vec2::new((x - c.x) as f32 / rx, (z - c.y) as f32 / rz);
                let rough = (value(self.seed, Vec2::new(x as f32, z as f32) / 6.0, 920) - 0.5) * 0.3;
                for k in 0..height {
                    let shrink = (k as f32 - height as f32 * 0.55).max(0.0) / height as f32;
                    let edge = 1.0 - shrink + rough;
                    if d.length_squared() <= edge * edge {
                        self.set(x, floor + k, z, Mat::AIR);
                    }
                }
            }
        }
        // The way in, 3 m wide and high, arched.
        let mouth = cell_of(land.cave_mouth());
        for z in mouth.y - 3..=c.y {
            for k in 0..12 {
                let half = 6 - (k - 8).max(0);
                self.fill([c.x - half, floor + k, z], [c.x + half, floor + k + 1, z + 1], Mat::AIR);
            }
        }

        // Stumps of stone on the floor, away from the way in and the chest.
        for (i, (fx, fz)) in [(0.72, 0.3), (-0.74, 0.1), (-0.5, 0.6), (0.55, -0.55), (-0.6, -0.5)]
            .into_iter()
            .enumerate()
        {
            let (x, z) = (c.x + (fx * rx) as i32, c.y + (fz * rz) as i32);
            let tall = 2 + (hash01(self.seed, 0, IVec3::new(i as i32, 0, 0), 921) * 5.0) as i32;
            self.fill([x, floor, z], [x + 2, floor + tall / 2 + 1, z + 2], self.mats.stone);
            self.fill([x, floor, z], [x + 1, floor + tall + 1, z + 1], self.mats.stone);
        }

        // The sand pocket.
        let s = plan.sand_pocket;
        let lo = [c.x - s.x / 2, floor + height, c.y - s.z / 2];
        let hi = [lo[0] + s.x, floor + height + 2, lo[2] + s.z];
        self.fill(lo, hi, self.mats.clay);
        self.fill([lo[0], hi[1], lo[2]], [hi[0], hi[1] + s.y, hi[2]], self.mats.sand);
        // On a steep hill a corner of it can come near the open air.
        let pocket = (hi[1]..hi[1] + s.y)
            .flat_map(|y| (lo[2]..hi[2]).flat_map(move |z| (lo[0]..hi[0]).map(move |x| (x, y, z))));
        let pocket: Vec<IVec3> = pocket.map(|(x, y, z)| self.frame.voxel(x, y, z)).collect();
        crate::caves::firm(self.w, &pocket, self.mats.sand, self.mats.clay);

        // Lamps in the walls.
        let lamps = [
            (IVec2::new(c.x, c.y), IVec2::X),
            (IVec2::new(c.x, c.y + 4), IVec2::NEG_X),
            (IVec2::new(c.x, (c.y + mouth.y) / 2 - 4), IVec2::X),
        ];
        for (from, step) in lamps {
            let y = floor + 7;
            for n in 1..48 {
                let p = from + step * n;
                if !self.get(p.x, y, p.y).is_air() {
                    self.set(p.x, y, p.y, self.mats.lamp);
                    break;
                }
            }
        }

        let chest = self.chest(c.x - 2, floor, c.y + rz as i32 - 6, 1, gives);
        (chest, floor)
    }

    // ---- iron ----

    /// Two thin seams of iron in the rock: one through the cave, one around the crag.
    pub fn iron(&mut self, land: &Land<'_>, top: &dyn Fn(IVec2) -> i32) {
        let plan = self.plan;
        let (stone, dark, iron) = (self.mats.stone, self.mats.dark_stone, self.mats.iron);
        let room = cell_of(plan.cave);
        let floor = (land.cave_floor_m() / VOXEL_M).round() as i32;
        let crag = cell_of(plan.crag);
        let reach = (plan.crag_radius * 0.8 / VOXEL_M) as i32;
        for z in crag.y - reach..crag.y + reach {
            for x in crag.x - reach..crag.x + reach {
                let top = top(IVec2::new(x, z));
                let grain = value(self.seed, Vec2::new(x as f32, z as f32) / 5.0, 930);
                if grain < 0.45 {
                    continue;
                }
                // A tilted sheet around the crag, and one that crosses the cave room.
                let high = (plan.crag_top * 4.0) as i32 - 34 + (x - crag.x) / 6 + (z - crag.y) / 9;
                let near_room = (x - room.x).abs() < 40 && (z - room.y).abs() < 40;
                let low = floor + 8 + (room.x - x) * 2 / 5 + (room.y - z) / 6;
                let seams = [Some(high), near_room.then_some(low)];
                for y in seams.into_iter().flatten() {
                    for y in y..y + 2 + (grain > 0.7) as i32 {
                        let m = self.get(x, y, z);
                        if y < top && (m == stone || m == dark) {
                            self.set(x, y, z, iron);
                        }
                    }
                }
            }
        }
    }
}
