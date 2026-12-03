//! The compiler: a parsed tree to the interpreter's instructions (`Insn`), and what a search
//! needs to skip the positions where no match can start (`Scan`).
//!
//! The instructions are those of a backtracking machine with one position, the capture slots
//! and some registers (`exec.rs` runs them):
//!
//! - consuming: one character (`One`: a unit, one of two units, a class, any, any but a line
//!   terminator), forward or backward (a lookbehind's body reads right to left), and a literal
//!   run of units (`Str`);
//! - zero-width: the assertions `^ $ \b \B`;
//! - control: `Jump`, `Split` (try the first branch, and the second when it fails), `Save` (a
//!   capture's start or end), `Reset` (the captures of a loop's body, at each iteration);
//! - loops: `Star`, a loop over one character that backtracks by position, with no stack entry
//!   per iteration; `Loop` / `LoopEnd` with a counter register for any other counted loop, and
//!   `Mark` / `EmptyCheck` for the rule that an optional iteration may not match the empty
//!   string (RepeatMatcher, 22.2.2.3.1);
//! - `BackRef` (one group or the groups of a name; ignoring case; forward or backward);
//! - `Look` / `LookEnd` around a lookaround's body;
//! - `Match`.
//!
//! A character with `u` / `v` is a code point and the subject is read as UTF-16 (a surrogate
//! pair is one character), so a literal astral character compiles to its two units and a
//! literal lone surrogate to a class (it must not match half of a pair).

use crate::charset::{CharSet, MAX_CODE_POINT, MAX_UNIT};
use crate::parse::{Assert, INFINITE, Node, Parsed, Repeat};
use memchr::memmem;

/// An unset capture slot.
pub(crate) const NONE: u32 = u32::MAX;

/// What one character must be.
#[derive(Clone, Copy, Debug)]
pub(crate) enum One {
    /// This code unit (a character that is one unit in every reading).
    Char(u16),
    /// One of two code units.
    Char2(u16, u16),
    /// A character of class `classes[i]`.
    Set(u32),
    Any,
    /// Any character but a line terminator.
    Dot,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Insn {
    One(One),
    OneBack(One),
    /// The units `lits[at..at + len]`, forward.
    Str { at: u32, len: u32 },
    Assert(Assert),
    Jump(u32),
    /// Go on at the first; when that fails, at the second (same position).
    Split(u32, u32),
    /// `Split`, but straight to the second when the unit at the position is not one the first
    /// branch can start with (`guards[g]`): an alternative that cannot match is not tried.
    SplitIf(u32, u32, u32),
    /// Slot `k` takes the position.
    Save(u32),
    /// Slots `from..to` become unset.
    Reset(u32, u32),
    /// `one` repeated `min..=max` times, as many as can be first (`greedy`) or as few.
    Star { one: One, min: u32, max: u32, greedy: bool },
    StarBack { one: One, min: u32, max: u32, greedy: bool },
    /// Register `reg` (an iteration counter) becomes 0.
    LoopInit(u32),
    /// A counted loop's head: its body follows, `exit` is after it.
    Loop { reg: u32, min: u32, max: u32, greedy: bool, exit: u32 },
    /// A counted loop's iteration ends: fails when the iteration was optional (counter at
    /// least `min`) and matched nothing (the position is register `mark`'s, unless `NONE`),
    /// else counts it and goes back to `head`.
    LoopEnd { reg: u32, mark: u32, min: u32, head: u32 },
    /// Register `reg` takes the position (where an iteration starts).
    Mark(u32),
    /// Fails when the position is register `reg`'s: the iteration matched nothing.
    EmptyCheck(u32),
    /// The text of the first group of `lists[at..at + count]` that took part (none: matches
    /// empty).
    BackRef { at: u32, count: u32, ignore_case: bool, back: bool },
    /// A lookaround's body follows, up to its `LookEnd`; `end` is after that. Registers
    /// `reg` and `reg + 1` keep the backtrack stack's height and the position. `snap` are the
    /// body's capture slots (a positive lookaround keeps what they captured).
    Look { negate: bool, reg: u32, snap: (u32, u32), end: u32 },
    LookEnd { negate: bool, reg: u32 },
    Match,
}

/// A class as the interpreter tests it: a bitmap for the characters below 256 (every Latin-1
/// unit) and sorted ranges for the rest.
pub(crate) struct Class {
    pub bits: [u64; 4],
    pub high: Box<[(u32, u32)]>,
}

impl Class {
    fn new(set: &CharSet) -> Class {
        let mut bits = [0u64; 4];
        let mut high = Vec::new();
        for &(a, b) in set.ranges() {
            for c in a..=b.min(255) {
                bits[(c >> 6) as usize] |= 1 << (c & 63);
            }
            if b >= 256 {
                high.push((a.max(256), b));
            }
        }
        Class { bits, high: high.into_boxed_slice() }
    }

