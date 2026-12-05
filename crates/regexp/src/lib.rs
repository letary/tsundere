//! tsundere's regular expressions: ECMAScript's pattern syntax and semantics (ECMA-262 22.2,
//! with Annex B's syntax without `u` / `v`) behind a small API that knows nothing of the VM.
//!
//! Internal to `tsundere-vm`, the tsundere engine's library: published only because it needs
//! this crate. No stability: anything here may change in any release. Use `tsundere-vm`.
//! Built with the engine's nightly Rust, `nightly-2026-11-18`.
//!
//! A pattern is parsed to a tree (`parse.rs`), compiled to the instructions of a backtracking
//! machine (`compile.rs`) and run by an interpreter (`exec.rs`) generic over how the subject is
//! read: Latin-1 bytes in place, UTF-16 units one per character (no `u` / `v`), or UTF-16 with
//! surrogate pairs as one character (`u` / `v`). Positions are always code unit indices.
//!
//! - `Regex::new(pattern, flags)`: the pattern's UTF-16 units and the flags that shape matching
//!   (`i m s u v`; `g y d` are the caller's: where a search starts and what a match reports).
//!   `validate` parses only.
//! - `Regex::exec(subject, start, sticky, steps, scratch)`: the first match at or after `start`
//!   (only at `start` when `sticky`); the groups are then read from the scratch. A search may
//!   resume at most `steps` choices: past that, or past the backtrack stack's bound, it ends
//!   with `Exhausted` instead of running for as long as an exponential pattern would.
//! - `Scratch`: the capture slots and the backtrack stack, kept by the caller between searches
//!   so that a search allocates nothing once they have grown.
//!
//! The Unicode data (properties, case folding) is generated from the Unicode Character
//! Database by `gen/tables.ts` into `tables.rs`.

#![forbid(unsafe_code)]

mod charset;
mod compile;
mod exec;
mod parse;
mod tables;
mod unicode;

pub use tables::UNICODE_VERSION;

/// The flags a pattern is compiled with.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags {
    /// `i`
    pub ignore_case: bool,
    /// `m`
    pub multiline: bool,
    /// `s`
    pub dot_all: bool,
    /// `u`
    pub unicode: bool,
    /// `v`
    pub unicode_sets: bool,
}

impl Flags {
    /// The flags of a string of `i m s u v` (each at most once, not both `u` and `v`).
    pub fn parse(text: &str) -> Option<Flags> {
        let mut f = Flags::default();
        for c in text.chars() {
            let slot = match c {
                'i' => &mut f.ignore_case,
                'm' => &mut f.multiline,
                's' => &mut f.dot_all,
                'u' => &mut f.unicode,
                'v' => &mut f.unicode_sets,
                _ => return None,
            };
            if *slot {
                return None;
            }
            *slot = true;
        }
        (!(f.unicode && f.unicode_sets)).then_some(f)
    }
}

/// Why a pattern is not a regular expression (the constructor's SyntaxError): V8's words where
/// V8 has them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Error(&'static str);

impl Error {
    pub fn message(self) -> &'static str {
        self.0
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(self.0)
    }
}

/// A search that ran out of steps, or of room for its backtrack stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Exhausted;

