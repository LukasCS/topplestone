//! Events, actions and places. Plain data without the engine and without `tp_core`.
//!
//! All places are world metres. No type here knows a fixed "up": a [`Frame`] carries its own
//! directions, so scripts work on the flat island and on the round planet.

use glam::Vec3;

/// Edge of a voxel in metres.
pub const VOXEL_M: f32 = 0.25;
/// In a [`Block`]: leave this voxel as it is.
pub const KEEP: u16 = u16::MAX;
/// Material number of air.
pub const AIR: u16 = 0;

/// A place with directions: a corner and three unit vectors at right angles.
///
/// Voxel `(x, y, z)` of a frame goes along `side`, `up` and `front`. On the island a frame from
/// the game lies exactly on the voxel grid. On a round world `up` points away from the middle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Frame {
    pub corner: Vec3,
    pub side: Vec3,
    pub up: Vec3,
    pub front: Vec3,
}

impl Frame {
    /// Makes the directions clean. `None` if they are no directions or not finite.
    /// `side` is always `up x front`.
    pub fn new(corner: Vec3, up: Vec3, front: Vec3) -> Option<Frame> {
        let up = up.try_normalize()?;
        let front = (front - up * front.dot(up)).try_normalize()?;
        let side = up.cross(front);
        (corner.is_finite() && side.is_finite()).then_some(Frame { corner, side, up, front })
    }

    /// A frame whose `up` is the opposite of `down`, with any front.
    pub fn standing(corner: Vec3, down: Vec3) -> Option<Frame> {
        let front = if down.normalize_or_zero().z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        Frame::new(corner, -down, front)
    }

    /// World place of a point given in voxels of this frame.
    pub fn point(&self, voxels: Vec3) -> Vec3 {
        self.corner + (self.side * voxels.x + self.up * voxels.y + self.front * voxels.z) * VOXEL_M
    }

    /// The reverse of [`Frame::point`].
    pub fn voxels(&self, world: Vec3) -> Vec3 {
        let d = (world - self.corner) / VOXEL_M;
        Vec3::new(d.dot(self.side), d.dot(self.up), d.dot(self.front))
    }

    /// Middle of a voxel of this frame, in the world.
    pub fn middle(&self, x: u32, y: u32, z: u32) -> Vec3 {
        self.point(Vec3::new(x as f32, y as f32, z as f32) + 0.5)
    }
}

/// Position of a voxel in a list: x first, then z, then y. So one layer lies together.
pub fn index(size: [u32; 3], x: u32, y: u32, z: u32) -> usize {
    (x + size[0] * (z + size[2] * y)) as usize
}

/// A box of voxels with its materials, standing at a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub frame: Frame,
    /// Voxels along side, up and front.
    pub size: [u32; 3],
    /// See [`index`]. [`KEEP`] leaves a voxel as it is.
    pub mats: Vec<u16>,
}

impl Block {
    /// What the block wants at this world point. `None` outside and for [`KEEP`].
    ///
    /// To put a block into a world, go over the voxels near it and ask for their middles. That
    /// leaves no holes, also when the frame does not lie along the grid of the world.
    pub fn mat_at(&self, world: Vec3) -> Option<u16> {
        let v = inside(&self.frame, self.size, world)?;
        self.mats.get(index(self.size, v[0], v[1], v[2])).copied().filter(|&m| m != KEEP)
    }

    /// Middle and radius of a ball around the block, in metres.
    pub fn bounds(&self) -> (Vec3, f32) {
        box_bounds(&self.frame, self.size)
    }
}

fn inside(frame: &Frame, size: [u32; 3], world: Vec3) -> Option<[u32; 3]> {
    let v = frame.voxels(world).floor();
    let ok = |c: f32, n: u32| c >= 0.0 && c < n as f32;
    (ok(v.x, size[0]) && ok(v.y, size[1]) && ok(v.z, size[2]))
        .then_some([v.x as u32, v.y as u32, v.z as u32])
}

fn box_bounds(frame: &Frame, size: [u32; 3]) -> (Vec3, f32) {
    let half = Vec3::from_array(size.map(|s| s as f32)) * 0.5;
    (frame.point(half), half.length() * VOXEL_M)
}

/// A solid shape to fill.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Shape {
    Ball { center: Vec3, radius: f32 },
    /// Size in voxels along side, up and front.
    Box { frame: Frame, size: [u32; 3] },
    /// Stands on `base` and goes `height` metres along the unit vector `up`.
    Cylinder { base: Vec3, up: Vec3, radius: f32, height: f32 },
}

impl Shape {
    /// Is this world point inside? Ask for the middles of voxels.
    pub fn contains(&self, p: Vec3) -> bool {
        match *self {
            Shape::Ball { center, radius } => p.distance_squared(center) <= radius * radius,
            Shape::Box { ref frame, size } => inside(frame, size, p).is_some(),
            Shape::Cylinder { base, up, radius, height } => {
                let d = p - base;
                let h = d.dot(up);
                (0.0..=height).contains(&h) && (d - up * h).length_squared() <= radius * radius
            }
        }
    }

