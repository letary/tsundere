//! The interpreter: runs a program's instructions (`compile.rs`) against a subject, with an
//! explicit backtrack stack, so that no pattern and no subject grows the native stack.
//!
//! It is generic over how the subject is read (`Text`) and compiled once per reading:
//!
//! - `Latin1`: a string of one byte per unit, read in place (never widened);
//! - `Ucs2`: UTF-16 without `u` / `v`, every unit a character;
//! - `Utf16`: UTF-16 with `u` / `v`, a surrogate pair one character.
//!
//! The backtrack stack holds frames of three words: a choice to resume (`CHOICE`), a slot's
//! value to restore (`UNDO`: every write of a capture or a register pushes the old value, so
//! backtracking past it undoes it), a `Star` loop's place (`GREEDY`: the positions it may still
//! give back, one frame for the whole loop; `LAZY`: how far it has gone), and the bottom of a
//! negative lookaround (`NEG`: where to go on when its body fails).
//!
//! The work of a search is bounded: every resumed choice is a step, and a search that runs out
//! of steps, or whose stack outgrows `MAX_FRAMES`, ends with `Exhausted`. A failed attempt
//! unwinds its whole stack, which leaves every capture slot unset again for the next one.

use crate::compile::{Class, First, Insn, NONE, One, Program, Scan};
use crate::parse::Assert;
use crate::unicode;
use crate::{Exhausted, Scratch};

/// The most frames the backtrack stack may hold (12 bytes each): a search that needs more
/// ends as one that ran out of steps.
const MAX_FRAMES: usize = 1 << 22;

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    /// The kind in the top four bits, a program counter or a slot below.
    tag: u32,
    a: u32,
    b: u32,
}

const KIND: u32 = 0xf000_0000;
const CHOICE: u32 = 0 << 28;
const UNDO: u32 = 1 << 28;
const GREEDY: u32 = 2 << 28;
const GREEDY_BACK: u32 = 3 << 28;
const LAZY: u32 = 4 << 28;
const LAZY_BACK: u32 = 5 << 28;
const NEG: u32 = 6 << 28;

const fn is_lead(u: u32) -> bool {
    matches!(u, 0xd800..=0xdbff)
}

const fn is_trail(u: u32) -> bool {
    matches!(u, 0xdc00..=0xdfff)
}

const fn is_line_terminator(c: u32) -> bool {
    matches!(c, 0x0a | 0x0d | 0x2028 | 0x2029)
}

fn is_word(u: u32, unicode_ic: bool) -> bool {
    matches!(u, 0x30..=0x39 | 0x41..=0x5a | 0x5f | 0x61..=0x7a) || (unicode_ic && (u == 0x17f || u == 0x212a))
}

/// A subject as the interpreter reads it.
pub(crate) trait Text: Copy {
    /// Whether a surrogate pair is one character.
    const PAIRS: bool;
    fn len(self) -> usize;
    /// The unit at `i < len`.
    fn unit(self, i: usize) -> u32;

    /// The character at `pos` and where it ends.
    #[inline(always)]
    fn next(self, pos: usize) -> Option<(u32, usize)> {
        if pos >= self.len() {
            return None;
        }
        let u = self.unit(pos);
        if Self::PAIRS && is_lead(u) && pos + 1 < self.len() {
            let t = self.unit(pos + 1);
            if is_trail(t) {
                return Some((0x10000 + ((u - 0xd800) << 10) + (t - 0xdc00), pos + 2));
            }
        }
        Some((u, pos + 1))
    }

    /// The character that ends at `pos` and where it starts.
    #[inline(always)]
    fn prev(self, pos: usize) -> Option<(u32, usize)> {
        if pos == 0 {
            return None;
        }
        let u = self.unit(pos - 1);
        if Self::PAIRS && is_trail(u) && pos >= 2 {
            let l = self.unit(pos - 2);
            if is_lead(l) {
                return Some((0x10000 + ((l - 0xd800) << 10) + (u - 0xdc00), pos - 2));
            }
        }
        Some((u, pos - 1))
    }

