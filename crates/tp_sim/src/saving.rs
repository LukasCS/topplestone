//! Between the running simulation and `tp_save` (design chapter 13).
//!
//! Only things without material numbers go into `sim_state`: `tp_save` renumbers the rest.

use crate::{Event, Goal, HeartState, LiveItem, Mode, Sim, SimConfig};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use tp_beasts::{Beast, Mood};
use tp_adventure::tame::Order;
use tp_core::{BodyId, Caps, Mat};
use tp_data::PackSet;
use tp_save::{SaveData, SaveError, SavedBody};
use tp_worldgen::{GENERATOR_VERSION, WorldKind};

/// Packs that came later and do not change what the generator makes on the island.
const LATER_PACKS: [&str; 3] = ["climates", "contraptions", "scripted_example"];

#[derive(Serialize, Deserialize)]
struct State {
    goal: Goal,
    /// Which saved body the Heart is, or is in.
    heart_body: Option<u32>,
    wave: Option<f32>,
    beasts: Vec<Beast>,
    items: Vec<LiveItem>,
    /// Fixtures that have nothing to give any more.
    empty: Vec<bool>,
    got: Vec<String>,
    /// Places of water below landed parts that swim.
    floats: Vec<Vec<IVec3>>,
}

/// One Heart in a save. Body numbers are places in the list of saved bodies.
#[derive(Serialize, Deserialize)]
struct SavedHeart {
    state: HeartState,
    raised: bool,
    body: Option<u32>,
}

/// What came with the planet and the adventure. It stands behind `State` in the same bytes. A
/// save of the first version ends before it: that is an island in free building.
#[derive(Serialize, Deserialize)]
struct More {
    hearts: Vec<SavedHeart>,
    adventure: tp_adventure::Adventure,
    peopled: bool,
    ores: bool,
    machines: tp_contraption::Machines,
    /// The numbers that `machines` uses, in the order of the saved bodies.
    bodies: Vec<BodyId>,
    /// The walking stone and its place in the list of bodies.
    strider: Option<(tp_beasts::Strider, u32)>,
    scripts: tp_script::ScriptSave,
    /// Mods whose scripts are switched off.
    scripts_off: Vec<String>,
}

fn bad(text: &str) -> SaveError {
    SaveError::Bad(text.into())
}

impl Sim {
    /// Is this a good moment to save? While parts are about to fall they are still in the
    /// world, and after loading they would hang there. The window waits for `true`, usually
    /// a few steps.
    pub fn can_save(&self) -> bool {
        !self.reach.busy() && self.pieces.waiting() == 0 && self.log.rules.is_empty()
    }

    /// Everything needed to go on. Undo steps, the running quake and what the player holds
    /// are not kept: held things are put down.
    pub fn to_save(&self) -> SaveData {
        let ids: Vec<BodyId> = self.bodies.ids().collect();
        let bodies = ids
            .iter()
            .filter_map(|&id| {
                let (pos, rot) = self.bodies.pose(id);
                let (vel, spin) = self.bodies.velocity(id);
                Some(SavedBody {
                    piece: self.bodies.piece(id)?.clone(),
                    pos,
                    rot,
                    vel,
                    spin,
                    is_heart: self.is_awake_heart(id),
                })
            })
            .collect();
        let place = |body: BodyId| ids.iter().position(|&id| id == body).map(|i| i as u32);
        let body_of = |state: HeartState| match state {
            HeartState::Falling { body, .. } | HeartState::Awake { body } => place(body),
            _ => None,
        };
        let heart_body = body_of(self.goal.heart);
        let heart = |h: &crate::Heart| SavedHeart { state: h.state, raised: h.raised, body: body_of(h.state) };
        let off = |s: tp_script::ScriptInfo| (s.state == tp_script::ScriptState::Off).then_some(s.pack);
        let more = More {
            hearts: self.hearts.iter().map(heart).collect(),
            adventure: self.life.adv.clone(),
            peopled: self.life.peopled,
            ores: self.life.ores,
            machines: self.machines.clone(),
            bodies: ids.clone(),
            strider: self.strider.as_ref().and_then(|(s, id)| Some((s.clone(), place(*id)?))),
            scripts: self.mods.host.save(),
            scripts_off: self.scripts().into_iter().filter_map(off).collect(),
        };
        let mut beasts = self.beasts.clone();
        for b in beasts.iter_mut().filter(|b| b.mood == Mood::Held) {
            b.mood = Mood::Dizzy;
        }
        let state = State {
            goal: Goal { quake_left: None, ..self.goal },
            heart_body,
            wave: self.round.wave,
            beasts,
            items: self.items.clone(),
            empty: self.fixtures.iter().map(|f| f.gives.is_empty()).collect(),
            got: self.got.clone(),
            floats: self.pieces.floats.clone(),
        };
        SaveData {
            generator_version: GENERATOR_VERSION,
            seed: self.cfg.seed,
            size: self.world.size_bricks().as_uvec3().to_array(),
            packs: self.packs.packs.iter().map(|p| (p.id.clone(), p.version.clone())).collect(),
            materials: tp_save::material_names(&self.packs.mats),
            tick: self.steps,
            player: Some(self.player),
            look: self.look,
            bodies,
            bricks: self.touched.iter().map(|&i| (i, self.world.brick(i).clone())).collect(),
            burning: self.cells.burning().iter().map(|v| v.to_array()).collect(),
            fixtures_open: self.fixtures.iter().map(|f| f.open).collect(),
            // Only plain numbers, texts and lists: this cannot fail.
            sim_state: {
                let mut bytes = postcard::to_stdvec(&state).unwrap_or_default();
                bytes.extend(postcard::to_stdvec(&more).unwrap_or_default());
                bytes
            },
            best_height: self.goal.best_height,
        }
    }

