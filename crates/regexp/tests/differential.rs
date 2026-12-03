//! The differential test: this engine against `regress` (a dev-dependency, never linked into
//! the engine) on patterns and subjects from a seeded generator. The two must agree on whether
//! a pattern compiles, on whether it matches, and on every group's range; this engine must also
//! give a Latin-1 subject the same answer as the same subject in UTF-16.
//!
//! The generator draws from ECMAScript patterns with and without `u` / `v`: `i m s`, classes
//! (set operations and `\q{}` with `v`), escapes, groups (named too), lookarounds, back
//! references, quantifiers (lazy too), assertions, over a small alphabet chosen for the case
//! rules (ſ K k s ß ẞ σ ς Σ é É, U+212A) and for surrogates (pairs and lone halves).
//!
//! Where regress departs from the spec the two disagree, and the test says why: it takes the
//! feature away (`explain`) and the divergence must go with it. Each kind is a known departure
//! of regress, checked against V8 too (`gen/judge.mjs`, which ran every divergence of the long
//! run through node: V8 gave this engine's answer for each):
//!
//! - `fold`: U+017F and U+212A with `i`. Without `u` / `v` regress folds them to `s` and `k`, but
//!   Canonicalize (ECMA-262 22.2.2.7.3, step 7) never maps a non-ASCII character to an ASCII
//!   one; with `u` / `v` it leaves them out of WordCharacters (22.2.2.9.3, extraWordChars:
//!   `\w`, `\W`, `\b` count them as word characters) and, with `v`, out of simple case folding
//!   (22.2.2.7.3, step 1: CaseFolding.txt maps U+212A to `k`);
//! - `empty string`: `\q{...|}` with `v` has the empty string, and a class with it matches
//!   empty (CompileAtom, 22.2.2.7, the EmptyMatcher of a ClassSetCharacter list); regress never
//!   matches it;
//! - `pair`: with `u` / `v` a back reference compares characters (BackreferenceMatcher,
//!   22.2.2.7.2: Input is a list of code points), so a capture of a lone lead surrogate does
//!   not match the first half of a pair; regress compares units;
//! - `self reference`: a back reference inside the group it names matches empty, the group's
//!   capture being undefined until the group ends (the capture is set in the continuation of
//!   the group's matcher, 22.2.2.7, and RepeatMatcher resets it per iteration); regress keeps a
//!   capture made on a path it backtracked out of. The generator writes each pattern twice,
//!   the second with those references as `(?:)`, the same pattern by the spec;
//! - `lead escape`: with `u` / `v`, `\uD83D\u{1F600}` is two escapes (RegExpUnicodeEscapeSequence,
//!   22.2.1: `u HexLeadSurrogate` alone when no `\uXXXX` trail follows); regress rejects it;
//! - `escaped pair`: without `u` / `v`, `😀` is two code units (22.2.1,
//!   `RegExpUnicodeEscapeSequence[~UnicodeMode] :: u Hex4Digits`), so `😀*` repeats
//!   the trail only and a class of the two is two units; regress joins them into one code point
//!   (which then never matches a unit). Taken away as `\uD83D(?:)\uDE00`, the same pattern.
//!
//! The generator leaves out the patterns regress does not end on: a loop of two or more
//! iterations around a quantifier over something that can match empty (`(?:(?:a|)?b)+c` on
//! "ab", `(?:(?:a?){2}){2}1` on "a"). Its backtrack stack grows without bound there, where
//! RepeatMatcher (22.2.2.3.1, step 2.b) ends every such search; `tests/matching.rs` has node's
//! answers for them. It also leaves out `v` with `i` on a set operation or `\P{...}`: regress
//! folds case after the operation, MaybeSimpleCaseFolding (22.2.2.9) folds the operands first
//! (`/[\p{L}--[a-z]]/vi` matches no ASCII letter; `tests/matching.rs` has node's answers).
//!
//! `cargo test -p tsundere-regexp --test differential` runs a fixed small count; the long run is
//! `DIFF_COUNT=200000 DIFF_SEED=1 cargo test --release -p tsundere-regexp --test differential --
//! --nocapture`, under `timeout`. `DIFF_OUT=<file>` writes each divergence as a JSON line (the
//! pattern, flags, subject units, both answers and the kind), for node to judge
//! (`gen/judge.mjs`). The test holds at most `MEMORY_CAP` of memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use tsundere_regexp::{Flags, Regex, Scratch, Subject};

