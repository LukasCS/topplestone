//! Which screen is shown, making and loading worlds, saving, hot reload of the packs.

use crate::feed::Feed;
use crate::hands::{Hands, Tool};
use crate::icons::{self, CORNER};
use crate::juice::{Banner, Juice};
use crate::models::{self, Model};
use crate::places::Places;
use crate::play::Game;
use crate::settings::Settings;
use crate::sounds::Cues;
use crate::view::{self, View};
use crate::work::{self, Work};
use crate::{GamePlugin, Part, web};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::window::WindowCloseRequested;
use std::path::PathBuf;
use tp_core::{BlockShape, Caps, Mat, VoxelGrid};
use tp_data::Watcher;
use tp_render::{Preparing, VoxelScene};
use tp_sim::{Addons, Command, Mode, PackSet, PlanetSize, Sim, SimConfig, WorldKind, WorldSize};

const AUTOSAVE_SECONDS: f32 = 120.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Page {
    /// Nothing but a line of text, while a world is made.
    #[default]
    Wait,
    Title,
    /// The list of saved worlds.
    Worlds,
    Options,
    Help,
    Pause,
    /// The packs, and switches for those with a script.
    Mods,
    /// Materials and shapes, while the world goes on.
    Pick,
    /// The bag and what can be made from it, while the world goes on.
    Bag,
    /// Parts of machines and whole buildings, while the world goes on.
    Machines,
    Play,
}

impl Page {
    /// The world goes on behind these pages.
    pub fn runs(self) -> bool {
        matches!(self, Page::Play | Page::Pick | Page::Bag | Page::Machines)
    }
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
    /// Pictures without waiting shaders, while the waiting page stays. `None` = no veil.
    veil: Option<u8>,
    /// What the waiting page says.
    pub wait_words: String,
    pub seed: Option<u64>,
    /// The kind of world that is made next.
    pub world: WorldKind,
    pub places: Option<Places>,
    watcher: Option<Watcher>,
    since_look: f32,
    since_save: f32,
    /// The place of the bag that was clicked last.
    pub picked: Option<usize>,
    /// Counts up when lists on a page changed, so that the page is made again.
    pub version: u32,
    pub debug: bool,
}

impl Flow {
    pub fn go(&mut self, page: Page) {
        if matches!(page, Page::Options | Page::Help | Page::Worlds | Page::Mods)
            && matches!(self.page, Page::Title | Page::Pause | Page::Play)
        {
            self.back = if self.page == Page::Play { Page::Pause } else { self.page };
        }
        self.page = page;
    }

    /// The other kind of world, for the switch on the title page.
    pub fn other_world(&self) -> WorldKind {
        match self.world {
            WorldKind::Planet(_) => WorldKind::Island(WorldSize::here()),
            WorldKind::Island(_) => WorldKind::Planet(PlanetSize::here()),
        }
    }

    pub fn go_back(&mut self) {
        self.page = match self.page {
            Page::Options | Page::Help | Page::Worlds | Page::Mods => self.back,
            Page::Pause | Page::Pick | Page::Bag | Page::Machines => Page::Play,
            Page::Play => Page::Pause,
            other => other,
        };
    }

    pub fn start(&mut self, job: Job) {
        self.page = Page::Wait;
        self.wait_words = match &job {
            Job::New { .. } if matches!(self.world, WorldKind::Planet(_)) => "Making the planet ...".into(),
            Job::New { .. } => "Making the island ...".into(),
            Job::Load { .. } => "Loading ...".into(),
        };
        self.version += 1;
        self.job = Some((job, 2));
    }

    fn packs(&self, keep: Option<&tp_core::MatTable>) -> PackSet {
        let set = self.places.as_ref().and_then(|p| p.packs()).map(|dir| PackSet::load_dir(&dir, keep));
        // A folder without the base game is of no use.
        set.filter(|s| s.mats.find("core:grass").is_some()).unwrap_or_else(PackSet::builtin)
    }

    /// Rules, machines and scripts of the packs on the disk. A new world has those that are
    /// built in.
    fn addons(&self, sim: &Sim) -> Option<Addons> {
        let dir = self.places.as_ref().and_then(|p| p.packs())?;
        Some(Addons::read_dir(&dir, sim.packs()))
    }
}

