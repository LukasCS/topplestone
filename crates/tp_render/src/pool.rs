//! Bricks as the shader reads them, and the places they get in the storage buffer.
//!
//! Most bricks hold only a few materials. They are written short, so that the surface of a
//! whole planet fits: 17 words for one material and air, 49 words for up to four, 144 for more.
//! A brick in low detail needs 2 words: one material for each of its 8 leaves.

use crate::layout::*;
use tp_core::Brick;

/// Words of the four ways to write a brick, and of the table of a chunk.
const SIZES: [u32; 5] = [144, 49, 17, 2, TABLE_WORDS];
pub const COARSE: u32 = 3;
pub const TABLE: u32 = 4;
const PAGE: u32 = 4_096;

/// How the brick behind a pointer is written. `None` = the pointer says everything.
pub fn way_of(pointer: u32) -> Option<u32> {
    (pointer != 0 && pointer & ONE_MATERIAL == 0).then(|| pointer >> 28 & 3)
}

pub fn words_of(pointer: u32) -> u32 {
    way_of(pointer).map_or(0, |w| SIZES[w as usize])
}

/// The way in the bits of a pointer, for a brick at `place`.
pub fn pointer_to(way: u32, place: u32, has_clear: bool) -> u32 {
    way << 28 | place | if has_clear { HAS_CLEAR } else { 0 }
}

/// A brick with mixed contents, written for the shader.
pub struct Written {
    pub way: u32,
    pub has_clear: bool,
    words: [u32; 144],
}

impl Written {
    pub fn words(&self) -> &[u32] {
        &self.words[..SIZES[self.way as usize] as usize]
    }

    pub fn new(mats: &[u8; 512], masks: &[u64; 8], clear: &[bool; 256]) -> Written {
        let mut w = Written { way: 0, has_clear: false, words: [0; 144] };
        for (pair, mask) in w.words.as_chunks_mut::<2>().0.iter_mut().zip(masks) {
            *pair = [*mask as u32, (*mask >> 32) as u32];
        }
        // The first four materials that are not air.
        let (mut found, mut count) = ([0u8; 4], 0);
        let mut last = 0;
        for &m in mats {
            if m == 0 || m == last {
                continue;
            }
            last = m;
            w.has_clear |= clear[m as usize];
            if count <= 4 && !found[..count.min(4)].contains(&m) {
                if count < 4 {
                    found[count] = m;
                }
                count += 1;
            }
        }
        match count {
            0 | 1 => {
                w.way = 2;
                w.words[16] = found[0] as u32;
            }
            2..=4 => {
                w.way = 1;
                w.words[16] = u32::from_le_bytes(found);
                for (n, &m) in mats.iter().enumerate() {
                    let i = found.iter().position(|&f| f == m && m != 0).unwrap_or(0) as u32;
                    w.words[17 + n / 16] |= i << (n % 16 * 2);
                }
            }
            _ => {
                for (word, four) in w.words[16..].iter_mut().zip(mats.as_chunks::<4>().0) {
                    *word = u32::from_le_bytes(*four);
                }
            }
        }
        w
    }
}

/// Reads a voxel of a written brick the way the shader does. `n` = place in the brick.
pub fn read(pointer: u32, words: &[u32], n: usize) -> u8 {
    let (x, z, y) = (n & 7, n >> 3 & 7, n >> 6);
    let leaf = (x >> 2) + 2 * (z >> 2) + 4 * (y >> 2);
    let Some(way) = way_of(pointer) else { return (pointer & 255) as u8 };
    if way == COARSE {
        return words[leaf / 4].to_le_bytes()[leaf % 4];
    }
    let bit = (x & 3) + 4 * (z & 3) + 16 * (y & 3);
    if words[2 * leaf + bit / 32] >> (bit % 32) & 1 == 0 {
        return 0;
    }
    match way {
        2 => words[16] as u8,
        1 => words[16].to_le_bytes()[(words[17 + n / 16] >> (n % 16 * 2) & 3) as usize],
        _ => words[16 + n / 4].to_le_bytes()[n % 4],
    }
}

