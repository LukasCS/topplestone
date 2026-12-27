//! Carries the simulation into the drawing: changed bricks, pieces, creatures, jars, lamps.
//!
//! The simulation runs 60 steps per second, pictures come at any speed. So the last three
//! poses of everything that moves are kept, and each picture shows a point between them.

use crate::models::Model;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use std::collections::BTreeMap;
use tp_core::{BRICK_V, BodyId, Brick, Mat, VOXEL_M, VoxelGrid};
use tp_render::{GridHandle, SmallBox, VoxelScene};
use tp_sim::tp_adventure::adventure::Event as LifeEvent;
use tp_sim::tp_contraption::Block;
use tp_sim::{Event, STEP, Sim, StepOut};

pub type Pose = (Vec3, Quat);

/// The last three poses, oldest first.
#[derive(Copy, Clone, Debug)]
pub struct Trail([Pose; 3]);

impl Trail {
    pub fn new(p: Pose) -> Trail {
        Trail([p; 3])
    }

    pub fn push(&mut self, p: Pose) {
        self.0 = [self.0[1], self.0[2], p];
    }

    /// `t` from 0 to 1 lies between the last two poses, `t` from -1 to 0 between the two before.
    pub fn at(&self, t: f32) -> Pose {
        let (a, b, t) = if t < 0.0 { (self.0[0], self.0[1], t + 1.0) } else { (self.0[1], self.0[2], t) };
        let t = t.clamp(0.0, 1.0);
        (a.0.lerp(b.0, t), a.1.slerp(b.1, t))
    }
}

struct Moving {
    grid: GridHandle,
    trail: Trail,
}

/// A glowing voxel group of the world.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Lamp {
    pub at: Vec3,
    pub color: [f32; 3],
}

/// A creature of the adventure rules. Its voxels break off, so they are kept here.
struct Creature {
    parts: Vec<Moving>,
    grids: Vec<VoxelGrid>,
    key: String,
    stone: bool,
}

/// Heaps of things on the ground that are drawn, and how far.
const PILES: usize = 24;
const PILES_M: f32 = 60.0;

#[derive(Resource, Default)]
pub struct Feed {
    bodies: HashMap<BodyId, Moving>,
    beasts: HashMap<u32, Vec<Moving>>,
    creatures: HashMap<u32, Creature>,
    items: HashMap<u32, Moving>,
    /// Heaps by place and first thing: grid, half of its width, height.
    piles: HashMap<([i32; 3], String), (GridHandle, Vec3, f32)>,
    /// Ropes, wheels and the like of the last two steps.
    blocks: [Vec<Block>; 2],
    shots: Vec<(Vec3, Vec3, [u8; 3], bool)>,
    /// Steps, for what is looked at only sometimes.
    steps: u32,
    lamps: BTreeMap<u32, Vec<Lamp>>,
    /// Colour of the light that a material gives, if it glows.
    glows: Vec<Option<[f32; 3]>>,
    eye: Option<Trail>,
    /// How far the shown eye is behind the real one after a step up, in metres.
    behind: f32,
    last_eye: Vec3,
    was_on_ground: bool,
}

impl Feed {
    /// Takes everything that moves out of the drawing.
    pub fn clear(&mut self, scene: &mut VoxelScene) {
        let gone = self
            .bodies
            .drain()
            .map(|b| b.1.grid)
            .chain(self.items.drain().map(|b| b.1.grid))
            .chain(self.piles.drain().map(|b| b.1.0))
            .chain(self.creatures.drain().flat_map(|b| b.1.parts).map(|m| m.grid))
            .chain(self.beasts.drain().flat_map(|b| b.1).map(|m| m.grid));
        for grid in gone {
            scene.remove_grid(grid);
        }
        self.blocks = Default::default();
        self.shots.clear();
    }