    #[inline(always)]
    pub(crate) fn has_byte(&self, b: u8) -> bool {
        self.bits[(b >> 6) as usize] >> (b & 63) & 1 != 0
    }

    #[inline(always)]
    pub(crate) fn contains(&self, c: u32) -> bool {
        if c < 256 {
            return self.has_byte(c as u8);
        }
        let h = &self.high;
        if h.len() <= 4 {
            return h.iter().any(|&(a, b)| a <= c && c <= b);
        }
        let i = h.partition_point(|r| r.1 < c);
        i < h.len() && h[i].0 <= c
    }
}

/// The units a match can start with: a bitmap of those below 256, and whether any other can.
pub(crate) struct First {
    pub bits: [u64; 4],
    pub high: bool,
    /// The bytes of `bits` when there are one to three of them and `high` is false: a
    /// Latin-1 subject is searched with memchr.
    pub bytes: Vec<u8>,
}

impl First {
    #[inline(always)]
    pub(crate) fn has(&self, u: u32) -> bool {
        if u < 256 { self.bits[(u >> 6) as usize] >> (u & 63) & 1 != 0 } else { self.high }
    }
}

/// How a search finds where to try the program.
pub(crate) enum Scan {
    /// At every position.
    Every,
    /// The pattern starts with `^` (not multiline): only at the start of the search.
    Anchored,
    /// Where these units are (two or more): the match starts with them. The finder is for a
    /// Latin-1 subject, none when a unit is not Latin-1 (no Latin-1 subject has a match).
    Literal(Box<[u16]>, Option<memmem::Finder<'static>>),
    /// Where one of these units is.
    First(First),
    /// Nowhere: nothing can match.
    Never,
}

pub(crate) struct Program {
    pub insns: Vec<Insn>,
    pub classes: Vec<Class>,
    /// The first units of the guarded alternatives (`SplitIf`).
    pub guards: Vec<First>,
    pub lits: Vec<u16>,
    /// The groups of the back references.
    pub lists: Vec<u32>,
    /// The capture slots (two per group, the whole match first) and the registers.
    pub slots: usize,
    /// `u` / `v`: a character is a code point, a UTF-16 subject is read in pairs, case is
    /// simple case folding.
    pub unicode: bool,
    pub scan: Scan,
}

pub(crate) fn compile(parsed: Parsed, unicode: bool) -> Program {
    let mut node = parsed.node;
    simplify(&mut node, unicode);
    let captures = 2 * (parsed.groups as usize + 1);
    let mut c = Compiler { insns: Vec::new(), classes: Vec::new(), guards: Vec::new(), lits: Vec::new(), lists: Vec::new(), regs: captures as u32, unicode };
    c.emit(&node, false);
    c.insns.push(Insn::Match);
    let scan = scan(&node, unicode);
    Program { insns: c.insns, classes: c.classes, guards: c.guards, lits: c.lits, lists: c.lists, slots: c.regs as usize, unicode, scan }
}

const fn is_surrogate(c: u32) -> bool {
    matches!(c, 0xd800..=0xdfff)
}

/// A character that is one code unit in every reading of the subject.
fn is_unit_char(c: u32, unicode: bool) -> bool {
    if unicode { c <= 0xffff && !is_surrogate(c) } else { c <= 0xffff }
}

fn all_chars(unicode: bool) -> CharSet {
    CharSet::range(0, if unicode { MAX_CODE_POINT } else { MAX_UNIT })
}

fn line_terminators() -> CharSet {
    CharSet::from_ranges(vec![(0x0a, 0x0a), (0x0d, 0x0d), (0x2028, 0x2029)])
}

/// The set one character of a node can be, for a node that is one character.
fn single_set(n: &Node, unicode: bool) -> Option<CharSet> {
    match n {
        Node::Char(c) => Some(CharSet::single(*c)),
        Node::Set(s) => Some(s.clone()),
        Node::Dot { all: true } => Some(all_chars(unicode)),
        Node::Dot { all: false } => Some(all_chars(unicode).subtract(&line_terminators())),
        _ => None,
    }
}

/// The tree made simpler to match, in place: sequences flattened, the empty steps of a
/// sequence dropped, and adjacent alternatives that are each one character (with no group)
/// merged into one class. Merging them changes nothing: each consumes one character and goes
/// on the same way, so only whether one of them matches counts. This recurses once per nesting
/// level, so its frame is kept small: the work on one node is out of line.
fn simplify(n: &mut Node, unicode: bool) {
    match n {
        Node::Seq(items) => {
            for it in items.iter_mut() {
                simplify(it, unicode);
            }
            flatten(n);
        }
        Node::Alt(alts) => {
            for a in alts.iter_mut() {
                simplify(a, unicode);
            }
            merge_alternatives(n, unicode);
        }
        Node::Group(_, body) => simplify(body, unicode),
        Node::Repeat(r) => simplify(&mut r.body, unicode),
        Node::Look(l) => simplify(&mut l.body, unicode),
        _ => {}
    }
}

/// A sequence of simplified nodes without its empty steps and nested sequences.
#[inline(never)]
fn flatten(n: &mut Node) {
    let Node::Seq(items) = n else { return };
    let mut out = Vec::with_capacity(items.len());
    for it in std::mem::take(items) {
        match it {
            Node::Empty => {}
            Node::Seq(inner) => out.extend(inner),
            other => out.push(other),
        }
    }
    *n = match out.len() {
        0 => Node::Empty,
        1 => out.pop().unwrap(),
        _ => Node::Seq(out),
    };
}

/// Alternatives of simplified nodes with the adjacent one-character ones merged.
#[inline(never)]
fn merge_alternatives(n: &mut Node, unicode: bool) {
    let Node::Alt(alts) = n else { return };
    let mut out: Vec<Node> = Vec::with_capacity(alts.len());
    for a in std::mem::take(alts) {
        if let (Some(prev), Some(this)) = (out.last().and_then(|p| single_set(p, unicode)), single_set(&a, unicode)) {
            let mut merged = prev;
            merged.add_set(&this);
            *out.last_mut().unwrap() = Node::Set(merged);
            continue;
        }
        out.push(a);
    }
    *n = if out.len() == 1 { out.pop().unwrap() } else { Node::Alt(out) };
}

/// Whether a node can match the empty string.
fn can_be_empty(n: &Node) -> bool {
    match n {
        Node::Empty | Node::Assert(_) | Node::Look(_) | Node::BackRef { .. } => true,
        Node::Char(_) | Node::Set(_) | Node::Dot { .. } => false,
        Node::Seq(items) => items.iter().all(can_be_empty),
        Node::Alt(alts) => alts.iter().any(can_be_empty),
        Node::Group(_, b) => can_be_empty(b),
        Node::Repeat(r) => r.min == 0 || can_be_empty(&r.body),
    }
}

/// About how many instructions a node compiles to.
fn size(n: &Node) -> usize {
    match n {
        Node::Seq(items) | Node::Alt(items) => items.iter().map(size).sum::<usize>() + items.len(),
        Node::Group(_, b) => size(b) + 2,
        Node::Repeat(r) => size(&r.body) + 4,
        Node::Look(l) => size(&l.body) + 2,
        _ => 1,
    }
}

struct Compiler {
    insns: Vec<Insn>,
    classes: Vec<Class>,
    guards: Vec<First>,
    lits: Vec<u16>,
    lists: Vec<u32>,
    /// The next free slot: the registers follow the capture slots.
    regs: u32,
    unicode: bool,
}

impl Compiler {
    fn pc(&self) -> u32 {
        self.insns.len() as u32
    }