    /// Whether units `a..a + len` and `b..b + len` are equal (both in bounds).
    fn same(self, a: usize, b: usize, len: usize) -> bool;
    /// Whether the units at `pos` are `lit`.
    fn starts_with(self, pos: usize, lit: &[u16]) -> bool;
    /// The first position at or after `from` with a unit of `f`.
    fn find_first(self, f: &First, from: usize) -> Option<usize>;
    /// The first position at or after `from` where `lit` is.
    fn find_literal(self, lit: &[u16], finder: Option<&memchr::memmem::Finder<'static>>, from: usize) -> Option<usize>;
    /// The last position in `from..to` with unit `u`.
    fn rfind(self, u: u16, from: usize, to: usize) -> Option<usize>;
}

#[derive(Clone, Copy)]
pub(crate) struct Latin1<'a>(pub &'a [u8]);
#[derive(Clone, Copy)]
pub(crate) struct Ucs2<'a>(pub &'a [u16]);
#[derive(Clone, Copy)]
pub(crate) struct Utf16<'a>(pub &'a [u16]);

impl Text for Latin1<'_> {
    const PAIRS: bool = false;

    #[inline(always)]
    fn len(self) -> usize {
        self.0.len()
    }

    #[inline(always)]
    fn unit(self, i: usize) -> u32 {
        self.0[i] as u32
    }

    fn same(self, a: usize, b: usize, len: usize) -> bool {
        self.0[a..a + len] == self.0[b..b + len]
    }

    #[inline(always)]
    fn starts_with(self, pos: usize, lit: &[u16]) -> bool {
        match self.0.get(pos..pos + lit.len()) {
            Some(s) => s.iter().zip(lit).all(|(&b, &l)| b as u16 == l),
            None => false,
        }
    }

    fn find_first(self, f: &First, from: usize) -> Option<usize> {
        let hay = self.0.get(from..)?;
        let at = match f.bytes[..] {
            [a] => memchr::memchr(a, hay),
            [a, b] => memchr::memchr2(a, b, hay),
            [a, b, c] => memchr::memchr3(a, b, c, hay),
            _ => hay.iter().position(|&b| f.bits[(b >> 6) as usize] >> (b & 63) & 1 != 0),
        };
        at.map(|i| from + i)
    }

    fn find_literal(self, _lit: &[u16], finder: Option<&memchr::memmem::Finder<'static>>, from: usize) -> Option<usize> {
        let hay = self.0.get(from..)?;
        finder?.find(hay).map(|i| from + i)
    }

    fn rfind(self, u: u16, from: usize, to: usize) -> Option<usize> {
        if u > 255 {
            return None;
        }
        memchr::memrchr(u as u8, &self.0[from..to]).map(|i| from + i)
    }
}

/// The wide readings share their searches.
fn wide_find_first(w: &[u16], f: &First, from: usize) -> Option<usize> {
    let hay = w.get(from..)?;
    hay.iter().position(|&u| f.has(u as u32)).map(|i| from + i)
}

fn wide_find_literal(w: &[u16], lit: &[u16], mut from: usize) -> Option<usize> {
    let first = lit[0];
    loop {
        let hay = w.get(from..)?;
        let i = from + hay.iter().position(|&u| u == first)?;
        if w[i..].starts_with(lit) {
            return Some(i);
        }
        from = i + 1;
    }
}

macro_rules! wide_text {
    ($t:ident, $pairs:expr) => {
        impl Text for $t<'_> {
            const PAIRS: bool = $pairs;

            #[inline(always)]
            fn len(self) -> usize {
                self.0.len()
            }

            #[inline(always)]
            fn unit(self, i: usize) -> u32 {
                self.0[i] as u32
            }

            fn same(self, a: usize, b: usize, len: usize) -> bool {
                self.0[a..a + len] == self.0[b..b + len]
            }

            #[inline(always)]
            fn starts_with(self, pos: usize, lit: &[u16]) -> bool {
                self.0.get(pos..pos + lit.len()) == Some(lit)
            }

            fn find_first(self, f: &First, from: usize) -> Option<usize> {
                wide_find_first(self.0, f, from)
            }

            fn find_literal(self, lit: &[u16], _finder: Option<&memchr::memmem::Finder<'static>>, from: usize) -> Option<usize> {
                wide_find_literal(self.0, lit, from)
            }

            fn rfind(self, u: u16, from: usize, to: usize) -> Option<usize> {
                self.0[from..to].iter().rposition(|&x| x == u).map(|i| from + i)
            }
        }
    };
}

wide_text!(Ucs2, false);
wide_text!(Utf16, true);

