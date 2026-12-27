//! A small world for trying scripts without the game: tests and the tool `tp_mod` use it.
//!
//! It is much simpler than the game. It has flat ground or a small round planet. Pieces that a
//! script makes fall and land, blasts break things, but nothing that is cut off comes loose, and
//! fire only burns what it touches.

use crate::types::*;
use crate::world::ScriptWorld;
use glam::{IVec3, Vec3};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// What the practice world knows of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct PracticeMat {
    pub key: String,
    pub color: [u8; 3],
    pub solid: bool,
    /// Power that breaks it. `f32::INFINITY` = never.
    pub toughness: f32,
    pub burns: bool,
}

impl PracticeMat {
    fn new(key: &str, color: [u8; 3], solid: bool, toughness: f32) -> PracticeMat {
        PracticeMat { key: key.into(), color, solid, toughness, burns: false }
    }
}

/// The materials that the engine owns, in the order of the game.
pub fn fixed_mats() -> Vec<PracticeMat> {
    let never = f32::INFINITY;
    vec![
        PracticeMat::new("core:air", [0; 3], false, never),
        PracticeMat::new("core:bedrock", [52, 48, 56], true, never),
        PracticeMat::new("core:sea", [38, 122, 158], false, never),
        PracticeMat::new("core:water", [70, 160, 196], false, never),
        PracticeMat::new("core:rubble", [142, 134, 122], true, 8.0),
        PracticeMat::new("core:heart", [255, 176, 92], true, never),
    ]
}

/// Reads names and colours of the materials of these pack folders. Only for trying things out:
/// the pack reader of the game checks much more.
pub fn read_mats(folders: &[&Path]) -> Vec<PracticeMat> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        material: Vec<toml::Table>,
    }
    let mut out = fixed_mats();
    for folder in folders {
        let text = std::fs::read_to_string(folder.join("materials.toml")).unwrap_or_default();
        let (Some(meta), Ok(file)) = (crate::files::meta(folder), toml::from_str::<File>(&text)) else {
            continue;
        };
        for m in file.material {
            let text = |k: &str| m.get(k).and_then(|v| v.as_str());
            let Some(key) = text("key") else { continue };
            let number = m
                .get("toughness")
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            out.push(PracticeMat {
                key: if key.contains(':') { key.into() } else { format!("{}:{key}", meta.id) },
                color: text("color_a").and_then(color).unwrap_or([200; 3]),
                solid: true,
                toughness: number.map_or(f32::INFINITY, |n| n as f32),
                burns: m.contains_key("burn"),
            });
        }
    }
    out
}

fn color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ground {
    /// Down is minus Y.
    Flat,
    /// Down goes to the middle.
    Round,
}

struct Falling {
    block: Block,
    speed: Vec3,
    id: u32,
}

/// A cube of voxels, 192 on an edge (48 m), with the corner at (0, 0, 0).
pub struct Practice {
    pub mats: Vec<PracticeMat>,
    voxels: Vec<u16>,
    ground: Ground,
    pub player: PlayerInfo,
    pub creatures: Vec<CreatureInfo>,
    falling: Vec<Falling>,
    next_id: u32,
    /// Texts, sounds and everything that this world only writes down.
    pub log: Vec<String>,
    /// Number of voxel changes since the start.
    pub changed: u64,
}

impl Practice {
    pub const EDGE: i32 = 192;
    /// The flat ground: first voxel layer of air.
    pub const FLOOR: i32 = 24;
    /// Radius of the round world in metres.
    pub const RADIUS: f32 = 8.0;

