//! The parser: a pattern's code units to a tree (`Node`), by ECMA-262's grammar (22.2.1) with
//! Annex B's (B.1.2) when neither `u` nor `v` is set, and every early error of both.
//!
//! The tree is what the pattern means under its flags, with the flags gone: a character with
//! `i` is already the set of the characters Canonicalize makes equal to it, a class is the set
//! of characters it matches (closed over case, inverted), `.` knows whether it takes line
//! terminators, `^` / `$` whether they are the line's, a back reference whether it ignores case.
//! The modifiers (`(?i:...)`, `(?-m:...)`) change those flags for a part of the pattern only, so
//! resolving them while parsing is what makes them work.
//!
//! With `u` or `v` the pattern is read as code points (a surrogate pair is one character), and
//! a character of the tree is a code point; without, as code units, and a character is a unit.
//!
//! Before the parse a scan counts the capturing groups and collects the group names: a decimal
//! escape is a back reference only when it names a group of the whole pattern (Annex B makes it
//! an octal or an identity escape otherwise), and `\k<name>` may name a group further on.
//!
//! The parser recurses once per nested group or class, so nesting is bounded (`MAX_DEPTH`): it
//! runs on whatever native stack the embedder has left. The functions on that path keep their
//! frames small: what one atom needs (an escape, a class's sets, a name, a quantifier) is in
//! functions kept out of line (`#[inline(never)]`), and a `v` class's sets travel boxed.

use crate::charset::{CharSet, MAX_CODE_POINT, MAX_UNIT};
use crate::unicode::{self, Property};
use crate::Flags;
use std::collections::BTreeSet;

pub(crate) type Error = &'static str;

/// The deepest nesting of groups and classes a pattern may have.
const MAX_DEPTH: u32 = 256;

#[cfg(test)]
pub(crate) fn tests_max_depth() -> usize {
    MAX_DEPTH as usize
}

/// The count of an unbounded quantifier (`*`, `+`, `{n,}`).
pub(crate) const INFINITE: u32 = u32::MAX;

pub(crate) enum Node {
    /// Matches the empty string.
    Empty,
    /// One character: a code point with `u` / `v`, a code unit without.
    Char(u32),
    /// One character of the set.
    Set(CharSet),
    /// `.`: any character, or (`all` false) any but a line terminator.
    Dot { all: bool },
    Seq(Vec<Node>),
    /// The alternatives in order of priority.
    Alt(Vec<Node>),
    /// A capturing group: its number (1..) and its body.
    Group(u32, Box<Node>),
    Repeat(Box<Repeat>),
    Assert(Assert),
    Look(Box<Look>),
    /// `\1`, `\k<name>`: the groups it names (several for a name of groups in different
    /// alternatives: the one that took part), and whether it compares ignoring case.
    BackRef { groups: Vec<u32>, ignore_case: bool },
}

pub(crate) struct Repeat {
    pub body: Node,
    pub min: u32,
    /// `INFINITE` for no bound.
    pub max: u32,
    pub greedy: bool,
    /// The capturing groups inside the body, `first..end`: reset at every iteration.
    pub groups: (u32, u32),
}