    /// Goes on from a save. The world is generated again and the changes are put on top.
    pub fn from_save(mut save: SaveData, mut packs: PackSet, caps: Caps) -> Result<Sim, SaveError> {
        save.made_by(GENERATOR_VERSION)?;
        let kind = WorldKind::of_bricks(save.size.into())
            .ok_or_else(|| bad("the save is for a world of another size"))?;
        let damaged = |_| bad("the save file is damaged");
        let (mut state, rest) = postcard::take_from_bytes::<State>(&save.sim_state).map_err(damaged)?;
        let more: Option<More> = match rest {
            [] => None,
            bytes => Some(postcard::from_bytes(bytes).map_err(damaged)?),
        };
        let other_packs = {
            let old = |id: &&String| !LATER_PACKS.contains(&id.as_str());
            let now = packs.packs.iter().map(|p| &p.id).filter(old);
            !now.eq(save.packs.iter().map(|p| &p.0).filter(old))
        };
        let names = save.materials.clone();
        tp_save::match_materials(&mut save, &mut packs.mats)?;

        // The mode comes with the adventure below.
        let cfg = SimConfig { seed: save.seed, world: kind, mode: Mode::Free, caps };
        let (mut world, mut marks) = tp_worldgen::generate_world(cfg.seed, cfg.world, &packs);
        // The Hearts and the bell are described by the untouched world.
        let round = crate::goal::Round::new(&world, &packs.mats, &marks);
        let hearts = crate::goal::hearts_of(&world, &marks);
        tp_save::apply_bricks(&save, &mut world)?;
        let creatures = std::mem::take(&mut marks.creatures);
        let mut sim = Sim::with_world(cfg, packs, world, marks);
        sim.marks.creatures = creatures;
        sim.round = round;
        sim.hearts = hearts;
        sim.touched = save.bricks.iter().map(|b| b.0).collect();
        sim.steps = save.tick;

        if let Some(p) = save.player {
            sim.player = p;
        }
        if !save.look.is_normalized() {
            save.look = save.look.normalize_or(sim.look);
        }
        sim.look = save.look;
        for (f, open) in sim.fixtures.iter_mut().zip(&save.fixtures_open) {
            f.open = *open;
        }
        for (f, _) in sim.fixtures.iter_mut().zip(&state.empty).filter(|x| *x.1) {
            f.gives.clear();
        }
        sim.got = std::mem::take(&mut state.got);
        sim.pieces.floats = std::mem::take(&mut state.floats);

        let bricks: Vec<u32> = save.bricks.iter().map(|b| b.0).collect();
        tp_cells::wake_bricks(&mut sim.cells, &sim.world, &sim.packs.mats, bricks);
        for v in &save.burning {
            tp_cells::ignite(&mut sim.cells, &sim.world, &sim.packs.mats, IVec3::from_array(*v));
        }

        let mut ids = Vec::new();
        for b in save.bodies {
            let id = sim.bodies.add_at(&sim.packs.mats, b.piece, b.pos, b.rot, b.vel, b.spin);
            ids.push(id);
        }
        sim.goal = state.goal;
        let first = SavedHeart { state: state.goal.heart, raised: state.goal.raised, body: state.heart_body };
        let (saved, more) = match more {
            Some(mut m) => (std::mem::take(&mut m.hearts), Some(m)),
            None => (vec![first], None),
        };
        for (i, h) in saved.into_iter().enumerate().take(sim.hearts.len()) {
            let place = h.body.and_then(|i| ids.get(i as usize).copied().flatten());
            sim.hearts[i].raised = h.raised;
            sim.hearts[i].state = match (h.state, place) {
                (HeartState::Falling { at, .. }, Some(body)) => HeartState::Falling { body, at },
                (HeartState::Awake { .. }, Some(body)) => {
                    sim.bodies.set_keep(body, true);
                    HeartState::Awake { body }
                }
                (HeartState::Falling { .. } | HeartState::Awake { .. }, None) => {
                    HeartState::Lost { seconds_left: 1.0 }
                }
                (other, _) => other,
            };
            if !sim.heart_is_whole(i) {
                sim.hearts[i].state = HeartState::Lost { seconds_left: 1.0 };
            }
        }
        sim.set_wave(state.wave.filter(|w| w.is_finite()));
        if let Some(m) = more {
            sim.take_more(m, &ids, &names);
        }
        sim.show_goal();
        state.beasts.truncate(caps.beasts);
        state.beasts.retain(|b| b.walker.pos.is_finite() && b.walker.vel.is_finite());
        sim.beasts = state.beasts;
        state.items.truncate(crate::MAX_ITEMS);
        state.items.retain(|j| j.pos.is_finite() && j.vel.is_finite());
        sim.next_item = state.items.iter().map(|j| j.number + 1).max().unwrap_or(0);
        sim.items = state.items;

        sim.early.push(Event::Jumped);
        if other_packs {
            sim.early.push(Event::Message(
                "This world was made with other mods. Trees and plants can look cut off.".into(),
            ));
        }
        Ok(sim)
    }

