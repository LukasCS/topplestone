use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A material number. Numbers can differ between runs: saves and packs use names.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Mat(pub u8);

impl Mat {
    pub const AIR: Mat = Mat(0);
    pub const BEDROCK: Mat = Mat(1);
    pub const SEA: Mat = Mat(2);
    pub const WATER: Mat = Mat(3);
    pub const RUBBLE: Mat = Mat(4);
    pub const HEART: Mat = Mat(5);
    /// The first number that packs can use.
    pub const FIRST_FREE: usize = 6;

    pub const fn is_air(self) -> bool {
        self.0 == 0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatKind {
    Air,
    Solid,
    /// Falls like sand. Carries what rests on it, but is never part of a falling piece.
    Grain,
    /// Limited fresh water.
    Liquid,
    /// Endless sea.
    Sea,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Burn {
    pub seconds: f32,
    /// Chance to catch fire from one burning neighbour, per fire step (5 per second).
    pub catch: f32,
    pub leaves: Mat,
}

/// Toughness of a material that never breaks.
pub const NEVER_BREAKS: u16 = u16::MAX;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatDef {
    /// "pack:name", for example "core:oak_log".
    pub key: String,
    pub kind: MatKind,
    pub color_a: [u8; 3],
    pub color_b: [u8; 3],
    pub glow: f32,
    pub see_through: bool,
    /// Kilograms per cubic metre.
    pub density: f32,
    pub toughness: u16,
    /// Metres it can hang out sideways.
    pub reach: u8,
    /// Touching voxel pairs needed between two blocks, 1 to 16.
    pub grip: u8,
    pub burn: Option<Burn>,
    /// "stone", "wood", "soft", "glass" or "metal".
    pub sound: String,
}

impl MatDef {
    /// A plain grey solid. A start point for tests and for the pack reader.
    pub fn plain(key: &str) -> MatDef {
        MatDef {
            key: key.to_string(),
            kind: MatKind::Solid,
            color_a: [128, 128, 128],
            color_b: [120, 120, 120],
            glow: 0.0,
            see_through: false,
            density: 1500.0,
            toughness: 10,
            reach: 3,
            grip: 4,
            burn: None,
            sound: "stone".to_string(),
        }
    }
}

/// All materials of the running game. 256 slots; the first six are fixed.
#[derive(Clone, Debug)]
pub struct MatTable {
    defs: Vec<MatDef>,
    // Copies for the inner loops of the rules.
    kinds: [MatKind; 256],
    tough: [u16; 256],
    by_key: HashMap<String, Mat>,
}

impl Default for MatTable {
    fn default() -> Self {
        Self::new()
    }
}

impl MatTable {
    /// A table with only the six fixed materials.
    pub fn new() -> MatTable {
        let mut t = MatTable {
            defs: Vec::with_capacity(256),
            kinds: [MatKind::Air; 256],
            tough: [0; 256],
            by_key: HashMap::new(),
        };
        let base = |key: &str, kind, a, b, density, toughness, reach| MatDef {
            kind,
            color_a: a,
            color_b: b,
            density,
            toughness,
            reach,
            ..MatDef::plain(key)
        };
        t.push(base("core:air", MatKind::Air, [0; 3], [0; 3], 0.0, 0, 0));
        t.push(MatDef {
            grip: 1,
            ..base("core:bedrock", MatKind::Solid, [52, 48, 56], [42, 39, 47], 3000.0, NEVER_BREAKS, 0)
        });
        t.push(MatDef {
            see_through: true,
            sound: "soft".into(),
            ..base("core:sea", MatKind::Sea, [38, 122, 158], [34, 112, 150], 1000.0, 0, 0)
        });
        t.push(MatDef {
            see_through: true,
            sound: "soft".into(),
            ..base("core:water", MatKind::Liquid, [70, 160, 196], [64, 150, 190], 1000.0, 0, 0)
        });
        t.push(base("core:rubble", MatKind::Grain, [142, 134, 122], [118, 111, 101], 1600.0, 8, 0));
        t.push(MatDef {
            glow: 1.0,
            sound: "glass".into(),
            ..base("core:heart", MatKind::Solid, [255, 176, 92], [255, 140, 96], 480.0, NEVER_BREAKS, 0)
        });
        t
    }

    fn push(&mut self, def: MatDef) -> Mat {
        let m = Mat(self.defs.len() as u8);
        self.kinds[m.0 as usize] = def.kind;
        self.tough[m.0 as usize] = def.toughness;
        self.by_key.insert(def.key.clone(), m);
        self.defs.push(def);
        m
    }

    /// Adds a material. If the name is known, its values change and its number stays.
    /// `None` means that all 256 slots are used.
    pub fn add(&mut self, def: MatDef) -> Option<Mat> {
        if let Some(m) = self.find(&def.key) {
            self.kinds[m.0 as usize] = def.kind;
            self.tough[m.0 as usize] = def.toughness;
            self.defs[m.0 as usize] = def;
            return Some(m);
        }
        (self.defs.len() < 256).then(|| self.push(def))
    }

    /// Adds a pink stand-in for a material whose pack is gone. It keeps the name.
    pub fn add_missing(&mut self, key: &str) -> Option<Mat> {
        if let Some(m) = self.find(key) {
            return Some(m);
        }
        self.add(MatDef { color_a: [255, 0, 200], color_b: [220, 0, 170], ..MatDef::plain(key) })
    }

    /// Unknown numbers give air.
    pub fn get(&self, m: Mat) -> &MatDef {
        self.defs.get(m.0 as usize).unwrap_or(&self.defs[0])
    }

    /// Finds a material by its full name ("core:stone").
    pub fn find(&self, key: &str) -> Option<Mat> {
        self.by_key.get(key).copied()
    }

    /// Number of used slots, air included.
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn iter(&self) -> impl Iterator<Item = (Mat, &MatDef)> {
        self.defs.iter().enumerate().map(|(i, d)| (Mat(i as u8), d))
    }

    #[inline]
    pub fn kind(&self, m: Mat) -> MatKind {
        self.kinds[m.0 as usize]
    }

    #[inline]
    pub fn toughness(&self, m: Mat) -> u16 {
        self.tough[m.0 as usize]
    }

    /// Blocks movement and rays: solids and grains.
    #[inline]
    pub fn is_solid(&self, m: Mat) -> bool {
        matches!(self.kind(m), MatKind::Solid | MatKind::Grain)
    }

    /// Water or sea.
    #[inline]
    pub fn is_liquid(&self, m: Mat) -> bool {
        matches!(self.kind(m), MatKind::Liquid | MatKind::Sea)
    }

    /// Can this power break the material? Liquids and air never "break".
    #[inline]
    pub fn breaks(&self, m: Mat, power: f32) -> bool {
        let tough = self.toughness(m);
        self.is_solid(m) && tough != NEVER_BREAKS && power > tough as f32
    }

    /// Kilograms of one voxel of this material.
    pub fn voxel_mass(&self, m: Mat) -> f32 {
        self.get(m).density * crate::VOXEL_M3
    }
}
