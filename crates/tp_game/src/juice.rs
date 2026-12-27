//! Turns events into things to see, hear and feel: crumbs, dust, shaking, light, words.

use crate::play::Game;
use crate::sounds::{Cues, stuff};
use crate::{Flow, Page, Part, feed::Feed, hands::Hands, plan};
use bevy::prelude::*;
use tp_core::{BodyId, Cause, Mat, VOXEL_M, hash01};
use tp_render::{Burst, CrumbKind, Crumbs, Glow, GridHandle, GridStyle, VoxelScene};
use tp_sim::tp_adventure::adventure::Event as Life;
use crate::hud::{name_of, some_of};
use tp_sim::tp_adventure::vitals::Cause as Harm;
use tp_sim::tp_contraption::Event as Machine;
use tp_sim::{Event, Mode, Power, Sim};
use tp_sound::Sound;

/// Seconds that a line of text stays.
pub const SAY_SECONDS: f32 = 6.0;
const SAY_MOST: usize = 5;
const SQUASH_SECONDS: f32 = 0.16;

struct Flash {
    light: Glow,
    left: f32,
    of: f32,
}

/// A copy of a placed block that is a little too large at first and settles into its place.
struct Squash {
    grid: GridHandle,
    age: f32,
}

/// The large words in the middle of the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Banner {
    pub title: String,
    pub text: String,
    pub left: f32,
}

#[derive(Resource, Default)]
pub struct Juice {
    /// 0 to 1, fades by itself.
    pub shake: f32,
    /// 0 to 1: how far the player lies on the ground.
    pub fallen: f32,
    flashes: Vec<Flash>,
    squash: Vec<Squash>,
    /// Texts with the seconds they have left, oldest first.
    pub said: Vec<(String, f32)>,
    pub banner: Banner,
    /// Texts that mods put into the world: text, place, seconds left.
    pub signs: Vec<(String, Vec3, f32)>,
    /// What went into the bag just now: key, count, seconds left. For the screen.
    pub got: Vec<(String, u32, f32)>,
    /// 0 to 1: red edges of the screen after a wound.
    pub hurt: f32,
    made: i32,
    stepped: f32,
}

/// What each power does, for the moment when it is won and for the list of keys.
pub fn power_text(p: Power) -> (&'static str, &'static str) {
    match p {
        Power::Rope => ("Rope of the Meadow", "It pulls you to the place you look at, or a light piece to you."),
        Power::WindHorn => ("Wind Horn of the Dunes", "It blows loose things, creatures and fire away."),
        Power::GreenHand => ("Green Hand of the Jungle", "A tree grows where you point."),
        Power::FrostBreath => ("Frost Breath", "Water and sea in front of you turn to ice."),
        Power::SeaLung => ("Sea Lung of the Lagoon", "You never run out of breath and swim fast. It always works."),
        Power::QuakeHammer => ("Quake Hammer of the Ashland", "One blow breaks a deep hole."),
    }
}

impl Juice {
    /// Shows a line of text. The same line again only stays longer.
    pub fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.said.retain(|s| s.0 != text);
        self.said.push((text, SAY_SECONDS));
        let extra = self.said.len().saturating_sub(SAY_MOST);
        self.said.drain(..extra);
    }

    pub fn flashes(&self) -> impl Iterator<Item = Glow> + '_ {
        self.flashes.iter().map(|f| {
            let s = (f.left / f.of).clamp(0.0, 1.0);
            Glow { color: f.light.color.map(|c| c * s * s), ..f.light }
        })
    }

    fn flash(&mut self, at: Vec3, color: [f32; 3], radius: f32, seconds: f32) {
        self.flashes.push(Flash { light: Glow { at, color, radius }, left: seconds, of: seconds });
    }

    fn random(&mut self) -> f32 {
        self.made = self.made.wrapping_add(1);
        hash01(17, 1, IVec3::new(self.made, 0, 0), 3)
    }

    /// Another world: nothing of the old one stays.
    pub fn clear(&mut self, scene: &mut VoxelScene) {
        for s in self.squash.drain(..) {
            scene.remove_grid(s.grid);
        }
        *self = Juice::default();
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Juice>();
    app.add_systems(Update, (react, fade).chain().in_set(Part::Show));
}

/// How strongly something at this distance is felt.
fn felt(at: Vec3, eye: Vec3, metres: f32) -> f32 {
    (1.0 - at.distance(eye) / metres).max(0.0)
}

