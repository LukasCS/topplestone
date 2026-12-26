//! Which screen is shown, making and loading islands, saving, hot reload of the packs.

use crate::feed::Feed;
use crate::hands::Hands;
use crate::icons::{self, CORNER};
use crate::juice::{Banner, Juice};
use crate::models::{self, Model};
use crate::places::Places;
use crate::play::Game;
use crate::settings::Settings;
use crate::view::{self, View};
use crate::{GamePlugin, Part, web};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::window::WindowCloseRequested;
use std::path::PathBuf;
use tp_core::{BlockShape, Caps, Mat};
use tp_data::Watcher;
use tp_render::VoxelScene;
use tp_sim::{PackSet, Sim, SimConfig, WorldSize};

const AUTOSAVE_SECONDS: f32 = 120.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Page {
    /// Nothing but a line of text, while an island is made.
    #[default]
    Wait,
    Title,
    /// The list of saved islands.
    Islands,
    Options,
    Help,
    Pause,
    /// Materials and shapes, while the world goes on.
    Pick,
    Play,
}

/// Work that takes about a second. It starts two pictures later, so that the text is seen.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    New { seed: u64, play: bool },
    Load { dir: PathBuf },
}

#[derive(Resource, Default)]
pub struct Flow {
    pub page: Page,
    /// Where the way back from options and help leads.
    back: Page,
    job: Option<(Job, u8)>,
    /// Pictures of the first island until the page around the game takes its waiting text away.
    /// The browser stops for a moment while it prepares the shaders; nobody should see that.
    ready_in: Option<u8>,
    pub seed: Option<u64>,
    pub size: Option<WorldSize>,
    pub places: Option<Places>,
    watcher: Option<Watcher>,
    since_look: f32,
    since_save: f32,
    /// Counts up when lists on a page changed, so that the page is made again.
    pub version: u32,
    pub debug: bool,
}

impl Flow {
    pub fn go(&mut self, page: Page) {
        if matches!(page, Page::Options | Page::Help | Page::Islands)
            && matches!(self.page, Page::Title | Page::Pause | Page::Play)
        {
            self.back = if self.page == Page::Play { Page::Pause } else { self.page };
        }
        self.page = page;
    }

    pub fn go_back(&mut self) {
        self.page = match self.page {
            Page::Options | Page::Help | Page::Islands => self.back,
            Page::Pause | Page::Pick => Page::Play,
            Page::Play => Page::Pause,
            other => other,
        };
    }

    pub fn start(&mut self, job: Job) {
        self.page = Page::Wait;
        self.job = Some((job, 2));
    }

    fn packs(&self, keep: Option<&tp_core::MatTable>) -> PackSet {
        let set = self.places.as_ref().and_then(|p| p.packs()).map(|dir| PackSet::load_dir(&dir, keep));
        // A folder without the base game is of no use.
        set.filter(|s| s.mats.find("core:grass").is_some()).unwrap_or_else(PackSet::builtin)
    }
}

/// Pictures for the menus, made from the materials of the packs.
#[derive(Resource, Default)]
pub struct Art {
    pub tools: Vec<Handle<Image>>,
    pub frost_jar: Handle<Image>,
    pub mats: HashMap<Mat, Handle<Image>>,
    pub shapes: Vec<Handle<Image>>,
    pub title: Handle<Image>,
}

impl Art {
    fn make(sim: &Sim, files: &mut Assets<Image>) -> Art {
        let t = sim.mats();
        let planks = models::mat(t, "core:planks");
        let mut model = |m: Model, px: u32| files.add(icons::draw(&m.build(t).grid, t, CORNER, px, px));
        let tools = [
            Model::Hand,
            Model::Pick,
            Model::Block(planks, BlockShape::Cube, 0),
            Model::Chisel(planks),
            Model::Jar { cold: false },
            Model::Torch,
            Model::Bucket,
        ];
        let tools = tools.map(|m| model(m, 56)).to_vec();
        let frost_jar = model(Model::Jar { cold: true }, 56);
        let can = |m: &Mat| crate::hands::can_build(sim, *m);
        let mats = t.iter().map(|m| m.0).filter(can).map(|m| (m, model(Model::Block(m, BlockShape::Cube, 0), 48)));
        let mats = mats.collect();
        let stone = models::mat(t, "core:old_stone");
        let shapes = BlockShape::ALL.map(|s| files.add(icons::draw(&view::shape_icon(s, stone), t, CORNER, 48, 48)));
        let title = files.add(icons::draw(&models::title(t), t, icons::FRONT, 1100, 190));
        Art { tools, frost_jar, mats, shapes: shapes.to_vec(), title }
    }
}

