//! Small voxel models made in code: the tools in the hand, the jars, the letters of the title.
//! They use the materials of the packs, so they change with them.

use bevy::math::{EulerRot, IVec3, Quat, Vec3};
use tp_core::{BlockShape, Mat, MatTable, VoxelGrid};

/// A model that the player holds. In its grid +y points up and -z away from the player.
#[derive(Clone, Debug)]
pub struct Held {
    pub grid: VoxelGrid,
    /// Edge of one voxel in metres, as if it were held at arm's length.
    pub voxel_m: f32,
    /// The voxel point that lies in the hand.
    pub grip: Vec3,
    /// Place of the grip seen from the eye: right, up, back.
    pub at: Vec3,
    pub turn: Quat,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    Hand,
    Pick,
    Block(Mat, BlockShape, u8),
    Chisel(Mat),
    Jar { cold: bool },
    Torch,
    Bucket,
    /// The tool for machines.
    Wheel,
}

/// A material by name. Packs can be broken or changed, so there is always an answer.
pub fn mat(t: &MatTable, name: &str) -> Mat {
    t.find(name).unwrap_or(Mat::RUBBLE)
}

pub fn boxes(size: [i32; 3], list: &[([i32; 3], [i32; 3], Mat)]) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::from_array(size));
    for &(lo, hi, m) in list {
        g.fill_box(IVec3::from_array(lo), IVec3::from_array(hi), m);
    }
    g
}

pub fn shaped(shape: BlockShape, turn: u8, m: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::splat(4));
    let mask = shape.mask(turn);
    for b in (0..64).filter(|b| mask >> b & 1 == 1) {
        g.set(IVec3::new(b & 3, b >> 4, b >> 2 & 3), m);
    }
    g
}

impl Model {
    pub fn build(self, t: &MatTable) -> Held {
        let m = |name: &str| mat(t, name);
        let (oak, iron, planks) = (m("core:oak_log"), m("core:iron"), m("core:planks"));
        let (copper, hide, cloth) = (m("core:copper"), m("core:hide"), m("core:wool_blue"));
        let turn = |yaw: f32, pitch: f32, roll: f32| {
            Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), roll.to_radians())
        };
        match self {
            Model::Hand => Held {
                // An arm that points away from the player, with a fist at its end.
                grid: boxes(
                    [6, 6, 20],
                    &[
                        ([0, 0, 8], [6, 6, 20], cloth),
                        ([1, 1, 6], [5, 5, 8], hide),
                        ([0, 0, 0], [6, 5, 6], hide),
                        ([0, 5, 2], [2, 6, 6], hide),
                    ],
                ),
                voxel_m: 0.020,
                grip: Vec3::new(3.0, 3.0, 6.0),
                at: Vec3::new(0.34, -0.27, -0.60),
                turn: turn(12.0, 16.0, 6.0),
            },
            Model::Pick => {
                let mut g = boxes([3, 22, 17], &[([1, 0, 8], [2, 21, 10], oak), ([0, 0, 7], [3, 3, 11], cloth)]);
                // The head: a bow, thin and low at both ends.
                for z in 0..17i32 {
                    let out = (z - 8).abs();
                    let top = 21 - out * out / 16;
                    let thick = if out < 2 { 4 } else { 3 - out / 4 };
                    let wide = if out < 5 { (0, 3) } else { (1, 2) };
                    g.fill_box(IVec3::new(wide.0, top - thick, z), IVec3::new(wide.1, top, z + 1), iron);
                }
                Held {
                    grid: g,
                    voxel_m: 0.024,
                    grip: Vec3::new(1.5, 4.0, 9.0),
                    at: Vec3::new(0.34, -0.34, -0.58),
                    turn: turn(14.0, -18.0, 4.0),
                }
            }
            Model::Block(mat, shape, turned) => Held {
                grid: shaped(shape, turned, mat),
                voxel_m: 0.042,
                grip: Vec3::splat(2.0),
                at: Vec3::new(0.37, -0.25, -0.70),
                turn: turn(28.0, 8.0, 0.0),
            },
            Model::Chisel(mat) => Held {
                grid: boxes(
                    [4, 18, 4],
                    &[
                        ([0, 0, 0], [4, 6, 4], planks),
                        ([0, 5, 0], [4, 6, 4], copper),
                        ([1, 6, 1], [3, 14, 3], iron),
                        ([1, 14, 1], [3, 15, 2], iron),
                        // The voxel that would be placed.
                        ([1, 16, 1], [3, 18, 3], mat),
                    ],
                ),
                voxel_m: 0.024,
                grip: Vec3::new(2.0, 3.0, 2.0),
                at: Vec3::new(0.32, -0.32, -0.58),
                turn: turn(18.0, -38.0, 10.0),
            },
            Model::Jar { cold } => {
                let (body, band) =
                    if cold { (m("core:ice"), m("core:wool_white")) } else { (m("core:clay"), m("core:wool_red")) };
                Held {
                    grid: boxes(
                        [8, 12, 8],
                        &[
                            ([1, 0, 1], [7, 8, 7], body),
                            ([0, 1, 1], [8, 7, 7], body),
                            ([1, 1, 0], [7, 7, 8], body),
                            ([0, 3, 0], [8, 5, 8], Mat::AIR),
                            ([0, 3, 1], [8, 5, 7], band),
                            ([1, 3, 0], [7, 5, 8], band),
                            ([2, 8, 2], [6, 9, 6], copper),
                            ([3, 9, 3], [4, 11, 4], m("core:thatch")),
                            ([3, 11, 3], [4, 12, 4], m("core:lamp")),
                        ],
                    ),
                    voxel_m: 0.022,
                    grip: Vec3::new(4.0, 3.0, 4.0),
                    at: Vec3::new(0.35, -0.29, -0.64),
                    turn: turn(20.0, 6.0, -6.0),
                }
            }
            Model::Torch => Held {
                grid: boxes(
                    [4, 20, 4],
                    &[
                        ([1, 0, 1], [3, 14, 3], oak),
                        ([0, 13, 0], [4, 17, 4], m("core:charcoal")),
                        ([0, 17, 0], [4, 18, 4], m("core:lamp")),
                        ([1, 18, 1], [3, 20, 3], m("core:lamp")),
                    ],
                ),
                voxel_m: 0.024,
                grip: Vec3::new(2.0, 4.0, 2.0),
                at: Vec3::new(0.34, -0.36, -0.60),
                turn: turn(10.0, -16.0, -8.0),
            },
            Model::Wheel => {
                // A cog with spokes on a short axle.
                let mut g = VoxelGrid::for_voxels(IVec3::new(4, 15, 15));
                for y in 0..15 {
                    for z in 0..15 {
                        let p = Vec3::new(0.0, y as f32 - 7.0, z as f32 - 7.0);
                        let far = p.length();
                        let tooth = (p.y.atan2(p.z) * 8.0 / std::f32::consts::TAU).rem_euclid(1.0) < 0.5;
                        let spoke = p.y.abs() < 1.0 || p.z.abs() < 1.0;
                        let m = if far < 1.6 {
                            copper
                        } else if (4.4..6.2).contains(&far) || far < 7.6 && far >= 6.2 && tooth {
                            iron
                        } else if far < 4.4 && spoke {
                            oak
                        } else {
                            continue;
                        };
                        let thick = if far < 1.6 { (0, 4) } else { (1, 3) };
                        g.fill_box(IVec3::new(thick.0, y, z), IVec3::new(thick.1, y + 1, z + 1), m);
                    }
                }
                Held {
                    grid: g,
                    voxel_m: 0.022,
                    grip: Vec3::new(2.0, 5.0, 7.5),
                    at: Vec3::new(0.36, -0.28, -0.64),
                    turn: turn(52.0, 0.0, 8.0),
                }
            }
            Model::Bucket => Held {
                grid: boxes(
                    [10, 13, 10],
                    &[
                        ([1, 0, 1], [9, 1, 9], iron),
                        ([1, 1, 1], [9, 4, 9], iron),
                        ([0, 4, 0], [10, 8, 10], iron),
                        ([1, 2, 1], [9, 8, 9], Mat::AIR),
                        ([1, 2, 1], [9, 6, 9], m("core:wool_blue")),
                        ([0, 8, 4], [1, 12, 6], copper),
                        ([9, 8, 4], [10, 12, 6], copper),
                        ([0, 12, 4], [10, 13, 6], copper),
                    ],
                ),
                voxel_m: 0.024,
                grip: Vec3::new(5.0, 10.0, 5.0),
                at: Vec3::new(0.38, -0.20, -0.72),
                turn: turn(24.0, 14.0, 0.0),
            },
        }
    }
}

