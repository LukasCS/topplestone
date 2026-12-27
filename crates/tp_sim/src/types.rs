//! What goes into the simulation and what comes out of it.

use glam::{IVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use tp_core::{BlockShape, BodyId, Caps, Cause, Hit, Mat};
use tp_adventure::Mode;
use tp_worldgen::{Climate, PlanetSize, WorldKind, WorldSize};

#[derive(Copy, Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    /// The flat island or the round planet.
    pub world: WorldKind,
    /// Free building or adventure at the start. `Command::SetMode` changes it later.
    pub mode: Mode,
    pub caps: Caps,
}

impl SimConfig {
    pub fn island(seed: u64, size: WorldSize) -> SimConfig {
        SimConfig { seed, world: WorldKind::Island(size), mode: Mode::Free, caps: Caps::here() }
    }

    pub fn planet(seed: u64, size: PlanetSize) -> SimConfig {
        SimConfig { world: WorldKind::Planet(size), ..SimConfig::island(seed, WorldSize::Big) }
    }
}

impl Default for SimConfig {
    fn default() -> Self {
        SimConfig::island(1, WorldSize::here())
    }
}

/// What a raised Heart gives to the player. Each climate of the planet has its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Power {
    /// Meadow: pulls the player to the place he looks at.
    Rope,
    /// Dunes: blows loose things, creatures and fire away.
    WindHorn,
    /// Jungle: a tree or a bush grows where he points.
    GreenHand,
    /// Frost: water and sea freeze to ice.
    FrostBreath,
    /// Lagoon: he never runs out of breath and swims fast. It always works.
    SeaLung,
    /// Ashland: one blow breaks a deep hole.
    QuakeHammer,
}

impl Power {
    pub const ALL: [Power; 6] =
        [Power::Rope, Power::WindHorn, Power::GreenHand, Power::FrostBreath, Power::SeaLung, Power::QuakeHammer];

    pub fn of(climate: Climate) -> Power {
        match climate {
            Climate::Meadow => Power::Rope,
            Climate::Dunes => Power::WindHorn,
            Climate::Jungle => Power::GreenHand,
            Climate::Frost => Power::FrostBreath,
            Climate::Lagoon => Power::SeaLung,
            Climate::Ashland => Power::QuakeHammer,
        }
    }

    /// Name in `powers.adv`-style lists and pictures.
    pub fn key(self) -> &'static str {
        match self {
            Power::Rope => "rope",
            Power::WindHorn => "wind_horn",
            Power::GreenHand => "green_hand",
            Power::FrostBreath => "frost_breath",
            Power::SeaLung => "sea_lung",
            Power::QuakeHammer => "quake_hammer",
        }
    }
}

/// What a tool points at. The voxel of a body is in the body's own grid.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    World(IVec3),
    Body(BodyId, IVec3),
    /// `Beast::number`
    Beast(u32),
    /// A creature of the adventure rules: `Critter::id`.
    Critter(u32),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DigTool {
    /// The bare hand hits: pushes things, makes a Heart ring, breaks almost nothing.
    Hand,
    /// One bite of the pick: ball of 0.5 m radius, power 30. The window repeats it 4 times
    /// per second while the button is held.
    Pick,
    /// The long flat cut of the pick, along the ground and across the view: 2 m wide,
    /// 0.5 m high, 0.75 m deep, power 30. The voxel pointed at is in its lower layer.
    Notch,
    /// Removes the whole 1 m block.
    Block,
    /// Removes one voxel.
    Chisel,
}