/// Whether the position `pos` splits a surrogate pair (with pairs read as one character).
#[inline(always)]
fn splits_pair<T: Text>(t: T, pos: usize) -> bool {
    T::PAIRS && pos > 0 && pos < t.len() && is_trail(t.unit(pos)) && is_lead(t.unit(pos - 1))
}

/// Where `one` matches at `pos` forward: the end of the character.
#[inline(always)]
fn one_fwd<T: Text>(classes: &[Class], t: T, one: One, pos: usize) -> Option<usize> {
    match one {
        One::Char(c) => (pos < t.len() && t.unit(pos) == c as u32).then_some(pos + 1),
        One::Char2(a, b) => {
            if pos >= t.len() {
                return None;
            }
            let u = t.unit(pos);
            (u == a as u32 || u == b as u32).then_some(pos + 1)
        }
        One::Set(k) => {
            let (c, n) = t.next(pos)?;
            classes[k as usize].contains(c).then_some(n)
        }
        One::Any => t.next(pos).map(|(_, n)| n),
        One::Dot => {
            let (c, n) = t.next(pos)?;
            (!is_line_terminator(c)).then_some(n)
        }
    }
}

/// Where `one` matches backward from `pos`: the start of the character before it.
#[inline(always)]
fn one_back<T: Text>(classes: &[Class], t: T, one: One, pos: usize) -> Option<usize> {
    match one {
        One::Char(c) => (pos > 0 && t.unit(pos - 1) == c as u32).then(|| pos - 1),
        One::Char2(a, b) => {
            if pos == 0 {
                return None;
            }
            let u = t.unit(pos - 1);
            (u == a as u32 || u == b as u32).then(|| pos - 1)
        }
        One::Set(k) => {
            let (c, n) = t.prev(pos)?;
            classes[k as usize].contains(c).then_some(n)
        }
        One::Any => t.prev(pos).map(|(_, n)| n),
        One::Dot => {
            let (c, n) = t.prev(pos)?;
            (!is_line_terminator(c)).then_some(n)
        }
    }
}

/// `one` as many times as it matches from `pos`, up to `limit`: where that ends and how many.
#[inline(always)]
fn many_fwd<T: Text>(classes: &[Class], t: T, one: One, mut pos: usize, limit: u32) -> (usize, u32) {
    let mut n = 0u32;
    let len = t.len();
    if !T::PAIRS {
        // A character is a unit: tight loops per kind.
        let room = (len - pos).min(limit as usize);
        let end = pos + room;
        match one {
            One::Char(c) => {
                while pos < end && t.unit(pos) == c as u32 {
                    pos += 1;
                }
            }
            One::Char2(a, b) => {
                while pos < end && (t.unit(pos) == a as u32 || t.unit(pos) == b as u32) {
                    pos += 1;
                }
            }
            One::Set(k) => {
                let class = &classes[k as usize];
                while pos < end && class.contains(t.unit(pos)) {
                    pos += 1;
                }
            }
            One::Any => pos = end,
            One::Dot => {
                while pos < end && !is_line_terminator(t.unit(pos)) {
                    pos += 1;
                }
            }
        }
        return (pos, (pos - (end - room)) as u32);
    }
    while n < limit {
        match one_fwd(classes, t, one, pos) {
            Some(p) => {
                pos = p;
                n += 1;
            }
            None => break,
        }
    }
    (pos, n)
}

#[inline(always)]
fn many_back<T: Text>(classes: &[Class], t: T, one: One, mut pos: usize, limit: u32) -> (usize, u32) {
    let mut n = 0u32;
    while n < limit {
        match one_back(classes, t, one, pos) {
            Some(p) => {
                pos = p;
                n += 1;
            }
            None => break,
        }
    }
    (pos, n)
}

/// One character back from `pos`, not before `floor` (where a run of characters started).
#[inline(always)]
fn step_back<T: Text>(t: T, pos: usize, floor: usize) -> usize {
    if T::PAIRS && pos >= floor + 2 && is_trail(t.unit(pos - 1)) && is_lead(t.unit(pos - 2)) { pos - 2 } else { pos - 1 }
}

/// One character on from `pos`, not past `ceiling`.
#[inline(always)]
fn step_fwd<T: Text>(t: T, pos: usize, ceiling: usize) -> usize {
    if T::PAIRS && pos + 2 <= ceiling && is_lead(t.unit(pos)) && is_trail(t.unit(pos + 1)) { pos + 2 } else { pos + 1 }
}

