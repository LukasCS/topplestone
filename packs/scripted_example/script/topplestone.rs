//! The Topplestone script kit, version 1. Copy this file next to your own script and leave it as
//! it is. `docs/MODDING.md` explains everything with examples.
//!
//! A script is a type that implements [`Mod`]. The game calls its functions when something
//! happens. The script looks at the world with questions (`mat_at`, `ray`, `read_box`, ...) and
//! changes it with actions (`fill_ball`, `explode`, `show_text`, ...).
//!
//! * Places are world metres. A voxel is 0.25 m.
//! * There is no fixed "up": use `up(place)` or a [`Frame`]. Then your mod also works on the
//!   round planet.
//! * Actions happen after the event. Until the next tick, questions show the world as it was.
//! * Every action gives `true` if the game accepted it. If not, the reason is in the messages.

#![allow(dead_code)]

use std::cell::RefCell;
use std::ops::{Add, AddAssign, Mul, Neg, Sub};

/// Edge of a voxel in metres.
pub const VOXEL: f32 = 0.25;

// ---------------------------------------------------------------------------------------------
// What the game calls
// ---------------------------------------------------------------------------------------------

/// Your script. Write only the functions that you need.
#[allow(unused_variables)]
pub trait Mod: Default {
    /// Once at the start. `fresh`: the world is new, not loaded.
    fn on_start(&mut self, fresh: bool) {}
    /// 20 times per second. `dt`: seconds since the last tick. `age`: seconds since the world began.
    fn on_tick(&mut self, dt: f32, age: f64) {}
    /// Voxels were broken, placed, burnt or converted.
    fn on_voxels_changed(&mut self, change: &Change) {}
    /// A piece came loose and begins to fall.
    fn on_piece_loose(&mut self, piece: &Piece) {}
    /// A piece hit the ground. `energy` in joules: 20,000 is a hard hit, 2,000,000 a fallen tower.
    fn on_piece_landed(&mut self, piece: &Piece, energy: f32) {}
    /// A thrown item went off at `used.at`.
    fn on_item_used(&mut self, used: &ItemUsed) {}
    /// A creature came near the player.
    fn on_creature_near(&mut self, creature: &Creature, distance: f32) {}
    /// A Heart was raised. `height` in metres.
    fn on_heart_raised(&mut self, at: Vec3, height: f32) {}
    /// The player pressed "use" on a voxel.
    fn on_voxel_used(&mut self, at: Vec3, normal: Vec3, mat: Mat) {}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// Falling pieces, fire, water, creatures.
    World,
    Player,
    /// This script or another one.
    Script,
}

/// Voxels that changed in one tick around one place.
#[derive(Clone, Debug)]
pub struct Change {
    /// Middle of the changed place.
    pub at: Vec3,
    pub radius: f32,
    pub who: Who,
    /// Old material, new material, number of voxels.
    pub list: Vec<(Mat, Mat, u32)>,
}

impl Change {
    /// How many voxels of this material are gone.
    pub fn lost(&self, mat: Mat) -> u32 {
        self.list.iter().filter(|c| c.0 == mat).map(|c| c.2).sum()
    }
    /// How many voxels of this material are new.
    pub fn gained(&self, mat: Mat) -> u32 {
        self.list.iter().filter(|c| c.1 == mat).map(|c| c.2).sum()
    }
}

/// A loose or landed piece.
#[derive(Clone, Debug)]
pub struct Piece {
    pub id: u32,
    /// Its middle.
    pub at: Vec3,
    /// Metres per second.
    pub speed: Vec3,
    pub voxels: u32,
    /// Materials and voxels, the most frequent first.
    pub mats: Vec<(Mat, u32)>,
}

impl Piece {
    pub fn count(&self, mat: Mat) -> u32 {
        self.mats.iter().find(|m| m.0 == mat).map_or(0, |m| m.1)
    }
}

