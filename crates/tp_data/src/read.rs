//! Typed reading of TOML tables that remembers line numbers, so that every mistake can be
//! reported with file and line.

use glam::{IVec3, Vec3};
use std::cell::RefCell;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// A mistake inside one entry: line (1 = first) and reason.
#[derive(Clone, Debug)]
pub struct Bad {
    pub line: u32,
    pub reason: String,
}

pub type Read<T> = Result<T, Bad>;

/// The line that contains byte `at`.
pub fn line_of(text: &str, at: usize) -> u32 {
    let end = at.min(text.len());
    1 + text.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count() as u32
}

/// One table of a file. It notes which keys were asked for, so that typing mistakes in key
/// names are found by [`Fields::finish`].
pub struct Fields<'a, 'i> {
    pub text: &'a str,
    /// Line of the table itself, used when something is missing.
    pub line: u32,
    items: Vec<(&'a str, u32, &'a Spanned<DeValue<'i>>)>,
    used: RefCell<Vec<bool>>,
}

impl<'a, 'i> Fields<'a, 'i> {
    pub fn new(text: &'a str, line: u32, table: &'a DeTable<'i>) -> Self {
        let mut items: Vec<_> = table
            .iter()
            .map(|(k, v)| (k.get_ref().as_ref(), line_of(text, k.span().start), v))
            .collect();
        items.sort_by_key(|i| i.2.span().start);
        let used = RefCell::new(vec![false; items.len()]);
        Fields { text, line, items, used }
    }

    fn get(&self, key: &str) -> Option<(u32, &'a Spanned<DeValue<'i>>)> {
        let i = self.items.iter().position(|e| e.0 == key)?;
        self.used.borrow_mut()[i] = true;
        Some((self.items[i].1, self.items[i].2))
    }

    /// The line of a key, or of the table if the key is not there.
    pub fn line_of_key(&self, key: &str) -> u32 {
        self.items.iter().find(|e| e.0 == key).map_or(self.line, |e| e.1)
    }

    pub fn bad(&self, key: &str, reason: impl std::fmt::Display) -> Bad {
        Bad { line: self.line_of_key(key), reason: format!("{key}: {reason}") }
    }

    pub fn missing(&self, key: &str) -> Bad {
        Bad { line: self.line, reason: format!("{key} is missing") }
    }

    /// Turns an optional value into a required one.
    pub fn need<T>(&self, key: &str, v: Option<T>) -> Read<T> {
        v.ok_or_else(|| self.missing(key))
    }

    pub fn str(&self, key: &str) -> Read<Option<&'a str>> {
        match self.get(key) {
            None => Ok(None),
            Some((_, v)) => match v.get_ref() {
                DeValue::String(s) => Ok(Some(s.as_ref())),
                other => Err(self.bad(key, format!("must be a text, not {}", kind(other)))),
            },
        }
    }

    pub fn bool(&self, key: &str) -> Read<Option<bool>> {
        match self.get(key) {
            None => Ok(None),
            Some((_, v)) => match v.get_ref() {
                DeValue::Boolean(b) => Ok(Some(*b)),
                other => Err(self.bad(key, format!("must be true or false, not {}", kind(other)))),
            },
        }
    }

    /// A number from `lo` to `hi`, written with or without a point.
    pub fn num(&self, key: &str, lo: f32, hi: f32) -> Read<Option<f32>> {
        match self.get(key) {
            None => Ok(None),
            Some((_, v)) => self.number(key, v.get_ref(), lo, hi).map(Some),
        }
    }

    fn number(&self, key: &str, v: &DeValue<'_>, lo: f32, hi: f32) -> Read<f32> {
        let n = match v {
            DeValue::Integer(i) => {
                i64::from_str_radix(i.as_str(), i.radix()).ok().map(|n| n as f64)
            }
            DeValue::Float(f) => f.as_str().parse::<f64>().ok(),
            other => return Err(self.bad(key, format!("must be a number, not {}", kind(other)))),
        };
        match n {
            Some(n) if n >= lo as f64 && n <= hi as f64 => Ok(n as f32),
            _ => Err(self.bad(key, format!("must be from {lo} to {hi}"))),
        }
    }

    /// A whole number from `lo` to `hi`.
    pub fn int(&self, key: &str, lo: i64, hi: i64) -> Read<Option<i64>> {
        match self.get(key) {
            None => Ok(None),
            Some((_, v)) => self.integer(key, v.get_ref(), lo, hi).map(Some),
        }
    }