fn assert<T: Text>(t: T, a: Assert, pos: usize) -> bool {
    let word = |i: usize, uic: bool| i < t.len() && is_word(t.unit(i), uic);
    match a {
        Assert::Start => pos == 0,
        Assert::End => pos == t.len(),
        Assert::LineStart => pos == 0 || is_line_terminator(t.unit(pos - 1)),
        Assert::LineEnd => pos == t.len() || is_line_terminator(t.unit(pos)),
        Assert::Word { unicode_ic } => (pos > 0 && word(pos - 1, unicode_ic)) != word(pos, unicode_ic),
        Assert::NotWord { unicode_ic } => (pos > 0 && word(pos - 1, unicode_ic)) == word(pos, unicode_ic),
    }
}

/// A back reference to the capture `s..e` at `pos`: where it ends (forward) or starts
/// (backward). Ignoring case, characters compare by Canonicalize (`unicode`: the folding of
/// `u` / `v`).
fn backref<T: Text>(t: T, s: usize, e: usize, pos: usize, ignore_case: bool, back: bool, unicode: bool) -> Option<usize> {
    let len = e - s;
    if !ignore_case {
        if !back {
            if pos + len > t.len() || !t.same(s, pos, len) || splits_pair(t, pos + len) {
                return None;
            }
            return Some(pos + len);
        }
        if len > pos || !t.same(s, pos - len, len) || splits_pair(t, pos - len) {
            return None;
        }
        return Some(pos - len);
    }
    if !T::PAIRS {
        let from = if back { pos.checked_sub(len)? } else { pos };
        if from + len > t.len() {
            return None;
        }
        for i in 0..len {
            if !unicode::same_case_class(t.unit(s + i), t.unit(from + i), unicode) {
                return None;
            }
        }
        return Some(if back { from } else { from + len });
    }
    // With pairs, character by character: the capture's characters against as many of the
    // subject's.
    let from = if back {
        let mut chars = 0;
        let mut i = s;
        while i < e {
            i = t.next(i)?.1;
            chars += 1;
        }
        let mut j = pos;
        for _ in 0..chars {
            j = t.prev(j)?.1;
        }
        j
    } else {
        pos
    };
    let (mut i, mut j) = (s, from);
    while i < e {
        let (a, ni) = t.next(i)?;
        let (b, nj) = t.next(j)?;
        if !unicode::same_case_class(a, b, unicode) {
            return None;
        }
        i = ni;
        j = nj;
    }
    Some(if back { from } else { j })
}

impl Program {
    /// The search: the first match at or after `start` (at `start` only when `sticky`).
    pub(crate) fn search<T: Text>(&self, t: T, start: usize, sticky: bool, steps: &mut u64, s: &mut Scratch) -> Result<bool, Exhausted> {
        let len = t.len();
        if start > len {
            return Ok(false);
        }
        s.slots.clear();
        s.slots.resize(self.slots, NONE);
        s.stack.clear();
        if sticky || matches!(self.scan, Scan::Anchored) {
            return self.attempt(t, start, steps, s);
        }
        let mut p = start;
        loop {
            let q = match &self.scan {
                Scan::Every | Scan::Anchored => p,
                Scan::Never => return Ok(false),
                Scan::First(f) => match t.find_first(f, p) {
                    Some(q) => q,
                    None => return Ok(false),
                },
                Scan::Literal(lit, finder) => match t.find_literal(lit, finder.as_ref(), p) {
                    Some(q) => q,
                    None => return Ok(false),
                },
            };
            if splits_pair(t, q) && q > start {
                p = q + 1;
                continue;
            }
            if self.attempt(t, q, steps, s)? {
                return Ok(true);
            }
            if q >= len {
                return Ok(false);
            }
            p = step_fwd(t, q, len);
        }
    }

    fn attempt<T: Text>(&self, t: T, start: usize, steps: &mut u64, s: &mut Scratch) -> Result<bool, Exhausted> {
        s.slots[0] = start as u32;
        let r = self.run(t, start, steps, s);
        if !matches!(r, Ok(true)) {
            s.stack.clear();
        }
        r
    }

