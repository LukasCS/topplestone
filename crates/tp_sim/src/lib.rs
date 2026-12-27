//! Ties the rules together: commands, order of work, undo, holding, goal (design chapters 11, 17.1).
//!
//! One [`Sim::step`] is 1/60 second. Every third step is also a world tick (20 per second).
//!
//! Order inside a step:
//! 1. commands (their voxels are in [`StepOut::bricks`] of the same step),
//! 2. on a world tick: sand, water, fire; blasts; damage to pieces; break rules; new pieces;
//!    the flowers of a raised Heart,
//! 3. thrown jars, the adventure rules, the walking stone, the contraptions,
//! 4. physics of the pieces, then the player and the creatures,
//! 5. impacts and landings,
//! 6. the goal,
//! 7. on a world tick: the scripts of the mods. What they want is done at once.
//!
//! Every voxel change goes through [`edits::Log`], because four readers need it: the break
//! rules, the sand and water rules, the physics and the drawing. They read at different times.

mod addons;
mod blasts;
mod creatures;
mod edits;
pub mod explorer;
mod goal;
mod hands;
mod impact;
mod life;
mod machines;
mod mods;
mod pieces;
mod player;
mod powers;
mod saving;
pub mod scenes;
mod strider;
mod tools;
mod types;
mod undo;

use glam::{IVec3, UVec3, Vec3};
use hands::Held;
use std::collections::BTreeSet;
use tp_beasts::Beast;
use tp_break::ReachMap;
use tp_cells::CellState;
use tp_core::{
    BlockShape, BodyId, Fixture, Hit, Mat, MatTable, SupportView, VoxelGrid, Walker, WorldInfo,
};
use tp_physics::{Bodies, PhysOut};

pub use addons::Addons;
pub use blasts::{BLASTS_PER_TICK, MAX_ITEMS};
pub use goal::{Heart, QUAKE_RADIUS, QUAKE_SECONDS, RAISE_HEIGHT, WAKE_DROP};
pub use hands::MAX_CARRY;
pub use machines::{MachineCommand, REST_NAME};
pub use pieces::MAX_WAITING;
pub use tools::REACH_M;
pub use tp_break::Quake;
pub use tp_data::PackSet;
pub use tp_core::Caps;
pub use tp_save::{self, SaveData, SaveError};
pub use tp_adventure::{self, Mode};
pub use tp_contraption;
pub use tp_script;
pub use tp_worldgen::{self, Landmarks, PlanetSize, WorldKind, WorldSize};
pub use types::*;
pub use undo::MAX_UNDO;

/// Steps per world tick.
pub const STEPS_PER_TICK: u64 = 3;
/// Seconds per step.
pub const STEP: f32 = tp_physics::STEP;

/// The whole game without a window.
pub struct Sim {
    cfg: SimConfig,
    packs: PackSet,
    world: VoxelGrid,
    marks: Landmarks,
    fixtures: Vec<Fixture>,
    reach: ReachMap,
    cells: CellState,
    bodies: Bodies,
    phys: PhysOut,
    beasts: Vec<Beast>,
    items: Vec<LiveItem>,
    next_item: u32,
    log: edits::Log,
    /// Bricks that were ever changed, for saving.
    touched: BTreeSet<u32>,
    pieces: pieces::Pieces,
    impact: impact::Impact,
    undo: undo::Undo,
    tools: tools::Tools,
    held: Option<Held>,
    hearts: Vec<Heart>,
    round: goal::Round,
    goal: Goal,
    /// The Topplestone that walks, and its body.
    strider: Option<(tp_beasts::Strider, BodyId)>,
    machines: tp_contraption::Machines,
    addons: Addons,
    life: life::Life,
    mods: mods::Mods,
    powers: powers::Powers,
    player: Walker,
    legs: player::Legs,
    look: Vec3,
    /// Loud things of this step, for the creatures.
    noises: Vec<Vec3>,
    /// Item names that chests gave to the player.
    got: Vec<String>,
    /// Events from outside of `step` (loading). The next step hands them out.
    early: Vec<Event>,
    steps: u64,
}

impl Sim {
    pub fn new(cfg: SimConfig, packs: PackSet) -> Sim {
        let (world, marks) = tp_worldgen::generate_world(cfg.seed, cfg.world, &packs);
        Sim::with_world(cfg, packs, world, marks)
    }

