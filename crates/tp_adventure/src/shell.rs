//! The body of a creature as voxels in a fight. Hard voxels are a shell: a blow on them
//! breaks them away and hurts little. A blow on a soft place, or through a hole in the shell,
//! hurts fully. The rule is the same as for walls: fresh blows add up until something breaks.

use crate::defs::Rules;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Voxels of one body part.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shell {
    pub size: IVec3,
    /// Edge of these voxels in metres.
    pub voxel_m: f32,
    /// Toughness of every voxel, 0 = empty. Not saved: it is read from the pack again.
    #[serde(skip)]
    tough: Vec<u16>,
    /// What was broken away, as numbers of voxels.
    pub gone: Vec<u32>,
    /// Power of fresh blows.
    crack: f32,
    /// Seconds until the blows are forgotten.
    fresh: f32,
}

impl Shell {
    /// The places of the voxels that were broken away.
    pub fn gone_voxels(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.gone.iter().map(|&i| self.place(i))
    }
}

/// What a blow did to a body part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chip {
    /// Voxels that broke away, in the numbers of the part. The simulation clears them in its
    /// own grid and lets crumbs fly.
    pub gone: Vec<IVec3>,
    /// The blow met something hard.
    pub hard: bool,
}

impl Shell {
    /// `toughness` gives 0 for empty voxels.
    pub fn new(size: IVec3, voxel_m: f32, toughness: impl Fn(IVec3) -> u16) -> Shell {
        let size = size.max(IVec3::ZERO);
        let mut tough = Vec::with_capacity(size.element_product() as usize);
        for y in 0..size.y {
            for z in 0..size.z {
                for x in 0..size.x {
                    tough.push(toughness(IVec3::new(x, y, z)));
                }
            }
        }
        Shell { size, voxel_m, tough, gone: Vec::new(), crack: 0.0, fresh: 0.0 }
    }

    /// After loading: the voxels of the pack, minus what was broken away.
    pub fn with_damage_of(mut self, saved: &Shell) -> Shell {
        if self.size == saved.size {
            for &i in &saved.gone {
                if let Some(t) = self.tough.get_mut(i as usize).filter(|t| **t > 0) {
                    *t = 0;
                    self.gone.push(i);
                }
            }
        }
        self
    }