/// Five by seven letters, one text line per row.
fn letter(c: char) -> [&'static str; 7] {
    match c {
        'T' => ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
        'O' => [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        'P' => ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
        'L' => ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
        'E' => ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
        'S' => [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
        'N' => ["#...#", "##..#", "#.#.#", "#.#.#", "#..##", "#...#", "#...#"],
        _ => ["....."; 7],
    }
}

/// The name of the game in stone: two voxels per dot, moss on top, a Heart in the first O.
pub fn title(t: &MatTable) -> VoxelGrid {
    let text = "TOPPLESTONE";
    let (stone, dark, moss) = (mat(t, "core:old_stone"), mat(t, "core:dark_stone"), mat(t, "core:moss"));
    let mut g = VoxelGrid::for_voxels(IVec3::new(text.len() as i32 * 12, 20, 6));
    for (i, c) in text.chars().enumerate() {
        // The last letters sink a little, as if the ground gave way.
        let sink = [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2][i];
        let rows = letter(c);
        for (r, row) in rows.iter().enumerate() {
            for (k, _) in row.chars().enumerate().filter(|d| d.1 == '#') {
                let lo = IVec3::new(i as i32 * 12 + k as i32 * 2, 16 - r as i32 * 2 - sink, 1);
                g.fill_box(lo, lo + IVec3::new(2, 2, 4), if r == 6 { dark } else { stone });
                let bare = r == 0 || rows[r - 1].as_bytes()[k] != b'#';
                if bare && (i * 7 + k * 3 + r) % 4 < 2 {
                    g.fill_box(lo + IVec3::Y, lo + IVec3::new(2, 2, 4), moss);
                }
            }
        }
    }
    g.fill_box(IVec3::new(16, 8, 1), IVec3::new(18, 12, 4), Mat::HEART);
    g
}