    pub fn new(ground: Ground, mats: Vec<PracticeMat>) -> Practice {
        // Without the pack `core` the ground is rubble.
        let find = |key: &str| mats.iter().position(|m| m.key == key).map_or(4, |i| i as u16);
        let (grass, dirt, stone) = (find("core:grass"), find("core:dirt"), find("core:stone"));
        let n = Self::EDGE;
        let middle = Vec3::splat(n as f32 * VOXEL_M * 0.5);
        let mut voxels = Vec::with_capacity((n * n * n) as usize);
        for v in Self::all(IVec3::ZERO, IVec3::splat(n)) {
            let (depth, lowest) = match ground {
                Ground::Flat => (Self::FLOOR - 1 - v.y, v.y == 0),
                Ground::Round => {
                    let p = (v.as_vec3() + 0.5) * VOXEL_M;
                    let depth = ((Self::RADIUS - p.distance(middle)) / VOXEL_M).floor() as i32;
                    (depth, depth > 24)
                }
            };
            voxels.push(match depth {
                _ if lowest => 1,
                ..0 => AIR,
                0 => grass,
                1..4 => dirt,
                _ => stone,
            });
        }
        let feet = match ground {
            Ground::Flat => Vec3::new(middle.x, Self::FLOOR as f32 * VOXEL_M, middle.z - 6.0),
            Ground::Round => middle + Vec3::Y * (Self::RADIUS + VOXEL_M),
        };
        let player = PlayerInfo { feet, eyes: feet + Vec3::Y * 1.6, look: Vec3::Z };
        Practice {
            mats,
            voxels,
            ground,
            player,
            creatures: Vec::new(),
            falling: Vec::new(),
            next_id: 0,
            log: Vec::new(),
            changed: 0,
        }
    }

    pub fn middle(&self) -> Vec3 {
        Vec3::splat(Self::EDGE as f32 * VOXEL_M * 0.5)
    }

    fn all(lo: IVec3, hi: IVec3) -> impl Iterator<Item = IVec3> {
        (lo.y..hi.y).flat_map(move |y| {
            (lo.z..hi.z).flat_map(move |z| (lo.x..hi.x).map(move |x| IVec3::new(x, y, z)))
        })
    }

    fn at(v: IVec3) -> Option<usize> {
        let ok = v.cmpge(IVec3::ZERO).all() && v.cmplt(IVec3::splat(Self::EDGE)).all();
        ok.then(|| (v.x + Self::EDGE * (v.z + Self::EDGE * v.y)) as usize)
    }

    pub fn get(&self, v: IVec3) -> u16 {
        Self::at(v).map_or(AIR, |i| self.voxels[i])
    }

    pub fn set(&mut self, v: IVec3, mat: u16) {
        if let Some(i) = Self::at(v) {
            self.voxels[i] = mat;
        }
    }

    /// How many voxels of a material there are. 0 for an unknown name.
    pub fn count(&self, key: &str) -> usize {
        let Some(id) = self.mat_id(key) else { return 0 };
        self.voxels.iter().filter(|&&m| m == id).count()
    }

    /// Changes voxels inside of a ball and tells what changed. What never breaks stays.
    fn change(
        &mut self,
        (center, radius): (Vec3, f32),
        who: Who,
        wanted: impl Fn(Vec3, u16) -> Option<u16>,
        events: &mut Vec<Event>,
    ) {
        let edge = IVec3::splat(Self::EDGE);
        let lo = ((center - radius) / VOXEL_M).floor().as_ivec3().clamp(IVec3::ZERO, edge);
        let hi = ((center + radius) / VOXEL_M).ceil().as_ivec3().clamp(IVec3::ZERO, edge);
        let mut changes: BTreeMap<(u16, u16), u32> = BTreeMap::new();
        for v in Self::all(lo, hi) {
            let old = self.get(v);
            let m = &self.mats[old as usize];
            if m.solid && m.toughness.is_infinite() {
                continue;
            }
            if let Some(new) = wanted((v.as_vec3() + 0.5) * VOXEL_M, old).filter(|&n| n != old) {
                self.set(v, new);
                *changes.entry((old, new)).or_default() += 1;
            }
        }
        if !changes.is_empty() {
            self.changed += changes.values().map(|&n| u64::from(n)).sum::<u64>();
            let changes =
                changes.into_iter().map(|((from, to), count)| Changed { from, to, count }).collect();
            events.push(Event::VoxelsChanged { at: center, radius, who, changes });
        }
    }