/// A string to search: Latin-1 (a byte per unit) or UTF-16.
#[derive(Clone, Copy)]
pub enum Subject<'a> {
    Latin1(&'a [u8]),
    Utf16(&'a [u16]),
}

/// A group name with the groups of that name (more than one when they are in different
/// alternatives; at most one of them takes part in a match).
pub struct GroupName {
    pub name: Box<str>,
    pub groups: Box<[u32]>,
}

/// What a search works in: the capture slots (and registers) and the backtrack stack. After a
/// search that matched, the groups are read from it.
#[derive(Default)]
pub struct Scratch {
    slots: Vec<u32>,
    stack: Vec<exec::Frame>,
}

impl Scratch {
    pub fn new() -> Scratch {
        Scratch::default()
    }

    /// Group `i` of the last match (0: the whole match) as a range of units, `None` when it
    /// took no part.
    pub fn group(&self, i: usize) -> Option<(usize, usize)> {
        let (a, b) = (*self.slots.get(2 * i)?, *self.slots.get(2 * i + 1)?);
        (a != compile::NONE && b != compile::NONE).then_some((a as usize, b as usize))
    }
}

/// A compiled regular expression.
pub struct Regex {
    program: compile::Program,
    groups: usize,
    names: Box<[GroupName]>,
}

/// Checks a pattern's syntax under these flags.
pub fn validate(pattern: &[u16], flags: Flags) -> Result<(), Error> {
    parse::parse(pattern, flags).map(|_| ()).map_err(Error)
}

impl Regex {
    /// Compiles a pattern (its UTF-16 units) with these flags.
    pub fn new(pattern: &[u16], flags: Flags) -> Result<Regex, Error> {
        let parsed = parse::parse(pattern, flags).map_err(Error)?;
        let groups = parsed.groups as usize;
        let names = parsed.names.iter().map(|(n, g)| GroupName { name: n.as_str().into(), groups: g.clone().into_boxed_slice() }).collect();
        let program = compile::compile(parsed, flags.unicode || flags.unicode_sets);
        Ok(Regex { program, groups, names })
    }

    /// The capturing groups, the whole match not counted.
    pub fn groups(&self) -> usize {
        self.groups
    }

    /// The group names in order of first appearance.
    pub fn names(&self) -> &[GroupName] {
        &self.names
    }

    /// Searches `subject` from `start` (a unit index): whether there is a match at or after it
    /// (at it when `sticky`). A subject longer than `u32::MAX - 1` units is exhausted at once.
    pub fn exec(&self, subject: Subject, start: usize, sticky: bool, steps: u64, scratch: &mut Scratch) -> Result<bool, Exhausted> {
        let mut steps = steps;
        let p = &self.program;
        let found = match subject {
            Subject::Latin1(b) if b.len() < u32::MAX as usize => p.search(exec::Latin1(b), start, sticky, &mut steps, scratch),
            Subject::Utf16(w) if w.len() < u32::MAX as usize => {
                if p.unicode {
                    p.search(exec::Utf16(w), start, sticky, &mut steps, scratch)
                } else {
                    p.search(exec::Ucs2(w), start, sticky, &mut steps, scratch)
                }
            }
            _ => Err(Exhausted),
        };
        // The groups are in the slots; the stack's frames are of no use after the search. One
        // that grew far (a search near its bounds) is not kept: a caller holds a scratch for as
        // long as its pattern.
        scratch.stack.clear();
        if scratch.stack.capacity() > KEPT_FRAMES {
            scratch.stack.shrink_to(KEPT_FRAMES);
        }
        found
    }
}

/// The backtrack stack a scratch keeps between searches, in frames (12 bytes each).
const KEPT_FRAMES: usize = 1 << 14;

#[cfg(test)]
mod tests {
    use super::*;

    /// The parser and the compiler recurse once per nesting level; the deepest pattern allowed
    /// must fit a small stack, since the engine runs on whatever native stack its embedder has
    /// left (the VM leaves a native function hundreds of KB). Measured in a release build: 256
    /// nested groups about 121 KB, 256 nested `v` classes about 149 KB.
    #[test]
    fn deepest_nesting_fits_a_small_stack() {
        let stack = if cfg!(debug_assertions) { 1 << 20 } else { 192 << 10 };
        let t = std::thread::Builder::new().stack_size(stack).spawn(|| {
            let deep = parse::tests_max_depth();
            let patterns = [
                ("(".repeat(deep) + "a" + &")*".repeat(deep), ""),
                ("(?:(?=".repeat(deep / 2) + "a" + &"))".repeat(deep / 2), ""),
                ("(?<=(".repeat(deep / 2) + "a" + &"))".repeat(deep / 2), "i"),
                ("[".repeat(deep) + "a" + &"]".repeat(deep), "v"),
            ];
            for (p, f) in patterns {
                let units: Vec<u16> = p.encode_utf16().collect();
                let re = Regex::new(&units, Flags::parse(f).unwrap()).unwrap();
                let mut s = Scratch::new();
                assert!(re.exec(Subject::Latin1(b"xaa"), 0, false, 1 << 20, &mut s).unwrap());
            }
        });
        t.unwrap().join().unwrap();
    }
}