#[allow(clippy::too_many_arguments)]
fn react(
    flow: Res<Flow>,
    time: Res<Time>,
    game: Option<Res<Game>>,
    feed: Res<Feed>,
    mut hands: ResMut<Hands>,
    mut juice: ResMut<Juice>,
    mut cues: ResMut<Cues>,
    mut crumbs: ResMut<Crumbs>,
    mut scene: ResMut<VoxelScene>,
) {
    let Some(game) = game else { return };
    let (sim, j, cues) = (&game.sim, &mut *juice, &mut *cues);
    let eye = feed.eye(game.between());
    cues.ear = eye;
    // Behind the title only pictures, no words and sounds.
    let title = !game.started;
    let color = |m: Mat| sim.mats().get(m).color_a;
    let up = sim.player().up;
    let info = sim.world().info();
    let mut burst = |kind, at, radius, color, count: f32, speed| {
        crumbs.burst(Burst { kind, at, radius, color, count: count.max(1.0) as u32, speed });
    };

    for e in game.events.iter() {
        match e {
            Event::Message(text) if !title => j.say(text.clone()),
            Event::Broke { at, mat, voxels } => {
                let n = (*voxels as f32).sqrt();
                burst(CrumbKind::Chips, *at, 0.12 * n.min(8.0), color(*mat), (n * 4.0).min(60.0), 2.6);
                if *voxels > 12 {
                    burst(CrumbKind::Dust, *at, 0.15 * n.min(10.0), color(*mat), (n * 0.6).min(14.0), 0.9);
                }
                if !title {
                    cues.play_at(Sound::Hit(stuff(sim, *mat)), 0.55, *at, 12.0);
                }
            }
            Event::Placed { at, mat, voxels } => {
                cues.play_at(Sound::Place(stuff(sim, *mat)), 0.6, *at, 12.0);
                let n = (*voxels as f32 / 16.0).clamp(1.0, 24.0);
                burst(CrumbKind::Dust, *at, 0.4, [210, 200, 185], n * 1.5, 0.8);
                squash(j, sim, &mut scene, *at, *mat, *voxels);
            }
            Event::Loose { at, mat, voxels, cause } => {
                let n = (*voxels as f32).cbrt();
                burst(CrumbKind::Dust, *at, 0.1 * n, color(*mat), (n * 1.2).min(40.0), 1.0);
                burst(CrumbKind::Chips, *at, 0.1 * n, color(*mat), (n * 2.0).min(60.0), 1.5);
                if *voxels >= 32 && !matches!(cause, Cause::Blast) && !title {
                    let gain = (0.25 + *voxels as f32 / 6000.0).min(1.0);
                    cues.play_at(Sound::Crack(stuff(sim, *mat)), gain, *at, 18.0 + n);
                }
            }
            Event::Hit { at, mat, energy } => {
                if *energy <= 0.0 {
                    if !title {
                        cues.play_at(Sound::Hit(stuff(sim, *mat)), 0.35, *at, 10.0);
                    }
                    let metal = sim.mats().get(*mat).sound == "metal";
                    let kind = if metal { CrumbKind::Spark } else { CrumbKind::Chips };
                    burst(kind, *at, 0.1, color(*mat), 4.0, 2.0);
                    continue;
                }
                let force = (energy / 40_000.0).cbrt().min(3.0);
                burst(CrumbKind::Dust, *at, 0.3 + force * 0.5, color(*mat), 3.0 + force * 8.0, 1.5);
                if !title {
                    cues.play_at(Sound::Thud(stuff(sim, *mat)), (0.15 + force * 0.4).min(1.0), *at, 10.0 + force * 12.0);
                }
                j.shake = j.shake.max(0.35 * force.min(1.6) * felt(*at, eye, 45.0));
            }
            Event::Landed { at, mat, voxels } => {
                let n = (*voxels as f32).cbrt();
                burst(CrumbKind::Dust, *at, 0.14 * n, color(*mat), (n * 3.0).min(120.0), 0.4 + n * 0.05);
                if *voxels > 64 && !title {
                    cues.play_at(Sound::Thud(stuff(sim, *mat)), (n / 28.0).min(0.8), *at, 8.0 + n);
                }
                j.shake = j.shake.max((n / 40.0).min(0.7) * felt(*at, eye, 50.0));
            }
            Event::Blast { at, radius, cold: true } => {
                burst(CrumbKind::Dust, *at, radius * 0.7, [225, 240, 250], 90.0, 4.0);
                burst(CrumbKind::Chips, *at, radius * 0.4, [185, 220, 245], 60.0, 6.0);
                j.flash(*at, [1.6, 3.0, 5.0], radius * 5.0, 0.5);
                cues.play_at(Sound::Hit(tp_sound::Stuff::Glass), 1.0, *at, 30.0);
                cues.play_at(Sound::Splash, 0.6, *at, 20.0);
            }
            Event::Blast { at, radius, .. } => {
                burst(CrumbKind::Flame, *at, radius * 0.4, [255, 170, 60], 40.0, 7.0);
                burst(CrumbKind::Spark, *at, radius * 0.3, [255, 220, 130], 50.0, 12.0);
                burst(CrumbKind::Smoke, *at, radius * 0.7, [105, 100, 96], 30.0, 2.6);
                burst(CrumbKind::Dust, *at, *radius, [150, 135, 115], 60.0, 5.0);
                j.flash(*at, [6.0, 3.6, 1.6], radius * 6.0, 0.35);
                cues.play_at(Sound::Blast, 1.0, *at, 40.0);
                j.shake = j.shake.max(1.1 * felt(*at, eye, 40.0));
            }
            Event::FireStarted { at } => {
                burst(CrumbKind::Flame, *at, 0.25, [255, 160, 60], 10.0, 1.5);
                cues.play_at(Sound::Hit(tp_sound::Stuff::Soft), 0.3, *at, 10.0);
            }
            Event::Splash { at } => {
                burst(CrumbKind::Drops, *at + up * 0.3, 0.35, [150, 205, 235], 40.0, 3.4);
                cues.play_at(Sound::Splash, 0.6, *at, 12.0);
            }
            Event::HeartAwake { at } => {
                burst(CrumbKind::Spark, *at, 0.5, [255, 150, 90], 120.0, 7.0);
                j.flash(*at, [5.0, 1.8, 0.8], 30.0, 1.5);
                cues.play(Sound::Chord, 0.5);
                j.banner = Banner {
                    title: "The Heart is awake".into(),
                    text: "Find it in the rubble and carry it to the Hearth.".into(),
                    left: 6.0,
                };
            }
            Event::HeartHit { at } => {
                burst(CrumbKind::Spark, *at, 0.3, [255, 140, 90], 24.0, 3.5);
                j.flash(*at, [4.0, 1.4, 0.7], 12.0, 0.5);
                cues.play_at(Sound::HeartPing, 0.8, *at, 25.0);
            }
            Event::QuakeStart => {
                cues.play_at(Sound::Bell, 1.0, sim.landmarks().bell, 60.0);
                j.banner = Banner {
                    title: "The ground shakes".into(),
                    text: "Your tower has to hold the Heart for 20 seconds.".into(),
                    left: 4.0,
                };
            }
            Event::QuakeEnd { held: false } => j.say("The ground is quiet again. No Heart was high enough."),
            Event::HeartRaised { height, toppled, .. } => {
                cues.play(Sound::Chord, 1.0);
                if let Some(at) = sim.heart_place() {
                    burst(CrumbKind::Spark, at, 0.6, [255, 200, 120], 200.0, 9.0);
                    j.flash(at, [6.0, 3.0, 1.2], 60.0, 3.0);
                }
                let s = game.seconds() as u32;
                let (all, up) = (sim.hearts().len(), sim.hearts().iter().filter(|h| h.raised).count());
                let next = if all > 1 && up < all {
                    format!("Hearts raised: {up} of {all}. The next one waits in another land.")
                } else {
                    "Keep building. A higher tower beats this one.".into()
                };
                j.banner = Banner {
                    title: "The land wakes".into(),
                    text: format!(
                        "Your tower: {height:.1} m    Time: {}:{:02}    Voxels toppled: {toppled}\n{next}",
                        s / 60,
                        s % 60
                    ),
                    left: 14.0,
                };
            }
            Event::PowerGained { power } => {
                let (name, text) = power_text(*power);
                hands.power = *power as usize;
                j.banner.title = name.into();
                j.banner.text = format!("{text}\nG uses it, Shift + G takes the next one.\n{}", j.banner.text);
                j.banner.left = 16.0;
            }
            Event::PowerUsed { power, at } => {
                let (kind, tint, name) = match power {
                    Power::Rope => (CrumbKind::Dust, [235, 210, 150], "throw"),
                    Power::WindHorn => (CrumbKind::Dust, [235, 235, 225], "air_high"),
                    Power::GreenHand => (CrumbKind::Chips, [90, 175, 70], "healed"),
                    Power::FrostBreath => (CrumbKind::Dust, [215, 240, 255], "ice_crack"),
                    Power::SeaLung => (CrumbKind::Drops, [150, 205, 235], "splash"),
                    Power::QuakeHammer => (CrumbKind::Dust, [120, 100, 90], "far_rumble"),
                };
                burst(kind, *at, 0.8, tint, 60.0, 4.0);
                if *power == Power::WindHorn {
                    let way = sim.look();
                    (1..8).for_each(|k| burst(kind, eye + way * k as f32 * 1.8, 0.5 + k as f32 * 0.25, tint, 12.0, 6.0));
                }
                if *power == Power::QuakeHammer {
                    burst(CrumbKind::Spark, *at, 0.5, [255, 170, 80], 40.0, 8.0);
                    cues.play_at(Sound::Blast, 0.6, *at, 25.0);
                    j.shake = j.shake.max(0.9 * felt(*at, eye, 40.0));
                }
                cues.play_name(name, 1.0, *at);
            }
            Event::CoreAwake => {
                cues.play(Sound::CoreWakes, 1.0);
                j.shake = 0.6;
                j.banner = Banner {
                    title: "The heart of the world beats".into(),
                    text: "All six Hearts are raised. The hollow middle of the planet glows.\nDig down, and fall through the world.".into(),
                    left: 18.0,
                };
            }
            Event::Used { fixture, .. } => {
                if let Some(cell) = sim.fixtures().get(*fixture as usize).and_then(|f| f.cells().first()) {
                    cues.play_at(Sound::Creak, 0.6, info.center(cell.0), 14.0);
                }
            }
            Event::Got { items } => {
                let names: Vec<&str> =
                    items.iter().map(|i| sim.packs().item(i).map_or(i.as_str(), |d| d.name.as_str())).collect();
                let how = if sim.mode() == Mode::Free { " Take tool 5 and press F to choose it." } else { "" };
                j.say(format!("You found: {}.{how}", names.join(", ")));
                cues.play(Sound::Place(tp_sound::Stuff::Glass), 0.6);
            }
            Event::Life(e) if !title => life(sim, e, eye, j, cues, &mut burst),
            Event::Machine(e) if !title => machine(e, cues, &mut burst),
            Event::Sign { text, seconds, at } => match at {
                Some(at) => {
                    j.signs.retain(|s| s.1.distance(*at) > 0.1);
                    j.signs.push((text.clone(), *at, *seconds));
                    let extra = j.signs.len().saturating_sub(MAX_SIGNS);
                    j.signs.drain(..extra);
                }
                None => {
                    j.say(text.clone());
                    if let Some(s) = j.said.last_mut() {
                        s.1 = seconds.clamp(1.0, 30.0);
                    }
                }
            },
            Event::Sound { name, at, loudness } if !title => {
                cues.play_name(name, *loudness, *at);
            }
            Event::Bonk { .. } => {
                cues.play(Sound::Bonk, 0.9);
                j.shake = j.shake.max(0.7);
            }
            _ => {}
        }
    }

    // ---- things that go on ----
    let dt = time.delta_secs();
    let playing = flow.page == Page::Play || title;
    if playing {
        flames(sim, eye, j, &mut burst, dt);
    }
    let p = sim.player();
    let pace = (p.vel - up * p.vel.dot(up)).length();
    if flow.page == Page::Play && p.on_ground && !p.flying && pace > 0.5 {
        hands.walked += pace * dt;
        // One step for every 1.6 m, longer steps when running.
        let step = if pace > 5.5 { 2.3 } else { 1.6 };
        j.stepped += pace * dt;
        if j.stepped > step {
            j.stepped = 0.0;
            let ground = sim.world().get(info.voxel_at(p.pos - up * 0.1));
            if !ground.is_air() {
                // The sounds have their loudness built in. Running is louder.
                cues.play(Sound::Step(stuff(sim, ground)), if pace > 5.5 { 0.9 } else { 0.6 });
            }
        }
    }
}