#[derive(Clone, Debug)]
pub struct ItemUsed {
    /// Full name: "core:blast_jar".
    pub item: String,
    pub at: Vec3,
    /// The way it flew.
    pub dir: Vec3,
}

#[derive(Clone, Debug)]
pub struct Creature {
    pub id: u32,
    /// Full name: "core:tumbleback".
    pub kind: String,
    pub at: Vec3,
}

// ---------------------------------------------------------------------------------------------
// Places
// ---------------------------------------------------------------------------------------------

/// A place or a direction. Places are metres.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    pub const ZERO: Vec3 = vec3(0.0, 0.0, 0.0);

    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        vec3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn distance(self, o: Vec3) -> f32 {
        (self - o).length()
    }
    /// The same direction with length 1. Zero stays zero.
    pub fn unit(self) -> Vec3 {
        let l = self.length();
        if l > 1e-9 { self * (1.0 / l) } else { Vec3::ZERO }
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        vec3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, o: Vec3) {
        *self = *self + o;
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        vec3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        self * -1.0
    }
}
impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, f: f32) -> Vec3 {
        vec3(self.x * f, self.y * f, self.z * f)
    }
}

/// A place with directions, for building. Voxel (x, y, z) of a frame goes x voxels to the side,
/// y voxels up and z voxels to the front. Get one with [`frame`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Frame {
    pub corner: Vec3,
    pub side: Vec3,
    pub up: Vec3,
    pub front: Vec3,
}

impl Frame {
    /// The same frame, moved by voxels.
    pub fn moved(&self, side: i32, up: i32, front: i32) -> Frame {
        Frame { corner: self.point(side as f32, up as f32, front as f32), ..*self }
    }
    /// World place of a point given in voxels.
    pub fn point(&self, side: f32, up: f32, front: f32) -> Vec3 {
        self.corner + (self.side * side + self.up * up + self.front * front) * VOXEL
    }
    /// World place of the middle of a voxel.
    pub fn middle(&self, side: i32, up: i32, front: i32) -> Vec3 {
        self.point(side as f32 + 0.5, up as f32 + 0.5, front as f32 + 0.5)
    }
    /// The frame turned a quarter to the side.
    pub fn turned(&self) -> Frame {
        Frame { side: -self.front, front: self.side, ..*self }
    }
}

/// A material. Ask for its number once with [`mat`] and keep it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Mat(pub u16);

impl Mat {
    pub const AIR: Mat = Mat(0);
    /// In [`Cells`]: leave this voxel as it is.
    pub const KEEP: Mat = Mat(u16::MAX);

    pub fn is_air(self) -> bool {
        self.0 == 0
    }
}

impl Default for Mat {
    fn default() -> Mat {
        Mat::KEEP
    }
}

/// A box of voxels, to read or write many at once.
#[derive(Clone, Debug)]
pub struct Cells {
    pub frame: Frame,
    /// Voxels to the side, up and to the front. 1 to 256 each.
    pub size: [u32; 3],
    /// x first, then z, then y.
    pub mats: Vec<Mat>,
}