pub(crate) struct Look {
    pub body: Node,
    pub behind: bool,
    pub negate: bool,
    /// The capturing groups inside the body, `first..end`.
    pub groups: (u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Assert {
    /// `^`: the start of the input.
    Start,
    /// `^` with `m`: the start of a line.
    LineStart,
    End,
    LineEnd,
    /// `\b`; `unicode_ic`: with `u` / `v` and `i`, U+017F and U+212A are word characters too.
    Word { unicode_ic: bool },
    NotWord { unicode_ic: bool },
}

/// A parsed pattern: its tree, how many capturing groups it has, and its group names in order
/// of first appearance, each with the groups of that name.
pub(crate) struct Parsed {
    pub node: Node,
    pub groups: u32,
    pub names: Vec<(String, Vec<u32>)>,
}

pub(crate) fn parse(pattern: &[u16], flags: Flags) -> Result<Parsed, Error> {
    let unicode = flags.unicode || flags.unicode_sets;
    let s: Vec<u32> = if unicode {
        char::decode_utf16(pattern.iter().copied()).map(|r| r.map(|c| c as u32).unwrap_or_else(|e| e.unpaired_surrogate() as u32)).collect()
    } else {
        pattern.iter().map(|&u| u as u32).collect()
    };
    let (total, names) = scan(&s, unicode, flags.unicode_sets);
    let mut p = Parser {
        s: &s,
        i: 0,
        unicode,
        sets: flags.unicode_sets,
        // Annex B: without u / v, `\k` is a back reference only in a pattern with a group name.
        named: unicode || !names.is_empty(),
        ignore_case: flags.ignore_case,
        multiline: flags.multiline,
        dot_all: flags.dot_all,
        groups: 0,
        total,
        names,
        defined: Vec::new(),
        path: Vec::new(),
        disjunctions: 0,
        depth: 0,
    };
    let node = p.disjunction()?;
    if p.i < s.len() {
        return Err("Unmatched ')'");
    }
    Ok(Parsed { node, groups: p.groups, names: p.names })
}

/// A character as the syntax sees it: an ASCII one as its byte, anything else as 0xFF (which
/// no rule of the grammar names).
fn ascii(c: u32) -> u8 {
    if c < 0x80 { c as u8 } else { 0xff }
}

const fn is_lead(c: u32) -> bool {
    matches!(c, 0xd800..=0xdbff)
}

const fn is_trail(c: u32) -> bool {
    matches!(c, 0xdc00..=0xdfff)
}

fn hex(c: u32) -> Option<u32> {
    char::from_u32(c)?.to_digit(16)
}

fn is_syntax_char(c: u32) -> bool {
    matches!(ascii(c), b'^' | b'$' | b'\\' | b'.' | b'*' | b'+' | b'?' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'|')
}

/// The scan before the parse: the number of capturing groups, and the group names in order of
/// first appearance with their groups. It skips escapes and classes so that it counts the `(`
/// the parse will; a name it cannot read is left to the parse to reject.
fn scan(s: &[u32], unicode: bool, sets: bool) -> (u32, Vec<(String, Vec<u32>)>) {
    let mut count = 0u32;
    let mut names: Vec<(String, Vec<u32>)> = Vec::new();
    let mut depth = 0u32;
    let mut i = 0;
    while i < s.len() {
        let c = ascii(s[i]);
        if c == b'\\' {
            i += 2;
            continue;
        }
        if depth > 0 {
            if c == b']' {
                depth -= 1;
            } else if c == b'[' && sets {
                depth += 1;
            }
            i += 1;
            continue;
        }
        match c {
            b'[' => depth = 1,
            b'(' if s.get(i + 1).map(|&c| ascii(c)) == Some(b'?') => {
                if s.get(i + 2).map(|&c| ascii(c)) == Some(b'<') && !matches!(s.get(i + 3).map(|&c| ascii(c)), Some(b'=' | b'!')) {
                    count += 1;
                    if let Ok((name, _)) = group_name(s, i + 3, unicode) {
                        match names.iter_mut().find(|n| n.0 == name) {
                            Some(n) => n.1.push(count),
                            None => names.push((name, vec![count])),
                        }
                    }
                }
            }
            b'(' => count += 1,
            _ => {}
        }
        i += 1;
    }
    (count, names)
}

/// RegExpUnicodeEscapeSequence[+UnicodeMode] after `\u`, at `i`: `{hex}`, or four hex digits
/// (a lead surrogate's followed by `\u` and a trail surrogate's is the pair's code point).
/// The code point and where it ends.
fn unicode_escape(s: &[u32], i: usize) -> Option<(u32, usize)> {
    if s.get(i).copied() == Some('{' as u32) {
        let mut v = 0u32;
        let mut j = i + 1;
        while let Some(d) = s.get(j).and_then(|&c| hex(c)) {
            v = v.checked_mul(16)?.checked_add(d)?;
            if v > MAX_CODE_POINT {
                return None;
            }
            j += 1;
        }
        if j == i + 1 || s.get(j).copied() != Some('}' as u32) {
            return None;
        }
        return Some((v, j + 1));
    }
    let four = |at: usize| -> Option<u32> { (0..4).try_fold(0u32, |v, k| Some(v * 16 + hex(*s.get(at + k)?)?)) };
    let v = four(i)?;
    if is_lead(v) && s.get(i + 4).copied() == Some('\\' as u32) && s.get(i + 5).copied() == Some('u' as u32) {
        if let Some(t) = four(i + 6).filter(|&t| is_trail(t)) {
            return Some((0x10000 + ((v - 0xd800) << 10) + (t - 0xdc00), i + 10));
        }
    }
    Some((v, i + 4))
}

/// A group name (RegExpIdentifierName) and its `>`, from `i` (after the `<`): the name and
/// where the `>` ends. Without u / v a surrogate pair of the pattern is one code point too.
fn group_name(s: &[u32], mut i: usize, unicode: bool) -> Result<(String, usize), Error> {
    const BAD: Error = "Invalid capture group name";
    let mut name = String::new();
    loop {
        let c0 = *s.get(i).ok_or(BAD)?;
        if c0 == '>' as u32 {
            break;
        }
        let (c, next) = if c0 == '\\' as u32 {
            if s.get(i + 1).copied() != Some('u' as u32) {
                return Err(BAD);
            }
            unicode_escape(s, i + 2).ok_or(BAD)?
        } else if !unicode && is_lead(c0) && s.get(i + 1).is_some_and(|&t| is_trail(t)) {
            (0x10000 + ((c0 - 0xd800) << 10) + (s[i + 1] - 0xdc00), i + 2)
        } else {
            (c0, i + 1)
        };
        let ok = if name.is_empty() { unicode::is_id_start(c) } else { unicode::is_id_continue(c) };
        let ch = char::from_u32(c).filter(|_| ok).ok_or(BAD)?;
        name.push(ch);
        i = next;
    }
    if name.is_empty() {
        return Err(BAD);
    }
    Ok((name, i + 1))
}

/// A class atom without `v`: a character, or the set of an escape like `\d`.
enum ClassAtom {
    Char(u32),
    Set(CharSet),
}

/// A class with `v` while it is parsed: its single characters, its strings (of other lengths
/// than one) and MayContainStrings. With `i` both are folded (MaybeSimpleCaseFolding).
#[derive(Default)]
struct ClassSet {
    chars: CharSet,
    strings: BTreeSet<Vec<u32>>,
    may_contain_strings: bool,
}

impl ClassSet {
    #[inline(never)]
    fn of(chars: CharSet) -> ClassSet {
        ClassSet { chars, ..ClassSet::default() }
    }

    #[inline(never)]
    fn union(&mut self, o: ClassSet) {
        self.chars.add_set(&o.chars);
        self.strings.extend(o.strings);
        self.may_contain_strings |= o.may_contain_strings;
    }

    #[inline(never)]
    fn intersect(&mut self, o: ClassSet) {
        self.chars = self.chars.intersect(&o.chars);
        self.strings.retain(|s| o.strings.contains(s));
        self.may_contain_strings &= o.may_contain_strings;
    }

    #[inline(never)]
    fn subtract(&mut self, o: ClassSet) {
        self.chars = self.chars.subtract(&o.chars);
        self.strings.retain(|s| !o.strings.contains(s));
    }
}

/// An operand of a `v` class: a character (which may start a range) or a set.
enum Operand {
    Char(u32),
    Set(Box<ClassSet>),
}

struct Parser<'a> {
    s: &'a [u32],
    i: usize,
    /// `u` or `v`: UnicodeMode.
    unicode: bool,
    /// `v`: UnicodeSetsMode.
    sets: bool,
    /// NamedCaptureGroups: `\k` is a back reference.
    named: bool,
    /// The flags in force here (the modifiers change them for a group).
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    /// The capturing groups opened so far.
    groups: u32,
    /// The capturing groups of the whole pattern.
    total: u32,
    names: Vec<(String, Vec<u32>)>,
    /// The named groups defined so far, each with where it is (`path`).
    defined: Vec<(String, Vec<(u32, u32)>)>,
    /// Where the parse is: per enclosing disjunction, its number and the alternative's.
    path: Vec<(u32, u32)>,
    disjunctions: u32,
    depth: u32,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).map(|&c| ascii(c))
    }

    fn peek_at(&self, k: usize) -> Option<u8> {
        self.s.get(self.i + k).map(|&c| ascii(c))
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Option<u32> {
        let c = self.s.get(self.i).copied();
        self.i += c.is_some() as usize;
        c
    }

    fn max_char(&self) -> u32 {
        if self.unicode { MAX_CODE_POINT } else { MAX_UNIT }
    }

    fn disjunction(&mut self) -> Result<Node, Error> {
        let id = self.disjunctions;
        self.disjunctions += 1;
        let mut alts = Vec::new();
        let mut k = 0;
        loop {
            self.path.push((id, k));
            let a = self.alternative();
            self.path.pop();
            alts.push(a?);
            if !self.eat(b'|') {
                break;
            }
            k += 1;
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap() } else { Node::Alt(alts) })
    }

    fn alternative(&mut self) -> Result<Node, Error> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            self.term(&mut items)?;
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap(),
            _ => Node::Seq(items),
        })
    }

    /// A body in parentheses, from after its opening to after its `)`.
    fn nested(&mut self) -> Result<Node, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("Regular expression too large");
        }
        let node = self.disjunction()?;
        self.depth -= 1;
        if !self.eat(b')') {
            return Err("Unterminated group");
        }
        Ok(node)
    }

    fn term(&mut self, items: &mut Vec<Node>) -> Result<(), Error> {
        let groups_before = self.groups;
        // The assertions; a lookahead can be quantified without u / v (Annex B).
        let (atom, quantifiable) = match (self.peek(), self.peek_at(1), self.peek_at(2), self.peek_at(3)) {
            (Some(b'^'), ..) => {
                self.i += 1;
                (Node::Assert(if self.multiline { Assert::LineStart } else { Assert::Start }), false)
            }
            (Some(b'$'), ..) => {
                self.i += 1;
                (Node::Assert(if self.multiline { Assert::LineEnd } else { Assert::End }), false)
            }
            (Some(b'\\'), Some(b @ (b'b' | b'B')), ..) => {
                self.i += 2;
                let unicode_ic = self.unicode && self.ignore_case;
                (Node::Assert(if b == b'b' { Assert::Word { unicode_ic } } else { Assert::NotWord { unicode_ic } }), false)
            }
            (Some(b'('), Some(b'?'), Some(b @ (b'=' | b'!')), _) => {
                self.i += 3;
                (self.look(false, b == b'!')?, !self.unicode)
            }
            (Some(b'('), Some(b'?'), Some(b'<'), Some(b @ (b'=' | b'!'))) => {
                self.i += 4;
                (self.look(true, b == b'!')?, false)
            }
            _ => (self.atom()?, true),
        };
        let Some((min, max, greedy)) = self.quantifier()? else {
            items.push(atom);
            return Ok(());
        };
        if !quantifiable {
            return Err("Nothing to repeat");
        }
        let groups = (groups_before + 1, self.groups + 1);
        items.push(Node::Repeat(Box::new(Repeat { body: atom, min, max, greedy, groups })));
        Ok(())
    }

    fn look(&mut self, behind: bool, negate: bool) -> Result<Node, Error> {
        let first = self.groups + 1;
        let body = self.nested()?;
        Ok(Node::Look(Box::new(Look { body, behind, negate, groups: (first, self.groups + 1) })))
    }

    /// `{n}`, `{n,}`, `{n,m}` at the parse position: the bounds and its length, `None` when
    /// the text there is no such quantifier.
    fn braced(&self) -> Result<Option<(u32, u32, usize)>, Error> {
        let mut j = self.i + 1;
        let digits = |j: &mut usize| -> Option<u64> {
            let start = *j;
            let mut v = 0u64;
            while let Some(d) = self.s.get(*j).and_then(|&c| char::from_u32(c)?.to_digit(10)) {
                v = v.saturating_mul(10).saturating_add(d as u64);
                *j += 1;
            }
            (*j > start).then_some(v)
        };
        let Some(min) = digits(&mut j) else { return Ok(None) };
        let max = if self.s.get(j).copied() == Some(',' as u32) {
            j += 1;
            digits(&mut j)
        } else {
            Some(min)
        };
        if self.s.get(j).copied() != Some('}' as u32) {
            return Ok(None);
        }
        if max.is_some_and(|m| m < min) {
            return Err("numbers out of order in {} quantifier");
        }
        // A count past what any string can hold is as good as its largest value.
        let clamp = |v: u64| v.min(INFINITE as u64 - 1) as u32;
        Ok(Some((clamp(min), max.map_or(INFINITE, clamp), j + 1 - self.i)))
    }

    #[inline(never)]
    fn quantifier(&mut self) -> Result<Option<(u32, u32, bool)>, Error> {
        let (min, max) = match self.peek() {
            Some(b'*') => (0, INFINITE),
            Some(b'+') => (1, INFINITE),
            Some(b'?') => (0, 1),
            Some(b'{') => match self.braced()? {
                Some((min, max, len)) => {
                    self.i += len - 1;
                    (min, max)
                }
                None if self.unicode => return Err("Incomplete quantifier"),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        self.i += 1;
        let greedy = !self.eat(b'?');
        Ok(Some((min, max, greedy)))
    }

    fn atom(&mut self) -> Result<Node, Error> {
        let c = self.next().expect("an atom where the alternative goes on");
        match ascii(c) {
            b'.' => Ok(Node::Dot { all: self.dot_all }),
            b'(' => self.group(),
            b'[' => self.class(),
            b'\\' => self.atom_escape(),
            b'*' | b'+' | b'?' => Err("Nothing to repeat"),
            b'{' if self.unicode => Err("Lone quantifier brackets"),
            b'{' => {
                // Annex B: a `{` that is no quantifier is itself; one that is has nothing to repeat.
                self.i -= 1;
                if self.braced()?.is_some() {
                    return Err("Nothing to repeat");
                }
                self.i += 1;
                Ok(self.literal(c))
            }
            b'}' | b']' if self.unicode => Err("Lone quantifier brackets"),
            _ => Ok(self.literal(c)),
        }
    }

    /// A character of the pattern as a node: with `i`, the set of the characters Canonicalize
    /// makes equal to it.
    #[inline(never)]
    fn literal(&self, c: u32) -> Node {
        if self.ignore_case {
            let class = unicode::case_class(c, self.unicode);
            if class.len() > 1 {
                return Node::Set(CharSet::from_ranges(class.into_iter().map(|x| (x, x)).collect()));
            }
        }
        Node::Char(c)
    }

    /// After `(`: a group, a named group, a group with modifiers.
    fn group(&mut self) -> Result<Node, Error> {
        if !self.eat(b'?') {
            self.groups += 1;
            let index = self.groups;
            let body = self.nested()?;
            return Ok(Node::Group(index, Box::new(body)));
        }
        match self.peek() {
            Some(b':') => {
                self.i += 1;
                self.nested()
            }
            Some(b'<') => {
                self.define_name()?;
                self.groups += 1;
                let index = self.groups;
                let body = self.nested()?;
                Ok(Node::Group(index, Box::new(body)))
            }
            _ => self.modifiers(),
        }
    }

    /// A group's name and its `>`, at the `<`: read, checked against the names defined so far
    /// (one name twice only in different alternatives), and recorded with where it is.
    #[inline(never)]
    fn define_name(&mut self) -> Result<(), Error> {
        let (name, next) = group_name(self.s, self.i + 1, self.unicode)?;
        self.i = next;
        for (other, where_) in &self.defined {
            if *other == name && !exclusive(where_, &self.path) {
                return Err("Duplicate capture group name");
            }
        }
        self.defined.push((name, self.path.clone()));
        Ok(())
    }

    /// `(?ims-ims:` ... `)`: the body with those flags added and removed.
    #[inline(never)]
    fn modifiers(&mut self) -> Result<Node, Error> {
        const BAD: Error = "Invalid group";
        let read = |p: &mut Parser| -> Result<u8, Error> {
            let mut bits = 0u8;
            loop {
                let bit = match p.peek() {
                    Some(b'i') => 1,
                    Some(b'm') => 2,
                    Some(b's') => 4,
                    _ => return Ok(bits),
                };
                if bits & bit != 0 {
                    return Err("Repeated flag in modifiers");
                }
                bits |= bit;
                p.i += 1;
            }
        };
        let add = read(self)?;
        let remove = if self.eat(b'-') {
            let r = read(self)?;
            if add == 0 && r == 0 {
                return Err(BAD);
            }
            r
        } else {
            0
        };
        if !self.eat(b':') || (add == 0 && remove == 0) {
            return Err(BAD);
        }
        if add & remove != 0 {
            return Err("Repeated flag in modifiers");
        }
        let saved = (self.ignore_case, self.multiline, self.dot_all);
        let set = |on: bool, bit: u8| if add & bit != 0 { true } else if remove & bit != 0 { false } else { on };
        self.ignore_case = set(self.ignore_case, 1);
        self.multiline = set(self.multiline, 2);
        self.dot_all = set(self.dot_all, 4);
        let body = self.nested();
        (self.ignore_case, self.multiline, self.dot_all) = saved;
        body
    }

    /// After `\` outside a class.
    #[inline(never)]
    fn atom_escape(&mut self) -> Result<Node, Error> {
        let Some(c) = self.next() else { return Err("\\ at end of pattern") };
        match ascii(c) {
            b'd' | b'D' | b's' | b'S' | b'w' | b'W' => {
                if self.sets {
                    let v = self.escape_set_v(ascii(c));
                    return Ok(self.set_node_v(v));
                }
                let set = self.escape_set(ascii(c));
                Ok(Node::Set(self.finish(set, false)))
            }
            b'p' | b'P' if self.unicode => {
                let negate = c == 'P' as u32;
                if self.sets {
                    let v = self.property_v(negate)?;
                    return Ok(self.set_node_v(v));
                }
                let set = self.property(negate)?;
                Ok(Node::Set(self.finish(set, false)))
            }
            b'k' if self.named => {
                if !self.eat(b'<') {
                    return Err("Invalid named reference");
                }
                let (name, next) = group_name(self.s, self.i, self.unicode).map_err(|_| "Invalid named reference")?;
                self.i = next;
                match self.names.iter().find(|n| n.0 == name) {
                    Some((_, groups)) => Ok(Node::BackRef { groups: groups.clone(), ignore_case: self.ignore_case }),
                    None => Err("Invalid named capture referenced"),
                }
            }
            b'1'..=b'9' => {
                let after_first = self.i;
                let mut n = c - '0' as u32;
                while let Some(d) = self.peek().filter(|d| d.is_ascii_digit()) {
                    n = n.saturating_mul(10).saturating_add((d - b'0') as u32);
                    self.i += 1;
                }
                if n <= self.total {
                    return Ok(Node::BackRef { groups: vec![n], ignore_case: self.ignore_case });
                }
                if self.unicode {
                    return Err("Invalid escape");
                }
                // Annex B: no such group; an octal escape, or `\8` / `\9` the digit itself.
                self.i = after_first;
                let v = if c >= '8' as u32 { c } else { self.legacy_octal(c) };
                Ok(self.literal(v))
            }
            b'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    Ok(self.literal(l as u32 % 32))
                }
                _ if self.unicode => Err("Invalid unicode escape"),
                _ => {
                    // Annex B: `\` is itself and the `c` is read next.
                    self.i -= 1;
                    Ok(self.literal('\\' as u32))
                }
            },
            _ => {
                let v = self.character_escape(c)?;
                Ok(self.literal(v))
            }
        }
    }

    /// LegacyOctalEscapeSequence from its first digit (read): up to three octal digits, the
    /// value at most 0o377.
    fn legacy_octal(&mut self, first: u32) -> u32 {
        let mut v = first - '0' as u32;
        let octal = |p: &Parser| p.peek().filter(|d| (b'0'..=b'7').contains(d)).map(|d| (d - b'0') as u32);
        if let Some(d) = octal(self) {
            v = v * 8 + d;
            self.i += 1;
            if first <= '3' as u32 {
                if let Some(d) = octal(self) {
                    v = v * 8 + d;
                    self.i += 1;
                }
            }
        }
        v
    }

    /// CharacterEscape after `\` and its first character `c` (read), for what is not `c`
    /// (the caller's, with its Annex B forms) nor a decimal digit other than `\0`: the
    /// character it stands for.
    fn character_escape(&mut self, c: u32) -> Result<u32, Error> {
        Ok(match ascii(c) {
            b'f' => 0x0c,
            b'n' => 0x0a,
            b'r' => 0x0d,
            b't' => 0x09,
            b'v' => 0x0b,
            b'0' => {
                if self.peek().is_some_and(|d| d.is_ascii_digit()) {
                    if self.unicode {
                        return Err("Invalid decimal escape");
                    }
                    return Ok(self.legacy_octal(c));
                }
                0
            }
            b'x' => {
                match (self.s.get(self.i).and_then(|&d| hex(d)), self.s.get(self.i + 1).and_then(|&d| hex(d))) {
                    (Some(a), Some(b)) => {
                        self.i += 2;
                        a * 16 + b
                    }
                    _ if self.unicode => return Err("Invalid escape"),
                    _ => c,
                }
            }
            b'u' => {
                if self.unicode {
                    let (v, next) = unicode_escape(self.s, self.i).ok_or("Invalid Unicode escape")?;
                    self.i = next;
                    v
                } else if let Some(v) = (0..4).try_fold(0u32, |v, k| Some(v * 16 + hex(*self.s.get(self.i + k)?)?)) {
                    self.i += 4;
                    v
                } else {
                    c
                }
            }
            b'k' if self.named => return Err("Invalid escape"),
            _ if self.unicode => {
                // IdentityEscape[+UnicodeMode]: a syntax character or `/`.
                if is_syntax_char(c) || c == '/' as u32 {
                    c
                } else {
                    return Err("Invalid escape");
                }
            }
            _ => c,
        })
    }

    /// The set of `\d`, `\D`, `\s`, `\S`, `\w`, `\W` without `v` (before closing over case).
    fn escape_set(&self, c: u8) -> CharSet {
        let base = match c.to_ascii_lowercase() {
            b'd' => CharSet::range('0' as u32, '9' as u32),
            b's' => space(),
            _ => self.word_chars(),
        };
        if c.is_ascii_uppercase() { base.complement(self.max_char()) } else { base }
    }

    /// WordCharacters: `[A-Za-z0-9_]`, and with `u` / `v` and `i` the characters that
    /// Canonicalize makes one of those (U+017F, U+212A).
    fn word_chars(&self) -> CharSet {
        let mut w = CharSet::from_ranges(vec![(0x30, 0x39), (0x41, 0x5a), (0x5f, 0x5f), (0x61, 0x7a)]);
        if self.unicode && self.ignore_case {
            w.add(0x17f, 0x17f);
            w.add(0x212a, 0x212a);
        }
        w
    }

    /// `\p{...}` / `\P{...}` without `v`: after the `p`, the set (a complement for `P`).
    fn property(&mut self, negate: bool) -> Result<CharSet, Error> {
        match self.property_name(false)? {
            Property::Chars(set) => Ok(if negate { set.complement(MAX_CODE_POINT) } else { set }),
            Property::Strings(..) => Err("Invalid property name"),
        }
    }

    /// The `{name}` or `{name=value}` of a property escape and what it names.
    fn property_name(&mut self, strings: bool) -> Result<Property, Error> {
        const BAD: Error = "Invalid property name";
        if !self.eat(b'{') {
            return Err(BAD);
        }
        let read = |p: &mut Parser, digits: bool| -> String {
            let mut t = String::new();
            while let Some(c) = p.peek().filter(|c| c.is_ascii_alphabetic() || *c == b'_' || (digits && c.is_ascii_digit())) {
                t.push(c as char);
                p.i += 1;
            }
            t
        };
        let name = read(self, true);
        let value = if self.eat(b'=') {
            if name.bytes().any(|b| b.is_ascii_digit()) {
                return Err(BAD);
            }
            Some(read(self, true))
        } else {
            None
        };
        if !self.eat(b'}') || name.is_empty() || value.as_deref() == Some("") {
            return Err(BAD);
        }
        unicode::property(&name, value.as_deref(), strings).ok_or(BAD)
    }

    /// A class's set as it matches: closed over case with `i`, then inverted for `[^`.
    fn finish(&self, set: CharSet, invert: bool) -> CharSet {
        let s = if self.ignore_case { unicode::close_over_case(&set, self.unicode) } else { set };
        if invert { s.complement(self.max_char()) } else { s }
    }

    /// After `[`.
    #[inline(never)]
    fn class(&mut self) -> Result<Node, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("Regular expression too large");
        }
        let node = if self.sets { self.class_v() } else { self.class_ranges() };
        self.depth -= 1;
        node
    }

    /// A class without `v` (ClassContents of NonemptyClassRanges), after `[`.
    fn class_ranges(&mut self) -> Result<Node, Error> {
        let invert = self.eat(b'^');
        let mut set = CharSet::new();
        let add = |set: &mut CharSet, a: ClassAtom| match a {
            ClassAtom::Char(c) => set.add(c, c),
            ClassAtom::Set(s) => set.add_set(&s),
        };
        loop {
            match self.peek() {
                None => return Err("Unterminated character class"),
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                _ => {}
            }
            let a = self.class_atom()?;
            if self.peek() == Some(b'-') && self.peek_at(1).is_some_and(|c| c != b']') {
                self.i += 1;
                let b = self.class_atom()?;
                match (a, b) {
                    (ClassAtom::Char(x), ClassAtom::Char(y)) => {
                        if x > y {
                            return Err("Range out of order in character class");
                        }
                        set.add(x, y);
                    }
                    _ if self.unicode => return Err("Invalid character class"),
                    (a, b) => {
                        // Annex B: a range with a class escape at an end is its three parts.
                        add(&mut set, a);
                        set.add('-' as u32, '-' as u32);
                        add(&mut set, b);
                    }
                }
            } else {
                add(&mut set, a);
            }
        }
        Ok(Node::Set(self.finish(set, invert)))
    }

    /// A ClassAtom without `v`.
    fn class_atom(&mut self) -> Result<ClassAtom, Error> {
        let c = self.next().ok_or("Unterminated character class")?;
        if c != '\\' as u32 {
            return Ok(ClassAtom::Char(c));
        }
        let e = self.next().ok_or("\\ at end of pattern")?;
        Ok(ClassAtom::Char(match ascii(e) {
            b'b' => 0x08,
            b'-' if self.unicode => e,
            b'd' | b'D' | b's' | b'S' | b'w' | b'W' => return Ok(ClassAtom::Set(self.escape_set(ascii(e)))),
            b'p' | b'P' if self.unicode => return Ok(ClassAtom::Set(self.property(e == 'P' as u32)?)),
            b'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() || (!self.unicode && (l.is_ascii_digit() || l == b'_')) => {
                    self.i += 1;
                    l as u32 % 32
                }
                _ if self.unicode => return Err("Invalid class escape"),
                _ => {
                    self.i -= 1;
                    '\\' as u32
                }
            },
            b'0' if !self.peek().is_some_and(|d| d.is_ascii_digit()) => 0,
            b'0'..=b'9' if self.unicode => return Err("Invalid class escape"),
            b'8' | b'9' => e,
            b'0'..=b'7' => self.legacy_octal(e),
            _ => self.character_escape(e)?,
        }))
    }

    // -----------------------------------------------------------------------------------------
    // Classes with `v` (ClassSetExpression)

    /// After `[` with `v`.
    fn class_v(&mut self) -> Result<Node, Error> {
        let negate = self.eat(b'^');
        let v = self.class_contents_v()?;
        if negate && v.may_contain_strings {
            return Err("Negated character class may contain strings");
        }
        let v = if negate { ClassSet::of(self.complement_v(&v.chars)) } else { *v };
        Ok(self.set_node_v(v))
    }

    /// CharacterComplement: the characters of AllCharacters not in `set` (with `i`, only those
    /// simple case folding leaves alone, the ones a folded set is made of).
    #[inline(never)]
    fn complement_v(&self, set: &CharSet) -> CharSet {
        if self.ignore_case { unicode::unfolded().subtract(set) } else { set.complement(MAX_CODE_POINT) }
    }

    /// MaybeSimpleCaseFolding of a set.
    #[inline(never)]
    fn fold_v(&self, set: CharSet) -> CharSet {
        if self.ignore_case { unicode::fold_set(&set) } else { set }
    }

    fn fold_char_v(&self, c: u32) -> u32 {
        if self.ignore_case { unicode::fold(c) } else { c }
    }

    /// What a `v` class matches: one of its strings (the longest first), one of its characters,
    /// or the empty string when it has it; each character of a string compared as `i` has it.
    #[inline(never)]
    fn set_node_v(&self, v: ClassSet) -> Node {
        let chars = if self.ignore_case { unicode::close_over_case(&v.chars, true) } else { v.chars };
        if v.strings.is_empty() {
            return Node::Set(chars);
        }
        let mut strings: Vec<Vec<u32>> = v.strings.into_iter().collect();
        strings.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let mut alts = Vec::new();
        let mut empty = false;
        for s in strings {
            if s.is_empty() {
                empty = true;
                continue;
            }
            alts.push(Node::Seq(s.iter().map(|&c| self.literal(c)).collect()));
        }
        if !chars.is_empty() {
            alts.push(Node::Set(chars));
        }
        if empty {
            alts.push(Node::Empty);
        }
        if alts.len() == 1 { alts.pop().unwrap() } else { Node::Alt(alts) }
    }

    /// ClassContents with `v` up to and with its `]`: a union, an intersection or a
    /// subtraction, never two kinds at one level.
    fn class_contents_v(&mut self) -> Result<Box<ClassSet>, Error> {
        const BAD: Error = "Invalid set operation in character class";
        if self.eat(b']') {
            return Ok(Box::default());
        }
        let (mut acc, ranged) = self.operand_or_range_v()?;
        let op = match (self.peek(), self.peek_at(1)) {
            (Some(b'&'), Some(b'&')) => Some(b'&'),
            (Some(b'-'), Some(b'-')) => Some(b'-'),
            _ => None,
        };
        let Some(op) = op else {
            loop {
                match (self.peek(), self.peek_at(1)) {
                    (None, _) => return Err("Unterminated character class"),
                    (Some(b']'), _) => {
                        self.i += 1;
                        return Ok(acc);
                    }
                    (Some(b'&'), Some(b'&')) | (Some(b'-'), Some(b'-')) => return Err(BAD),
                    _ => {}
                }
                acc.union(*self.operand_or_range_v()?.0);
            }
        };
        if ranged {
            return Err(BAD);
        }
        loop {
            match (self.peek(), self.peek_at(1)) {
                (Some(a), Some(b)) if a == op && b == op => self.i += 2,
                (Some(b']'), _) => {
                    self.i += 1;
                    return Ok(acc);
                }
                (None, _) => return Err("Unterminated character class"),
                _ => return Err(BAD),
            }
            if op == b'&' && self.peek() == Some(b'&') {
                return Err(BAD);
            }
            let o = match self.operand_v()? {
                Operand::Char(c) => ClassSet::of(CharSet::single(self.fold_char_v(c))),
                Operand::Set(s) => *s,
            };
            if op == b'&' { acc.intersect(o) } else { acc.subtract(o) }
        }
    }

    /// A ClassSetOperand or a ClassSetRange, and whether it was a range.
    fn operand_or_range_v(&mut self) -> Result<(Box<ClassSet>, bool), Error> {
        match self.operand_v()? {
            Operand::Set(s) => Ok((s, false)),
            Operand::Char(a) => {
                if self.peek() == Some(b'-') && self.peek_at(1) != Some(b'-') {
                    self.i += 1;
                    let Operand::Char(b) = self.operand_v()? else { return Err("Invalid character class") };
                    if a > b {
                        return Err("Range out of order in character class");
                    }
                    return Ok((Box::new(ClassSet::of(self.fold_v(CharSet::range(a, b)))), true));
                }
                Ok((Box::new(ClassSet::of(CharSet::single(self.fold_char_v(a)))), false))
            }
        }
    }

    /// A ClassSetOperand: a nested class, `\q{...}`, a class escape, a ClassSetCharacter (a
    /// character comes back unfolded: it may start a range).
    fn operand_v(&mut self) -> Result<Operand, Error> {
        let c = self.next().ok_or("Unterminated character class")?;
        match ascii(c) {
            b'[' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("Regular expression too large");
                }
                let negate = self.eat(b'^');
                let v = self.class_contents_v()?;
                self.depth -= 1;
                if !negate {
                    return Ok(Operand::Set(v));
                }
                if v.may_contain_strings {
                    return Err("Negated character class may contain strings");
                }
                Ok(Operand::Set(Box::new(ClassSet::of(self.complement_v(&v.chars)))))
            }
            b'\\' => self.escape_operand_v(),
            _ => {
                self.i -= 1;
                Ok(Operand::Char(self.class_set_character()?))
            }
        }
    }

    /// An escape as a ClassSetOperand, after its `\` (out of line: the class parser recurses
    /// once per nested class, and this is no part of it).
    #[inline(never)]
    fn escape_operand_v(&mut self) -> Result<Operand, Error> {
        let e = self.next().ok_or("\\ at end of pattern")?;
        match ascii(e) {
            b'd' | b'D' | b's' | b'S' | b'w' | b'W' => Ok(Operand::Set(Box::new(self.escape_set_v(ascii(e))))),
            b'p' | b'P' => Ok(Operand::Set(Box::new(self.property_v(e == 'P' as u32)?))),
            b'q' => Ok(Operand::Set(Box::new(self.class_strings_v()?))),
            b'b' => Ok(Operand::Char(0x08)),
            b'&' | b'-' | b'!' | b'#' | b'%' | b',' | b':' | b';' | b'<' | b'=' | b'>' | b'@' | b'`' | b'~' => Ok(Operand::Char(e)),
            b'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    Ok(Operand::Char(l as u32 % 32))
                }
                _ => Err("Invalid class escape"),
            },
            b'1'..=b'9' => Err("Invalid class escape"),
            _ => Ok(Operand::Char(self.character_escape(e)?)),
        }
    }

    /// An unescaped ClassSetCharacter at the parse position.
    #[inline(never)]
    fn class_set_character(&mut self) -> Result<u32, Error> {
        let c = self.next().ok_or("Unterminated character class")?;
        let a = ascii(c);
        if matches!(a, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'/' | b'-' | b'\\' | b'|') {
            return Err("Invalid set operation in character class");
        }
        let double = b"&!#$%*+,.:;<=>?@^`~";
        if double.contains(&a) && self.peek() == Some(a) {
            return Err("Invalid set operation in character class");
        }
        Ok(c)
    }

    /// `\q{...}` after the `q`: its strings (single characters in the set).
    #[inline(never)]
    fn class_strings_v(&mut self) -> Result<ClassSet, Error> {
        if !self.eat(b'{') {
            return Err("Invalid escape");
        }
        let mut v = ClassSet::default();
        let mut s = Vec::new();
        loop {
            match self.peek() {
                None => return Err("Unterminated character class"),
                Some(b'}') | Some(b'|') => {
                    let close = self.peek() == Some(b'}');
                    self.i += 1;
                    if s.len() == 1 {
                        v.chars.add(s[0], s[0]);
                    } else {
                        v.may_contain_strings = true;
                        v.strings.insert(std::mem::take(&mut s));
                    }
                    s.clear();
                    if close {
                        return Ok(v);
                    }
                }
                Some(b'\\') => {
                    self.i += 1;
                    let e = self.next().ok_or("\\ at end of pattern")?;
                    let c = match ascii(e) {
                        b'b' => 0x08,
                        b'&' | b'-' | b'!' | b'#' | b'%' | b',' | b':' | b';' | b'<' | b'=' | b'>' | b'@' | b'`' | b'~' => e,
                        b'c' => match self.peek() {
                            Some(l) if l.is_ascii_alphabetic() => {
                                self.i += 1;
                                l as u32 % 32
                            }
                            _ => return Err("Invalid class escape"),
                        },
                        b'1'..=b'9' => return Err("Invalid class escape"),
                        _ => self.character_escape(e)?,
                    };
                    s.push(self.fold_char_v(c));
                }
                _ => {
                    let c = self.class_set_character()?;
                    s.push(self.fold_char_v(c));
                }
            }
        }
    }

    /// `\d` & co. with `v`: folded with `i`, complements taken as CharacterComplement.
    #[inline(never)]
    fn escape_set_v(&self, c: u8) -> ClassSet {
        let base = match c.to_ascii_lowercase() {
            b'd' => CharSet::range('0' as u32, '9' as u32),
            b's' => space(),
            _ => self.word_chars(),
        };
        let base = self.fold_v(base);
        ClassSet::of(if c.is_ascii_uppercase() { self.complement_v(&base) } else { base })
    }

    /// `\p{...}` / `\P{...}` with `v`, after the `p`: properties of strings too (not with `P`).
    #[inline(never)]
    fn property_v(&mut self, negate: bool) -> Result<ClassSet, Error> {
        match self.property_name(true)? {
            Property::Chars(set) => {
                let set = self.fold_v(set);
                Ok(ClassSet::of(if negate { self.complement_v(&set) } else { set }))
            }
            Property::Strings(..) if negate => Err("Invalid property name"),
            Property::Strings(chars, seqs) => {
                let strings = seqs.into_iter().map(|s| s.into_iter().map(|c| self.fold_char_v(c)).collect()).collect();
                Ok(ClassSet { chars: self.fold_v(chars), strings, may_contain_strings: true })
            }
        }
    }
}