    fn take_more(&mut self, m: More, ids: &[Option<BodyId>], names: &[String]) {
        self.life.adv = m.adventure;
        self.life.peopled = m.peopled;
        self.life.ores = m.ores;
        self.cfg.mode = self.life.adv.mode;
        self.ready_life();
        self.start_life();
        self.machines = m.machines;
        self.machines.set_defs(self.addons.parts.clone());
        let mats = &self.packs.mats;
        let new_mat = |old: Mat| {
            let name = names.get(old.0 as usize);
            name.and_then(|n| mats.find(n)).unwrap_or(if old.is_air() { Mat::AIR } else { Mat::RUBBLE })
        };
        self.machines.rename_mats(new_mat);
        let place = |old: BodyId| m.bodies.iter().position(|b| *b == old);
        let now = |old| place(old).and_then(|i| ids.get(i).copied().flatten());
        self.machines.renumber(now);
        for t in &mut self.life.adv.tames {
            if let Order::Pull { cart } = t.order {
                t.order = now(BodyId(cart)).map_or(Order::Follow, |b| Order::Pull { cart: b.0 });
            }
        }
        self.strider = m.strider.and_then(|(s, i)| Some((s, (*ids.get(i as usize)?)?)));
        for pack in &m.scripts_off {
            self.mods.host.set_on(pack, false);
        }
        self.mods.host.start_world(self.cfg.seed, Some(m.scripts));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, WorldSize};

    /// A save of the first version ends behind `State`. It opens as an island in free building,
    /// with the round as it was.
    #[test]
    fn save_of_the_first_version_opens() {
        let mut sim = Sim::new(SimConfig::island(3, WorldSize::Test), PackSet::builtin());
        let mut out = crate::StepOut::default();
        let feet = sim.landmarks().hearth + glam::Vec3::Y;
        sim.step(&[Command::Teleport { feet }], &mut out);
        let at = sim.world().info().voxel_at(feet) + glam::IVec3::new(8, 4, 0);
        let brick = sim.mats().find("core:brick").unwrap();
        sim.step(&[Command::SetVoxel { at, mat: brick }], &mut out);
        sim.goal.best_height = 4.5;
        let mut old = sim.to_save();
        let (_, rest) = postcard::take_from_bytes::<State>(&old.sim_state).unwrap();
        assert!(!rest.is_empty());
        let end = old.sim_state.len() - rest.len();
        old.sim_state.truncate(end);
        // It knew only these two packs.
        old.packs.retain(|p| p.0 == "core" || p.0 == "frostwood");

        let old = tp_save::decode(&tp_save::encode(&old)).unwrap();
        let mut back = Sim::from_save(old, PackSet::builtin(), Caps::here()).unwrap();
        assert_eq!(back.world().hash(), sim.world().hash());
        assert_eq!(back.mode(), Mode::Free);
        assert_eq!(back.hearts().len(), 1);
        assert_eq!(back.goal().heart, sim.goal().heart);
        back.step(&[], &mut out);
        let said = |e: &Event| matches!(e, Event::Message(m) if m.contains("pack") || m.contains("mod"));
        assert!(!out.events.iter().any(said), "{:?}", out.events);
    }
}