pub(crate) fn build(app: &mut App, plugin: &GamePlugin) {
    let settings = Settings::read(plugin.places.as_ref());
    let watcher = plugin.places.as_ref().and_then(|p| p.packs()).map(|dir| Watcher::new(&dir));
    let mut flow = Flow {
        seed: plugin.seed,
        size: plugin.size,
        places: plugin.places.clone(),
        watcher,
        ..Flow::default()
    };
    flow.start(Job::New { seed: plugin.seed.unwrap_or_else(web::fresh_number), play: false });
    app.insert_resource(flow)
        .insert_resource(settings)
        .init_resource::<Art>()
        .add_message::<WindowCloseRequested>()
        .add_systems(Update, (keys, work, reload, autosave).chain().in_set(Part::Flow))
        .add_systems(Last, save_at_the_end);
}

/// Everything that has to know about a new world.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Shown<'w> {
    feed: ResMut<'w, Feed>,
    scene: ResMut<'w, VoxelScene>,
    view: ResMut<'w, View>,
    juice: ResMut<'w, Juice>,
    hands: ResMut<'w, Hands>,
}

impl Shown<'_> {
    fn world(&mut self, sim: &Sim) {
        self.view.clear(&mut self.scene);
        self.juice.clear(&mut self.scene);
        self.feed.reset(sim, &mut self.scene);
        self.hands.enter(sim);
    }
}

/// The player takes over the world that is shown.
pub fn begin(flow: &mut Flow, game: &mut Game, hands: &mut Hands, juice: &mut Juice) {
    game.started = true;
    game.zero_seconds = game.sim.goal().seconds;
    hands.enter(&game.sim);
    flow.page = Page::Play;
    flow.since_save = 0.0;
    juice.banner = Banner {
        title: "Topple theirs. Raise yours.".into(),
        text: "Or build what you like. Everything breaks, and everything can be built with.".into(),
        left: 7.0,
    };
}

fn work(
    mut flow: ResMut<Flow>,
    mut shown: Shown,
    mut art: ResMut<Art>,
    mut files: ResMut<Assets<Image>>,
    game: Option<ResMut<Game>>,
    mut commands: Commands,
) {
    match &mut flow.job {
        None => {
            match flow.ready_in {
                Some(0) => {
                    flow.ready_in = None;
                    web::say_ready();
                }
                Some(n) => flow.ready_in = Some(n - 1),
                None => {}
            }
            return;
        }
        Some((_, wait @ 1..)) => {
            *wait -= 1;
            return;
        }
        Some(_) => {}
    }
    let Some((job, _)) = flow.job.take() else { return };
    let packs = flow.packs(None);
    let problems: Vec<String> = packs.problems.iter().map(|p| p.to_string()).collect();
    let mut words = Vec::new();
    let made = match &job {
        Job::New { seed, .. } => {
            let size = flow.size.unwrap_or(WorldSize::here());
            Some(Sim::new(SimConfig { seed: *seed, size, caps: Caps::here() }, packs))
        }
        Job::Load { dir } => match tp_save::read_latest(dir) {
            Ok(Some(save)) => Sim::from_save(save, packs, Caps::here()).map_err(|e| words.push(e.to_string())).ok(),
            Ok(None) => {
                words.push("There is no save of this island.".into());
                None
            }
            Err(e) => {
                words.push(e.to_string());
                None
            }
        },
    };
    let Some(sim) = made else {
        // The old world is still there.
        flow.page = if game.as_ref().is_some_and(|g| g.started) { Page::Pause } else { Page::Title };
        words.iter().for_each(|w| shown.juice.say(format!("Loading did not work: {w}")));
        flow.version += 1;
        return;
    };
    shown.world(&sim);
    *art = Art::make(&sim, &mut files);
    let mut new = Game::new(sim);
    flow.page = Page::Title;
    match job {
        Job::New { play: true, .. } => begin(&mut flow, &mut new, &mut shown.hands, &mut shown.juice),
        Job::Load { .. } => {
            begin(&mut flow, &mut new, &mut shown.hands, &mut shown.juice);
            // The clock of the round goes on.
            new.zero_seconds = 0.0;
            shown.juice.banner = Banner::default();
            shown.juice.say("Welcome back.");
        }
        Job::New { .. } => {}
    }
    problems.iter().take(4).for_each(|p| shown.juice.say(p.clone()));
    match game {
        Some(mut old) => *old = new,
        None => commands.insert_resource(new),
    }
    flow.version += 1;
    flow.ready_in = Some(20);
}

fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut flow: ResMut<Flow>,
    mut settings: ResMut<Settings>,
    mut juice: ResMut<Juice>,
    mut feed: ResMut<Feed>,
    mut scene: ResMut<VoxelScene>,
    game: Option<ResMut<Game>>,
) {
    let Some(mut game) = game else { return };
    if flow.page == Page::Wait {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        flow.go_back();
    }
    if keys.just_pressed(KeyCode::Tab) {
        match flow.page {
            Page::Play => flow.go(Page::Pick),
            Page::Pick => flow.go(Page::Play),
            _ => {}
        }
    }
    if keys.just_pressed(KeyCode::F1) || keys.just_pressed(KeyCode::KeyH) {
        match flow.page {
            Page::Help => flow.go_back(),
            Page::Play | Page::Pause | Page::Title => flow.go(Page::Help),
            _ => {}
        }
    }
    if keys.just_pressed(KeyCode::F2) {
        settings.hints ^= true;
    }
    if keys.just_pressed(KeyCode::F3) {
        flow.debug ^= true;
    }
    if !game.started || flow.places.is_none() {
        return;
    }
    if keys.just_pressed(KeyCode::F5) {
        juice.say(save(&mut flow, &mut game, &mut feed, &mut scene));
    }
    if keys.just_pressed(KeyCode::F9)
        && let Some(p) = &flow.places
    {
        let dir = p.island(game.sim.config().seed);
        flow.start(Job::Load { dir });
    }
}