/// Everything the player does goes through here. Tests, replays, mods and later other
/// players use the same door. Places too far from the player are refused with a `Message`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Wanted walk for this and all later steps, until the next `Move`. `dir` is in world space, length 0 to 1.
    /// Up and down count only when flying or swimming. `jump` counts once.
    Move { dir: Vec3, run: bool, jump: bool, fly: bool },
    /// View direction, a unit vector.
    Look { dir: Vec3 },
    Dig { target: Target, normal: IVec3, tool: DigTool },
    /// One shaped block at a 1 m place. `turn`: see `BlockShape::mask`.
    PlaceBlock { leaf: IVec3, shape: BlockShape, turn: u8, mat: Mat },
    /// One world voxel. `Mat::AIR` removes it.
    SetVoxel { at: IVec3, mat: Mat },
    /// A box of blocks from `min` up to and including `max`: at most 32 blocks on an edge
    /// and 1,024 blocks in all.
    Fill { min: IVec3, max: IVec3, shape: BlockShape, turn: u8, mat: Mat },
    /// Picks up the loose piece, awake Heart or creature that the player looks at. Works
    /// also for a piece that has landed, as long as nobody changed it.
    Grab,
    /// Moves (metres, nearer is negative) and turns what is held.
    AdjustHeld { nearer: f32, turn: Quat },
    /// Puts down what is held.
    Drop,
    /// Throws what is held along the view.
    Throw,
    /// Throws an item ("core:blast_jar"), or places it at `at` in world metres.
    UseItem { item: String, at: Option<Vec3> },
    Ignite { target: Target },
    /// Empties a bucket: 64 voxels of water from this world voxel on.
    Pour { at: IVec3 },
    /// Fills a bucket: takes up to 64 voxels of fresh water, or sea without end.
    Scoop { at: IVec3 },
    /// Opens or shuts the door, lever or chest that owns this world voxel.
    Use { at: IVec3 },
    /// What the player shows in the hand. Red wool makes the Tumbleback angry.
    Show { mat: Option<Mat> },
    Undo,
    Redo,
    /// Starts the quake if the player is near the bell.
    RingBell,
    /// Uses a power that a raised Heart gave.
    Power { power: Power },
    /// Free building or adventure. Can be changed at any time.
    SetMode { mode: Mode },
    /// Bag, crafting, food, weapons, animals.
    Life(LifeCommand),
    /// Hinges, ropes, carts, stamps.
    Machine(crate::MachineCommand),
    /// Switches the script of a mod on or off.
    Script { pack: String, on: bool },
    /// For tests, mods and scenes: a creature by name.
    Spawn { creature: String, at: Vec3 },
    /// For tests, mods and scenes: moves the player and what he holds.
    Teleport { feet: Vec3 },
}

/// What the player does with his bag and with creatures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LifeCommand {
    /// Takes this place of the bag into the hand.
    Hand { slot: usize },
    /// Moves a thing in the bag, or puts it on a thing of the same kind.
    Swap { from: usize, to: usize },
    /// Puts half of a place on the ground (`all` = the whole).
    PutAway { slot: usize, all: bool },
    /// Takes the shield on the arm, or puts it back into the bag.
    Shield { slot: Option<usize> },
    Eat { slot: usize },
    /// Lights the torch or puts it out.
    Torch,
    /// Starts to make something. The name of a recipe.
    Make { recipe: String },
    Cancel { job: usize },
    /// Repairs a tool, or makes it better.
    Mend { slot: usize, better: bool },
    /// Puts a crafting table, bed or chest on the ground at this point.
    SetUp { station: String, at: Vec3 },
    /// Moves a thing between the bag and the chest with this place in the list of stations.
    Chest { station: usize, slot: usize, out: bool },
    /// Plants a seed on the ground at this point.
    Plant { seed: String, at: Vec3 },
    /// Shoots with a sling or throws a spear.
    Shoot,
    /// Lies in the bed near him until morning, or stands up.
    Sleep { on: bool },
    /// Gives a creature (`Beast::number`) the food from this place in the bag.
    Feed { beast: u32, slot: usize },
    /// Tells a tame creature to follow, to stay, or to do what it likes.
    Order { beast: u32 },
}

/// What the window shows and plays. Places are world metres.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Broke { at: Vec3, mat: Mat, voxels: u32 },
    Placed { at: Vec3, mat: Mat, voxels: u32 },
    Loose { at: Vec3, mat: Mat, voxels: u32, cause: Cause },
    /// Something hit something. A tool that did not break anything has the energy 0.
    Hit { at: Vec3, mat: Mat, energy: f32 },
    Landed { at: Vec3, mat: Mat, voxels: u32 },
    /// `cold` = a blast that puts out fire, like the frost jar.
    Blast { at: Vec3, radius: f32, cold: bool },
    FireStarted { at: Vec3 },
    Splash { at: Vec3 },
    HeartAwake { at: Vec3 },
    /// Somebody or something hit a Heart. It does not break, but it reacts.
    HeartHit { at: Vec3 },
    /// The bell rang and the ground shakes.
    QuakeStart,
    /// `held` = an awake Heart lay high enough in the Hearth at the end.
    QuakeEnd { held: bool },
    /// `stone`: which Topplestone the Heart came from, a place in `Landmarks::stones`.
    HeartRaised { stone: usize, height: f32, seconds: f32, toppled: u64 },
    /// The first time that this Heart was raised, on a world with several Hearts.
    PowerGained { power: Power },
    PowerUsed { power: Power, at: Vec3 },
    /// The last Heart was raised: the middle of the planet glows.
    CoreAwake,
    /// A door, lever or chest: its place in `Sim::fixtures`.
    Used { fixture: u32, open: bool },
    /// The player got these items (chest).
    Got { items: Vec<String> },
    /// The player was knocked over.
    Bonk { at: Vec3 },
    /// The view must jump, not glide (teleport, load, wash up).
    Jumped,
    /// Something of the adventure rules: things found and made, damage, creatures, sounds.
    Life(tp_adventure::adventure::Event),
    Machine(tp_contraption::Event),
    /// A mod shows a text: on the screen, or as a sign in the world.
    Sign { text: String, seconds: f32, at: Option<Vec3> },
    /// A mod plays a sound of the list of `tp_sound`.
    Sound { name: String, at: Vec3, loudness: f32 },
    /// Text for the player.
    Message(String),
}

