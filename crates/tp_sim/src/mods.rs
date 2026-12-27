//! The scripts of the mods: what they see, what they hear and what they may do.
//!
//! They run once per world tick, after everything else. What they want is done at once with
//! the same rules as for the player: bedrock and Hearts stay, loose parts fall.

use crate::{Addons, Event, LiveItem, Sim, StepOut};
use glam::{IVec3, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use tp_adventure::beasts::Critter;
use tp_beasts::Beast;
use tp_core::{Blast, BodyId, Cause, Edits, Effect, Mat, MatTable, NEVER_BREAKS, Piece, VoxelGrid, WorldInfo};
use tp_script::{
    Action, Changed, CreatureInfo, Frame, Limits, PieceInfo, PlayerInfo, RayHit, ScriptHost, ScriptInfo,
    ScriptWorld, Who,
};

/// Creatures nearer than this are told to the scripts.
const NEAR_M: f32 = 6.0;
/// Larger pieces are described by their most common material only.
const MANY_VOXELS: u32 = 30_000;
/// The most voxels that one action may write.
const MOST_VOXELS: f32 = 300_000.0;
/// Scripts give creatures of both kinds one list of numbers.
const CRITTERS_FROM: u32 = 1 << 20;

pub(crate) struct Mods {
    pub host: ScriptHost,
    events: Vec<tp_script::Event>,
    /// The hardest hit of each piece so far, in joules.
    energy: BTreeMap<BodyId, f32>,
    near: BTreeSet<u32>,
    loaded: Vec<crate::addons::ScriptBytes>,
}

impl Mods {
    pub fn new(a: &Addons, seed: u64) -> Mods {
        let limits = if cfg!(target_arch = "wasm32") { Limits::browser() } else { Limits::desktop() };
        let mut m = Mods {
            host: ScriptHost::new(limits),
            events: Vec::new(),
            energy: BTreeMap::new(),
            near: BTreeSet::new(),
            loaded: Vec::new(),
        };
        m.take(a);
        m.host.start_world(seed, None);
        m
    }

    /// Takes over the scripts of the packs. Only what changed is started again.
    pub fn take(&mut self, a: &Addons) {
        for old in &self.loaded {
            if !a.scripts.iter().any(|s| s.pack == old.pack) {
                self.host.remove(&old.pack);
            }
        }
        for s in &a.scripts {
            if !self.loaded.contains(s) {
                self.host.add(&s.pack, &s.name, &s.wasm);
            }
        }
        self.loaded = a.scripts.clone();
    }

    pub fn item_used(&mut self, j: &LiveItem) {
        let dir = j.vel.normalize_or(Vec3::ZERO);
        self.events.push(tp_script::Event::ItemUsed { item: j.item.clone(), at: j.pos, dir });
    }
}

/// What the scripts can look at.
struct View<'a> {
    world: &'a VoxelGrid,
    mats: &'a MatTable,
    player: PlayerInfo,
    beasts: &'a [Beast],
    critters: &'a [Critter],
}

/// The directions of the grid at a voxel, as clean unit vectors.
pub(crate) fn grid_frame(info: &WorldInfo, v: IVec3) -> Frame {
    let f = info.frame(v);
    let corner = if info.is_planet() { None } else { Some(info.corner(v)) };
    let frame = Frame::new(f.at, f.y, f.z).or_else(|| Frame::new(f.at, Vec3::Y, Vec3::Z));
    let mut frame = frame.unwrap_or(Frame { corner: f.at, side: Vec3::X, up: Vec3::Y, front: Vec3::Z });
    // The middles are the same, also where voxels are not exactly 25 cm wide.
    frame.corner = corner.unwrap_or(f.at - (frame.side + frame.up + frame.front) * (tp_core::VOXEL_M * 0.5));
    frame
}