/// Saves the island and returns what to tell the player.
pub fn save(flow: &mut Flow, game: &mut Game, feed: &mut Feed, scene: &mut VoxelScene) -> String {
    let Some(places) = flow.places.clone() else {
        return "The browser version cannot save.".into();
    };
    flow.since_save = 0.0;
    game.settle(feed, scene);
    match tp_save::write_file(&places.island(game.sim.config().seed), &game.sim.to_save()) {
        Ok(_) => "Saved.".into(),
        Err(e) => format!("Saving did not work: {e}"),
    }
}

fn autosave(
    time: Res<Time>,
    mut flow: ResMut<Flow>,
    game: Option<ResMut<Game>>,
    mut feed: ResMut<Feed>,
    mut scene: ResMut<VoxelScene>,
    mut juice: ResMut<Juice>,
) {
    let Some(mut game) = game else { return };
    if !game.started || flow.page != Page::Play || flow.places.is_none() {
        return;
    }
    flow.since_save += time.delta_secs();
    // Wait for a quiet moment, but not for ever.
    let late = flow.since_save > AUTOSAVE_SECONDS + 30.0;
    if flow.since_save > AUTOSAVE_SECONDS && (late || game.sim.can_save()) {
        let words = save(&mut flow, &mut game, &mut feed, &mut scene);
        if words != "Saved." {
            juice.say(words);
        }
    }
}

fn save_at_the_end(
    mut closed: MessageReader<WindowCloseRequested>,
    mut exit: MessageReader<AppExit>,
    mut flow: ResMut<Flow>,
    settings: Res<Settings>,
    game: Option<ResMut<Game>>,
    mut feed: ResMut<Feed>,
    mut scene: ResMut<VoxelScene>,
    mut done: Local<bool>,
) {
    let ends = closed.read().count() + exit.read().count() > 0;
    if !ends || std::mem::replace(&mut *done, true) {
        return;
    }
    let Some(places) = flow.places.clone() else { return };
    if let Err(e) = settings.write(&places) {
        warn!("the settings were not saved: {e}");
    }
    if let Some(mut game) = game.filter(|g| g.started) {
        let words = save(&mut flow, &mut game, &mut feed, &mut scene);
        if words != "Saved." {
            warn!("{words}");
        }
    }
}

/// Changed pack files are used at once: colours and rules now, plants in the next new island.
fn reload(
    time: Res<Time>,
    mut flow: ResMut<Flow>,
    game: Option<ResMut<Game>>,
    mut shown: Shown,
    mut art: ResMut<Art>,
    mut files: ResMut<Assets<Image>>,
) {
    let (Some(mut game), flow) = (game, &mut *flow) else { return };
    let Some(watcher) = &mut flow.watcher else { return };
    flow.since_look += time.delta_secs();
    if flow.since_look < 0.5 || flow.page == Page::Wait {
        return;
    }
    flow.since_look = 0.0;
    if !watcher.changed() {
        return;
    }
    let packs = PackSet::load_dir(watcher.dir(), Some(game.sim.mats()));
    if packs.mats.find("core:grass").is_none() {
        shown.juice.say("The packs could not be read. The old ones stay.");
        return;
    }
    shown.juice.say("The packs changed and were read again.");
    for p in packs.problems.iter().take(4) {
        shown.juice.say(p.to_string());
    }
    game.sim.reload_packs(packs);
    let (look, tool) = (shown.hands.look(&game.sim), shown.hands.tool);
    shown.view.clear(&mut shown.scene);
    shown.feed.reset(&game.sim, &mut shown.scene);
    shown.hands.face(&game.sim, look);
    shown.hands.tool = tool;
    *art = Art::make(&game.sim, &mut files);
    flow.version += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_way_back() {
        let mut f = Flow { page: Page::Title, ..Flow::default() };
        f.go(Page::Options);
        f.go_back();
        assert_eq!(f.page, Page::Title);
        f.page = Page::Play;
        f.go_back();
        assert_eq!(f.page, Page::Pause);
        f.go(Page::Help);
        f.go_back();
        assert_eq!(f.page, Page::Pause);
        f.go_back();
        assert_eq!(f.page, Page::Play);
        // Help from inside the game leads to the pause, never straight back into a fall.
        f.go(Page::Help);
        f.go_back();
        assert_eq!(f.page, Page::Pause);
    }
}