/// Pictures for the menus, made from the materials of the packs.
#[derive(Resource, Default)]
pub struct Art {
    pub tools: Vec<Handle<Image>>,
    pub frost_jar: Handle<Image>,
    pub mats: HashMap<Mat, Handle<Image>>,
    pub shapes: Vec<Handle<Image>>,
    /// Things of the bag, by their key.
    pub things: HashMap<String, Handle<Image>>,
    /// What the tool for machines can do, by `Work::word`.
    pub works: HashMap<String, Handle<Image>>,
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
            Model::Wheel,
        ];
        let tools = tools.map(|m| model(m, 56)).to_vec();
        let frost_jar = model(Model::Jar { cold: true }, 56);
        let can = |m: &Mat| crate::hands::can_build(sim, *m);
        let mats = t.iter().map(|m| m.0).filter(can).map(|m| (m, model(Model::Block(m, BlockShape::Cube, 0), 48)));
        let mats: HashMap<Mat, Handle<Image>> = mats.collect();
        let stone = models::mat(t, "core:old_stone");
        let shapes = BlockShape::ALL.map(|s| files.add(icons::draw(&view::shape_icon(s, stone), t, CORNER, 48, 48)));
        let title = files.add(icons::draw(&models::title(t), t, icons::FRONT, 1100, 190));
        let mut picture = |g: &VoxelGrid| files.add(icons::draw(g, t, CORNER, 48, 48));
        let rules = sim.rules();
        let keys = rules.items.keys().chain(rules.tools.keys()).chain(rules.stations.keys());
        let mut things: HashMap<String, Handle<Image>> =
            keys.map(|k| (k.clone(), picture(&crate::things::model(k, rules, t).grid))).collect();
        things.extend(mats.iter().map(|(m, image)| (t.get(*m).key.clone(), image.clone())));
        let works = Work::all(sim).into_iter().map(|w| (w.word(), picture(&work::model(sim, &w)))).collect();
        Art { tools, frost_jar, mats, shapes: shapes.to_vec(), things, works, title }
    }

    /// The copier has a new building.
    pub fn copied(&mut self, sim: &Sim, files: &mut Assets<Image>) {
        let w = Work::Stamp(tp_sim::REST_NAME.into());
        self.works.insert(w.word(), files.add(icons::draw(&work::model(sim, &w), sim.mats(), CORNER, 48, 48)));
    }
}

pub(crate) fn build(app: &mut App, plugin: &GamePlugin) {
    let settings = Settings::read(plugin.places.as_ref());
    let watcher = plugin.places.as_ref().and_then(|p| p.packs()).map(|dir| Watcher::new(&dir));
    let mut flow = Flow {
        seed: plugin.seed,
        world: plugin.world.unwrap_or_default(),
        veil: plugin.veil.then_some(0),
        places: plugin.places.clone(),
        watcher,
        ..Flow::default()
    };
    flow.start(Job::New { seed: plugin.seed.unwrap_or_else(web::fresh_number), play: false });
    app.insert_resource(flow)
        .insert_resource(settings)
        .init_resource::<Art>()
        .add_message::<WindowCloseRequested>()
        .add_systems(Update, (keys, work, reload, news, autosave).chain().in_set(Part::Flow))
        .add_systems(Last, save_at_the_end);
}