/// What changed in one step. `Sim::step` empties it first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepOut {
    /// World bricks to upload, in rising order, each once.
    pub bricks: Vec<u32>,
    pub added: Vec<BodyId>,
    /// Bodies whose voxels changed. Poses change all the time and are not listed.
    pub changed: Vec<BodyId>,
    pub removed: Vec<BodyId>,
    /// At most [`StepOut::MAX_EVENTS`]. Only small ones (chips, hits) are left out when it is full.
    pub events: Vec<Event>,
}

impl StepOut {
    pub const MAX_EVENTS: usize = 128;

    pub(crate) fn say(&mut self, text: &str) {
        let e = Event::Message(text.to_string());
        if !self.events.contains(&e) {
            self.events.push(e);
        }
    }

    /// An event of which there can be hundreds in one step.
    pub(crate) fn small(&mut self, e: Event) {
        if self.events.len() < Self::MAX_EVENTS {
            self.events.push(e);
        }
    }

    pub(crate) fn body_gone(&mut self, id: BodyId) {
        self.changed.retain(|&b| b != id);
        match self.added.iter().position(|&b| b == id) {
            Some(i) => {
                self.added.remove(i);
            }
            None => self.removed.push(id),
        }
    }

    pub(crate) fn body_changed(&mut self, id: BodyId) {
        if !self.added.contains(&id) && !self.changed.contains(&id) {
            self.changed.push(id);
        }
    }
}

/// What the player looks at.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Aim {
    pub target: Target,
    /// Voxel and normal are in the grid of the target. Zero for a creature.
    pub hit: Hit,
}

/// A jar on its way or on the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveItem {
    pub item: String,
    pub number: u32,
    /// Middle of the jar.
    pub pos: Vec3,
    pub rot: Quat,
    pub fuse_left: f32,
    pub vel: Vec3,
    /// Turning speed, radians per second.
    pub spin: Vec3,
}

#[derive(Copy, Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum HeartState {
    /// Still part of the tower: lowest corner of its 2 x 2 x 2 voxels.
    Asleep { at: IVec3 },
    /// Asleep in a falling piece. `at` is its lowest corner in the grid of the body.
    /// It wakes when it has dropped 8 m from its first place.
    Falling { body: BodyId, at: IVec3 },
    Awake { body: BodyId },
    /// Out of the world. It comes back at the beach.
    Lost { seconds_left: f32 },
    #[default]
    None,
}

#[derive(Copy, Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Goal {
    pub heart: HeartState,
    /// Metres of the lowest point of the Heart above the Hearth floor. 0 while it is asleep.
    pub heart_height: f32,
    /// The awake Heart is inside the Hearth ring (at any height) and nobody holds it.
    pub in_ring: bool,
    /// Seconds left of a running quake.
    pub quake_left: Option<f32>,
    pub raised: bool,
    pub best_height: f32,
    /// Seconds since the start of the round.
    pub seconds: f32,
    /// Voxels that came loose or broke in this round.
    pub toppled: u64,
}

/// Sizes of all lists, for `sim_caps` and the bench.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct Stats {
    pub bodies: usize,
    /// Loose parts that hang in place until there is room for another body.
    pub waiting_pieces: usize,
    /// Grains and water that the next tick looks at. Never above the cap.
    pub cells: usize,
    /// Grains and water above the cap. They get their turn later.
    pub cells_waiting: usize,
    pub burning: usize,
    pub items: usize,
    pub beasts: usize,
    pub undo_steps: usize,
}