const MAX_SIGNS: usize = 8;

type Throw<'a> = dyn FnMut(CrumbKind, Vec3, f32, [u8; 3], f32, f32) + 'a;

/// The adventure: wounds, things for the bag, creatures.
fn life(sim: &Sim, e: &Life, eye: Vec3, j: &mut Juice, cues: &mut Cues, burst: &mut Throw) {
    let rules = sim.rules();
    let at_feet = sim.player().pos;
    match e {
        Life::Sound { name, at } => {
            cues.play_name(name, 1.0, *at);
        }
        Life::Got { key, count } => {
            match j.got.iter_mut().find(|g| g.0 == *key) {
                Some(g) => (g.1, g.2) = (g.1 + count, GOT_SECONDS),
                None => j.got.push((key.clone(), *count, GOT_SECONDS)),
            }
            let extra = j.got.len().saturating_sub(5);
            j.got.drain(..extra);
            cues.play(Sound::PickUp, 0.7);
        }
        Life::NoRoom { key, .. } => j.say(format!("Your bag is full. {} lies on the ground.", name_of(rules, key))),
        Life::Learnt { recipe } => {
            if let Some(r) = rules.recipe(recipe) {
                j.say(format!("You know how to make: {}. Press Tab.", name_of(rules, &r.makes)));
            }
        }
        Life::Made { key, count } => {
            j.say(format!("Ready: {}.", some_of(rules, key, *count)));
            cues.play(Sound::CraftDone, 0.9);
        }
        Life::Blunt { key } => {
            j.say(format!("{} is blunt. Mend it in the bag (Tab).", name_of(rules, key)));
            cues.play(Sound::ToolWorn, 1.0);
        }
        Life::ShieldBroke => {
            j.say("Your shield broke.");
            cues.play(Sound::ShieldBreaks, 1.0);
        }
        Life::TorchOut => {
            j.say("The torch went out.");
            cues.play_name("torch_out", 1.0, at_feet);
        }
        Life::Hurt { cause, amount } => {
            j.hurt = (j.hurt + 0.25 + amount * 0.02).min(1.0);
            j.shake = j.shake.max((amount * 0.02).min(0.6));
            let fell = matches!(cause, Harm::Fall);
            cues.play(if fell { Sound::FallHurt } else { Sound::Hurt }, 0.8);
        }
        Life::Fainted { .. } => {
            j.hurt = 1.0;
            cues.play(Sound::Faint, 1.0);
            j.banner = Banner {
                title: "You fainted".into(),
                text: "You wake up where you slept last. The materials you carried lie where you fell.".into(),
                left: 6.0,
            };
        }
        Life::Woke { .. } => cues.play(Sound::WakeUp, 0.8),
        Life::Phase { now } => {
            use tp_sim::tp_adventure::Phase;
            match now {
                Phase::Dusk => j.say("The sun goes down. Light and a roof keep you safe."),
                Phase::Dawn => j.say("The sun comes up."),
                _ => {}
            }
        }
        Life::Beaten { at, .. } => burst(CrumbKind::Dust, *at, 0.8, [120, 110, 130], 40.0, 2.0),
        Life::TurnedToStone { id } => {
            if let Some(c) = sim.adventure().critters.iter().find(|c| c.id == *id) {
                burst(CrumbKind::Dust, c.motion.pos, 0.9, [150, 148, 140], 50.0, 1.5);
            }
        }
        Life::Chipped { id, voxels, .. } => {
            if let Some(c) = sim.adventure().critters.iter().find(|c| c.id == *id) {
                let at = c.motion.pos.lerp(eye, 0.25);
                burst(CrumbKind::Chips, at, 0.4, [140, 132, 120], (voxels.len() as f32 * 2.0).min(50.0), 2.5);
            }
        }
        _ => {}
    }
}