    fn run<T: Text>(&self, t: T, start: usize, steps: &mut u64, s: &mut Scratch) -> Result<bool, Exhausted> {
        let insns = &self.insns[..];
        let classes = &self.classes[..];
        let Scratch { slots, stack } = s;
        let mut pc = 0usize;
        let mut pos = start;

        macro_rules! push {
            ($tag:expr, $a:expr, $b:expr) => {{
                if stack.len() >= MAX_FRAMES {
                    return Err(Exhausted);
                }
                stack.push(Frame { tag: $tag, a: $a as u32, b: $b as u32 });
            }};
        }
        macro_rules! set {
            ($k:expr, $v:expr) => {{
                let k = $k as usize;
                let v = $v as u32;
                let old = slots[k];
                if old != v {
                    push!(UNDO | k as u32, old, 0);
                    slots[k] = v;
                }
            }};
        }

        'run: loop {
            let ok = match insns[pc] {
                Insn::One(o) => match one_fwd(classes, t, o, pos) {
                    Some(p) => {
                        pos = p;
                        pc += 1;
                        true
                    }
                    None => false,
                },
                Insn::Str { at, len } => {
                    let lit = &self.lits[at as usize..(at + len) as usize];
                    if t.starts_with(pos, lit) {
                        pos += lit.len();
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Insn::OneBack(o) => match one_back(classes, t, o, pos) {
                    Some(p) => {
                        pos = p;
                        pc += 1;
                        true
                    }
                    None => false,
                },
                Insn::Assert(a) => {
                    pc += 1;
                    assert(t, a, pos)
                }
                Insn::Jump(to) => {
                    pc = to as usize;
                    true
                }
                Insn::Split(first, second) => {
                    push!(CHOICE | second, pos, 0);
                    pc = first as usize;
                    true
                }
                Insn::SplitIf(first, second, g) => {
                    if pos < t.len() && self.guards[g as usize].has(t.unit(pos)) {
                        push!(CHOICE | second, pos, 0);
                        pc = first as usize;
                    } else {
                        pc = second as usize;
                    }
                    true
                }
                Insn::Save(k) => {
                    set!(k, pos);
                    pc += 1;
                    true
                }
                Insn::Reset(from, to) => {
                    for k in from..to {
                        set!(k, NONE);
                    }
                    pc += 1;
                    true
                }
                Insn::Star { one, min, max, greedy } => {
                    let (at_min, n) = many_fwd(classes, t, one, pos, min);
                    if n < min {
                        false
                    } else if greedy {
                        let (end, _) = many_fwd(classes, t, one, at_min, max - min);
                        if end != at_min {
                            push!(GREEDY | (pc as u32 + 1), at_min, end);
                        }
                        pos = end;
                        pc += 1;
                        true
                    } else {
                        if min < max {
                            push!(LAZY | pc as u32, at_min, min);
                        }
                        pos = at_min;
                        pc += 1;
                        true
                    }
                }
                Insn::StarBack { one, min, max, greedy } => {
                    let (at_min, n) = many_back(classes, t, one, pos, min);
                    if n < min {
                        false
                    } else if greedy {
                        let (end, _) = many_back(classes, t, one, at_min, max - min);
                        if end != at_min {
                            push!(GREEDY_BACK | (pc as u32 + 1), at_min, end);
                        }
                        pos = end;
                        pc += 1;
                        true
                    } else {
                        if min < max {
                            push!(LAZY_BACK | pc as u32, at_min, min);
                        }
                        pos = at_min;
                        pc += 1;
                        true
                    }
                }
                Insn::LoopInit(reg) => {
                    set!(reg, 0);
                    pc += 1;
                    true
                }
                Insn::Loop { reg, min, max, greedy, exit } => {
                    let n = slots[reg as usize];
                    if n < min {
                        pc += 1;
                    } else if n >= max {
                        pc = exit as usize;
                    } else if greedy {
                        push!(CHOICE | exit, pos, 0);
                        pc += 1;
                    } else {
                        push!(CHOICE | (pc as u32 + 1), pos, 0);
                        pc = exit as usize;
                    }
                    true
                }
                Insn::LoopEnd { reg, mark, min, head } => {
                    let n = slots[reg as usize];
                    if mark != NONE && n >= min && slots[mark as usize] == pos as u32 {
                        false
                    } else {
                        set!(reg, n + 1);
                        pc = head as usize;
                        true
                    }
                }
                Insn::Mark(reg) => {
                    set!(reg, pos);
                    pc += 1;
                    true
                }
                Insn::EmptyCheck(reg) => {
                    pc += 1;
                    slots[reg as usize] != pos as u32
                }
                Insn::BackRef { at, count, ignore_case, back } => {
                    let mut cap = None;
                    for &g in &self.lists[at as usize..(at + count) as usize] {
                        let (a, b) = (slots[2 * g as usize], slots[2 * g as usize + 1]);
                        if a != NONE && b != NONE {
                            cap = Some((a as usize, b as usize));
                            break;
                        }
                    }
                    match cap {
                        None => {
                            pc += 1;
                            true
                        }
                        Some((a, b)) => match backref(t, a, b, pos, ignore_case, back, self.unicode) {
                            Some(p) => {
                                pos = p;
                                pc += 1;
                                true
                            }
                            None => false,
                        },
                    }
                }
                Insn::Look { negate: false, reg, snap, .. } => {
                    // What the body captures stays after it; backtracking past the lookaround
                    // restores the slots as they were.
                    for k in snap.0..snap.1 {
                        push!(UNDO | k, slots[k as usize], 0);
                    }
                    slots[reg as usize] = stack.len() as u32;
                    slots[reg as usize + 1] = pos as u32;
                    pc += 1;
                    true
                }
                Insn::Look { negate: true, reg, end, .. } => {
                    push!(NEG | end, pos, 0);
                    slots[reg as usize] = stack.len() as u32;
                    pc += 1;
                    true
                }
                Insn::LookEnd { negate: false, reg } => {
                    // The body matched: its choices are gone (a lookaround is atomic).
                    stack.truncate(slots[reg as usize] as usize);
                    pos = slots[reg as usize + 1] as usize;
                    pc += 1;
                    true
                }
                Insn::LookEnd { negate: true, reg } => {
                    // The body matched, so the lookaround fails: undo what the body did, drop
                    // its choices and the frame below them, and backtrack.
                    let h = slots[reg as usize] as usize;
                    while stack.len() > h {
                        let f = stack.pop().unwrap();
                        if f.tag & KIND == UNDO {
                            slots[(f.tag & !KIND) as usize] = f.a;
                        }
                    }
                    stack.pop();
                    false
                }
                Insn::Match => {
                    slots[1] = pos as u32;
                    return Ok(true);
                }
            };
            if ok {
                continue;
            }
            // Backtrack: undo writes until a choice resumes.
            loop {
                let Some(f) = stack.pop() else { return Ok(false) };
                let target = (f.tag & !KIND) as usize;
                let kind = f.tag & KIND;
                if kind == UNDO {
                    slots[target] = f.a;
                    continue;
                }
                if *steps == 0 {
                    return Err(Exhausted);
                }
                *steps -= 1;
                match kind {
                    CHOICE | NEG => {
                        pc = target;
                        pos = f.a as usize;
                        continue 'run;
                    }
                    GREEDY => {
                        // What follows needs a known unit: only a position with it can lead
                        // to a match, so the loop gives back up to the last one (a unit that
                        // starts a character in every reading, so a character boundary).
                        let need = match insns[target] {
                            Insn::One(One::Char(c)) => Some(c),
                            Insn::Str { at, .. } => Some(self.lits[at as usize]),
                            _ => None,
                        };
                        let p = match need {
                            None => step_back(t, f.b as usize, f.a as usize),
                            Some(c) => match t.rfind(c, f.a as usize, f.b as usize) {
                                Some(p) => p,
                                None => continue,
                            },
                        };
                        if p > f.a as usize {
                            stack.push(Frame { b: p as u32, ..f });
                        }
                        pc = target;
                        pos = p;
                        continue 'run;
                    }
                    GREEDY_BACK => {
                        let p = step_fwd(t, f.b as usize, f.a as usize);
                        if p < f.a as usize {
                            stack.push(Frame { b: p as u32, ..f });
                        }
                        pc = target;
                        pos = p;
                        continue 'run;
                    }
                    LAZY | LAZY_BACK => {
                        let (Insn::Star { one, max, .. } | Insn::StarBack { one, max, .. }) = insns[target] else { unreachable!("a lazy frame of a Star") };
                        let next = if kind == LAZY { one_fwd(classes, t, one, f.a as usize) } else { one_back(classes, t, one, f.a as usize) };
                        if let Some(p) = next {
                            if f.b + 1 < max {
                                stack.push(Frame { tag: f.tag, a: p as u32, b: f.b + 1 });
                            }
                            pc = target + 1;
                            pos = p;
                            continue 'run;
                        }
                    }
                    _ => unreachable!("a frame of no kind"),
                }
            }
        }
    }
}
