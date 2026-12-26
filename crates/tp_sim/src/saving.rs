//! Between the running simulation and `tp_save` (design chapter 13).
//!
//! Only things without material numbers go into `sim_state`: `tp_save` renumbers the rest.

use crate::{Event, Goal, HeartState, LiveItem, Sim, SimConfig};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use tp_beasts::{Beast, Mood};
use tp_core::{BodyId, Caps};
use tp_data::PackSet;
use tp_save::{SaveData, SaveError, SavedBody};
use tp_worldgen::{GENERATOR_VERSION, WorldSize};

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
                    is_heart: matches!(self.goal.heart, HeartState::Awake { body } if body == id),
                })
            })
            .collect();
        let heart_body = match self.goal.heart {
            HeartState::Falling { body, .. } | HeartState::Awake { body } => {
                ids.iter().position(|&id| id == body).map(|i| i as u32)
            }
            _ => None,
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
            sim_state: postcard::to_stdvec(&state).unwrap_or_default(),
            best_height: self.goal.best_height,
        }
    }

    /// Goes on from a save. The world is generated again and the changes are put on top.
    pub fn from_save(mut save: SaveData, mut packs: PackSet, caps: Caps) -> Result<Sim, SaveError> {
        save.made_by(GENERATOR_VERSION)?;
        let size = WorldSize::ALL
            .into_iter()
            .find(|s| s.bricks().to_array() == save.size)
            .ok_or_else(|| bad("the save is for a world of another size"))?;
        let mut state: State =
            postcard::from_bytes(&save.sim_state).map_err(|_| bad("the save file is damaged"))?;
        let other_packs = {
            let now = packs.packs.iter().map(|p| &p.id);
            !now.eq(save.packs.iter().map(|p| &p.0))
        };
        tp_save::match_materials(&mut save, &mut packs.mats)?;

        let cfg = SimConfig { seed: save.seed, size, caps };
        let (mut world, mut marks) = tp_worldgen::generate(cfg.seed, cfg.size, &packs);
        // The Heart and the bell are described by the untouched world.
        let heart = marks.stones.first().map(|s| s.heart);
        let round = crate::goal::Round::new(&world, &packs.mats, &marks, heart);
        tp_save::apply_bricks(&save, &mut world)?;
        let creatures = std::mem::take(&mut marks.creatures);
        let mut sim = Sim::with_world(cfg, packs, world, marks);
        sim.marks.creatures = creatures;
        sim.round = round;
        sim.round.set_wave(state.wave.filter(|w| w.is_finite()));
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
        let place = state.heart_body.and_then(|i| ids.get(i as usize).copied().flatten());
        sim.goal.heart = match (state.goal.heart, place) {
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
        if !sim.heart_is_whole() {
            sim.goal.heart = HeartState::Lost { seconds_left: 1.0 };
        }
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
}