    /// A simulation in any world: tests, scenes and later the workshop of modders. Places in
    /// `marks` that do not exist can stay at their default values.
    pub fn with_world(cfg: SimConfig, packs: PackSet, world: VoxelGrid, marks: Landmarks) -> Sim {
        let mut player = Walker::player(marks.player);
        if world.info().is_planet() {
            player.up = world.info().up_at(player.pos);
        }
        let addons = Addons::builtin(&packs);
        let mut sim = Sim {
            reach: ReachMap::new(&world, &packs.mats),
            cells: CellState::new(cfg.caps),
            bodies: Bodies::new(cfg.caps),
            phys: PhysOut::default(),
            beasts: Vec::new(),
            items: Vec::new(),
            next_item: 0,
            log: edits::Log::default(),
            touched: BTreeSet::new(),
            pieces: pieces::Pieces::default(),
            impact: impact::Impact::default(),
            undo: undo::Undo::default(),
            tools: tools::Tools::default(),
            held: None,
            hearts: goal::hearts_of(&world, &marks),
            round: goal::Round::new(&world, &packs.mats, &marks),
            goal: Goal::default(),
            strider: None,
            machines: tp_contraption::Machines::new(addons.parts.clone()),
            life: life::Life::new(&addons, &cfg, marks.player),
            mods: mods::Mods::new(&addons, cfg.seed),
            powers: powers::Powers::default(),
            addons,
            look: (marks.player_look - player.eye()).normalize_or(Vec3::X),
            fixtures: marks.fixtures.clone(),
            player,
            legs: player::Legs::default(),
            noises: Vec::new(),
            got: Vec::new(),
            early: Vec::new(),
            steps: 0,
            cfg,
            packs,
            world,
            marks,
        };
        for (name, feet) in sim.marks.creatures.clone() {
            sim.add_beast(&name, feet);
        }
        sim.show_goal();
        sim.start_life();
        sim
    }

    /// One step of 1/60 second. Commands work in the same step, so a placed block is in
    /// `out.bricks` at once.
    pub fn step(&mut self, cmds: &[Command], out: &mut StepOut) {
        let mut events = std::mem::take(&mut out.events);
        events.clear();
        events.append(&mut self.early);
        *out = StepOut { events, ..StepOut::default() };
        self.noises.clear();
        for c in cmds {
            self.command(c, out);
        }
        self.mods_hear(out, 0, tp_script::Who::Player);
        let heard = out.events.len();
        self.steps += 1;
        let tick = self.steps.is_multiple_of(STEPS_PER_TICK);
        if tick {
            self.tick(out);
        }
        self.move_items();
        self.live(out);
        self.walk_stone(out);
        self.run_machines(out);

        let mut walkers = Vec::with_capacity(1 + self.beasts.len());
        walkers.push(self.player);
        walkers.extend(self.beasts.iter().map(|b| b.walker));
        self.bodies.set_walkers(&walkers);
        self.carry(out);
        let mut phys = std::mem::take(&mut self.phys);
        self.bodies.step(&self.world, &self.packs.mats, &self.log.phys, &mut phys);
        self.log.phys.clear();
        self.move_player(out);
        self.move_beasts(out);
        self.haul();

        self.impacts(&phys, out);
        for &id in &phys.lost {
            self.lose_body(id, out);
        }
        for &id in &phys.rested {
            self.land(id, out);
        }
        self.phys = phys;
        self.goal_step(out);
        self.mods_hear(out, heard, tp_script::Who::World);
        if tick {
            self.run_mods(out);
        }

        out.bricks.extend(&self.log.bricks);
        self.touched.append(&mut self.log.bricks);
    }

    /// One world tick, 20 per second.
    fn tick(&mut self, out: &mut StepOut) {
        let tick = self.steps / STEPS_PER_TICK;
        let mut e = tp_core::Edits::new();
        tp_cells::step(&mut self.world, &self.packs.mats, &mut self.cells, tick, self.cfg.seed, &mut e);
        self.log.all(&e);
        self.grow_flowers();
        self.blasts(out);
        self.damage_bodies(out);
        self.break_rules(out);
        tp_cells::wake(&mut self.cells, &self.world, &self.log.cells);
        self.log.cells.clear();
        self.impact.new_tick(self.cfg.caps.crushes_per_tick);
        self.bodies_in_water(out);
        self.bodies_hit_beasts();
    }


    // ---- reading, for the window, tests and saves ----

