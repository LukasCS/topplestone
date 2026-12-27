//! The bytes between the game and a script: little endian, fields one after the other, texts
//! and lists with their length in front (u16). `docs/MODDING.md` lists every message.

use crate::types::*;
use glam::Vec3;

#[derive(Default)]
pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn vec3(&mut self, v: Vec3) -> &mut Self {
        self.f32(v.x).f32(v.y).f32(v.z)
    }
    pub fn text(&mut self, s: &str) -> &mut Self {
        let s = cut(s, 1000);
        self.u16(s.len() as u16);
        self.0.extend(s.as_bytes());
        self
    }
    pub fn frame(&mut self, f: &Frame) -> &mut Self {
        self.vec3(f.corner).vec3(f.side).vec3(f.up).vec3(f.front)
    }
    pub fn creature(&mut self, c: &CreatureInfo) -> &mut Self {
        self.u32(c.id).vec3(c.at).text(&c.kind)
    }
    fn piece(&mut self, p: &PieceInfo) -> &mut Self {
        self.u32(p.id).vec3(p.at).vec3(p.speed).u32(p.voxels);
        let n = p.mats.len().min(16);
        self.u16(n as u16);
        for &(m, count) in &p.mats[..n] {
            self.u16(m).u32(count);
        }
        self
    }
}

/// The start of a text, cut between letters.
pub(crate) fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Number and bytes of an event.
pub(crate) fn event(e: &Event) -> (i32, Vec<u8>) {
    let mut w = Writer::default();
    let kind = match e {
        Event::Start { fresh, seed } => {
            w.u8(*fresh as u8).u64(*seed);
            0
        }
        Event::Tick { dt, seconds } => {
            w.f32(*dt).f64(*seconds);
            1
        }
        Event::VoxelsChanged { at, radius, who, changes } => {
            let n = changes.len().min(16);
            w.vec3(*at).f32(*radius).u8(*who as u8).u16(n as u16);
            for c in &changes[..n] {
                w.u16(c.from).u16(c.to).u32(c.count);
            }
            2
        }
        Event::PieceLoose { piece } => {
            w.piece(piece);
            3
        }
        Event::PieceLanded { piece, energy } => {
            w.piece(piece).f32(*energy);
            4
        }
        Event::ItemUsed { item, at, dir } => {
            w.text(item).vec3(*at).vec3(*dir);
            5
        }
        Event::CreatureNear { creature, distance } => {
            w.creature(creature).f32(*distance);
            6
        }
        Event::HeartRaised { at, height } => {
            w.vec3(*at).f32(*height);
            7
        }
        Event::VoxelUsed { at, normal, mat } => {
            w.vec3(*at).vec3(*normal).u16(*mat);
            8
        }
    };
    (kind, w.0)
}

/// Reads bytes that a script wrote. Everything can be wrong in them.
pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    pub fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|b| b[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }
    /// Only finite numbers, as in `f32`.
    pub fn f64(&mut self) -> Option<f64> {
        self.array().map(f64::from_le_bytes).filter(|v| v.is_finite())
    }
    pub fn f32(&mut self) -> Option<f32> {
        self.array().map(f32::from_le_bytes).filter(|v| v.is_finite())
    }
    /// Only places that a world can have (1,000 km).
    pub fn vec3(&mut self) -> Option<Vec3> {
        let v = Vec3::new(self.f32()?, self.f32()?, self.f32()?);
        (v.abs().max_element() < 1e6).then_some(v)
    }
    pub fn text(&mut self) -> Option<&'a str> {
        let n = self.u16()? as usize;
        std::str::from_utf8(self.take(n)?).ok()
    }
    pub fn frame(&mut self) -> Option<Frame> {
        let (corner, _side, up, front) = (self.vec3()?, self.vec3()?, self.vec3()?, self.vec3()?);
        Frame::new(corner, up, front)
    }
    pub fn size(&mut self) -> Option<[u32; 3]> {
        let s = [self.u32()?, self.u32()?, self.u32()?];
        s.iter().all(|n| (1..=256).contains(n)).then_some(s)
    }
    fn shape(&mut self) -> Option<Shape> {
        Some(match self.u8()? {
            0 => Shape::Ball { center: self.vec3()?, radius: self.f32()?.max(0.0) },
            1 => Shape::Box { frame: self.frame()?, size: self.size()? },
            2 => Shape::Cylinder {
                base: self.vec3()?,
                up: self.vec3()?.try_normalize()?,
                radius: self.f32()?.max(0.0),
                height: self.f32()?.max(0.0),
            },
            _ => return None,
        })
    }
    fn block(&mut self) -> Option<Block> {
        let (frame, size) = (self.frame()?, self.size()?);
        let n = size.iter().product::<u32>() as usize;
        let bytes = self.take(n * 2)?;
        let mats = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        Some(Block { frame, size, mats })
    }
}

/// Reads an action. Names are still as the script wrote them. `None`: not understood.
pub(crate) fn action(bytes: &[u8]) -> Option<Action> {
    let mut r = Reader(bytes);
    let a = match r.u8()? {
        0 => Action::Fill {
            shape: r.shape()?,
            mat: r.u16()?,
            only: Some(r.u16()?).filter(|&m| m != KEEP),
        },
        1 => Action::Paint { block: r.block()? },
        2 => Action::Prefab { prefab: r.text()?.into(), frame: r.frame()?, loose: r.u8()? != 0 },
        3 => Action::Explode {
            at: r.vec3()?,
            radius: r.f32()?,
            power: r.f32()?,
            sets_fire: r.u8()? != 0,
            puts_out_fire: r.u8()? != 0,
        },
        4 => Action::Ignite { at: r.vec3()?, radius: r.f32()? },
        5 => Action::Push { at: r.vec3()?, radius: r.f32()?, speed: r.vec3()? },
        6 => Action::SpawnCreature { creature: r.text()?.into(), at: r.vec3()? },
        7 => Action::SpawnPiece { block: r.block()?, speed: r.vec3()? },
        8 => Action::PlaySound { sound: r.text()?.into(), at: r.vec3()?, loudness: r.f32()? },
        9 => Action::ShowText {
            text: r.text()?.into(),
            seconds: r.f32()?,
            at: if r.u8()? != 0 { Some(r.vec3()?) } else { None },
        },
        10 => Action::SetValue { name: r.text()?.into(), value: r.f64()? },
        _ => return None,
    };
    r.0.is_empty().then_some(a)
}