/// The same brick in low detail: for each leaf the material of its highest voxel, because the
/// land is mostly seen from above. A leaf with only one voxel counts too: a thin mast stays.
pub fn coarse(pointer: u32, words: &[u32]) -> [u32; 2] {
    let mut out = [0u32; 2];
    if way_of(pointer).is_none() {
        return [(pointer & 255) * 0x0101_0101; 2];
    }
    for leaf in 0..8usize {
        let mask = words[2 * leaf] as u64 | (words[2 * leaf + 1] as u64) << 32;
        if mask == 0 {
            continue;
        }
        let top = 63 - mask.leading_zeros() as usize;
        let (x, z, y) = (top & 3, top >> 2 & 3, top >> 4);
        let n = (x + 4 * (leaf & 1)) + 8 * (z + 4 * (leaf >> 1 & 1)) + 64 * (y + 4 * (leaf >> 2));
        out[leaf / 4] |= (read(pointer, words, n) as u32) << (leaf % 4 * 8);
    }
    out
}

pub fn most_common(b: &Brick) -> u8 {
    match b {
        Brick::Uniform(m) => m.0,
        Brick::Dense(d) => {
            let mut n = [0u16; 256];
            for &m in d.mats() {
                n[m as usize] += 1;
            }
            (1..=255u8).max_by_key(|&m| n[m as usize]).unwrap_or(0)
        }
    }
}

struct Page {
    size: u8,
    /// Places that were given back. Places from `fresh` on were never used.
    free: Vec<u16>,
    fresh: u16,
    used: u16,
}

/// Gives out places of five sizes. Pages of 4,096 words each hold places of one size; an empty
/// page can take another size.
pub struct Pool {
    first: u32,
    pages: Vec<Page>,
    limit: usize,
    /// Pages with room, for each size. The lowest page is filled first.
    room: [std::collections::BTreeSet<u32>; 5],
    empty: Vec<u32>,
}

impl Pool {
    /// For the words from `first` up to, but not including, `end`.
    pub fn new(first: u32, end: u32) -> Pool {
        Pool {
            first,
            pages: Vec::new(),
            limit: ((end - first) / PAGE) as usize,
            room: Default::default(),
            empty: Vec::new(),
        }
    }

    /// Words from the first place to the end of the last page that was ever used.
    pub fn reach(&self) -> u32 {
        self.pages.len() as u32 * PAGE
    }

    pub fn capacity(&self) -> u32 {
        self.limit as u32 * PAGE
    }

    /// Pages that nobody uses.
    pub fn free_pages(&self) -> usize {
        self.limit - self.pages.len() + self.empty.len()
    }

    pub fn take(&mut self, size: u32) -> Option<u32> {
        let s = size as usize;
        let p = match self.room[s].first() {
            Some(&p) => p,
            None => {
                let page = || Page { size: size as u8, free: Vec::new(), fresh: 0, used: 0 };
                let p = match self.empty.pop() {
                    Some(p) => {
                        self.pages[p as usize] = page();
                        p
                    }
                    None if self.pages.len() < self.limit => {
                        self.pages.push(page());
                        self.pages.len() as u32 - 1
                    }
                    None => return None,
                };
                self.room[s].insert(p);
                p
            }
        };
        let page = &mut self.pages[p as usize];
        let n = page.free.pop().unwrap_or_else(|| {
            page.fresh += 1;
            page.fresh - 1
        });
        page.used += 1;
        if page.used as u32 == PAGE / SIZES[s] {
            self.room[s].remove(&p);
        }
        Some(self.first + p * PAGE + n as u32 * SIZES[s])
    }

    pub fn give_back(&mut self, size: u32, place: u32) {
        let (p, at) = ((place - self.first) / PAGE, (place - self.first) % PAGE);
        let page = &mut self.pages[p as usize];
        debug_assert_eq!(page.size as u32, size);
        page.free.push((at / SIZES[size as usize]) as u16);
        page.used -= 1;
        if page.used == 0 {
            self.room[size as usize].remove(&p);
            self.empty.push(p);
        } else {
            self.room[size as usize].insert(p);
        }
    }

    /// Gives back the place of a brick, if it has one.
    pub fn give_back_brick(&mut self, pointer: u32) {
        if let Some(way) = way_of(pointer) {
            self.give_back(way, pointer & PLACE_MASK);
        }
    }
}

/// The processor's own copy of written bricks, without a limit.
pub struct Shelf {
    pool: Pool,
    words: Vec<u32>,
    /// Bricks that lie here.
    pub count: usize,
}

impl Default for Shelf {
    fn default() -> Self {
        Shelf { pool: Pool::new(0, PLACE_MASK), words: Vec::new(), count: 0 }
    }
}

impl Shelf {
    pub fn words(&self, pointer: u32) -> &[u32] {
        let at = (pointer & PLACE_MASK) as usize;
        &self.words[at..at + words_of(pointer) as usize]
    }

    pub fn read(&self, pointer: u32, n: usize) -> u8 {
        match way_of(pointer) {
            None => (pointer & 255) as u8,
            Some(_) => read(pointer, self.words(pointer), n),
        }
    }