fn machine(e: &Machine, cues: &mut Cues, burst: &mut Throw) {
    let (name, at) = match e {
        Machine::Started { at, .. } => ("creak", at),
        Machine::Parked { at } => ("gate_shut", at),
        Machine::LetGo { at, .. } | Machine::Broke { at, .. } => {
            burst(CrumbKind::Spark, *at, 0.3, [255, 210, 120], 16.0, 4.0);
            ("tool_breaks", at)
        }
        Machine::RopeSnapped { at } => ("rope_snap", at),
        Machine::Grabbed { at } => ("winch", at),
        Machine::Switched { at, .. } => ("click", at),
        Machine::OnRails { at } => ("cart_roll", at),
        Machine::Derailed { at } => {
            burst(CrumbKind::Spark, *at, 0.4, [255, 210, 120], 24.0, 4.0);
            ("tool_breaks", at)
        }
    };
    cues.play_name(name, 0.9, *at);
}

const GOT_SECONDS: f32 = 3.0;

/// Fire on the ground and on falling pieces.
fn flames(
    sim: &Sim,
    eye: Vec3,
    j: &mut Juice,
    burst: &mut Throw,
    dt: f32,
) {
    // Some licks per burning voxel and second, at most 900 per second in all.
    let mut lick = |j: &mut Juice, all: usize, at: &dyn Fn(usize) -> Vec3| {
        let mut wish = (all as f32 * 5.0).min(900.0) * dt + j.random();
        while wish >= 1.0 {
            wish -= 1.0;
            let p = at((j.random() * all as f32) as usize % all);
            if p.distance(eye) > 90.0 {
                continue;
            }
            burst(CrumbKind::Flame, p, 0.16, [255, 160, 60], 1.0, 1.0);
            if j.random() < 0.05 {
                burst(CrumbKind::Smoke, p, 0.3, [120, 116, 114], 1.0, 0.9);
            }
        }
    };
    let burning = sim.burning();
    if !burning.is_empty() {
        lick(j, burning.len(), &|i| sim.world().info().center(burning[i]));
    }
    let ids: Vec<BodyId> = sim.bodies().ids().collect();
    for id in ids {
        let Some(piece) = sim.bodies().piece(id).filter(|p| !p.burning.is_empty()) else { continue };
        let (pos, rot) = sim.bodies().pose(id);
        lick(j, piece.burning.len(), &|i| pos + rot * piece.grid.info().center(piece.burning[i]));
    }
}