impl ScriptWorld for View<'_> {
    fn mat_count(&self) -> u16 {
        self.mats.len() as u16
    }
    fn mat_id(&self, key: &str) -> Option<u16> {
        self.mats.find(key).map(|m| m.0 as u16)
    }
    fn mat_key(&self, id: u16) -> Option<&str> {
        (id < self.mat_count()).then(|| self.mats.get(Mat(id as u8)).key.as_str())
    }
    fn is_solid(&self, id: u16) -> bool {
        id < self.mat_count() && self.mats.is_solid(Mat(id as u8))
    }
    fn mat_at(&self, p: Vec3) -> u16 {
        self.world.get(self.world.info().voxel_at(p)).0 as u16
    }
    fn down_at(&self, p: Vec3) -> Vec3 {
        -self.world.info().up_at(p)
    }
    fn frame_at(&self, p: Vec3) -> Frame {
        let info = self.world.info();
        grid_frame(info, info.voxel_at(p))
    }
    fn player(&self) -> Option<PlayerInfo> {
        Some(self.player)
    }
    fn creatures(&self, at: Vec3, radius: f32) -> Vec<CreatureInfo> {
        let mut all = everybody(self.beasts, self.critters);
        all.retain(|c| c.at.distance(at) < radius);
        all.sort_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)));
        all
    }
    fn ray(&self, from: Vec3, dir: Vec3, max: f32) -> Option<RayHit> {
        let hit = self.world.raycast(self.mats, from, dir, max)?;
        Some(RayHit {
            at: from + dir.normalize_or_zero() * hit.distance,
            normal: crate::way_of(self.world.info(), hit.voxel, hit.normal),
            mat: hit.mat.0 as u16,
        })
    }
}

fn everybody(beasts: &[Beast], critters: &[Critter]) -> Vec<CreatureInfo> {
    let one = beasts.iter().map(|b| CreatureInfo { id: b.number, kind: b.key.clone(), at: b.walker.pos });
    let two =
        critters.iter().map(|c| CreatureInfo { id: CRITTERS_FROM + c.id, kind: c.key.clone(), at: c.motion.pos });
    one.chain(two).collect()
}

impl Sim {
    /// All scripts with their switches, for the list of mods.
    pub fn scripts(&self) -> Vec<ScriptInfo> {
        self.mods.host.scripts()
    }

    /// Texts and mistakes of the scripts since the last call.
    pub fn take_script_messages(&mut self) -> Vec<tp_script::Message> {
        self.mods.host.take_messages()
    }

    fn anybody_listens(&self) -> bool {
        self.mods.host.scripts().iter().any(|s| s.state == tp_script::ScriptState::On)
    }

    /// Turns the events of a step, from the given one on, into events for scripts.
    pub(crate) fn mods_hear(&mut self, out: &StepOut, from: usize, who: Who) {
        if out.events.len() <= from && out.added.is_empty() || self.mods.loaded.is_empty() {
            return;
        }
        for e in &out.events[from.min(out.events.len())..] {
            let change = |at: Vec3, voxels: u32, from: Mat, to: Mat| {
                let radius = (voxels as f32 / 268.0).cbrt().max(0.25);
                let one = Changed { from: from.0 as u16, to: to.0 as u16, count: voxels };
                tp_script::Event::VoxelsChanged { at, radius, who, changes: vec![one] }
            };
            let new = match e {
                Event::Broke { at, mat, voxels } => change(*at, *voxels, *mat, Mat::AIR),
                Event::Placed { at, mat, voxels } => change(*at, *voxels, Mat::AIR, *mat),
                Event::HeartRaised { height, .. } => {
                    tp_script::Event::HeartRaised { at: self.marks.hearth, height: *height }
                }
                _ => continue,
            };
            if self.mods.events.len() < 256 {
                self.mods.events.push(new);
            }
        }
    }

    /// The pieces of this step, before a landed one is taken away.
    pub(crate) fn mods_piece(&mut self, id: BodyId, landed: bool) {
        if self.mods.loaded.is_empty() {
            return;
        }
        let Some(p) = self.bodies.piece(id) else { return };
        let voxels = p.grid.solid_count();
        let mut mats: Vec<(u16, u32)> = if voxels <= MANY_VOXELS {
            crate::life::counts(p.grid.filled().map(|c| c.1)).into_iter().map(|(m, n)| (m.0 as u16, n)).collect()
        } else {
            p.grid.filled().next().map(|c| (c.1.0 as u16, voxels)).into_iter().collect()
        };
        mats.sort_by_key(|m| std::cmp::Reverse(m.1));
        let speed = if landed { self.bodies.velocity_before(id).0 } else { self.bodies.velocity(id).0 };
        let piece = PieceInfo { id: id.0, at: self.bodies.center(id), speed, voxels, mats };
        self.mods.events.push(if landed {
            let energy = self.mods.energy.remove(&id).unwrap_or(0.0);
            tp_script::Event::PieceLanded { piece, energy }
        } else {
            tp_script::Event::PieceLoose { piece }
        });
    }

    pub(crate) fn mods_hit(&mut self, id: BodyId, energy: f32) {
        if !self.mods.loaded.is_empty() {
            let most = self.mods.energy.entry(id).or_default();
            *most = most.max(energy);
        }
    }

