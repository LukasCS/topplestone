//! Makes worlds from a seed (design chapter 12): the island, and the round planet (`planet.rs`).
//!
//! The island has a flat Hearth with a bay beside it, a hill with the Topplestone, a rocky
//! crag with a cave, a pond held by a thin clay bank above a dry stream bed, a ruined hut,
//! and whatever the packs scatter on it. The seed turns and mirrors the layout and changes
//! every coast, hill and tree.
//!
//! Only plus, minus, times, divide, square root and whole-number noise are used, so the
//! same input gives the same bytes on every computer.

mod build;
mod caves;
mod climate;
mod noise;
mod pack;
mod plan;
mod planet;
mod round;
mod ruins;
mod scatter;
mod spread;
mod stones;
mod terrain;

pub use climate::{Climate, climate_at};
pub use pack::climate_pack;
pub use stones::Way;

use glam::{IVec2, IVec3, UVec3, Vec2, Vec3};
use plan::{Frame, Plan, SEA_LAYER, cell_of};
use terrain::{Land, Mats, Pond};
use tp_core::{Fixture, Mat, PlanetShape, VOXEL_M, VoxelGrid};
use tp_data::{ItemKind, PackSet};

/// Part of every save. Raise it whenever the same seed gives another world.
pub const GENERATOR_VERSION: u32 = 1;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WorldSize {
    /// 256 x 64 x 256 m, desktop.
    Big,
    /// 128 x 64 x 128 m, browser.
    Small,
    /// 64 x 64 x 64 m, for tests.
    Test,
}

impl WorldSize {
    pub const ALL: [WorldSize; 3] = [WorldSize::Big, WorldSize::Small, WorldSize::Test];

    pub fn bricks(self) -> UVec3 {
        match self {
            WorldSize::Big => UVec3::new(128, 32, 128),
            WorldSize::Small => UVec3::new(64, 32, 64),
            WorldSize::Test => UVec3::new(32, 32, 32),
        }
    }

    /// The size for the computer this was compiled for.
    pub const fn here() -> WorldSize {
        if cfg!(target_arch = "wasm32") { WorldSize::Small } else { WorldSize::Big }
    }
}

/// Sizes of the round planet. The shapes are in `tp_core::PlanetShape`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PlanetSize {
    /// 407 m across, desktop.
    Big,
    /// 204 m across, browser.
    Small,
    /// 81 m across, for tests.
    Test,
}

impl PlanetSize {
    pub const ALL: [PlanetSize; 3] = [PlanetSize::Big, PlanetSize::Small, PlanetSize::Test];

    pub fn shape(self) -> PlanetShape {
        match self {
            PlanetSize::Big => PlanetShape::BIG,
            PlanetSize::Small => PlanetShape::SMALL,
            PlanetSize::Test => PlanetShape::TEST,
        }
    }

    /// The size for the computer this was compiled for.
    pub const fn here() -> PlanetSize {
        if cfg!(target_arch = "wasm32") { PlanetSize::Small } else { PlanetSize::Big }
    }
}

/// Which world to make. The choice at the start of a game, and what a save must remember.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WorldKind {
    /// The flat island of the first version.
    Island(WorldSize),
    Planet(PlanetSize),
}

impl Default for WorldKind {
    /// The round planet, as large as this machine can take it.
    fn default() -> Self {
        WorldKind::Planet(PlanetSize::here())
    }
}

impl WorldKind {
    /// Size of the grid in bricks. All kinds have different sizes, so an old save, which
    /// holds only the size, still says which world it belongs to.
    pub fn bricks(self) -> UVec3 {
        match self {
            WorldKind::Island(s) => s.bricks(),
            WorldKind::Planet(s) => s.shape().size_bricks(),
        }
    }

    pub fn all() -> impl Iterator<Item = WorldKind> {
        let islands = WorldSize::ALL.into_iter().map(WorldKind::Island);
        islands.chain(PlanetSize::ALL.into_iter().map(WorldKind::Planet))
    }

    /// The kind that belongs to a saved grid size.
    pub fn of_bricks(size: UVec3) -> Option<WorldKind> {
        WorldKind::all().find(|k| k.bricks() == size)
    }
}

/// Makes a world of any kind. The same input gives the same bytes on every computer.
pub fn generate_world(seed: u64, kind: WorldKind, packs: &PackSet) -> (VoxelGrid, Landmarks) {
    match kind {
        WorldKind::Island(size) => generate(seed, size, packs),
        WorldKind::Planet(size) => planet::generate(seed, size, packs),
    }
}

/// One Topplestone.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Stone {
    /// Lowest voxel corner of the tower and one past its highest one.
    pub min: IVec3,
    pub max: IVec3,
    /// Lowest corner of the Heart, a cube of 2 x 2 x 2 voxels.
    pub heart: IVec3,
    /// How this one is held.
    pub way: Way,
}

/// One climate of the planet. All places in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub climate: Climate,
    /// Its middle at the height of the sea.
    pub middle: Vec3,
    /// Its Topplestone: a place in `Landmarks::stones`.
    pub stone: usize,
    /// The middle of its lake.
    pub lake: Option<Vec3>,
}