    fn push(&mut self, i: Insn) -> u32 {
        self.insns.push(i);
        self.insns.len() as u32 - 1
    }

    fn reg(&mut self, n: u32) -> u32 {
        let r = self.regs;
        self.regs += n;
        r
    }

    // The compiler recurses once per nesting level (`emit`, `seq`, `repeat`): the work on one
    // node is kept out of line so that their frames stay small.

    /// The test for one character of `set`.
    #[inline(never)]
    fn one_of(&mut self, set: &CharSet) -> One {
        let unit = |c: u32| is_unit_char(c, self.unicode);
        if set.count() <= 2 {
            let mut cs = set.ranges().iter().flat_map(|&(a, b)| a..=b);
            match (cs.next(), cs.next()) {
                (Some(a), None) if unit(a) => return One::Char(a as u16),
                (Some(a), Some(b)) if unit(a) && unit(b) => return One::Char2(a as u16, b as u16),
                _ => {}
            }
        }
        let all = all_chars(self.unicode);
        if *set == all {
            return One::Any;
        }
        if *set == all.subtract(&line_terminators()) {
            return One::Dot;
        }
        self.classes.push(Class::new(set));
        One::Set(self.classes.len() as u32 - 1)
    }

    /// The test for a node that is one character, if it is.
    #[inline(never)]
    fn single(&mut self, n: &Node) -> Option<One> {
        match n {
            Node::Char(c) if is_unit_char(*c, self.unicode) => Some(One::Char(*c as u16)),
            Node::Char(c) => Some(self.one_of(&CharSet::single(*c))),
            Node::Set(s) => Some(self.one_of(s)),
            Node::Dot { all: true } => Some(One::Any),
            Node::Dot { all: false } => Some(One::Dot),
            _ => None,
        }
    }