    /// "Use" on something that is no door.
    pub(crate) fn mods_used(&mut self, v: IVec3, at: Vec3) {
        let mat = self.world.get(v);
        let normal = (self.player.eye() - at).normalize_or(self.player.up);
        self.mods.events.push(tp_script::Event::VoxelUsed { at, normal, mat: mat.0 as u16 });
    }

    pub(crate) fn run_mods(&mut self, out: &mut StepOut) {
        if !self.anybody_listens() {
            self.mods.events.clear();
            return;
        }
        let bodies = &self.bodies;
        self.mods.energy.retain(|id, _| bodies.contains(*id));
        let here = self.player.pos;
        let mut near = BTreeSet::new();
        for c in everybody(&self.beasts, &self.life.adv.critters) {
            let distance = c.at.distance(here);
            if distance < NEAR_M {
                near.insert(c.id);
                if !self.mods.near.contains(&c.id) {
                    self.mods.events.push(tp_script::Event::CreatureNear { creature: c, distance });
                }
            }
        }
        self.mods.near = near;
        let events = std::mem::take(&mut self.mods.events);
        let view = View {
            world: &self.world,
            mats: &self.packs.mats,
            player: PlayerInfo { feet: here, eyes: self.player.eye(), look: self.look },
            beasts: &self.beasts,
            critters: &self.life.adv.critters,
        };
        let dt = crate::STEP * crate::STEPS_PER_TICK as f32;
        let wanted = self.mods.host.tick(&view, dt, &events);
        for a in wanted {
            self.mod_action(a.action, out);
        }
    }

    /// May a script put this material there?
    fn script_may(&self, v: IVec3, new: u16) -> bool {
        let old = self.world.get(v);
        let t = &self.packs.mats;
        let ok = (new as usize) < t.len() && !matches!(Mat(new as u8), Mat::BEDROCK | Mat::HEART | Mat::SEA);
        ok && old != Mat::HEART
            && (old.is_air() || t.toughness(old) != NEVER_BREAKS)
            && !(t.is_solid(Mat(new as u8)) && self.is_in_player(v))
    }

    fn mod_action(&mut self, a: Action, out: &mut StepOut) {
        let info = *self.world.info();
        match a {
            Action::Fill { shape, mat, only } => {
                if shape.volume() > MOST_VOXELS {
                    return;
                }
                let (middle, radius) = shape.bounds();
                let want = |v: IVec3| shape.contains(info.center(v)).then_some(mat);
                self.script_write(middle, radius, &want, only, out);
            }
            Action::Paint { block } => {
                let (middle, radius) = block.bounds();
                let want = |v: IVec3| block.mat_at(info.center(v));
                self.script_write(middle, radius, &want, None, out);
            }
            Action::Prefab { prefab, frame, loose } => self.script_prefab(&prefab, &frame, loose, out),
            Action::Explode { at, radius, power, sets_fire, puts_out_fire } => {
                let effect = Effect { radius, power, sets_fire, puts_out_fire, convert: Vec::new() };
                self.blast(&Blast { at, effect }, out);
            }
            Action::Ignite { at, radius } => {
                let n = tp_cells::ignite_ball(&mut self.cells, &self.world, &self.packs.mats, at, radius.min(8.0));
                if n > 0 {
                    out.small(Event::FireStarted { at });
                }
            }
            Action::Push { at, radius, speed } => {
                let speed = speed.clamp_length_max(40.0);
                for id in self.bodies.near(at, radius) {
                    if !self.is_sleeping_heart(id) && self.held() != Some(id) {
                        self.bodies.push(id, self.bodies.center(id), speed * self.bodies.mass(id));
                    }
                }
                for b in self.beasts.iter_mut().filter(|b| b.walker.center().distance(at) < radius) {
                    b.walker.vel += speed;
                }
                self.life_push(|p| (p.distance(at) < radius).then_some(1.0), speed);
                if self.player.center().distance(at) < radius {
                    self.player.vel += speed;
                    self.player.on_ground = false;
                }
            }
            Action::SpawnCreature { creature, at } => {
                if self.packs.creature(&creature).is_some() {
                    self.add_beast(&creature, at);
                } else {
                    let rules = self.life.rules.clone();
                    let w = tp_adventure::joined::Voxels { grid: &self.world, mats: &self.packs.mats };
                    if self.life.adv.critters.len() < self.cfg.caps.beasts {
                        self.life.adv.add_critter(&rules, &w, &creature, at, &mut Vec::new());
                    }
                }
            }
            Action::SpawnPiece { block, speed } => {
                let size = IVec3::from_array(block.size.map(|s| s.min(128) as i32));
                let mut grid = VoxelGrid::for_voxels(size);
                for (i, &m) in block.mats.iter().enumerate() {
                    let i = i as i32;
                    let v = IVec3::new(i % size.x, i / (size.x * size.z), i / size.x % size.z);
                    let ok = (m as usize) < self.packs.mats.len();
                    if ok && self.packs.mats.is_solid(Mat(m as u8)) && !matches!(Mat(m as u8), Mat::BEDROCK | Mat::HEART) {
                        grid.set(v, Mat(m as u8));
                    }
                }
                self.script_piece(grid, &block.frame, IVec3::ZERO, speed, out);
            }
            Action::PlaySound { sound, at, loudness } => {
                out.small(Event::Sound { name: sound, at, loudness: loudness.clamp(0.0, 2.0) });
            }
            Action::ShowText { text, seconds, at } => {
                out.small(Event::Sign { text, seconds: seconds.clamp(0.5, 60.0), at });
            }
            Action::SetValue { .. } => {}
        }
    }