    fn index(&self, v: IVec3) -> Option<usize> {
        let inside = v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size).all();
        inside.then(|| ((v.y * self.size.z + v.z) * self.size.x + v.x) as usize)
    }

    fn place(&self, i: u32) -> IVec3 {
        let (i, x, z) = (i as i32, self.size.x, self.size.z);
        IVec3::new(i % x, i / (x * z), i / x % z)
    }

    /// Toughness, 0 = empty.
    pub fn get(&self, v: IVec3) -> u16 {
        self.index(v).and_then(|i| self.tough.get(i)).copied().unwrap_or(0)
    }

    pub fn count(&self) -> usize {
        self.tough.iter().filter(|t| **t > 0).count()
    }

    /// Height of the lowest row with a voxel in it, in metres.
    pub fn bottom(&self) -> f32 {
        let filled = |y: &i32| {
            (0..self.size.z).any(|z| (0..self.size.x).any(|x| self.get(IVec3::new(x, *y, z)) > 0))
        };
        (0..self.size.y).find(filled).unwrap_or(0) as f32 * self.voxel_m
    }

    /// Share of the voxels that is still there.
    pub fn left(&self) -> f32 {
        let left = self.count();
        if self.gone.is_empty() { 1.0 } else { left as f32 / (left + self.gone.len()) as f32 }
    }

    /// The first voxel on a line, all in metres of this part. Walks exactly from voxel to
    /// voxel. Returns the distance and the voxel.
    pub fn ray(&self, from: Vec3, dir: Vec3, max: f32) -> Option<(f32, IVec3)> {
        if self.tough.is_empty() || !(self.voxel_m > 0.0) {
            return None;
        }
        let (o, d) = (from / self.voxel_m, dir.normalize_or_zero());
        if d == Vec3::ZERO {
            return None;
        }
        // Where the line enters and leaves the box around the part.
        let inv = Vec3::ONE / d;
        let (a, b) = ((Vec3::ZERO - o) * inv, (self.size.as_vec3() - o) * inv);
        let fix = |v: Vec3, other: f32| {
            Vec3::from_array(v.to_array().map(|x| if x.is_nan() { other } else { x }))
        };
        let near = fix(a.min(b), f32::NEG_INFINITY).max_element().max(0.0);
        let far = fix(a.max(b), f32::INFINITY).min_element().min(max / self.voxel_m);
        if near > far {
            return None;
        }
        let start = o + d * (near + 1e-4);
        let mut v = start.floor().as_ivec3().clamp(IVec3::ZERO, self.size - 1);
        let step = IVec3::new(sign(d.x), sign(d.y), sign(d.z));
        let edge = (v + step.max(IVec3::ZERO)).as_vec3();
        let next = |i: usize| if step[i] == 0 { f32::INFINITY } else { (edge[i] - o[i]) * inv[i] };
        let mut next = Vec3::new(next(0), next(1), next(2));
        let mut t = near;
        while t <= far {
            if self.get(v) > 0 {
                return Some((t * self.voxel_m, v));
            }
            let i = if next.x <= next.y && next.x <= next.z {
                0
            } else if next.y <= next.z {
                1
            } else {
                2
            };
            t = next[i];
            v[i] += step[i];
            next[i] += inv[i].abs();
            if v[i] < 0 || v[i] >= self.size[i] {
                return None;
            }
        }
        None
    }

    /// A blow on this voxel. `radius` in metres. `soft_too`: soft voxels break as well, as in
    /// the earth on the back of an Ambleknoll; other creatures only lose their shell.
    pub fn chip(&mut self, rules: &Rules, at: IVec3, radius: f32, power: f32, soft_too: bool) -> Chip {
        let shell = rules.numbers.fight.shell_toughness;
        let hard = self.get(at) >= shell;
        if !hard && !soft_too {
            return Chip { gone: Vec::new(), hard };
        }
        self.crack = if self.fresh > 0.0 { self.crack } else { 0.0 } + power;
        self.fresh = rules.numbers.tools.adds_up_seconds;
        let r = (radius / self.voxel_m).clamp(0.5, 8.0);
        let (lo, hi) = (at - r.ceil() as i32, at + r.ceil() as i32);
        let mut gone = Vec::new();
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let v = IVec3::new(x, y, z);
                    if (v - at).as_vec3().length_squared() > r * r {
                        continue;
                    }
                    let Some(i) = self.index(v) else { continue };
                    let t = self.tough[i];
                    if t > 0 && (soft_too || t >= shell) && (t as f32) < self.crack {
                        self.tough[i] = 0;
                        self.gone.push(i as u32);
                        gone.push(v);
                    }
                }
            }
        }
        if !gone.is_empty() {
            self.crack = 0.0;
        }
        Chip { gone, hard }
    }

    pub fn step(&mut self, dt: f32) {
        self.fresh = (self.fresh - dt).max(0.0);
    }

    /// Something grows back, the last broken voxel first. The toughness comes from `fresh`,
    /// the part as the pack describes it. Returns the voxels that are there again.
    pub fn grow(&mut self, fresh: &Shell, many: usize) -> Vec<IVec3> {
        let mut out = Vec::new();
        while out.len() < many
            && let Some(i) = self.gone.pop()
        {
            if let (Some(t), Some(&was)) = (self.tough.get_mut(i as usize), fresh.tough.get(i as usize)) {
                *t = was;
                out.push(self.place(i));
            }
        }
        out
    }
}

fn sign(x: f32) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}