/// Lines that scripts write, and the picture of a building that was copied.
fn news(
    game: Option<ResMut<Game>>,
    mut juice: ResMut<Juice>,
    art: Option<ResMut<Art>>,
    mut files: ResMut<Assets<Image>>,
) {
    let (Some(mut game), Some(mut art)) = (game, art) else { return };
    for m in game.sim.take_script_messages() {
        juice.say(format!("{}: {}", m.pack, m.text));
    }
    let copied = |e: &tp_sim::Event| matches!(e, tp_sim::Event::Message(t) if t.starts_with("Copied:"));
    if game.events.iter().any(copied) {
        art.copied(&game.sim, &mut files);
    }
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

/// The player takes over the world that is shown. `mode` = `None` keeps that of a save.
pub fn begin(flow: &mut Flow, game: &mut Game, hands: &mut Hands, juice: &mut Juice, mode: Option<Mode>) {
    if let Some(mode) = mode
        && mode != game.sim.mode()
    {
        game.send(Command::SetMode { mode });
    }
    game.started = true;
    game.zero_seconds = game.sim.goal().seconds;
    hands.enter(&game.sim);
    flow.page = Page::Play;
    flow.since_save = 0.0;
    let text = match mode {
        Some(Mode::Adventure) => {
            "Hit trees and stones, then press Tab and make a tool.\nBuild a roof before it gets dark. Something comes at night."
        }
        _ => "Or build what you like. Everything breaks, and everything can be built with.",
    };
    juice.banner = Banner { title: "Topple theirs. Raise yours.".into(), text: text.into(), left: 7.0 };
}

/// The waiting page stays until the graphics card has all its programs, at most two minutes.
fn lift_veil(flow: &mut Flow, preparing: Option<&Preparing>, dt: f32, since: &mut f32) -> bool {
    let (Some(calm), Some(p)) = (flow.veil, preparing) else { return true };
    *since += dt;
    let calm = if p.waiting() == 0 { calm + 1 } else { 0 };
    if calm > 10 || *since > 120.0 {
        flow.veil = None;
        return true;
    }
    flow.veil = Some(calm);
    if *since > 1.5 && !flow.wait_words.starts_with("Prep") {
        flow.wait_words = "Preparing the pictures ...\nOnly the first start takes this long.".into();
        flow.version += 1;
    }
    false
}

fn work(
    mut flow: ResMut<Flow>,
    mut shown: Shown,
    mut art: ResMut<Art>,
    mut files: ResMut<Assets<Image>>,
    game: Option<ResMut<Game>>,
    preparing: Option<Res<Preparing>>,
    time: Res<Time>,
    mut since: Local<f32>,
    mut commands: Commands,
) {
    match &mut flow.job {
        None => {
            // The world is made and drawn behind the page.
            if flow.page == Page::Wait && flow.veil.is_some() {
                if !lift_veil(&mut flow, preparing.as_deref(), time.delta_secs(), &mut since) {
                    return;
                }
                flow.page = Page::Title;
            }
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
            let cfg = SimConfig { seed: *seed, world: flow.world, mode: Mode::Free, caps: Caps::here() };
            Some(Sim::new(cfg, packs))
        }
        Job::Load { dir } => match tp_save::read_latest(dir) {
            Ok(Some(save)) => Sim::from_save(save, packs, Caps::here()).map_err(|e| words.push(e.to_string())).ok(),
            Ok(None) => {
                words.push("There is no save of this world.".into());
                None
            }
            Err(e) => {
                words.push(e.to_string());
                None
            }
        },
    };
    let Some(mut sim) = made else {
        // The old world is still there.
        flow.page = if game.as_ref().is_some_and(|g| g.started) { Page::Pause } else { Page::Title };
        words.iter().for_each(|w| shown.juice.say(format!("Loading did not work: {w}")));
        flow.version += 1;
        return;
    };
    if let Some(a) = flow.addons(&sim) {
        sim.set_addons(a);
    }
    flow.world = sim.config().world;
    let problems = problems.into_iter().chain(sim.addons().problems.iter().map(|p| p.to_string()));
    let problems: Vec<String> = problems.collect();
    shown.world(&sim);
    *art = Art::make(&sim, &mut files);
    let mut new = Game::new(sim);
    // The veil is taken away later, see above.
    flow.page = if flow.veil.is_some() { Page::Wait } else { Page::Title };
    match job {
        Job::New { play: true, .. } => {
            begin(&mut flow, &mut new, &mut shown.hands, &mut shown.juice, Some(Mode::Free));
        }
        Job::Load { .. } => {
            begin(&mut flow, &mut new, &mut shown.hands, &mut shown.juice, None);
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
    hands: Res<Hands>,
    mut cues: ResMut<Cues>,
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
            Page::Play if hands.tool == Tool::Machines => flow.go(Page::Machines),
            Page::Play if game.sim.mode() == Mode::Adventure => flow.go(Page::Bag),
            Page::Play => flow.go(Page::Pick),
            Page::Pick | Page::Bag | Page::Machines => flow.go(Page::Play),
            _ => {}
        }
        match flow.page {
            Page::Bag => cues.play(tp_sound::Sound::BagOpen, 1.0),
            Page::Play => cues.play(tp_sound::Sound::BagClose, 0.7),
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
        let dir = p.save_of(game.sim.config().world, game.sim.config().seed);
        flow.start(Job::Load { dir });
    }
}

/// Saves the world and returns what to tell the player.
pub fn save(flow: &mut Flow, game: &mut Game, feed: &mut Feed, scene: &mut VoxelScene) -> String {
    let Some(places) = flow.places.clone() else {
        return "The browser version cannot save.".into();
    };
    flow.since_save = 0.0;
    game.settle(feed, scene);
    let dir = places.save_of(game.sim.config().world, game.sim.config().seed);
    match tp_save::write_file(&dir, &game.sim.to_save()) {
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

/// Changed pack files are used at once: colours, rules and scripts now, plants in the next new
/// world.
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
    if let Some(a) = flow.addons(&game.sim) {
        for p in a.problems.iter().take(4) {
            shown.juice.say(p.to_string());
        }
        game.sim.set_addons(a);
    }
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
        f.page = Page::Bag;
        f.go_back();
        assert_eq!(f.page, Page::Play);
    }
}