    fn integer(&self, key: &str, v: &DeValue<'_>, lo: i64, hi: i64) -> Read<i64> {
        let DeValue::Integer(i) = v else {
            return Err(self.bad(key, format!("must be a whole number, not {}", kind(v))));
        };
        match i64::from_str_radix(i.as_str(), i.radix()) {
            Ok(n) if n >= lo && n <= hi => Ok(n),
            _ => Err(self.bad(key, format!("must be from {lo} to {hi}"))),
        }
    }

    fn three(&self, key: &str) -> Read<Option<[&'a DeValue<'i>; 3]>> {
        let Some((_, v)) = self.get(key) else { return Ok(None) };
        let wrong = || self.bad(key, "must be a list of 3 numbers, like [1, 2, 3]");
        let DeValue::Array(a) = v.get_ref() else { return Err(wrong()) };
        match &a[..] {
            [x, y, z] => Ok(Some([x.get_ref(), y.get_ref(), z.get_ref()])),
            _ => Err(wrong()),
        }
    }

    pub fn vec3(&self, key: &str, lo: f32, hi: f32) -> Read<Option<Vec3>> {
        let Some(a) = self.three(key)? else { return Ok(None) };
        let n = |i: usize| self.number(key, a[i], lo, hi);
        Ok(Some(Vec3::new(n(0)?, n(1)?, n(2)?)))
    }

    pub fn ivec3(&self, key: &str, lo: i32, hi: i32) -> Read<Option<IVec3>> {
        let Some(a) = self.three(key)? else { return Ok(None) };
        let n = |i: usize| self.integer(key, a[i], lo as i64, hi as i64).map(|n| n as i32);
        Ok(Some(IVec3::new(n(0)?, n(1)?, n(2)?)))
    }

    /// A colour written as "#rrggbb".
    pub fn color(&self, key: &str) -> Read<Option<[u8; 3]>> {
        let Some(s) = self.str(key)? else { return Ok(None) };
        let hex = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(n) => Ok(Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])),
            None => Err(self.bad(key, format!("\"{s}\" is not a colour like \"#a0b0c0\""))),
        }
    }

    /// A list of texts.
    pub fn strings(&self, key: &str) -> Read<Option<Vec<&'a str>>> {
        let Some((_, v)) = self.get(key) else { return Ok(None) };
        let wrong = || self.bad(key, "must be a list of texts, like [\"a\", \"b\"]");
        let DeValue::Array(a) = v.get_ref() else { return Err(wrong()) };
        a.iter()
            .map(|e| match e.get_ref() {
                DeValue::String(s) => Ok(s.as_ref()),
                _ => Err(wrong()),
            })
            .collect::<Read<Vec<_>>>()
            .map(Some)
    }

    /// A table inside this one, like `burn = { .. }` or `[item.effect]`.
    pub fn table(&self, key: &str) -> Read<Option<Fields<'a, 'i>>> {
        let Some((line, v)) = self.get(key) else { return Ok(None) };
        match v.get_ref() {
            DeValue::Table(t) => Ok(Some(Fields::new(self.text, line, t))),
            other => Err(self.bad(key, format!("must be a table, not {}", kind(other)))),
        }
    }

    /// The entries of `[[key]]`. With each comes its place in the file, for ordering.
    pub fn tables(&self, key: &str) -> Read<Vec<(usize, Fields<'a, 'i>)>> {
        let Some((_, v)) = self.get(key) else { return Ok(Vec::new()) };
        let wrong = || self.bad(key, format!("must be written as [[{key}]]"));
        let DeValue::Array(a) = v.get_ref() else { return Err(wrong()) };
        a.iter()
            .map(|e| {
                let at = e.span().start;
                match e.get_ref() {
                    DeValue::Table(t) => Ok((at, Fields::new(self.text, line_of(self.text, at), t))),
                    _ => Err(wrong()),
                }
            })
            .collect()
    }

    /// Stops [`Fields::finish`] from reporting more: the table already has a problem.
    pub fn ignore_rest(&self) {
        self.used.borrow_mut().fill(true);
    }

    /// Fails on the first key that nothing asked for: most likely a typing mistake.
    pub fn finish(&self) -> Read<()> {
        let used = self.used.borrow();
        match self.items.iter().zip(used.iter()).find(|(_, u)| !**u) {
            None => Ok(()),
            Some(((key, line, _), _)) => {
                Err(Bad { line: *line, reason: format!("unknown key \"{key}\"") })
            }
        }
    }
}

fn kind(v: &DeValue<'_>) -> &'static str {
    match v {
        DeValue::String(_) => "a text",
        DeValue::Integer(_) => "a whole number",
        DeValue::Float(_) => "a number with a point",
        DeValue::Boolean(_) => "true or false",
        DeValue::Datetime(_) => "a date",
        DeValue::Array(_) => "a list",
        DeValue::Table(_) => "a table",
    }
}
