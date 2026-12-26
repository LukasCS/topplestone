//! Runs the simulation in steps of 1/60 second, at any number of pictures per second.
//!
//! A click must be seen in the same picture. So if a command waits and no step is due, one step
//! is taken early, and the clock is allowed to run up to one step ahead.

use crate::feed::Feed;
use crate::{Flow, Page, Part};
use bevy::platform::time::Instant;
use bevy::prelude::*;
use tp_render::VoxelScene;
use tp_sim::{Command, Event, STEP, Sim, StepOut};

/// If the simulation is slower than this, time slows down instead of stopping.
pub const MAX_STEPS: u32 = 4;

#[derive(Resource)]
pub struct Game {
    pub sim: Sim,
    out: StepOut,
    /// Everything that happened since the last picture.
    pub events: Vec<Event>,
    look: Option<Command>,
    walk: Option<Command>,
    queue: Vec<Command>,
    /// Seconds since the last step. Negative after an early step.
    late: f32,
    /// The player took over this world. Before that it is the background of the title.
    pub started: bool,
    /// `Goal::seconds` when the player took over.
    pub zero_seconds: f32,
    /// Slowest step of the last picture, in milliseconds.
    pub step_ms: f32,
    /// Steps taken for this picture.
    pub steps: u32,
}

impl Game {
    pub fn new(sim: Sim) -> Game {
        Game {
            sim,
            out: StepOut::default(),
            events: Vec::new(),
            look: None,
            walk: None,
            queue: Vec::new(),
            late: 0.0,
            started: false,
            zero_seconds: 0.0,
            step_ms: 0.0,
            steps: 0,
        }
    }

    /// Something the player did just now. It happens before the next picture.
    pub fn send(&mut self, c: Command) {
        self.queue.push(c);
    }

    pub fn look(&mut self, dir: Vec3) {
        self.look = Some(Command::Look { dir });
    }

    /// The wanted walk. A jump that was asked for is not lost if no step is due.
    pub fn walk(&mut self, dir: Vec3, run: bool, jump: bool, fly: bool) {
        let waits = matches!(self.walk, Some(Command::Move { jump: true, .. }));
        self.walk = Some(Command::Move { dir, run, jump: jump || waits, fly });
    }

    /// Where this picture lies between the steps, see `Trail::at`.
    pub fn between(&self) -> f32 {
        self.late / STEP
    }

    pub fn advance(&mut self, dt: f32, feed: &mut Feed, scene: &mut VoxelScene) {
        self.late = (self.late + dt).min(MAX_STEPS as f32 * STEP);
        (self.steps, self.step_ms) = (0, 0.0);
        loop {
            let early = !self.queue.is_empty() && self.late >= 0.0;
            if self.late < STEP * 0.999 && !early {
                break;
            }
            let mut cmds: Vec<Command> = self.look.take().into_iter().chain(self.walk.take()).collect();
            cmds.append(&mut self.queue);
            let start = Instant::now();
            self.sim.step(&cmds, &mut self.out);
            self.step_ms = self.step_ms.max(start.elapsed().as_secs_f32() * 1000.0);
            self.late -= STEP;
            self.steps += 1;
            self.events.append(&mut self.out.events.clone());
            feed.after_step(&self.sim, &self.out, scene);
        }
    }

    /// Steps until a save is allowed, at most two seconds. Parts that are about to fall would
    /// hang in the air after loading.
    pub fn settle(&mut self, feed: &mut Feed, scene: &mut VoxelScene) {
        for _ in 0..120 {
            if self.sim.can_save() {
                return;
            }
            self.late = STEP;
            self.advance(0.0, feed, scene);
        }
    }

    pub fn seconds(&self) -> f32 {
        (self.sim.goal().seconds - self.zero_seconds).max(0.0)
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Feed>();
    app.add_systems(Update, advance.in_set(Part::Play));
}

fn advance(
    time: Res<Time>,
    flow: Res<Flow>,
    game: Option<ResMut<Game>>,
    mut feed: ResMut<Feed>,
    mut scene: ResMut<VoxelScene>,
) {
    let Some(mut game) = game else { return };
    game.events.clear();
    // Behind the title the creatures walk about. A pause really stops everything.
    let runs = matches!(flow.page, Page::Play | Page::Pick) || !game.started;
    if runs {
        game.advance(time.delta_secs(), &mut feed, &mut scene);
    }
    feed.pose(game.between(), &mut scene);
}