    /// Middle and radius of a ball around the shape, in metres.
    pub fn bounds(&self) -> (Vec3, f32) {
        match *self {
            Shape::Ball { center, radius } => (center, radius),
            Shape::Box { ref frame, size } => box_bounds(frame, size),
            Shape::Cylinder { base, up, radius, height } => {
                (base + up * height * 0.5, radius.hypot(height * 0.5))
            }
        }
    }

    /// About how many voxels it holds.
    pub fn volume(&self) -> f32 {
        const V: f32 = VOXEL_M * VOXEL_M * VOXEL_M;
        let pi = std::f32::consts::PI;
        match *self {
            Shape::Ball { radius, .. } => 4.0 / 3.0 * pi * radius.powi(3) / V,
            Shape::Box { size, .. } => size.iter().map(|&s| s as f32).product(),
            Shape::Cylinder { radius, height, .. } => pi * radius * radius * height / V,
        }
    }
}

/// A loose or landed piece of the world.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceInfo {
    pub id: u32,
    /// Middle of the piece.
    pub at: Vec3,
    /// Metres per second. For a landed piece: the speed just before.
    pub speed: Vec3,
    pub voxels: u32,
    /// Material and number of voxels, the most frequent first. Scripts see the first 16.
    pub mats: Vec<(u16, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreatureInfo {
    pub id: u32,
    /// Full name: "core:tumbleback".
    pub kind: String,
    pub at: Vec3,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PlayerInfo {
    pub feet: Vec3,
    pub eyes: Vec3,
    /// Unit vector of the view.
    pub look: Vec3,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RayHit {
    pub at: Vec3,
    /// Out of the surface, a unit vector.
    pub normal: Vec3,
    pub mat: u16,
}

/// How many voxels of one material became another one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub from: u16,
    pub to: u16,
    pub count: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// Falling pieces, fire, water, creatures.
    World = 0,
    Player = 1,
    Script = 2,
}

/// What a script hears. The game gives a list of them to [`crate::ScriptHost::tick`].
///
/// `Start` and `Tick` are made by the host itself; the game does not send them.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `fresh`: the world is new. Otherwise it was loaded, or the script was started again.
    Start { fresh: bool, seed: u64 },
    /// `seconds`: age of the world.
    Tick { dt: f32, seconds: f64 },
    /// Put the changes of one tick and one place together. At most 16 kinds are passed on.
    VoxelsChanged { at: Vec3, radius: f32, who: Who, changes: Vec<Changed> },
    PieceLoose { piece: PieceInfo },
    /// `energy` in joules.
    PieceLanded { piece: PieceInfo, energy: f32 },
    /// A thrown item went off, or an item was used by hand. `dir`: flight or view direction.
    ItemUsed { item: String, at: Vec3, dir: Vec3 },
    /// Once each time a creature comes near the player.
    CreatureNear { creature: CreatureInfo, distance: f32 },
    /// `height` in metres above the ground of the Hearth.
    HeartRaised { at: Vec3, height: f32 },
    /// The player pressed "use" on a voxel that is no door, lever or chest.
    VoxelUsed { at: Vec3, normal: Vec3, mat: u16 },
}

/// What a script wants. The game does it with the same rules as for the player: bedrock and
/// Hearts stay, loose parts fall, places outside of the world are ignored.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// `only`: change just this material (air = fill empty places). This is also "convert".
    Fill { shape: Shape, mat: u16, only: Option<u16> },
    /// Writes a whole box at once, for example one that the script has read before.
    Paint { block: Block },
    /// A shape from `prefabs/*.toml`; its anchor comes to the corner of the frame.
    /// `loose`: it falls as one piece.
    Prefab { prefab: String, frame: Frame, loose: bool },
    Explode { at: Vec3, radius: f32, power: f32, sets_fire: bool, puts_out_fire: bool },
    Ignite { at: Vec3, radius: f32 },
    /// Adds speed (metres per second) to loose pieces, creatures and the player.
    Push { at: Vec3, radius: f32, speed: Vec3 },
    SpawnCreature { creature: String, at: Vec3 },
    /// A new loose piece.
    SpawnPiece { block: Block, speed: Vec3 },
    PlaySound { sound: String, at: Vec3, loudness: f32 },
    /// `at`: a sign in the world. `None`: a message on the screen.
    ShowText { text: String, seconds: f32, at: Option<Vec3> },
    /// A number that is saved with the world. The host keeps it; the game never gets this one.
    SetValue { name: String, value: f64 },
}

/// An action and the pack that asked for it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModAction {
    pub pack: String,
    pub action: Action,
}