/// Only for one block: a wall of 1,000 blocks that wobbles would look like jelly.
fn squash(j: &mut Juice, sim: &Sim, scene: &mut VoxelScene, at: Vec3, mat: Mat, voxels: u32) {
    if voxels > 64 || j.squash.len() > 8 {
        return;
    }
    let info = sim.world().info();
    let corner = (info.voxel_at(at) >> 2) * 4;
    let all = (0..64).map(|b| corner + IVec3::new(b & 3, b >> 4, b >> 2 & 3));
    let mine = all.filter(|v| sim.world().get(*v) == mat).map(|v| (v, mat));
    let Some((g, place)) = plan::grid_of(info, mine) else { return };
    let grid = scene.add_grid(&g, VOXEL_M);
    scene.set_pose(grid, place, Quat::IDENTITY);
    scene.set_style(grid, GridStyle::InHand);
    scene.set_stretch(grid, Vec3::splat(1.1));
    j.squash.push(Squash { grid, age: 0.0 });
}

fn fade(
    time: Res<Time>,
    flow: Res<Flow>,
    game: Option<Res<Game>>,
    mut juice: ResMut<Juice>,
    mut scene: ResMut<VoxelScene>,
) {
    if flow.page == Page::Pause {
        return;
    }
    let (dt, j) = (time.delta_secs(), &mut *juice);
    j.shake = (j.shake - dt * 1.6).max(0.0);
    if let Some(game) = &game {
        if let Some(left) = game.sim.goal().quake_left {
            j.shake = j.shake.max(0.28 * (left * 0.7).min(1.0));
        }
        let want = game.sim.knocked_down() as i32 as f32;
        j.fallen += (want - j.fallen) * (dt * 9.0).min(1.0);
    }
    j.flashes.iter_mut().for_each(|f| f.left -= dt);
    j.flashes.retain(|f| f.left > 0.0);
    j.hurt = (j.hurt - dt * 0.8).max(0.0);
    j.got.iter_mut().for_each(|g| g.2 -= dt);
    j.got.retain(|g| g.2 > 0.0);
    j.signs.iter_mut().for_each(|s| s.2 -= dt);
    j.signs.retain(|s| s.2 > 0.0);
    j.said.iter_mut().for_each(|s| s.1 -= dt);
    j.said.retain(|s| s.1 > 0.0);
    j.banner.left = (j.banner.left - dt).max(0.0);
    j.squash.retain_mut(|s| {
        s.age += dt;
        let x = s.age / SQUASH_SECONDS;
        if x >= 1.0 {
            scene.remove_grid(s.grid);
            return false;
        }
        // Wide and flat first, then tall and thin, then still.
        let wave = (x * std::f32::consts::TAU).cos() * (1.0 - x) * 0.09;
        scene.set_stretch(s.grid, Vec3::new(1.012 + wave, 1.012 - wave * 0.8, 1.012 + wave));
        true
    });
}