    /// Does what scripts want and lets pieces fall. Gives the events for the next tick.
    pub fn step(&mut self, actions: &[ModAction], dt: f32) -> Vec<Event> {
        let mut events = Vec::new();
        let me = Who::Script;
        for ModAction { pack, action } in actions {
            match action {
                Action::Fill { shape, mat, only } => {
                    let wanted = |p, old| {
                        (only.is_none_or(|o| o == old) && shape.contains(p)).then_some(*mat)
                    };
                    self.change(shape.bounds(), me, wanted, &mut events);
                }
                Action::Paint { block } => {
                    self.change(block.bounds(), me, |p, _| block.mat_at(p), &mut events);
                }
                Action::Explode { at, radius, power, .. } => {
                    let tough: Vec<f32> = self
                        .mats
                        .iter()
                        .map(|m| if m.solid { m.toughness } else { f32::INFINITY })
                        .collect();
                    let wanted = |p: Vec3, old: u16| {
                        let left = power * (1.0 - p.distance(*at) / radius);
                        (left > tough[old as usize]).then_some(AIR)
                    };
                    self.change((*at, *radius), me, wanted, &mut events);
                }
                Action::Ignite { at, radius } => {
                    let burns: Vec<bool> = self.mats.iter().map(|m| m.burns).collect();
                    let wanted = |p: Vec3, old: u16| {
                        (burns[old as usize] && p.distance(*at) <= *radius).then_some(AIR)
                    };
                    self.change((*at, *radius), me, wanted, &mut events);
                }
                Action::Push { at, radius, speed } => {
                    for f in &mut self.falling {
                        if f.block.bounds().0.distance(*at) <= *radius {
                            f.speed += *speed;
                        }
                    }
                }
                Action::SpawnPiece { block, speed } => {
                    let f = Falling { block: block.clone(), speed: *speed, id: self.new_id() };
                    events.push(Event::PieceLoose { piece: info(&f) });
                    self.falling.push(f);
                }
                Action::SpawnCreature { creature, at } => {
                    let c = CreatureInfo { id: self.new_id(), kind: creature.clone(), at: *at };
                    let distance = at.distance(self.player.feet);
                    if distance < 12.0 {
                        events.push(Event::CreatureNear { creature: c.clone(), distance });
                    }
                    self.creatures.push(c);
                }
                Action::ShowText { text, .. } => self.log.push(format!("{pack} shows: {text}")),
                Action::PlaySound { sound, .. } => self.log.push(format!("{pack} plays {sound}")),
                Action::Prefab { prefab, frame, loose } => {
                    let what = if *loose { "drops" } else { "places" };
                    self.log.push(format!("{pack} {what} the prefab {prefab} at {}", frame.corner));
                }
                Action::SetValue { .. } => {}
            }
        }
        self.fall(dt, &mut events);
        events
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn touches(&self, b: &Block) -> bool {
        let [sx, sy, sz] = b.size;
        Self::all(IVec3::ZERO, IVec3::new(sx as i32, sy as i32, sz as i32)).any(|v| {
            let (x, y, z) = (v.x as u32, v.y as u32, v.z as u32);
            b.mats[index(b.size, x, y, z)] != AIR
                && self.is_solid(self.mat_at(b.frame.middle(x, y, z)))
        })
    }

    fn fall(&mut self, dt: f32, events: &mut Vec<Event>) {
        for mut f in std::mem::take(&mut self.falling) {
            f.speed += self.down_at(f.block.bounds().0) * 9.81 * dt;
            let steps = (f.speed.length() * dt / 0.1).ceil().max(1.0);
            let mut landed = false;
            for _ in 0..steps as u32 {
                let before = f.block.frame.corner;
                f.block.frame.corner += f.speed * dt / steps;
                if self.touches(&f.block) {
                    f.block.frame.corner = before;
                    landed = true;
                    break;
                }
            }
            if landed {
                let piece = info(&f);
                let energy = 0.5 * piece.voxels as f32 * 15.0 * f.speed.length_squared();
                let b = &f.block;
                let wanted = |p, old| b.mat_at(p).filter(|&m| m != AIR && old == AIR);
                self.change(b.bounds(), Who::World, wanted, events);
                events.push(Event::PieceLanded { piece, energy });
            } else if f.block.bounds().0.distance(self.middle()) < 60.0 {
                self.falling.push(f);
            }
        }
    }

    /// A picture of the whole world from the side, with the things around `target` in the middle.
    pub fn picture(&self, target: Vec3, far: f32, width: u32, height: u32) -> Vec<u8> {
        let up = -self.down_at(target);
        let f = self.frame_at(target);
        let view = crate::picture::View {
            eye: (target + (f.side * 0.55 + up * 0.45 - f.front * 0.8).normalize() * far) / VOXEL_M,
            target: target / VOXEL_M,
            up,
            zoom: 0.42,
        };
        let color = |v: IVec3| Some(self.get(v)).filter(|&m| m != AIR).map(|m| self.mats[m as usize].color);
        crate::picture::draw(&view, IVec3::splat(Self::EDGE), color, width, height)
    }
}

fn info(f: &Falling) -> PieceInfo {
    let mut mats: BTreeMap<u16, u32> = BTreeMap::new();
    for &m in f.block.mats.iter().filter(|&&m| m != AIR) {
        *mats.entry(m).or_default() += 1;
    }
    let mut mats: Vec<_> = mats.into_iter().collect();
    mats.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    PieceInfo {
        id: f.id,
        at: f.block.bounds().0,
        speed: f.speed,
        voxels: mats.iter().map(|m| m.1).sum(),
        mats,
    }
}

impl ScriptWorld for Practice {
    fn mat_count(&self) -> u16 {
        self.mats.len() as u16
    }
    fn mat_id(&self, key: &str) -> Option<u16> {
        self.mats.iter().position(|m| m.key == key).map(|i| i as u16)
    }
    fn mat_key(&self, id: u16) -> Option<&str> {
        self.mats.get(id as usize).map(|m| m.key.as_str())
    }
    fn is_solid(&self, id: u16) -> bool {
        self.mats.get(id as usize).is_some_and(|m| m.solid)
    }
    fn mat_at(&self, p: Vec3) -> u16 {
        self.get((p / VOXEL_M).floor().as_ivec3())
    }
    fn down_at(&self, p: Vec3) -> Vec3 {
        match self.ground {
            Ground::Flat => Vec3::NEG_Y,
            Ground::Round => (self.middle() - p).try_normalize().unwrap_or(Vec3::NEG_Y),
        }
    }
    fn frame_at(&self, p: Vec3) -> Frame {
        let front = if self.down_at(p).z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let mut f = Frame::new(p, -self.down_at(p), front).unwrap_or(Frame {
            corner: p,
            side: Vec3::X,
            up: Vec3::Y,
            front: Vec3::Z,
        });
        f.corner = match self.ground {
            Ground::Flat => (p / VOXEL_M).floor() * VOXEL_M,
            // The world voxel at this point and voxel (0, 0, 0) have the same middle.
            Ground::Round => {
                ((p / VOXEL_M).floor() + 0.5) * VOXEL_M - (f.side + f.up + f.front) * (VOXEL_M * 0.5)
            }
        };
        f
    }
    fn player(&self) -> Option<PlayerInfo> {
        Some(self.player)
    }
    fn creatures(&self, at: Vec3, radius: f32) -> Vec<CreatureInfo> {
        let mut out: Vec<_> =
            self.creatures.iter().filter(|c| c.at.distance(at) <= radius).cloned().collect();
        out.sort_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)));
        out
    }
}