    pub fn config(&self) -> &SimConfig {
        &self.cfg
    }

    pub fn packs(&self) -> &PackSet {
        &self.packs
    }

    pub fn mats(&self) -> &MatTable {
        &self.packs.mats
    }

    pub fn world(&self) -> &VoxelGrid {
        &self.world
    }

    pub fn landmarks(&self) -> &Landmarks {
        &self.marks
    }

    pub fn fixtures(&self) -> &[Fixture] {
        &self.fixtures
    }

    /// Poses and grids of the falling pieces.
    pub fn bodies(&self) -> &Bodies {
        &self.bodies
    }

    pub fn beasts(&self) -> &[Beast] {
        &self.beasts
    }

    pub fn items(&self) -> &[LiveItem] {
        &self.items
    }

    pub fn player(&self) -> &Walker {
        &self.player
    }

    /// The player was knocked over and cannot walk for a moment.
    pub fn knocked_down(&self) -> bool {
        self.legs.down_left > 0.0
    }

    pub fn look(&self) -> Vec3 {
        self.look
    }

    pub fn goal(&self) -> &Goal {
        &self.goal
    }

    pub fn quake(&self) -> Quake {
        match self.goal.quake_left {
            Some(_) => Quake::Shaking { center: self.marks.hearth, radius: QUAKE_RADIUS },
            None => Quake::Calm,
        }
    }

    /// The wave of colour that a raised Heart sends over the land: middle and radius in metres.
    /// `None` before the first Heart is raised.
    pub fn wave(&self) -> Option<(Vec3, f32)> {
        self.round.wave.map(|r| (self.marks.hearth, r))
    }

    /// Burning voxels of the world, for lights and crumbs.
    pub fn burning(&self) -> &[IVec3] {
        self.cells.burning()
    }

    /// Steps since the start.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// The body in the player's hand.
    pub fn held(&self) -> Option<BodyId> {
        match self.held {
            Some(Held::Body { id, .. }) => Some(id),
            _ => None,
        }
    }

    /// The creature in the player's hands (`Beast::number`).
    pub fn held_beast(&self) -> Option<u32> {
        match self.held {
            Some(Held::Beast { number, .. }) => Some(number),
            _ => None,
        }
    }

    /// Items that chests gave to the player, each once.
    pub fn got(&self) -> &[String] {
        &self.got
    }

    /// Middle of the Heart that the player is busy with, wherever it is. `None` = no Heart or
    /// lost.
    pub fn heart_place(&self) -> Option<Vec3> {
        self.busy_heart().and_then(|i| self.heart_at(i))
    }

    /// Middle of one Heart in the world.
    pub fn heart_at(&self, i: usize) -> Option<Vec3> {
        match self.hearts.get(i)?.state {
            HeartState::Asleep { at } => Some(hands::heart_middle(self.world.info(), at)),
            HeartState::Falling { body, at } => {
                let (pos, rot) = self.bodies.pose(body);
                let info = *self.bodies.piece(body)?.grid.info();
                Some(pos + rot * hands::heart_middle(&info, at))
            }
            HeartState::Awake { body } => Some(self.bodies.center(body)),
            HeartState::Lost { .. } | HeartState::None => None,
        }
    }

    /// The nearest world voxel, body or creature in the view.
    pub fn aim(&self, max: f32) -> Option<Aim> {
        self.aim_from(self.player.eye(), self.look, max)
    }

    /// The same from any point. The window asks with the eye that it draws from, which glides
    /// between the steps, so a tool works exactly where the crosshair is.
    pub fn aim_from(&self, from: Vec3, look: Vec3, max: f32) -> Option<Aim> {
        let t = &self.packs.mats;
        let world = self.world.raycast(t, from, look, max);
        let mut far = world.map_or(max, |h| h.distance);
        let mut best = world.map(|hit| Aim { target: Target::World(hit.voxel), hit });
        if let Some((id, hit)) = self.bodies.raycast(t, from, look, far) {
            far = hit.distance;
            best = Some(Aim { target: Target::Body(id, hit.voxel), hit });
        }
        for b in &self.beasts {
            if self.held_beast() != Some(b.number)
                && let Some(distance) = creatures::ray_meets(&b.walker, from, look, far)
            {
                far = distance;
                let hit = Hit { voxel: IVec3::ZERO, normal: IVec3::ZERO, distance, mat: Mat::AIR };
                best = Some(Aim { target: Target::Beast(b.number), hit });
            }
        }
        if let Some((distance, id)) = self.critter_on_ray(from, look, far) {
            let hit = Hit { voxel: IVec3::ZERO, normal: IVec3::ZERO, distance, mat: Mat::AIR };
            best = Some(Aim { target: Target::Critter(id), hit });
        }
        best
    }