    /// Shows a different world, or the same one with changed packs.
    pub fn reset(&mut self, sim: &Sim, scene: &mut VoxelScene) {
        self.clear(scene);
        scene.set_materials(sim.mats());
        scene.upload_world(sim.world());
        self.glows = vec![None; 256];
        for (m, d) in sim.mats().iter() {
            if d.glow > 0.0 && m != Mat::HEART {
                self.glows[m.0 as usize] = Some(d.color_a.map(|c| (c as f32 / 255.0).powf(2.2) * d.glow));
            }
        }
        self.lamps.clear();
        for i in 0..sim.world().brick_count() {
            self.find_lamps(sim, i);
        }
        for id in sim.bodies().ids() {
            self.add_body(sim, scene, id);
        }
        self.eye = None;
        self.follow(sim, scene);
        self.piles(sim, scene);
        self.eye_step(sim);
    }

    fn add_body(&mut self, sim: &Sim, scene: &mut VoxelScene, id: BodyId) {
        let Some(piece) = sim.bodies().piece(id) else { return };
        let grid = scene.add_grid(&piece.grid, VOXEL_M);
        if let Some(old) = self.bodies.insert(id, Moving { grid, trail: Trail::new(sim.bodies().pose(id)) }) {
            scene.remove_grid(old.grid);
        }
    }