    fn one(&mut self, o: One, back: bool) {
        self.push(if back { Insn::OneBack(o) } else { Insn::One(o) });
    }

    /// A literal character: its units (two for an astral one with `u` / `v`), or a class for
    /// a lone surrogate with `u` / `v`.
    #[inline(never)]
    fn char(&mut self, c: u32, back: bool) {
        if is_unit_char(c, self.unicode) {
            self.one(One::Char(c as u16), back);
        } else if c > 0xffff {
            let lead = (0xd800 + ((c - 0x10000) >> 10)) as u16;
            let trail = (0xdc00 + ((c - 0x10000) & 0x3ff)) as u16;
            let (first, second) = if back { (trail, lead) } else { (lead, trail) };
            self.one(One::Char(first), back);
            self.one(One::Char(second), back);
        } else {
            let o = self.one_of(&CharSet::single(c));
            self.one(o, back);
        }
    }

    /// The guard of an alternative tried forward (`SplitIf`): the units it must start with,
    /// when they are known and not every unit.
    #[inline(never)]
    fn guard(&mut self, a: &Node) -> Option<u32> {
        let mut f = First { bits: [0; 4], high: false, bytes: Vec::new() };
        if first(a, &mut f) != Some(false) || (f.high && f.bits == [u64::MAX; 4]) {
            return None;
        }
        self.guards.push(f);
        Some(self.guards.len() as u32 - 1)
    }

    /// A sequence forward: runs of literal units become one `Str`.
    fn seq(&mut self, items: &[Node]) {
        let mut run: Vec<u16> = Vec::new();
        let flush = |c: &mut Compiler, run: &mut Vec<u16>| match run.len() {
            0 => {}
            1 => {
                c.one(One::Char(run[0]), false);
                run.clear();
            }
            n => {
                let at = c.lits.len() as u32;
                c.lits.extend_from_slice(run);
                c.push(Insn::Str { at, len: n as u32 });
                run.clear();
            }
        };
        for it in items {
            match it {
                Node::Char(ch) if is_unit_char(*ch, self.unicode) => run.push(*ch as u16),
                Node::Char(ch) if *ch > 0xffff => {
                    run.push((0xd800 + ((ch - 0x10000) >> 10)) as u16);
                    run.push((0xdc00 + ((ch - 0x10000) & 0x3ff)) as u16);
                }
                _ => {
                    flush(self, &mut run);
                    self.emit(it, false);
                }
            }
        }
        flush(self, &mut run);
    }

