//! The matcher behind `RegExp`: the `tsundere-regexp` crate (ECMAScript's pattern syntax and
//! semantics, a backtracking interpreter of its own), behind the three things the builtins ask
//! of it:
//!
//! - `compile(pattern, syntax)`: a `Program`, or the engine's message for a pattern it rejects
//!   (the constructor's SyntaxError);
//! - `Program::exec(units, start, sticky)`: the first match at or after `start` (only at
//!   `start` when sticky), as ranges of UTF-16 code units, JS's positions; `Err(TooLong)` when
//!   the search ran out of steps (the caller raises `TOO_LONG`);
//! - `Program::names()`: the group names, known when the pattern is compiled.
//!
//! The engine never sees `g`, `y` or `d`: where a search starts and what a match reports are
//! `RegExp`'s. It reads a string as it is stored, a Latin-1 string's bytes in place and a wide
//! string's units, as UTF-16 with the `u` and `v` flags (a surrogate pair is one character) and
//! as UCS-2 without them (every unit is one, as JS has it). The pattern is given as its units.
//!
//! A compiled program is shared by every RegExp of the same pattern and flags (`compile` keeps
//! the last ones made, up to `CACHE_LIMIT`): a literal in a function makes a new object each time
//! it runs, as JS has it, but compiles its pattern once, as JS engines do. The program keeps the
//! engine's scratch (the capture slots and the backtrack stack), so that a search allocates
//! nothing once it has grown; a search never runs JS, so no two use it at once.
//!
//! A search is bounded (`STEP_LIMIT`): a pattern that backtracks exponentially ends with an
//! error instead of hanging the app, where V8 runs it for as long as it takes.

use core::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use tsundere_regexp::{Flags, Regex, Scratch, Subject};
use tsundere_core::native::Units;

/// What the matcher's syntax depends on: the flags other than `g`, `y` and `d`.
#[derive(Clone, Copy, Default)]
pub(crate) struct Syntax {
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
}

impl Syntax {
    fn bits(self) -> u16 {
        self.ignore_case as u16 | (self.multiline as u16) << 1 | (self.dot_all as u16) << 2 | (self.unicode as u16) << 3 | (self.unicode_sets as u16) << 4
    }
}

/// A compiled pattern.
pub(crate) struct Program {
    re: Regex,
    scratch: RefCell<Scratch>,
    /// The names of the named groups in the order of their first appearance.
    names: Box<[Box<str>]>,
    /// Per name, its groups (several for groups of one name in different alternatives); none
    /// when the pattern has no names.
    named: Option<Arc<[Box<[u32]>]>>,
}

/// The slots of a match that fit in it without an allocation: the whole match and 7 groups.
const INLINE: usize = 16;

/// A match's slots (start and end per group, `u32::MAX` for a group that took no part).
enum Slots {
    Inline(u8, [u32; INLINE]),
    Heap(Box<[u32]>),
}

/// A match: the whole match and each capture group as a range of units (`None`: the group took
/// no part), and each named group's.
pub(crate) struct Match {
    slots: Slots,
    named: Option<Arc<[Box<[u32]>]>>,
}

impl Match {
    fn slots(&self) -> &[u32] {
        match &self.slots {
            Slots::Inline(n, s) => &s[..*n as usize],
            Slots::Heap(s) => s,
        }
    }

    /// Group `i`: 0 is the whole match, 1.. the capture groups.
    pub(crate) fn group(&self, i: usize) -> Option<(usize, usize)> {
        let s = self.slots();
        let (a, b) = (s[2 * i], s[2 * i + 1]);
        (a != u32::MAX && b != u32::MAX).then_some((a as usize, b as usize))
    }

    /// The number of groups, the whole match included.
    pub(crate) fn len(&self) -> usize {
        self.slots().len() / 2
    }

    pub(crate) fn start(&self) -> usize {
        self.slots()[0] as usize
    }

    pub(crate) fn end(&self) -> usize {
        self.slots()[1] as usize
    }

    /// The named group `k` (in the order of `Program::names`): of its groups, the one that took
    /// part.
    pub(crate) fn named(&self, k: usize) -> Option<(usize, usize)> {
        self.named.as_ref()?[k].iter().find_map(|&g| self.group(g as usize))
    }
}