impl Cells {
    /// A box that changes nothing yet.
    pub fn new(frame: Frame, size: [u32; 3]) -> Cells {
        let n = (size[0] * size[1] * size[2]) as usize;
        Cells { frame, size, mats: vec![Mat::KEEP; n] }
    }
    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let ok = |v: i32, n: u32| v >= 0 && (v as u32) < n;
        (ok(x, self.size[0]) && ok(y, self.size[1]) && ok(z, self.size[2])).then(|| {
            x as usize + self.size[0] as usize * (z as usize + self.size[2] as usize * y as usize)
        })
    }
    /// [`Mat::KEEP`] outside of the box.
    pub fn get(&self, x: i32, y: i32, z: i32) -> Mat {
        self.index(x, y, z).map_or(Mat::KEEP, |i| self.mats[i])
    }
    /// Does nothing outside of the box.
    pub fn set(&mut self, x: i32, y: i32, z: i32, mat: Mat) {
        if let Some(i) = self.index(x, y, z) {
            self.mats[i] = mat;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Questions
// ---------------------------------------------------------------------------------------------

/// The number of a material: "core:stone", or "moon_rock" for one of your own pack.
/// For an unknown name you get `Mat::KEEP`, and a message says so.
pub fn mat(name: &str) -> Mat {
    ask(1, |w| w.u8(0).text(name)).map_or(Mat::KEEP, |mut r| Mat(r.u16()))
}

/// The full name of a material.
pub fn mat_name(mat: Mat) -> String {
    ask(160, |w| w.u8(1).u16(mat.0)).map_or(String::new(), |r| r.rest())
}

/// The material at a place. Outside of the world it is air.
pub fn mat_at(at: Vec3) -> Mat {
    let f = Frame { corner: at, side: vec3(1.0, 0.0, 0.0), up: vec3(0.0, 1.0, 0.0), front: vec3(0.0, 0.0, 1.0) };
    // A box of one voxel whose middle is the place.
    let f = Frame { corner: f.point(-0.5, -0.5, -0.5), ..f };
    read_box(&f, [1, 1, 1]).map_or(Mat::AIR, |c| c.mats[0])
}

/// Direction to the ground, length 1.
pub fn down(at: Vec3) -> Vec3 {
    ask(12, |w| w.u8(3).vec3(at)).map_or(vec3(0.0, -1.0, 0.0), |mut r| r.vec3())
}

/// Direction away from the ground, length 1.
pub fn up(at: Vec3) -> Vec3 {
    -down(at)
}

/// A frame for building here, lined up with the voxels. The place lies in its voxel (0, 0, 0).
pub fn frame(at: Vec3) -> Frame {
    ask(48, |w| w.u8(2).vec3(at)).map_or(
        Frame { corner: at, side: vec3(1.0, 0.0, 0.0), up: vec3(0.0, 1.0, 0.0), front: vec3(0.0, 0.0, 1.0) },
        |mut r| Frame { corner: r.vec3(), side: r.vec3(), up: r.vec3(), front: r.vec3() },
    )
}

/// Reads a whole box. Much faster than many `mat_at`. `None` if you read too much in one tick.
pub fn read_box(frame: &Frame, size: [u32; 3]) -> Option<Cells> {
    let n = (size[0] * size[1] * size[2]) as usize;
    let mut r = ask(n * 2, |w| w.u8(4).frame(frame).size(size))?;
    let mats = (0..n).map(|_| Mat(r.u16())).collect();
    Some(Cells { frame: *frame, size, mats })
}

#[derive(Copy, Clone, Debug)]
pub struct Hit {
    pub at: Vec3,
    /// Out of the surface, length 1.
    pub normal: Vec3,
    pub mat: Mat,
}

/// The first solid voxel along a line. `max` in metres, at most 64.
pub fn ray(from: Vec3, dir: Vec3, max: f32) -> Option<Hit> {
    let mut r = ask(26, |w| w.u8(5).vec3(from).vec3(dir).f32(max))?;
    (!r.is_empty()).then(|| Hit { at: r.vec3(), normal: r.vec3(), mat: Mat(r.u16()) })
}

/// The ground under a place, at most `max` metres below.
pub fn ground_below(at: Vec3, max: f32) -> Option<Hit> {
    ray(at, down(at), max)
}

#[derive(Copy, Clone, Debug)]
pub struct Player {
    pub feet: Vec3,
    pub eyes: Vec3,
    /// Where the player looks, length 1.
    pub look: Vec3,
}

pub fn player() -> Option<Player> {
    let mut r = ask(36, |w| w.u8(6))?;
    (!r.is_empty()).then(|| Player { feet: r.vec3(), eyes: r.vec3(), look: r.vec3() })
}

/// Creatures around a place, the nearest first, at most 32.
pub fn creatures(at: Vec3, radius: f32) -> Vec<Creature> {
    let Some(mut r) = ask(4096, |w| w.u8(7).vec3(at).f32(radius)) else { return Vec::new() };
    (0..r.u16()).map(|_| r.creature()).collect()
}

/// A number that is saved with the world. Other packs can read yours: "your_pack:name".
pub fn value(name: &str) -> Option<f64> {
    let mut r = ask(8, |w| w.u8(8).text(name))?;
    (!r.is_empty()).then(|| r.f64())
}

/// A random number from 0 up to 1. The same world gives the same numbers.
pub fn random() -> f32 {
    (unsafe { game::random() } as u32 >> 8) as f32 / 16_777_216.0
}

/// A random number between two others.
pub fn random_between(low: f32, high: f32) -> f32 {
    low + (high - low) * random()
}

// ---------------------------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------------------------

/// Fills a ball. `radius` in metres. `Mat::AIR` digs.
pub fn fill_ball(center: Vec3, radius: f32, mat: Mat) -> bool {
    convert_ball(center, radius, Mat::KEEP, mat)
}
/// Turns one material into another inside of a ball. `from = Mat::AIR` fills only empty places.
pub fn convert_ball(center: Vec3, radius: f32, from: Mat, to: Mat) -> bool {
    act(|w| w.u8(0).u8(0).vec3(center).f32(radius).u16(to.0).u16(from.0))
}
/// Fills a box. `size` in voxels: side, up, front.
pub fn fill_box(frame: &Frame, size: [u32; 3], mat: Mat) -> bool {
    convert_box(frame, size, Mat::KEEP, mat)
}
pub fn convert_box(frame: &Frame, size: [u32; 3], from: Mat, to: Mat) -> bool {
    act(|w| w.u8(0).u8(1).frame(frame).size(size).u16(to.0).u16(from.0))
}
/// Fills a round column that stands on `base`. `radius` and `height` in metres.
pub fn fill_cylinder(base: Vec3, up: Vec3, radius: f32, height: f32, mat: Mat) -> bool {
    convert_cylinder(base, up, radius, height, Mat::KEEP, mat)
}
pub fn convert_cylinder(base: Vec3, up: Vec3, radius: f32, height: f32, from: Mat, to: Mat) -> bool {
    act(|w| w.u8(0).u8(2).vec3(base).vec3(up).f32(radius).f32(height).u16(to.0).u16(from.0))
}
/// Writes a whole box. Voxels with `Mat::KEEP` stay as they are.
pub fn paint(cells: &Cells) -> bool {
    act(|w| w.u8(1).cells(cells))
}
/// Builds a shape from `prefabs/`. Its anchor comes to the corner of the frame.
pub fn place_prefab(name: &str, frame: &Frame) -> bool {
    act(|w| w.u8(2).text(name).frame(frame).u8(0))
}
/// The same, but it falls as one piece.
pub fn drop_prefab(name: &str, frame: &Frame) -> bool {
    act(|w| w.u8(2).text(name).frame(frame).u8(1))
}
/// Breaks what is weaker than `power`. Stone needs more than 60. The power gets weaker with the
/// distance. `radius` at most 8 m.
pub fn explode(at: Vec3, radius: f32, power: f32) -> bool {
    act(|w| w.u8(3).vec3(at).f32(radius).f32(power).u8(0).u8(0))
}
pub fn explode_with_fire(at: Vec3, radius: f32, power: f32) -> bool {
    act(|w| w.u8(3).vec3(at).f32(radius).f32(power).u8(1).u8(0))
}
/// Puts out fire and breaks nothing.
pub fn put_out_fire(at: Vec3, radius: f32) -> bool {
    act(|w| w.u8(3).vec3(at).f32(radius).f32(0.0).u8(0).u8(1))
}
/// Sets fire to everything that burns.
pub fn ignite(at: Vec3, radius: f32) -> bool {
    act(|w| w.u8(4).vec3(at).f32(radius))
}
/// Adds speed (metres per second) to loose pieces, creatures and the player.
pub fn push(at: Vec3, radius: f32, speed: Vec3) -> bool {
    act(|w| w.u8(5).vec3(at).f32(radius).vec3(speed))
}
pub fn spawn_creature(kind: &str, at: Vec3) -> bool {
    act(|w| w.u8(6).text(kind).vec3(at))
}
/// A new loose piece. `speed` in metres per second.
pub fn spawn_piece(cells: &Cells, speed: Vec3) -> bool {
    act(|w| w.u8(7).cells(cells).vec3(speed))
}
/// `loudness` from 0 to 1. The guide lists the sounds of the game.
pub fn play_sound(name: &str, at: Vec3, loudness: f32) -> bool {
    act(|w| w.u8(8).text(name).vec3(at).f32(loudness))
}
/// A message on the screen.
pub fn show_text(text: &str) -> bool {
    act(|w| w.u8(9).text(text).f32(5.0).u8(0))
}
/// A text that floats in the world.
pub fn show_sign(text: &str, at: Vec3, seconds: f32) -> bool {
    act(|w| w.u8(9).text(text).f32(seconds).u8(1).vec3(at))
}
/// Keeps a number in the saved world. Everything else that a script remembers is gone after
/// loading.
pub fn set_value(name: &str, value: f64) -> bool {
    act(|w| w.u8(10).text(name).f64(value))
}

/// A line for the message list, for looking for mistakes. Players do not see it on the screen.
pub fn log(text: &str) {
    unsafe { game::log(0, text.as_ptr(), text.len() as u32) }
}

// ---------------------------------------------------------------------------------------------
// From here on: how it works inside. You do not need to read this.
// ---------------------------------------------------------------------------------------------

mod game {
    #[link(wasm_import_module = "topplestone")]
    unsafe extern "C" {
        pub fn event_read(to: *mut u8, room: u32) -> i32;
        pub fn act(from: *const u8, len: u32) -> i32;
        pub fn ask(from: *const u8, len: u32, to: *mut u8, room: u32) -> i32;
        pub fn log(level: i32, from: *const u8, len: u32);
        pub fn random() -> i32;
    }
}

thread_local! {
    static OUT: RefCell<Writer> = const { RefCell::new(Writer(Vec::new())) };
    static IN: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn act(write: impl FnOnce(&mut Writer) -> &mut Writer) -> bool {
    OUT.with_borrow_mut(|w| {
        w.0.clear();
        write(w);
        unsafe { game::act(w.0.as_ptr(), w.0.len() as u32) == 0 }
    })
}

/// `room`: the most bytes that the answer can have.
fn ask(room: usize, write: impl FnOnce(&mut Writer) -> &mut Writer) -> Option<Reader> {
    OUT.with_borrow_mut(|w| {
        w.0.clear();
        write(w);
        let mut to = vec![0; room.max(8)];
        let n = unsafe {
            game::ask(w.0.as_ptr(), w.0.len() as u32, to.as_mut_ptr(), to.len() as u32)
        };
        to.truncate(usize::try_from(n).ok()?);
        Some(Reader(to.into_iter()))
    })
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn vec3(&mut self, v: Vec3) -> &mut Self {
        self.f32(v.x).f32(v.y).f32(v.z)
    }
    fn text(&mut self, s: &str) -> &mut Self {
        let mut n = s.len().min(1000);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        self.u16(n as u16);
        self.0.extend(&s.as_bytes()[..n]);
        self
    }
    fn frame(&mut self, f: &Frame) -> &mut Self {
        self.vec3(f.corner).vec3(f.side).vec3(f.up).vec3(f.front)
    }
    fn size(&mut self, s: [u32; 3]) -> &mut Self {
        for n in s {
            self.0.extend(n.to_le_bytes());
        }
        self
    }
    fn cells(&mut self, c: &Cells) -> &mut Self {
        self.frame(&c.frame).size(c.size);
        for m in &c.mats {
            self.u16(m.0);
        }
        self
    }
}

/// Reads what the game wrote. Missing bytes are 0.
struct Reader(std::vec::IntoIter<u8>);

impl Reader {
    fn is_empty(&self) -> bool {
        self.0.as_slice().is_empty()
    }
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        std::array::from_fn(|_| self.0.next().unwrap_or(0))
    }
    fn u8(&mut self) -> u8 {
        self.0.next().unwrap_or(0)
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.bytes())
    }
    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.bytes())
    }
    fn vec3(&mut self) -> Vec3 {
        Vec3 { x: self.f32(), y: self.f32(), z: self.f32() }
    }
    fn text(&mut self) -> String {
        let n = self.u16() as usize;
        String::from_utf8_lossy(&self.0.by_ref().take(n).collect::<Vec<_>>()).into_owned()
    }
    fn rest(self) -> String {
        String::from_utf8_lossy(self.0.as_slice()).into_owned()
    }
    fn creature(&mut self) -> Creature {
        Creature { id: self.u32(), at: self.vec3(), kind: self.text() }
    }
    fn piece(&mut self) -> Piece {
        Piece {
            id: self.u32(),
            at: self.vec3(),
            speed: self.vec3(),
            voxels: self.u32(),
            mats: (0..self.u16()).map(|_| (Mat(self.u16()), self.u32())).collect(),
        }
    }
}