    /// Safety colours of the blocks around a point.
    pub fn support_view(&self, center: Vec3) -> SupportView {
        let min_leaf = self.world.info().voxel_at(center) / 4 - 16;
        self.reach.view(&self.world, &self.packs.mats, min_leaf, UVec3::splat(SupportView::MAX_SIZE))
    }

    /// Safety of a block if it were placed now: 0 = safe, 254 = at the limit, 255 = it would fall.
    pub fn preview_level(&self, leaf: IVec3, shape: BlockShape, turn: u8, mat: Mat) -> u8 {
        self.reach.level_if_placed(&self.world, &self.packs.mats, leaf, shape.mask(turn), mat)
    }

    pub fn stats(&self) -> Stats {
        Stats {
            bodies: self.bodies.len(),
            waiting_pieces: self.pieces.waiting(),
            cells: self.cells.active(),
            cells_waiting: self.cells.waiting(),
            burning: self.burning().len(),
            items: self.items.len(),
            beasts: self.beasts.len(),
            undo_steps: self.undo.len(),
        }
    }

    /// True when nothing moves by itself any more: no falling piece, no waiting work, no
    /// moving sand or water, no fire. A kept body (the awake Heart) does not count.
    pub fn calm(&self) -> bool {
        self.bodies.len() <= self.kept_bodies()
            && !self.reach.busy()
            && self.pieces.waiting() == 0
            && self.cells.active() == 0
            && self.burning().is_empty()
            && self.items.is_empty()
            && self.log.rules.is_empty()
    }

    /// Takes over changed packs while the game runs. Read them with `keep = Some(sim.mats())`.
    pub fn reload_packs(&mut self, packs: PackSet) {
        self.packs = packs;
        self.reach.refresh(&self.world, &self.packs.mats);
    }

    /// Takes over the parts of the packs that `tp_data` does not read: adventure rules,
    /// contraptions and scripts. A new `Sim` has those that are built in.
    pub fn set_addons(&mut self, addons: Addons) {
        self.machines.set_defs(addons.parts.clone());
        self.mods.take(&addons);
        self.addons = addons;
        self.ready_life();
    }

    pub fn addons(&self) -> &Addons {
        &self.addons
    }

    /// The most common material of some voxels of the world, and their middle.
    fn describe(&self, voxels: impl Iterator<Item = (IVec3, Mat)>) -> Option<(Vec3, Mat, u32)> {
        let info = self.world.info();
        let (mut sum, mut n, mut each) = (Vec3::ZERO, 0u32, [0u32; 256]);
        for (v, m) in voxels {
            sum += info.center(v);
            n += 1;
            each[m.0 as usize] += 1;
        }
        let most = (0..256).rev().max_by_key(|&i| each[i])?;
        (n > 0).then(|| (sum / n as f32, Mat(most as u8), n))
    }
}

/// A step from a voxel to its neighbour as a unit vector in the metres of the same grid.
pub fn way_of(info: &WorldInfo, v: IVec3, step: IVec3) -> Vec3 {
    if !info.is_planet() && !matches!(info.shape, tp_core::WorldShape::Patch(_)) {
        return step.as_vec3();
    }
    let f = info.frame(v);
    // A side of a voxel stands at a right angle to the two other ways, also where the ways
    // themselves are askew.
    let out = match step.abs().max_position() {
        0 => f.y.cross(f.z) * step.x as f32,
        1 => f.y * step.y as f32,
        _ => f.x.cross(f.y) * step.z as f32,
    };
    out.normalize_or(step.as_vec3())
}

/// The reverse for a free direction: how much of it goes along x, y and z of the addresses at
/// this voxel. The length does not matter.
pub fn along_grid(info: &WorldInfo, v: IVec3, dir: Vec3) -> Vec3 {
    if !info.is_planet() && !matches!(info.shape, tp_core::WorldShape::Patch(_)) {
        return dir;
    }
    let f = info.frame(v);
    let m = glam::Mat3::from_cols(f.x, f.y, f.z);
    if m.determinant().abs() < 1e-9 { dir } else { m.inverse() * dir }
}