/// How many compiled programs `compile` keeps for reuse; past it, it starts over.
const CACHE_LIMIT: usize = 256;

/// A program in the cache: its flags, its pattern, the program.
type Entry = (u16, Box<[u16]>, Arc<Program>);

thread_local! {
    /// The programs compiled last, by a hash of their flags and pattern. They hold no value of
    /// the VM's. Counted atomically (`Arc`, though a program stays on the VM's thread): a VM
    /// handed to another thread (`Vm::adopt_thread`) keeps using programs this cache of the
    /// thread it left still holds, which drops them when that thread ends.
    static CACHE: RefCell<HashMap<u64, Vec<Entry>>> = RefCell::new(HashMap::new());
}

/// A hash of the flags and the units (FNV-1a over the units), so that a lookup makes no key.
fn key_hash(bits: u16, u: Units) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ bits as u64;
    for i in 0..u.len() {
        h = (h ^ u.at(i) as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Compiles `pattern` (a string's units) with these flags, or gives the program compiled for
/// them before; `Err` is the engine's message.
pub(crate) fn compile(pattern: Units, syntax: &Syntax) -> Result<Arc<Program>, String> {
    let bits = syntax.bits();
    let hash = key_hash(bits, pattern);
    let same = |e: &&Entry| e.0 == bits && e.1.len() == pattern.len() && e.1.iter().enumerate().all(|(i, c)| *c == pattern.at(i));
    if let Some(p) = CACHE.with(|c| c.borrow().get(&hash).and_then(|v| v.iter().find(same).map(|e| e.2.clone()))) {
        return Ok(p);
    }
    let flags = Flags {
        ignore_case: syntax.ignore_case,
        multiline: syntax.multiline,
        dot_all: syntax.dot_all,
        unicode: syntax.unicode,
        unicode_sets: syntax.unicode_sets,
    };
    let units: Box<[u16]> = (0..pattern.len()).map(|i| pattern.at(i)).collect();
    let re = Regex::new(&units, flags).map_err(|e| e.message().to_string())?;
    let names = re.names().iter().map(|n| n.name.clone()).collect();
    let named = (!re.names().is_empty()).then(|| re.names().iter().map(|n| n.groups.clone()).collect());
    let p = Arc::new(Program { re, scratch: RefCell::new(Scratch::new()), names, named });
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= CACHE_LIMIT {
            c.clear();
        }
        c.entry(hash).or_default().push((bits, units, p.clone()));
    });
    Ok(p)
}

/// The choices one search may resume. A backtracking matcher takes time exponential in the
/// input for some patterns (`(a+)+$` against a run of `a` and a `b`); an engine inside an app
/// must end such a search, not hang the app. This many take about a second on a desktop; the
/// matches programs make take thousands at the most.
const STEP_LIMIT: u64 = 100_000_000;

/// What the error says when a search ran out of steps.
pub(crate) const TOO_LONG: &str = "Regular expression too complex: the match was stopped";

/// A search that ran out of steps (`STEP_LIMIT`) or of room for its backtracking.
pub(crate) struct TooLong;

impl Program {
    /// The first match in the string with units `u` that starts at or after `start` (exactly at
    /// `start` when `sticky`). `start` past the end finds nothing.
    pub(crate) fn exec(&self, u: Units, start: usize, sticky: bool) -> Result<Option<Match>, TooLong> {
        let subject = match u {
            Units::Narrow(b) => Subject::Latin1(b),
            Units::Wide(w) => Subject::Utf16(w),
        };
        let mut s = self.scratch.borrow_mut();
        if !self.re.exec(subject, start, sticky, STEP_LIMIT, &mut s).map_err(|_| TooLong)? {
            return Ok(None);
        }
        let n = 2 * (self.re.groups() + 1);
        let slot = |i: usize| s.group(i / 2).map_or(u32::MAX, |(a, b)| if i % 2 == 0 { a as u32 } else { b as u32 });
        let slots = if n <= INLINE {
            let mut a = [u32::MAX; INLINE];
            for (i, v) in a.iter_mut().enumerate().take(n) {
                *v = slot(i);
            }
            Slots::Inline(n as u8, a)
        } else {
            Slots::Heap((0..n).map(slot).collect())
        };
        Ok(Some(Match { slots, named: self.named.clone() }))
    }

    /// The names of the named groups, in the order of their first appearance (`Match::named`'s).
    pub(crate) fn names(&self) -> &[Box<str>] {
        &self.names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn find(pattern: &str, flags: Syntax, text: &str, start: usize) -> Option<Vec<Option<(usize, usize)>>> {
        let p = units(pattern);
        let prog = compile(Units::Wide(&p), &flags).ok()?;
        let t = units(text);
        prog.exec(Units::Wide(&t), start, false).ok()?.map(|m| (0..m.len()).map(|i| m.group(i)).collect())
    }

    /// Without `u` a surrogate pair is two characters; with it, one.
    #[test]
    fn pairs_by_flag() {
        let u = Syntax { unicode: true, ..Syntax::default() };
        assert_eq!(find("^.$", Syntax::default(), "\u{1f600}", 0), None);
        assert_eq!(find("^.$", u, "\u{1f600}", 0), Some(vec![Some((0, 2))]));
        assert_eq!(find("\u{1f600}", Syntax::default(), "a\u{1f600}", 0), Some(vec![Some((1, 3))]));
        assert_eq!(find("\u{1f600}", u, "a\u{1f600}", 0), Some(vec![Some((1, 3))]));
    }

    /// A Latin-1 subject is read in place: positions are units; sticky matches only where it
    /// starts.
    #[test]
    fn latin1_positions() {
        let p = units("(é+)(x)?");
        let prog = compile(Units::Wide(&p), &Syntax::default()).unwrap();
        let t = b"caf\xe9\xe9!";
        let m = prog.exec(Units::Narrow(t), 0, false).ok().flatten().unwrap();
        assert_eq!((0..m.len()).map(|i| m.group(i)).collect::<Vec<_>>(), vec![Some((3, 5)), Some((3, 5)), None]);
        assert!(prog.exec(Units::Narrow(t), 3, true).ok().flatten().is_some());
        assert!(prog.exec(Units::Narrow(t), 2, true).ok().flatten().is_none());
    }

    /// Named groups are known from the compile, in the order of the pattern; of two groups of
    /// one name, the one that took part.
    #[test]
    fn names() {
        let p = units("(?<b>x)|(?<a>y)(?<b>z)");
        let prog = compile(Units::Wide(&p), &Syntax::default()).unwrap();
        assert_eq!(prog.names().iter().map(|n| &**n).collect::<Vec<_>>(), vec!["b", "a"]);
        let t = units("yz");
        let m = prog.exec(Units::Wide(&t), 0, false).ok().flatten().unwrap();
        assert_eq!((m.named(0), m.named(1)), (Some((1, 2)), Some((0, 1))));
    }

    /// A match with more groups than fit inline.
    #[test]
    fn many_groups() {
        let p = units("(a)(b)(c)(d)(e)(f)(g)(h)(i)");
        let prog = compile(Units::Wide(&p), &Syntax::default()).unwrap();
        let m = prog.exec(Units::Narrow(b"xabcdefghi"), 0, false).ok().flatten().unwrap();
        assert_eq!((m.len(), m.group(9), m.start(), m.end()), (10, Some((9, 10)), 1, 10));
    }

    /// An exponential search ends with `TooLong`, and the program works afterwards.
    #[test]
    fn step_limit() {
        let p = units("(a+)+$");
        let prog = compile(Units::Wide(&p), &Syntax::default()).unwrap();
        let bad = "a".repeat(30) + "b";
        assert!(prog.exec(Units::Narrow(bad.as_bytes()), 0, false).is_err());
        assert!(prog.exec(Units::Narrow(b"aaaa"), 0, false).ok().flatten().is_some());
    }

    /// One program per pattern and flags.
    #[test]
    fn shared() {
        let p = units("a+b");
        let a = compile(Units::Wide(&p), &Syntax::default()).unwrap();
        let b = compile(Units::Narrow(b"a+b"), &Syntax::default()).unwrap();
        let c = compile(Units::Wide(&p), &Syntax { ignore_case: true, ..Syntax::default() }).unwrap();
        assert!(Arc::ptr_eq(&a, &b) && !Arc::ptr_eq(&a, &c));
    }
}