/// Whether two places of the pattern (`path`s) are in different alternatives of one
/// disjunction, so that a group at one and a group at the other never both take part.
fn exclusive(a: &[(u32, u32)], b: &[(u32, u32)]) -> bool {
    match a.iter().zip(b).find(|(x, y)| x != y) {
        Some((x, y)) => x.0 == y.0,
        None => false,
    }
}

/// `\s`: WhiteSpace and LineTerminator.
pub(crate) fn space() -> CharSet {
    CharSet::from_ranges(vec![
        (0x09, 0x0d),
        (0x20, 0x20),
        (0xa0, 0xa0),
        (0x1680, 0x1680),
        (0x2000, 0x200a),
        (0x2028, 0x2029),
        (0x202f, 0x202f),
        (0x205f, 0x205f),
        (0x3000, 0x3000),
        (0xfeff, 0xfeff),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(p: &str, flags: &str) -> bool {
        let units: Vec<u16> = p.encode_utf16().collect();
        parse(&units, Flags::parse(flags).unwrap()).is_ok()
    }

    #[test]
    fn space_is_white_space_and_line_terminators() {
        let Some(Property::Chars(zs)) = unicode::property("Zs", None, false) else { panic!() };
        let mut expected = zs;
        expected.add_set(&CharSet::from_ranges(vec![(0x09, 0x0d), (0x2028, 0x2029), (0xfeff, 0xfeff)]));
        assert_eq!(space(), expected);
    }

    #[test]
    fn early_errors() {
        for (p, f) in [
            ("(", ""), ("a)", ""), ("[b-a]", ""), ("a**", ""), ("a{2,1}", ""), ("\\", ""), ("[", ""), ("{", "u"), ("}", "u"), ("]", "u"),
            ("{1}", ""), ("(?<n>a)(?<n>b)", ""), ("\\k<x>(?<y>.)", ""), ("\\p{Nope}", "u"), ("\\1", "u"), ("(?<a>.)\\k", ""), ("^*", ""),
            ("(?<=a)*", ""), ("(?=a)*", "u"), ("\\c", "u"), ("[\\d-a]", "u"), ("(?-:a)", ""), ("(?ii:a)", ""), ("(?i-i:a)", ""), ("(?x:a)", ""),
            ("[a&&&b]", "v"), ("[a-z&&b]", "v"), ("[a&&b--c]", "v"), ("[(]", "v"), ("[^\\p{RGI_Emoji}]", "v"), ("\\P{RGI_Emoji}", "v"),
            ("[^\\q{ab}]", "v"), ("\\p{RGI_Emoji}", "u"), ("\\p{gc}", "u"), ("\\p{ General_Category=Lu}", "u"), ("[\\k]", "u"), ("(?<a>x)[\\k]", ""),
            ("\\u{110000}", "u"), ("(?<\\ud800>a)", ""), ("[a--]", "v"),
        ] {
            assert!(!ok(p, f), "/{p}/{f} should be an error");
        }
    }

    #[test]
    fn valid() {
        for (p, f) in [
            ("{", ""), ("a{", ""), ("a{1", ""), ("a{1,", ""), ("}", ""), ("]", ""), ("\\8", ""), ("\\1(a)", ""), ("\\2(a)", ""), ("[\\d-a]", ""),
            ("\\c", ""), ("[\\c]", ""), ("[\\c_]", ""), ("\\k", ""), ("\\k<a>", ""), ("(?=a)*", ""), ("(?<a>x)|(?<a>y)", ""), ("(?i:a)(?-i:b)(?m-s:c)", ""),
            ("[\\p{RGI_Emoji}--\\q{x}]", "v"), ("[[a-z]--[aeiou]]", "v"), ("[\\w&&\\d]", "v"), ("\\p{Script=Greek}\\p{scx=Grek}\\p{Lu}", "u"),
            ("(?<\\u{1d49c}>x)\\k<\\ud835\\udc9c>", "u"), ("(?<a>.)(?:(?<b>.)|(?<b>.))", ""), ("\\u{2}", ""), ("[\\-]", "u"), ("\\/", "u"),
        ] {
            assert!(ok(p, f), "/{p}/{f} should parse");
        }
        // A pattern of the most nesting allowed parses, one deeper does not.
        let deep = "(".repeat(MAX_DEPTH as usize) + &")".repeat(MAX_DEPTH as usize);
        assert!(ok(&deep, ""));
        let deeper = "(".repeat(MAX_DEPTH as usize + 1) + &")".repeat(MAX_DEPTH as usize + 1);
        assert!(!ok(&deeper, ""));
    }
}