    fn emit(&mut self, n: &Node, back: bool) {
        match n {
            Node::Empty => {}
            Node::Char(c) => self.char(*c, back),
            Node::Set(_) | Node::Dot { .. } => {
                let o = self.single(n).expect("one character");
                self.one(o, back);
            }
            Node::Seq(items) if back => {
                for it in items.iter().rev() {
                    self.emit(it, true);
                }
            }
            Node::Seq(items) => self.seq(items),
            Node::Alt(alts) => {
                let mut ends = Vec::new();
                for (k, a) in alts.iter().enumerate() {
                    if k + 1 == alts.len() {
                        self.emit(a, back);
                        break;
                    }
                    let guard = if back { None } else { self.guard(a) };
                    let split = self.push(Insn::Split(0, 0));
                    self.emit(a, back);
                    ends.push(self.push(Insn::Jump(0)));
                    self.insns[split as usize] = match guard {
                        Some(g) => Insn::SplitIf(split + 1, self.pc(), g),
                        None => Insn::Split(split + 1, self.pc()),
                    };
                }
                let end = self.pc();
                for j in ends {
                    self.insns[j as usize] = Insn::Jump(end);
                }
            }
            Node::Group(k, body) => {
                let (s, e) = (2 * k, 2 * k + 1);
                self.push(Insn::Save(if back { e } else { s }));
                self.emit(body, back);
                self.push(Insn::Save(if back { s } else { e }));
            }
            Node::Repeat(r) => self.repeat(r, back),
            Node::Assert(a) => {
                self.push(Insn::Assert(*a));
            }
            Node::Look(l) => {
                let reg = self.reg(2);
                let snap = (2 * l.groups.0, 2 * l.groups.1);
                let at = self.push(Insn::Look { negate: l.negate, reg, snap, end: 0 });
                self.emit(&l.body, l.behind);
                self.push(Insn::LookEnd { negate: l.negate, reg });
                let end = self.pc();
                self.insns[at as usize] = Insn::Look { negate: l.negate, reg, snap, end };
            }
            Node::BackRef { groups, ignore_case } => {
                let at = self.lists.len() as u32;
                self.lists.extend_from_slice(groups);
                self.push(Insn::BackRef { at, count: groups.len() as u32, ignore_case: *ignore_case, back });
            }
        }
    }

    /// The start of an iteration: where it starts (when the body can match empty, for the
    /// empty check) and its captures reset.
    fn iteration_start(&mut self, r: &Repeat, mark: Option<u32>) {
        if let Some(m) = mark {
            self.push(Insn::Mark(m));
        }
        if r.groups.0 < r.groups.1 {
            self.push(Insn::Reset(2 * r.groups.0, 2 * r.groups.1));
        }
    }

