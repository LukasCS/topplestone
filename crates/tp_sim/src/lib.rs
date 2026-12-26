//! Ties the rules together: commands, order of work, undo, holding, goal (design chapters 11, 17.1).
//!
//! One [`Sim::step`] is 1/60 second. Every third step is also a world tick (20 per second).
//!
//! Order inside a step:
//! 1. commands (their voxels are in [`StepOut::bricks`] of the same step),
//! 2. on a world tick: sand, water, fire; blasts; damage to pieces; break rules; new pieces;
//!    the flowers of a raised Heart,
//! 3. thrown jars,
//! 4. physics of the pieces, then the player and the creatures,
//! 5. impacts and landings,
//! 6. the goal.
//!
//! Every voxel change goes through [`edits::Log`], because four readers need it: the break
//! rules, the sand and water rules, the physics and the drawing. They read at different times.

mod blasts;
mod creatures;
mod edits;
mod goal;
mod hands;
mod impact;
mod pieces;
mod player;
mod saving;
pub mod scenes;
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
    BlockShape, BodyId, Down, Fixture, Hit, Mat, MatTable, SupportView, VoxelGrid, Walker, voxel_center,
};
use tp_physics::{Bodies, PhysOut};

pub use blasts::{BLASTS_PER_TICK, MAX_ITEMS};
pub use goal::{QUAKE_RADIUS, QUAKE_SECONDS, RAISE_HEIGHT, WAKE_DROP};
pub use hands::MAX_CARRY;
pub use pieces::MAX_WAITING;
pub use tools::REACH_M;
pub use tp_break::Quake;
pub use tp_data::PackSet;
pub use tp_save::{SaveData, SaveError};
pub use tp_worldgen::{Landmarks, WorldSize};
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
    round: goal::Round,
    goal: Goal,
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
        let (world, marks) = tp_worldgen::generate(cfg.seed, cfg.size, &packs);
        Sim::with_world(cfg, packs, world, marks)
    }

    /// A simulation in any world: tests, scenes and later the workshop of modders. Places in
    /// `marks` that do not exist can stay at their default values.
    pub fn with_world(cfg: SimConfig, packs: PackSet, world: VoxelGrid, marks: Landmarks) -> Sim {
        let player = Walker::player(marks.player);
        let heart = marks.stones.first().map(|s| s.heart);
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
            round: goal::Round::new(&world, &packs.mats, &marks, heart),
            goal: Goal {
                heart: heart.map_or(HeartState::None, |at| HeartState::Asleep { at }),
                ..Goal::default()
            },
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
        self.steps += 1;
        if self.steps.is_multiple_of(STEPS_PER_TICK) {
            self.tick(out);
        }
        self.move_items();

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

        self.impacts(&phys, out);
        for &id in &phys.lost {
            self.lose_body(id, out);
        }
        for &id in &phys.rested {
            self.land(id, out);
        }
        self.phys = phys;
        self.goal_step(out);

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

    fn down(&self, at: Vec3) -> Down {
        tp_core::down_at(self.world.info(), at)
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

    /// Middle of the Heart in the world, wherever it is. `None` = no Heart or lost.
    pub fn heart_place(&self) -> Option<Vec3> {
        let middle = Vec3::splat(tp_core::VOXEL_M);
        match self.goal.heart {
            HeartState::Asleep { at } => Some(tp_core::voxel_corner(at) + middle),
            HeartState::Falling { body, at } => {
                let (pos, rot) = self.bodies.pose(body);
                Some(pos + rot * (tp_core::voxel_corner(at) + middle))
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
        best
    }

    /// Safety colours of the blocks around a point.
    pub fn support_view(&self, center: Vec3) -> SupportView {
        let min_leaf = tp_core::voxel_at(center) / 4 - 16;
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
        let heart = matches!(self.goal.heart, HeartState::Awake { .. }) as usize;
        self.bodies.len() <= heart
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

    /// The most common material of some voxels, and their middle.
    fn describe(voxels: impl Iterator<Item = (IVec3, Mat)>) -> Option<(Vec3, Mat, u32)> {
        let (mut sum, mut n, mut each) = (Vec3::ZERO, 0u32, [0u32; 256]);
        for (v, m) in voxels {
            sum += voxel_center(v);
            n += 1;
            each[m.0 as usize] += 1;
        }
        let most = (0..256).rev().max_by_key(|&i| each[i])?;
        (n > 0).then(|| (sum / n as f32, Mat(most as u8), n))
    }
}