    fn script_write(
        &mut self,
        middle: Vec3,
        radius: f32,
        want: &dyn Fn(IVec3) -> Option<u16>,
        only: Option<u16>,
        out: &mut StepOut,
    ) {
        let mut e = Edits::new();
        for (v, _) in self.world.ball(middle, radius.min(40.0) + 0.05) {
            let Some(m) = want(v) else { continue };
            let old = self.world.get(v).0 as u16;
            if only.is_none_or(|o| o == old) && self.script_may(v, m) {
                e.set(&mut self.world, v, Mat(m as u8));
            }
        }
        self.script_done(&e, out);
    }

    fn script_done(&mut self, e: &Edits, out: &mut StepOut) {
        let t = &self.packs.mats;
        let new = e.changes.iter().filter(|c| t.is_solid(c.new)).map(|c| (c.at, c.new));
        let gone = e.changes.iter().filter(|c| t.is_solid(c.old) && !t.is_solid(c.new)).map(|c| (c.at, c.old));
        if let Some((at, mat, voxels)) = self.describe(new) {
            out.small(Event::Placed { at, mat, voxels });
        }
        if let Some((at, mat, voxels)) = self.describe(gone) {
            out.small(Event::Broke { at, mat, voxels });
        }
        self.log.all(e);
    }

    fn script_prefab(&mut self, key: &str, frame: &Frame, loose: bool, out: &mut StepOut) {
        let Some((grid, anchor)) = self.packs.prefab(key).map(|d| d.build()) else { return };
        if loose {
            return self.script_piece(grid, frame, anchor, Vec3::ZERO, out);
        }
        // Ask every voxel of the world near it what the prefab wants there: that leaves no holes.
        let size = grid.size_voxels();
        let half = size.as_vec3() * 0.5 - anchor.as_vec3();
        let want = |v: IVec3| {
            let p = frame.voxels(self.world.info().center(v)).floor().as_ivec3() + anchor;
            let m = grid.get(p);
            (!m.is_air()).then_some(m.0 as u16)
        };
        let mut e = Edits::new();
        let near = self.world.ball(frame.point(half), (size.as_vec3().length() * 0.125 + 0.3).min(40.0));
        let wanted: Vec<(IVec3, u16)> = near.into_iter().filter_map(|(v, _)| Some((v, want(v)?))).collect();
        for (v, m) in wanted {
            if self.script_may(v, m) {
                e.set(&mut self.world, v, Mat(m as u8));
            }
        }
        self.script_done(&e, out);
    }

    /// A new loose piece whose voxel `anchor` stands at the corner of the frame.
    fn script_piece(&mut self, grid: VoxelGrid, f: &Frame, anchor: IVec3, speed: Vec3, out: &mut StepOut) {
        if grid.solid_count() == 0 {
            return;
        }
        self.make_room(out);
        let rot = Quat::from_mat3(&glam::Mat3::from_cols(f.side, f.up, f.front)).normalize();
        let pos = f.point(-anchor.as_vec3());
        let piece = Piece { grid, origin: IVec3::ZERO, burning: Vec::new(), cause: Cause::Cut };
        let speed = speed.clamp_length_max(60.0);
        if let Some(id) = self.bodies.add_at(&self.packs.mats, piece, pos, rot, speed, Vec3::ZERO) {
            out.added.push(id);
        }
    }
}