    pub fn put(&mut self, w: &Written) -> u32 {
        // 2^28 words are 1 GiB: far more than any world needs.
        let Some(at) = self.pool.take(w.way) else { return ONE_MATERIAL | w.words[16] & 255 };
        if self.words.len() < self.pool.reach() as usize {
            self.words.resize(self.pool.reach() as usize, 0);
        }
        self.words[at as usize..][..w.words().len()].copy_from_slice(w.words());
        self.count += 1;
        pointer_to(w.way, at, w.has_clear)
    }

    /// Writes a brick and returns its pointer.
    pub fn store(&mut self, b: &Brick, clear: &[bool; 256]) -> u32 {
        match b {
            Brick::Uniform(m) if m.is_air() => 0,
            Brick::Uniform(m) => ONE_MATERIAL | m.0 as u32,
            Brick::Dense(d) => self.put(&Written::new(d.mats(), d.masks(), clear)),
        }
    }

    pub fn remove(&mut self, pointer: u32) {
        if way_of(pointer).is_some() {
            self.count -= 1;
            self.pool.give_back_brick(pointer);
        }
    }

    /// Copies a brick from another shelf.
    pub fn take_over(&mut self, from: &Shelf, pointer: u32) -> u32 {
        let Some(way) = way_of(pointer) else { return pointer };
        let mut w = Written { way, has_clear: pointer & HAS_CLEAR != 0, words: [0; 144] };
        let words = from.words(pointer);
        w.words[..words.len()].copy_from_slice(words);
        self.put(&w)
    }

    pub fn holds_clear(&self, pointer: u32, clear: &[bool; 256]) -> bool {
        (0..512).any(|n| clear[self.read(pointer, n) as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tp_core::Mat;

    #[test]
    fn render_bricks_written_and_read() {
        let mut clear = [false; 256];
        clear[7] = true;
        let mut shelf = Shelf::default();
        for kinds in 1..9u32 {
            for round in 0..40u32 {
                let r = |i: usize| tp_core::hash_u64(kinds as u64, round as u64, glam::IVec3::new(i as i32, 0, 0), 3) >> 9;
                let mats: [u8; 512] = std::array::from_fn(|i| {
                    if r(i) % 3 == 0 { 0 } else { 3 + (r(i) / 7 % kinds as u64) as u8 }
                });
                let b = Brick::from_mats(&mats);
                let p = shelf.store(&b, &clear);
                for (i, &m) in mats.iter().enumerate() {
                    assert_eq!(shelf.read(p, i), m);
                }
                assert_eq!(way_of(p), Some(if kinds == 1 { 2 } else if kinds <= 4 { 1 } else { 0 }));
                assert_eq!(p & HAS_CLEAR != 0, mats.contains(&7));
                let low = coarse(p, shelf.words(p));
                let masks = b.masks();
                for (leaf, mask) in masks.iter().enumerate() {
                    let m = low[leaf / 4].to_le_bytes()[leaf % 4];
                    assert_eq!(m == 0, *mask == 0);
                }
                if round % 2 == 0 {
                    shelf.remove(p);
                }
            }
        }
        assert_eq!(shelf.count, 160);
        assert_eq!(shelf.store(&Brick::Uniform(Mat(9)), &clear), ONE_MATERIAL | 9);
    }

    #[test]
    fn render_pool_places_never_overlap() {
        let mut p = Pool::new(100, 100 + 40 * PAGE);
        let mut held: Vec<(u32, u32)> = Vec::new();
        for i in 0..40_000u32 {
            let r = (tp_core::hash_u64(4, i as u64, glam::IVec3::ZERO, 1) >> 11) as u32;
            if r % 5 < 3 {
                let size = r / 5 % 5;
                if let Some(at) = p.take(size) {
                    assert!(at >= 100 && at + SIZES[size as usize] <= 100 + 40 * PAGE);
                    held.push((size, at));
                }
            } else if !held.is_empty() {
                let (size, at) = held.swap_remove(r as usize / 5 % held.len());
                p.give_back(size, at);
            }
        }
        held.sort_by_key(|h| h.1);
        assert!(held.windows(2).all(|w| w[0].1 + SIZES[w[0].0 as usize] <= w[1].1));
        held.into_iter().for_each(|(s, at)| p.give_back(s, at));
        assert_eq!(p.free_pages(), 40);
        assert!((0..40).all(|_| (0..PAGE / 144).all(|_| p.take(0).is_some())));
        assert_eq!(p.take(0), None);
    }
}