/// The memory the test may hold. regress has no bound on its backtrack stack (the published
/// crate has no step limit), and a pattern it loops on would take the machine's memory: past
/// this the test stops, naming the pattern (`CURRENT`).
const MEMORY_CAP: usize = 512 << 20;

struct Capped;

static HELD: AtomicUsize = AtomicUsize::new(0);

/// The pattern being run, as bytes, for the report of a test stopped by `MEMORY_CAP`.
static CURRENT: std::sync::Mutex<[u8; 256]> = std::sync::Mutex::new([0; 256]);

unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if HELD.fetch_add(layout.size(), Ordering::Relaxed) + layout.size() > MEMORY_CAP {
            if let Ok(c) = CURRENT.try_lock() {
                let n = c.iter().position(|&b| b == 0).unwrap_or(c.len());
                let _ = std::io::Write::write_all(&mut std::io::stderr(), b"memory cap reached on pattern: ");
                let _ = std::io::Write::write_all(&mut std::io::stderr(), &c[..n]);
                let _ = std::io::Write::write_all(&mut std::io::stderr(), b"\n");
            }
            std::process::abort();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Capped = Capped;

fn note(pattern: &str, flags: &str) {
    let mut c = CURRENT.lock().unwrap();
    *c = [0; 256];
    for (d, s) in c.iter_mut().zip(pattern.bytes().chain(b"  /".iter().copied()).chain(flags.bytes())) {
        *d = s;
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Literal characters of a pattern (none is syntax).
const LITERALS: &[&str] = &["a", "b", "c", "A", "B", "k", "K", "s", "S", "-", " ", "_", "1", "é", "É", "ß", "ẞ", "σ", "ς", "Σ", "\u{1f600}", "x"];
/// The characters subjects are made of, as UTF-16 units (a pair is drawn whole or in halves).
const SUBJECT: &[&[u16]] = &[
    &[0x61], &[0x62], &[0x63], &[0x41], &[0x42], &[0x6b], &[0x4b], &[0x73], &[0x53], &[0x17f], &[0x212a], &[0x2d], &[0x20], &[0x0a], &[0x5f], &[0x31],
    &[0xe9], &[0xc9], &[0xdf], &[0x1e9e], &[0x3c3], &[0x3c2], &[0x3a3], &[0xd83d, 0xde00], &[0xd83d], &[0xde00], &[0x78],
];

struct Gen<'a> {
    r: &'a mut Rng,
    unicode: bool,
    sets: bool,
    ignore_case: bool,
    groups: u32,
    names: u32,
    /// The groups open where the generator is (their numbers, and their names' numbers).
    open: Vec<(u32, Option<u32>)>,
    out: String,
    /// The same pattern with every back reference inside the group it names as `(?:)`: by the
    /// spec the same pattern (such a reference always matches empty), and the "self reference"
    /// kind of divergence when regress agrees on it.
    twin: String,
}

/// What the generator knows of a piece of pattern it made: whether it can match the empty
/// string, and whether it holds a quantifier over something that can (the shape regress does
/// not end on inside a loop of two or more iterations).
#[derive(Clone, Copy, Default)]
struct Shape {
    nullable: bool,
    risky: bool,
}

impl Gen<'_> {
    fn put(&mut self, s: &str) {
        self.out.push_str(s);
        self.twin.push_str(s);
    }

    fn put_char(&mut self, c: char) {
        self.out.push(c);
        self.twin.push(c);
    }

    /// A back reference: in the twin, `(?:)` when it is inside the group it names.
    fn reference(&mut self, text: &str, inside: bool) {
        self.out.push_str(text);
        self.twin.push_str(if inside { "(?:)" } else { text });
    }

    fn disjunction(&mut self, depth: u32) -> Shape {
        let alts = if self.r.chance(25) { 2 + self.r.below(2) } else { 1 };
        let mut shape = Shape::default();
        for k in 0..alts {
            if k > 0 {
                self.put_char('|');
            }
            let terms = self.r.below(if depth == 0 { 5 } else { 4 });
            let mut alt = Shape { nullable: true, risky: false };
            for _ in 0..terms {
                let t = self.term(depth);
                alt.nullable &= t.nullable;
                alt.risky |= t.risky;
            }
            shape.nullable |= alt.nullable;
            shape.risky |= alt.risky;
        }
        shape
    }

    fn term(&mut self, depth: u32) -> Shape {
        match self.r.below(100) {
            0..=5 => {
                let a = *self.r.pick(&["^", "$", "\\b", "\\B"]);
                self.put(a);
                return Shape { nullable: true, risky: false };
            }
            6..=9 if depth < 3 => {
                let behind = self.r.chance(50);
                let open = match (behind, self.r.chance(50)) {
                    (false, false) => "(?=",
                    (false, true) => "(?!",
                    (true, false) => "(?<=",
                    (true, true) => "(?<!",
                };
                self.put(open);
                let inner = self.disjunction(depth + 1);
                self.put_char(')');
                let shape = Shape { nullable: true, risky: inner.risky };
                // Annex B: a lookahead can be quantified without u / v.
                if !behind && !self.unicode && self.r.chance(20) {
                    return self.quantifier(shape);
                }
                return shape;
            }
            _ => {}
        }
        let a = self.atom(depth);
        if self.r.chance(35) { self.quantifier(a) } else { a }
    }

    /// A quantifier on an atom of this shape, and the shape of the whole. Never a loop of two
    /// or more iterations around a risky atom: regress loops without end on those (it does not
    /// stop `(?:(?:a|)?b)+c` on "ab"; RepeatMatcher, 22.2.2.3.1, ends every such search).
    fn quantifier(&mut self, atom: Shape) -> Shape {
        let all: &[(&str, u32, u32)] = &[("*", 0, 9), ("+", 1, 9), ("?", 0, 1), ("{2}", 2, 2), ("{0,2}", 0, 2), ("{1,}", 1, 9), ("{1,3}", 1, 3), ("{0}", 0, 0)];
        let (mut q, mut min, mut max) = *self.r.pick(all);
        if atom.risky && max >= 2 {
            (q, min, max) = ("?", 0, 1);
        }
        self.put(q);
        if self.r.chance(30) {
            self.put_char('?');
        }
        Shape { nullable: atom.nullable || min == 0, risky: atom.risky || (max >= 1 && atom.nullable) }
    }

    fn atom(&mut self, depth: u32) -> Shape {
        let solid = Shape { nullable: false, risky: false };
        match self.r.below(100) {
            0..=39 => {
                let c = *self.r.pick(LITERALS);
                self.put(c);
            }
            40..=44 => self.put_char('.'),
            45..=59 => {
                // A `v` class may match the empty string (`\q{}`); count it as one that may.
                let empty = self.class();
                return Shape { nullable: empty, risky: false };
            }
            60..=72 => self.escape(),
            73..=89 if depth < 3 => {
                let capturing = match self.r.below(3) {
                    0 => {
                        self.put("(?:");
                        false
                    }
                    1 => {
                        self.groups += 1;
                        self.open.push((self.groups, None));
                        self.put_char('(');
                        true
                    }
                    _ => {
                        self.groups += 1;
                        self.names += 1;
                        self.open.push((self.groups, Some(self.names)));
                        let text = format!("(?<n{}>", self.names);
                        self.put(&text);
                        true
                    }
                };
                let inner = self.disjunction(depth + 1);
                self.put_char(')');
                if capturing {
                    self.open.pop();
                }
                return inner;
            }
            90..=99 if self.groups > 0 => {
                if self.names > 0 && self.r.chance(30) {
                    let n = 1 + self.r.below(self.names as usize) as u32;
                    let inside = self.open.iter().any(|g| g.1 == Some(n));
                    self.reference(&format!("\\k<n{n}>"), inside);
                } else {
                    // In a group of its own: a digit after it would make another number.
                    let n = 1 + self.r.below(self.groups as usize) as u32;
                    let inside = self.open.iter().any(|g| g.0 == n);
                    self.reference(&format!("(?:\\{n})"), inside);
                }
                return Shape { nullable: true, risky: false };
            }
            _ => self.put_char('a'),
        }
        solid
    }

    fn escape(&mut self) {
        // `\0` in a group of its own: a digit after it is an error with `u` / `v`.
        let mut options = vec!["\\d", "\\D", "\\w", "\\W", "\\s", "\\S", "\\n", "\\x61", "\\u0061", "(?:\\0)", "\\uD83D", "\\uDE00", "\\/", "\\."];
        if self.unicode {
            options.extend_from_slice(&["\\u{1F600}", "\\p{L}", "\\p{Lu}", "\\p{Script=Greek}", "\\p{ASCII}", "\\u{61}"]);
            // Not with `v` and `i`: see the header.
            if !(self.sets && self.ignore_case) {
                options.push("\\P{Ll}");
            }
        } else {
            options.extend_from_slice(&["\\a", "\\8", "\\cJ"]);
        }
        let e = *self.r.pick(&options);
        self.put(e);
    }

    fn class_item(&mut self) {
        match self.r.below(10) {
            0..=4 => {
                let c = *self.r.pick(&["a", "b", "c", "A", "k", "s", "_", "1", "é", "ß", "σ", "x", " "]);
                self.put(c);
            }
            5..=6 => {
                let r = *self.r.pick(&["a-c", "A-Z", "a-z", "0-9", "\\u00e0-\\u00ff", "\\u0391-\\u03c9"]);
                self.put(r);
            }
            _ => {
                let e = *self.r.pick(&["\\d", "\\w", "\\s", "\\W", "\\D", "\\n"]);
                self.put(e);
            }
        }
    }

    fn class(&mut self) -> bool {
        self.put_char('[');
        let negate = self.r.chance(30);
        if negate {
            self.put_char('^');
        }
        let mut empty = false;
        if self.sets && self.r.chance(40) {
            // A set operation (not with `i`: see the header) or a nested class.
            match self.r.below(4) {
                0 if !self.ignore_case => self.put("\\w--\\d"),
                1 if !self.ignore_case => self.put("[a-z]&&[^aeiou]"),
                2 if !self.ignore_case => self.put("\\p{L}--[a-z]"),
                _ if !negate => {
                    self.put("\\q{ab|c|}x");
                    empty = true;
                }
                _ => self.put("[ab][c]"),
            }
        } else {
            for _ in 0..1 + self.r.below(3) {
                self.class_item();
            }
        }
        self.put_char(']');
        empty
    }
}

/// One generated pattern, its twin without self references, and its flags.
fn pattern(r: &mut Rng) -> (String, String, String) {
    let mut flags = String::new();
    if r.chance(40) {
        flags.push('i');
    }
    if r.chance(20) {
        flags.push('m');
    }
    if r.chance(20) {
        flags.push('s');
    }
    let (unicode, sets) = match r.below(10) {
        0..=3 => (true, false),
        4 => (true, true),
        _ => (false, false),
    };
    if sets {
        flags.push('v');
    } else if unicode {
        flags.push('u');
    }
    let ignore_case = flags.contains('i');
    let mut g = Gen { r, unicode, sets, ignore_case, groups: 0, names: 0, open: Vec::new(), out: String::new(), twin: String::new() };
    g.disjunction(0);
    (g.out, g.twin, flags)
}

fn subject(r: &mut Rng) -> Vec<u16> {
    let n = r.below(11);
    (0..n).flat_map(|_| r.pick(SUBJECT).iter().copied()).collect()
}

/// What a pattern on a subject gives: `Err` (no regular expression), `None`, or the ranges.
type Answer = Result<Option<Vec<Option<(usize, usize)>>>, ()>;

fn ours(re: &Result<Regex, tsundere_regexp::Error>, text: Subject, s: &mut Scratch) -> Option<Answer> {
    let Ok(re) = re else { return Some(Err(())) };
    match re.exec(text, 0, false, 10_000_000, s) {
        Err(_) => None,
        Ok(false) => Some(Ok(None)),
        Ok(true) => Some(Ok(Some((0..=re.groups()).map(|i| s.group(i)).collect()))),
    }
}

fn theirs(re: &Result<regress::Regex, regress::Error>, unicode: bool, text: &[u16]) -> Answer {
    let Ok(re) = re else { return Err(()) };
    let m = if unicode { re.find_from_utf16(text, 0).next() } else { re.find_from_ucs2(text, 0).next() };
    Ok(m.map(|m| std::iter::once(Some((m.range.start, m.range.end))).chain(m.captures.iter().map(|c| c.as_ref().map(|r| (r.start, r.end)))).collect()))
}

fn json(s: &str) -> String {
    let mut o = String::from("\"");
    for u in s.encode_utf16() {
        match u {
            0x22 => o.push_str("\\\""),
            0x5c => o.push_str("\\\\"),
            0x20..=0x7e => o.push(u as u8 as char),
            _ => {
                let _ = write!(o, "\\u{u:04x}");
            }
        }
    }
    o.push('"');
    o
}

fn show(a: &Answer) -> String {
    match a {
        Err(()) => "\"Err\"".into(),
        Ok(None) => "null".into(),
        Ok(Some(g)) => format!("{:?}", g.iter().map(|x| x.map(|(a, b)| vec![a, b])).collect::<Vec<_>>()).replace("None", "null").replace("Some(", "").replace("])", "]"),
    }
}

/// Both engines' patterns: ours, and regress's from code points (units without `u` / `v`).
fn compile_both(p: &str, f: &str) -> (Result<Regex, tsundere_regexp::Error>, Result<regress::Regex, regress::Error>, bool) {
    let units: Vec<u16> = p.encode_utf16().collect();
    let flags = Flags::parse(f).unwrap();
    let unicode = flags.unicode || flags.unicode_sets;
    let code_points: Vec<u32> = if unicode { p.chars().map(|c| c as u32).collect() } else { units.iter().map(|&u| u as u32).collect() };
    (Regex::new(&units, flags), regress::Regex::from_unicode(code_points.into_iter(), f), unicode)
}

/// Whether the engines agree on this pattern and subject (a search out of steps counts as no).
fn agree(p: &str, f: &str, text: &[u16], s: &mut Scratch) -> bool {
    let (mine, other, unicode) = compile_both(p, f);
    ours(&mine, Subject::Utf16(text), s).is_some_and(|a| a == theirs(&other, unicode, text))
}

/// Why the engines disagree on a pattern (`twin`: without its self references) and a subject:
/// the kinds of the header whose feature, taken away, makes them agree, one alone or all that
/// apply together; `None` when none does.
fn explain(p: &str, twin: &str, f: &str, text: &[u16], s: &mut Scratch) -> Option<String> {
    // The case classes of U+017F, U+212A and U+1E9E: s S ſ, k K K, ß ẞ.
    let folds = |u: u16| matches!(u, 0x73 | 0x53 | 0x17f | 0x6b | 0x4b | 0x212a | 0xdf | 0x1e9e);
    let surrogate = |u: u16| (0xd800..0xe000).contains(&u);
    let mut kinds: Vec<&str> = Vec::new();
    if f.contains('i') && text.iter().any(|&u| folds(u)) {
        kinds.push("fold");
    }
    if p.contains("\\q{ab|c|}") {
        kinds.push("empty string");
    }
    if (f.contains('u') || f.contains('v')) && text.iter().any(|&u| surrogate(u)) {
        kinds.push("pair");
    }
    if twin != p {
        kinds.push("self reference");
    }
    if p.contains("\\uD83D\\u{") {
        kinds.push("lead escape");
    }
    let unicode = f.contains('u') || f.contains('v');
    if !unicode && p.contains("\\uD83D\\uDE00") {
        kinds.push("escaped pair");
    }
    let without = |chosen: &[&str]| -> (String, Vec<u16>) {
        let mut q = if chosen.contains(&"self reference") { twin.to_string() } else { p.to_string() };
        if chosen.contains(&"empty string") {
            q = q.replace("\\q{ab|c|}", "\\q{ab|c}");
        }
        if chosen.contains(&"lead escape") {
            q = q.replace("\\uD83D\\u{", "\\uD83D(?:)\\u{");
        }
        if chosen.contains(&"escaped pair") {
            q = q.replace("\\uD83D\\uDE00", "\\uD83D(?:)\\uDE00");
        }
        let gone = |u: u16| (chosen.contains(&"fold") && folds(u)) || (chosen.contains(&"pair") && surrogate(u));
        (q, text.iter().map(|&u| if gone(u) { 0x23 } else { u }).collect())
    };
    for k in &kinds {
        let (q, t) = without(&[k]);
        if agree(&q, f, &t, s) {
            return Some(k.to_string());
        }
    }
    if kinds.len() > 1 {
        let (q, t) = without(&kinds);
        if agree(&q, f, &t, s) {
            return Some(kinds.join("+"));
        }
    }
    None
}

#[test]
fn against_regress() {
    let count: usize = std::env::var("DIFF_COUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(5000);
    let seed: u64 = std::env::var("DIFF_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
    let out = std::env::var("DIFF_OUT").ok();
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut s = Scratch::new();
    let (mut pairs, mut compiled, mut matched, mut exhausted) = (0usize, 0usize, 0usize, 0usize);
    let mut lines = Vec::new();
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    let mut unexplained = Vec::new();
    while pairs < count {
        let (p, twin, f) = pattern(&mut r);
        note(&p, &f);
        let (mine, other, unicode) = compile_both(&p, &f);
        compiled += mine.is_ok() as usize;
        for _ in 0..3 {
            let text = subject(&mut r);
            pairs += 1;
            let Some(a) = ours(&mine, Subject::Utf16(&text), &mut s) else {
                exhausted += 1;
                continue;
            };
            if text.iter().all(|&u| u < 256) {
                let bytes: Vec<u8> = text.iter().map(|&u| u as u8).collect();
                let narrow = ours(&mine, Subject::Latin1(&bytes), &mut s);
                assert_eq!(narrow.as_ref(), Some(&a), "/{p}/{f} on {text:x?}: Latin-1 and UTF-16 differ");
            }
            matched += matches!(a, Ok(Some(_))) as usize;
            let b = theirs(&other, unicode, &text);
            if a == b {
                continue;
            }
            let kind = explain(&p, &twin, &f, &text, &mut s);
            let line = format!(
                "{{\"pattern\":{},\"flags\":\"{f}\",\"subject\":{:?},\"ours\":{},\"regress\":{},\"kind\":{}}}",
                json(&p),
                text,
                show(&a),
                show(&b),
                kind.as_deref().map_or("null".to_string(), json)
            );
            match kind {
                Some(k) => *kinds.entry(k).or_default() += 1,
                None => unexplained.push(line.clone()),
            }
            lines.push(line);
        }
    }
    println!("{pairs} pairs ({compiled} patterns compiled, {matched} matches, {exhausted} out of steps), {} divergences: {kinds:?}, {} unexplained", lines.len(), unexplained.len());
    if let Some(path) = out {
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    for d in unexplained.iter().take(20) {
        println!("{d}");
    }
    assert!(unexplained.is_empty(), "{} divergences unexplained", unexplained.len());
}