/// Places the game needs to know, in metres unless a name says voxel. On the planet metres
/// are counted from its middle.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Landmarks {
    /// Feet of the player at the start, and where he looks.
    pub player: Vec3,
    pub player_look: Vec3,
    /// Middle of the Hearth floor. The ring has a radius of 10 m.
    pub hearth: Vec3,
    pub hearth_radius: f32,
    /// Middle of the bell.
    pub bell: Vec3,
    /// Where a Heart that fell into the sea comes back.
    pub beach: Vec3,
    /// The floor of the hut.
    pub hut: Vec3,
    /// The middle of the water of the pond.
    pub pond: Vec3,
    /// The floor in the middle of the cave room.
    pub cave: Vec3,
    pub stones: Vec<Stone>,
    /// Creature name and feet.
    pub creatures: Vec<(String, Vec3)>,
    /// In this order: the hut door, the hut chest, the sluice gate of the pond, the lever
    /// that lifts it (its `links` name the gate) and the cave chest. On the planet the doors
    /// and chests of the ruins follow.
    pub fixtures: Vec<Fixture>,
    /// Only on the planet: its six climates, the middles of the ruins and the cave mouths.
    pub regions: Vec<Region>,
    pub ruins: Vec<Vec3>,
    pub caves: Vec<Vec3>,
}

/// The wet sand of the bay: the first sandy place at the water, going out from the Hearth.
fn beach(
    plan: &Plan,
    heights: &terrain::Heights,
    frame: &Frame,
    w: &VoxelGrid,
    sand: Mat,
) -> (Vec2, i32) {
    let out = plan.hearth.normalize_or(Vec2::NEG_X);
    let mut last = (plan.hearth, (plan.floor / VOXEL_M) as i32);
    for i in 0..200 {
        let p = plan.hearth + out * (7.0 + i as f32 * 0.25);
        let c = frame.column(cell_of(p));
        let top = heights.get(c).top;
        if top <= SEA_LAYER {
            break;
        }
        if w.get(IVec3::new(c.x, top - 1, c.y)) == sand && w.get(IVec3::new(c.x, top, c.y)).is_air() {
            last = (plan::middle_of(cell_of(p)), top);
            if top <= SEA_LAYER + 1 {
                break;
            }
        }
    }
    last
}

/// Makes the island. The same input gives the same bytes on every computer.
pub fn generate(seed: u64, size: WorldSize, packs: &PackSet) -> (VoxelGrid, Landmarks) {
    let plan = Plan::of(size);
    let mats = Mats::find(packs);
    let mut w = VoxelGrid::new(size.bricks());
    w.set_sea_level(SEA_LAYER);
    let s = w.size_voxels();
    let frame = Frame::new(seed, &w);
    let land = Land { plan, seed, frame, pond: Pond::new(plan) };

    let heights = terrain::heights(&land, &mats, IVec2::new(s.x, s.z));
    terrain::write(&mut w, &heights, &mats);

    let floor = (plan.floor / VOXEL_M) as i32;
    let foot = (plan.stone_top / VOXEL_M) as i32;
    let jars: Vec<String> =
        packs.items.iter().filter(|i| i.kind == ItemKind::Thrown).map(|i| i.key.clone()).collect();

    let mut b = build::Build { w: &mut w, mats, frame, plan, seed };
    let (cave_chest, cave_layer) = b.cave(&land, jars.iter().take(1).cloned().collect());
    let top = |cell| heights.get(frame.column(cell)).top;
    b.iron(&land, &top);
    b.fallen_blocks(&top);
    let stone = b.stone(cell_of(plan.stone), foot, build::Tower::FIRST);
    let bell = b.hearth(floor);
    let [door, hut_chest] = b.hut(cell_of(plan.hut), floor, jars);
    let [gate, lever] = b.sluice(&land, 2);

    let mut keep = scatter::Keep::new(&land);
    let spots = scatter::creature_spots(&land, &heights, &w, mats.grass, &mut keep);
    scatter::scatter(&mut w, &land, &heights, packs, &keep);

    let (beach, beach_top) = beach(plan, &heights, &frame, &w, mats.sand);
    let marks = Landmarks {
        player: frame.point(plan.hearth + Vec2::new(-4.0, 1.5), plan.floor),
        player_look: frame.point(plan.stone, plan.stone_top + 13.0),
        hearth: frame.point(plan.hearth, plan.floor),
        hearth_radius: 10.0,
        bell: frame.point(Vec2::new(bell.x as f32, bell.z as f32) * VOXEL_M, bell.y as f32 * VOXEL_M),
        beach: frame.point(beach, beach_top as f32 * VOXEL_M),
        hut: frame.point(plan.hut, plan.floor),
        pond: frame.point(plan::middle_of(land.pond.middle), land.pond.level as f32 * VOXEL_M),
        cave: frame.point(plan.cave, cave_layer as f32 * VOXEL_M),
        stones: vec![stone],
        creatures: spots
            .into_iter()
            .map(|(p, top)| {
                ("core:tumbleback".to_string(), frame.point(plan::middle_of(cell_of(p)), top as f32 * VOXEL_M))
            })
            .collect(),
        fixtures: vec![door, hut_chest, gate, lever, cave_chest],
        ..Landmarks::default()
    };
    (w, marks)
}