    fn find_lamps(&mut self, sim: &Sim, brick: u32) {
        let glow = |m: u8| self.glows.get(m as usize).copied().flatten();
        let corner = sim.world().brick_pos(brick) * BRICK_V;
        let info = sim.world().info();
        let mut found: Vec<Lamp> = Vec::new();
        match sim.world().brick(brick) {
            Brick::Uniform(m) => {
                found.extend(glow(m.0).map(|color| Lamp { at: info.center(corner + 4), color }));
            }
            dense => {
                let mats = dense.to_mats();
                for (i, m) in mats.iter().enumerate().filter(|m| *m.1 != 0) {
                    let Some(color) = glow(*m) else { continue };
                    let i = i as i32;
                    // The order of `voxel_in_brick`: x, then z, then y.
                    let at = info.center(corner + IVec3::new(i & 7, i >> 6, i >> 3 & 7));
                    // One light for a whole lamp block.
                    if !found.iter().any(|l| l.at.distance(at) < 1.0) {
                        found.push(Lamp { at, color });
                    }
                }
                // A fire that lies between stones shines from its flames, not from its floor:
                // down there the stones would keep the light from everything around it.
                for l in &mut found {
                    let near = |i: &usize| {
                        let i = *i as i32;
                        let v = corner + IVec3::new(i & 7, i >> 6, i >> 3 & 7);
                        (info.center(v).distance(l.at) < 1.0).then_some(v)
                    };
                    let group: Vec<IVec3> = (0..mats.len()).filter(|i| glow(mats[*i]).is_some()).filter_map(|i| near(&i)).collect();
                    let open = |v: IVec3, d: IVec3| info.step(v, d).is_some_and(|n| sim.world().get(n).is_air());
                    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::NEG_Y];
                    if group.iter().any(|v| sides.iter().any(|d| open(*v, *d))) {
                        continue;
                    }
                    if let Some(v) = group.iter().find(|v| open(**v, IVec3::Y)) {
                        let up = if open(*v + IVec3::Y, IVec3::Y) { 2 } else { 1 };
                        l.at = info.center(*v + IVec3::Y * up);
                    }
                }
            }
        }
        if found.is_empty() {
            self.lamps.remove(&brick);
        } else {
            self.lamps.insert(brick, found);
        }
    }

    pub fn lamps(&self) -> impl Iterator<Item = &Lamp> {
        self.lamps.values().flatten()
    }

    /// Call it after every step of the simulation.
    pub fn after_step(&mut self, sim: &Sim, out: &StepOut, scene: &mut VoxelScene) {
        if !out.bricks.is_empty() {
            scene.update_bricks(sim.world(), &out.bricks);
            for &b in &out.bricks {
                self.find_lamps(sim, b);
            }
        }
        for id in &out.removed {
            if let Some(m) = self.bodies.remove(id) {
                scene.remove_grid(m.grid);
            }
        }
        for &id in &out.changed {
            if let (Some(m), Some(piece)) = (self.bodies.get(&id), sim.bodies().piece(id)) {
                scene.update_grid(m.grid, &piece.grid);
            }
        }
        for &id in &out.added {
            self.add_body(sim, scene, id);
        }
        for (id, m) in &mut self.bodies {
            m.trail.push(sim.bodies().pose(*id));
        }
        for e in &out.events {
            match e {
                Event::Life(LifeEvent::Chipped { id, part, voxels }) => self.chip(sim, scene, *id, *part, voxels, false),
                Event::Life(LifeEvent::Regrown { id, part, voxels }) => self.chip(sim, scene, *id, *part, voxels, true),
                _ => {}
            }
        }
        self.follow(sim, scene);
        self.steps = self.steps.wrapping_add(1);
        if self.steps % 6 == 0 {
            self.piles(sim, scene);
        }
        if out.events.contains(&tp_sim::Event::Jumped) {
            self.eye = None;
        }
        self.eye_step(sim);
    }

    /// The voxels of one part of a creature, in the materials of the world. `stone` = all grey.
    fn creature_grid(sim: &Sim, model: &VoxelGrid, stone: bool) -> VoxelGrid {
        let (from, to) = (&sim.addons().models.mats, sim.mats());
        let mut g = model.clone();
        for (v, m) in model.filled() {
            let new = if stone {
                let light = (v.x * 5 + v.y * 3 + v.z * 7) % 5 == 0;
                crate::models::mat(to, if light { "core:old_stone" } else { "core:stone" })
            } else {
                to.find(&from.get(m).key).unwrap_or(Mat::RUBBLE)
            };
            g.set(v, new);
        }
        g
    }

    fn chip(
        &mut self,
        sim: &Sim,
        scene: &mut VoxelScene,
        id: u32,
        part: usize,
        voxels: &[IVec3],
        back: bool,
    ) {
        let Some(c) = self.creatures.get_mut(&id) else { return };
        let Some(def) = sim.addons().models.creature(&c.key) else { return };
        let (Some(g), Some(m), Some(whole)) = (c.grids.get_mut(part), c.parts.get(part), def.parts.get(part)) else {
            return;
        };
        let whole = back.then(|| Feed::creature_grid(sim, &whole.grid, c.stone));
        for &v in voxels {
            g.set(v, whole.as_ref().map_or(Mat::AIR, |w| w.get(v)));
        }
        scene.update_grid(m.grid, g);
    }

    /// Heaps near the player: the first thing of each.
    fn piles(&mut self, sim: &Sim, scene: &mut VoxelScene) {
        let eye = sim.player().eye();
        let mut near: Vec<_> = sim.adventure().piles.all.iter().filter(|p| p.at.distance(eye) < PILES_M).collect();
        near.sort_by(|a, b| a.at.distance(eye).total_cmp(&b.at.distance(eye)));
        near.truncate(PILES);
        let key = |p: &tp_sim::tp_adventure::grow::Pile| {
            let what = p.things.first().map_or(String::new(), |t| t.key.clone());
            ((p.at * 8.0).round().as_ivec3().to_array(), what)
        };
        let want: std::collections::HashSet<_> = near.iter().map(|p| key(p)).collect();
        self.piles.retain(|k, p| {
            let stays = want.contains(k);
            if !stays {
                scene.remove_grid(p.0);
            }
            stays
        });
        for p in near {
            let k = key(p);
            if self.piles.contains_key(&k) {
                continue;
            }
            let model = crate::things::model(&k.1, sim.rules(), sim.mats());
            let (lo, hi) = model.grid.bounds().unwrap_or((IVec3::ZERO, IVec3::ONE));
            let size = (hi - lo).as_vec3();
            let voxel = 0.42 / size.max_element().max(1.0);
            let grid = scene.add_grid(&model.grid, voxel);
            let middle = (lo.as_vec3() + size * 0.5) * voxel;
            let up = sim.world().info().up_at(p.at);
            self.piles.insert(k, (grid, middle, size.y * voxel * 0.5));
            self.set_pile(scene, p.at, up, grid, middle, size.y * voxel * 0.5, 0.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn set_pile(&self, scene: &mut VoxelScene, at: Vec3, up: Vec3, grid: GridHandle, middle: Vec3, half: f32, now: f32) {
        let turn = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(now * 1.2 + at.x);
        let place = at + up * (half + 0.08 + 0.05 * (now * 2.0 + at.z).sin());
        scene.set_pose(grid, place - turn * middle, turn);
    }

    /// Things on the ground turn slowly, so that nobody takes them for blocks.
    pub fn turn_piles(&self, sim: &Sim, now: f32, scene: &mut VoxelScene) {
        for (k, p) in &self.piles {
            let at = IVec3::from_array(k.0).as_vec3() / 8.0;
            self.set_pile(scene, at, sim.world().info().up_at(at), p.0, p.1, p.2, now);
        }
    }

    /// Ropes, wheels, axles and what flies, for this picture.
    pub fn small_boxes(&self, sim: &Sim, t: f32, hand: Vec3, out: &mut Vec<SmallBox>) {
        out.clear();
        let [old, new] = &self.blocks;
        let same = old.len() == new.len();
        let t = t.clamp(0.0, 1.0);
        for (i, b) in new.iter().enumerate() {
            let (at, turn) = match old.get(i).filter(|_| same) {
                Some(a) => (a.at.lerp(b.at, t), a.turn.slerp(b.turn, t)),
                None => (b.at, b.turn),
            };
            out.push(SmallBox { at, turn, size: b.size.min(Vec3::splat(4.0)), color: b.color, glow: 0.0 });
        }
        for &(at, vel, color, long) in &self.shots {
            let turn = Quat::from_rotation_arc(Vec3::X, vel.normalize_or(Vec3::X));
            let size = if long { Vec3::new(1.3, 0.06, 0.06) } else { Vec3::splat(0.14) };
            out.push(SmallBox { at: at - vel * STEP * (1.0 - t), turn, size, color, glow: 0.0 });
        }
        if let Some(to) = sim.rope_to() {
            let (way, bits) = (to - hand, 24);
            let turn = Quat::from_rotation_arc(Vec3::X, way.normalize_or(Vec3::X));
            for i in 0..bits {
                let at = hand + way * (i as f32 + 0.5) / bits as f32;
                let color = if i % 2 == 0 { [240, 214, 150] } else { [206, 168, 96] };
                let size = Vec3::new((way.length() / bits as f32 * 1.05).min(4.0), 0.05, 0.05);
                out.push(SmallBox { at, turn, size, color, glow: 0.35 });
            }
        }
    }

    /// Creatures and jars. They are few, so they are compared with the lists of the simulation.
    fn follow(&mut self, sim: &Sim, scene: &mut VoxelScene) {
        self.beasts.retain(|n, parts| {
            let stays = sim.beasts().iter().any(|b| b.number == *n);
            if !stays {
                parts.iter().for_each(|p| scene.remove_grid(p.grid));
            }
            stays
        });
        for b in sim.beasts() {
            let Some(def) = sim.packs().creature(&b.key) else { continue };
            let poses = b.poses(def);
            match self.beasts.get_mut(&b.number) {
                Some(parts) => parts.iter_mut().zip(poses).for_each(|(p, pose)| p.trail.push(pose)),
                None => {
                    let parts = def.parts.iter().zip(poses).map(|(part, pose)| Moving {
                        grid: scene.add_grid(&part.grid, def.voxel_m),
                        trail: Trail::new(pose),
                    });
                    self.beasts.insert(b.number, parts.collect());
                }
            }
        }
        self.creatures.retain(|n, c| {
            let stays = sim.adventure().critters.iter().any(|b| b.id == *n && b.is_stone() == c.stone);
            if !stays {
                c.parts.iter().for_each(|p| scene.remove_grid(p.grid));
            }
            stays
        });
        for c in &sim.adventure().critters {
            let Some(def) = sim.addons().models.creature(&c.key) else { continue };
            let poses = sim.critter_poses(c);
            if let Some(old) = self.creatures.get_mut(&c.id) {
                old.parts.iter_mut().zip(poses).for_each(|(p, pose)| p.trail.push(pose));
                continue;
            }
            let stone = c.is_stone();
            let mut grids: Vec<VoxelGrid> =
                def.parts.iter().map(|p| Feed::creature_grid(sim, &p.grid, stone)).collect();
            for (g, shell) in grids.iter_mut().zip(&c.shells) {
                shell.gone_voxels().for_each(|v| {
                    g.set(v, Mat::AIR);
                });
            }
            let parts = grids.iter().zip(poses).map(|(g, pose)| Moving {
                grid: scene.add_grid(g, def.voxel_m),
                trail: Trail::new(pose),
            });
            let parts = parts.collect();
            self.creatures.insert(c.id, Creature { parts, grids, key: c.key.clone(), stone });
        }
        let info = sim.world().info();
        self.blocks.swap(0, 1);
        self.blocks[1] = if sim.machines().is_empty() {
            Vec::new()
        } else {
            sim.machines().blocks(sim.bodies(), sim.mats(), &|p| -info.up_at(p))
        };
        self.shots.clear();
        for s in &sim.adventure().shots {
            let color = match s.what.as_ref().and_then(|w| sim.mats().find(&w.key)) {
                Some(m) => sim.mats().get(m).color_a,
                None => [150, 112, 70],
            };
            let long = s.what.as_ref().is_some_and(|w| sim.rules().tools.contains_key(&w.key));
            self.shots.push((s.at, s.vel, color, long));
        }
        self.items.retain(|n, m| {
            let stays = sim.items().iter().any(|i| i.number == *n);
            if !stays {
                scene.remove_grid(m.grid);
            }
            stays
        });
        for i in sim.items() {
            // The jar turns around its middle: half of 8 x 12 x 8 voxels.
            let pose = (i.pos - i.rot * (Vec3::new(4.0, 5.0, 4.0) * JAR_VOXEL), i.rot);
            match self.items.get_mut(&i.number) {
                Some(m) => m.trail.push(pose),
                None => {
                    let model = Model::Jar { cold: is_cold(sim, &i.item) }.build(sim.mats());
                    let grid = scene.add_grid(&model.grid, JAR_VOXEL);
                    self.items.insert(i.number, Moving { grid, trail: Trail::new(pose) });
                }
            }
        }
    }

    /// The eye glides up a stair instead of jumping half a metre in one step.
    fn eye_step(&mut self, sim: &Sim) {
        let p = sim.player();
        let (eye, up) = (p.eye(), p.up);
        match &mut self.eye {
            None => {
                self.behind = 0.0;
                self.eye = Some(Trail::new((eye, Quat::IDENTITY)));
            }
            Some(trail) => {
                let rise = (eye - self.last_eye).dot(up);
                if p.on_ground && self.was_on_ground && rise.abs() > 0.05 {
                    self.behind = (self.behind + rise).clamp(-0.8, 0.8);
                }
                self.behind *= (-13.0 * STEP).exp();
                trail.push((eye - up * self.behind, Quat::IDENTITY));
            }
        }
        self.last_eye = eye;
        self.was_on_ground = p.on_ground;
    }

    /// The eye of the player for this picture.
    pub fn eye(&self, t: f32) -> Vec3 {
        self.eye.map_or(self.last_eye, |e| e.at(t).0)
    }

    /// Puts everything at its place for this picture.
    pub fn pose(&self, t: f32, scene: &mut VoxelScene) {
        let creatures = self.creatures.values().flat_map(|c| &c.parts);
        let all = self.bodies.values().chain(self.items.values()).chain(self.beasts.values().flatten()).chain(creatures);
        for m in all {
            let (pos, rot) = m.trail.at(t);
            scene.set_pose(m.grid, pos, rot);
        }
    }

    pub fn moving_grids(&self) -> usize {
        self.bodies.len()
            + self.items.len()
            + self.piles.len()
            + self.beasts.values().map(Vec::len).sum::<usize>()
            + self.creatures.values().map(|c| c.parts.len()).sum::<usize>()
    }
}

/// Jars in the world: 8 voxels make 0.4 m.
const JAR_VOXEL: f32 = 0.05;

/// Things that put out fire look cold.
pub fn is_cold(sim: &Sim, item: &str) -> bool {
    sim.packs().item(item).is_some_and(|i| i.effect.puts_out_fire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_trail_has_no_jumps() {
        let at = |x: f32| (Vec3::X * x, Quat::IDENTITY);
        let mut t = Trail::new(at(0.0));
        t.push(at(1.0));
        t.push(at(2.0));
        assert_eq!(t.at(0.5).0.x, 1.5);
        // A step that is taken one step too early goes on from the same place.
        t.push(at(3.0));
        assert_eq!(t.at(-0.5).0.x, 1.5);
        assert_eq!(t.at(0.0).0.x, 2.0);
    }
}