    fn repeat(&mut self, r: &Repeat, back: bool) {
        if r.max == 0 {
            return;
        }
        if let Some(one) = self.single(&r.body) {
            let (min, max, greedy) = (r.min, r.max, r.greedy);
            self.push(if back { Insn::StarBack { one, min, max, greedy } } else { Insn::Star { one, min, max, greedy } });
            return;
        }
        let mark = can_be_empty(&r.body).then(|| self.reg(1));
        let split = |greedy: bool, body: u32, exit: u32| if greedy { Insn::Split(body, exit) } else { Insn::Split(exit, body) };
        if r.min == 0 && r.max == 1 {
            let at = self.push(Insn::Split(0, 0));
            self.iteration_start(r, mark);
            self.emit(&r.body, back);
            if let Some(m) = mark {
                self.push(Insn::EmptyCheck(m));
            }
            self.insns[at as usize] = split(r.greedy, at + 1, self.pc());
            return;
        }
        if r.max == INFINITE && (r.min == 0 || (r.min == 1 && size(&r.body) <= 16)) {
            if r.min == 1 {
                // X+ as X X*: the first iteration is not optional, so it has no empty check.
                self.iteration_start(r, None);
                self.emit(&r.body, back);
            }
            let head = self.push(Insn::Split(0, 0));
            self.iteration_start(r, mark);
            self.emit(&r.body, back);
            if let Some(m) = mark {
                self.push(Insn::EmptyCheck(m));
            }
            self.push(Insn::Jump(head));
            self.insns[head as usize] = split(r.greedy, head + 1, self.pc());
            return;
        }
        let reg = self.reg(1);
        self.push(Insn::LoopInit(reg));
        let head = self.push(Insn::Loop { reg, min: r.min, max: r.max, greedy: r.greedy, exit: 0 });
        self.iteration_start(r, mark);
        self.emit(&r.body, back);
        self.push(Insn::LoopEnd { reg, mark: mark.unwrap_or(NONE), min: r.min, head });
        let exit = self.pc();
        self.insns[head as usize] = Insn::Loop { reg, min: r.min, max: r.max, greedy: r.greedy, exit };
    }
}

// ---------------------------------------------------------------------------------------------
// Where a match can start

/// Whether every match starts at the start of the input (`^` without `m` first).
fn anchored(n: &Node) -> bool {
    match n {
        Node::Assert(Assert::Start) => true,
        Node::Seq(items) => items.first().is_some_and(anchored),
        Node::Alt(alts) => alts.iter().all(anchored),
        Node::Group(_, b) => anchored(b),
        _ => false,
    }
}

/// The units every match starts with, into `out`; whether all of `n` was such units (so that
/// what follows it adds to them). The zero-width nodes add nothing and let the walk go on.
fn prefix(n: &Node, unicode: bool, out: &mut Vec<u16>) -> bool {
    match n {
        Node::Empty | Node::Assert(_) | Node::Look(_) => true,
        Node::Char(c) if is_unit_char(*c, unicode) => {
            out.push(*c as u16);
            true
        }
        Node::Char(c) if *c > 0xffff => {
            out.push((0xd800 + ((c - 0x10000) >> 10)) as u16);
            out.push((0xdc00 + ((c - 0x10000) & 0x3ff)) as u16);
            true
        }
        Node::Seq(items) => items.iter().all(|it| prefix(it, unicode, out)),
        Node::Group(_, b) => prefix(b, unicode, out),
        _ => false,
    }
}

/// Adds to `f` the first units of the matches of `n`; `None` when a match can start with any
/// unit, else whether `n` can match without consuming (so that what follows adds to them).
fn first(n: &Node, f: &mut First) -> Option<bool> {
    let unit = |f: &mut First, u: u32| {
        if u < 256 {
            f.bits[(u >> 6) as usize] |= 1 << (u & 63);
        } else {
            f.high = true;
        }
    };
    match n {
        Node::Empty | Node::Assert(_) | Node::Look(_) => Some(true),
        Node::Char(c) => {
            unit(f, if *c > 0xffff { 0xd800 + ((c - 0x10000) >> 10) } else { *c });
            Some(false)
        }
        Node::Set(s) => {
            for &(a, b) in s.ranges() {
                for c in a..=b.min(255) {
                    unit(f, c);
                }
                if b >= 256 {
                    f.high = true;
                }
            }
            Some(false)
        }
        Node::Dot { .. } | Node::BackRef { .. } => None,
        Node::Seq(items) => {
            for it in items {
                if !first(it, f)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        Node::Alt(alts) => {
            let mut empty = false;
            for a in alts {
                empty |= first(a, f)?;
            }
            Some(empty)
        }
        Node::Group(_, b) => first(b, f),
        Node::Repeat(r) => {
            if r.max == 0 {
                return Some(true);
            }
            let empty = first(&r.body, f)?;
            Some(empty || r.min == 0)
        }
    }
}

fn scan(n: &Node, unicode: bool) -> Scan {
    if anchored(n) {
        return Scan::Anchored;
    }
    let mut lit = Vec::new();
    prefix(n, unicode, &mut lit);
    if lit.len() >= 2 {
        let finder = lit.iter().all(|&u| u < 256).then(|| {
            let bytes: Vec<u8> = lit.iter().map(|&u| u as u8).collect();
            memmem::Finder::new(&bytes).into_owned()
        });
        return Scan::Literal(lit.into_boxed_slice(), finder);
    }
    let mut f = First { bits: [0; 4], high: false, bytes: Vec::new() };
    match first(n, &mut f) {
        Some(false) => {}
        _ => return Scan::Every,
    }
    let count: u32 = f.bits.iter().map(|w| w.count_ones()).sum();
    if count == 0 && !f.high {
        return Scan::Never;
    }
    if f.high && count > 128 {
        return Scan::Every;
    }
    if !f.high && count <= 3 {
        f.bytes = (0..=255u8).filter(|&b| f.has(b as u32)).collect();
    }
    Scan::First(f)
}