#[doc(hidden)]
pub fn run_event<T: Mod>(script: &mut T, kind: i32, len: i32) {
    let mut bytes = IN.take();
    bytes.resize(len.max(0) as usize, 0);
    unsafe { game::event_read(bytes.as_mut_ptr(), bytes.len() as u32) };
    let mut r = Reader(bytes.into_iter());
    match kind {
        0 => script.on_start(r.u8() != 0),
        1 => script.on_tick(r.f32(), r.f64()),
        2 => {
            let (at, radius) = (r.vec3(), r.f32());
            let who = match r.u8() {
                1 => Who::Player,
                2 => Who::Script,
                _ => Who::World,
            };
            let list = (0..r.u16()).map(|_| (Mat(r.u16()), Mat(r.u16()), r.u32())).collect();
            script.on_voxels_changed(&Change { at, radius, who, list });
        }
        3 => script.on_piece_loose(&r.piece()),
        4 => {
            let piece = r.piece();
            script.on_piece_landed(&piece, r.f32());
        }
        5 => script.on_item_used(&ItemUsed { item: r.text(), at: r.vec3(), dir: r.vec3() }),
        6 => {
            let creature = r.creature();
            script.on_creature_near(&creature, r.f32());
        }
        7 => script.on_heart_raised(r.vec3(), r.f32()),
        8 => script.on_voxel_used(r.vec3(), r.vec3(), Mat(r.u16())),
        // An event of a newer game.
        _ => {}
    }
}

/// Shows the text of a panic in the game.
#[doc(hidden)]
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|info| {
        let text = match info.payload().downcast_ref::<&str>() {
            Some(s) => s.to_string(),
            None => info.payload().downcast_ref::<String>().cloned().unwrap_or_default(),
        };
        let place = info.location().map(|l| format!("{} line {}: ", l.file(), l.line()));
        let text = place.unwrap_or_default() + &text;
        unsafe { game::log(3, text.as_ptr(), text.len() as u32) }
    }));
}

/// Tells the game which type is the script. Write it once: `start_mod!(MyMod);`
macro_rules! start_mod {
    ($script:ty) => {
        std::thread_local! {
            static SCRIPT: std::cell::RefCell<$script> = Default::default();
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn tp_version() -> i32 {
            $crate::topplestone::catch_panics();
            1
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn tp_event(kind: i32, len: i32) {
            SCRIPT.with_borrow_mut(|s| $crate::topplestone::run_event(s, kind, len));
        }
    };
}
pub(crate) use start_mod;
