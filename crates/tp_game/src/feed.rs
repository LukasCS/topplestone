//! Carries the simulation into the drawing: changed bricks, pieces, creatures, jars, lamps.
//!
//! The simulation runs 60 steps per second, pictures come at any speed. So the last three
//! poses of everything that moves are kept, and each picture shows a point between them.

use crate::models::Model;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use std::collections::BTreeMap;
use tp_core::{BRICK_V, BodyId, Brick, Mat, VOXEL_M, voxel_center};
use tp_render::{GridHandle, VoxelScene};
use tp_sim::{STEP, Sim, StepOut};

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

#[derive(Resource, Default)]
pub struct Feed {
    bodies: HashMap<BodyId, Moving>,
    beasts: HashMap<u32, Vec<Moving>>,
    items: HashMap<u32, Moving>,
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
            .chain(self.beasts.drain().flat_map(|b| b.1).map(|m| m.grid));
        for grid in gone {
            scene.remove_grid(grid);
        }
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
        let mut found: Vec<Lamp> = Vec::new();
        match sim.world().brick(brick) {
            Brick::Uniform(m) => {
                found.extend(glow(m.0).map(|color| Lamp { at: voxel_center(corner + 4), color }));
            }
            dense => {
                let mats = dense.to_mats();
                for (i, m) in mats.iter().enumerate().filter(|m| *m.1 != 0) {
                    let Some(color) = glow(*m) else { continue };
                    let i = i as i32;
                    // The order of `voxel_in_brick`: x, then z, then y.
                    let at = voxel_center(corner + IVec3::new(i & 7, i >> 6, i >> 3 & 7));
                    // One light for a whole lamp block.
                    if !found.iter().any(|l| l.at.distance(at) < 1.0) {
                        found.push(Lamp { at, color });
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
        self.follow(sim, scene);
        if out.events.contains(&tp_sim::Event::Jumped) {
            self.eye = None;
        }
        self.eye_step(sim);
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
        let (eye, up) = (p.eye(), p.down.up());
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
        let all = self.bodies.values().chain(self.items.values()).chain(self.beasts.values().flatten());
        for m in all {
            let (pos, rot) = m.trail.at(t);
            scene.set_pose(m.grid, pos, rot);
        }
    }

    pub fn moving_grids(&self) -> usize {
        self.bodies.len() + self.items.len() + self.beasts.values().map(Vec::len).sum::<usize>()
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
