//! What the matcher asks of Unicode, read from the generated tables (`tables.rs`, made by
//! `gen/tables.ts` from the Unicode Character Database): the sets the property escapes name,
//! the identifier characters of a group name, and case: simple case folding and the classes of
//! characters Canonicalize (ECMA-262 22.2.2.7.3) makes equal.
//!
//! Case is never computed per match: a class or a character with `i` becomes, when the pattern
//! is compiled, the set of every character that Canonicalize makes equal to one of its own
//! (`close_over_case`), and only a back reference with `i` compares characters while matching
//! (`same_case_class`). Those classes are cycles in the tables (each character maps to the next
//! of its class), so walking one from any member gives the whole class.

use crate::charset::{CharSet, MAX_CODE_POINT};
use crate::tables;
use std::sync::OnceLock;

/// The set a byte string of the tables encodes: per range, the gap from the end of the one
/// before and the length less one, as LEB128 numbers.
pub(crate) fn decode(bytes: &[u8]) -> CharSet {
    let mut s = CharSet::new();
    let mut at = 0;
    let mut next = 0u32;
    while at < bytes.len() {
        let a = next + leb(bytes, &mut at);
        let b = a + leb(bytes, &mut at);
        s.add(a, b);
        next = b + 1;
    }
    s
}

fn leb(bytes: &[u8], at: &mut usize) -> u32 {
    let mut n = 0u32;
    let mut shift = 0;
    loop {
        let b = bytes[*at];
        *at += 1;
        n |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            return n;
        }
        shift += 7;
    }
}

/// A table of runs `(first, last, delta, kind)` (see the generator): what it maps `c` to, if
/// anything.
fn run_lookup(table: &[(u32, u32, i32, u8)], c: u32) -> Option<u32> {
    let i = table.partition_point(|r| r.1 < c);
    let &(a, b, d, kind) = table.get(i)?;
    if c < a || c > b {
        return None;
    }
    let odd = (c - a) % 2 == 1;
    match kind {
        0 => Some(c.wrapping_add_signed(d)),
        1 => (!odd).then(|| c.wrapping_add_signed(d)),
        _ => Some(if odd { c - 1 } else { c + 1 }),
    }
}

/// Every character a table of runs maps, with what it maps it to, for the characters of `set`.
fn run_each(table: &[(u32, u32, i32, u8)], set: &CharSet, mut f: impl FnMut(u32, u32)) {
    let ranges = set.ranges();
    for &(a, b, d, kind) in table {
        let mut i = ranges.partition_point(|r| r.1 < a);
        while i < ranges.len() && ranges[i].0 <= b {
            let (lo, hi) = (a.max(ranges[i].0), b.min(ranges[i].1));
            for c in lo..=hi {
                let odd = (c - a) % 2 == 1;
                match kind {
                    0 => f(c, c.wrapping_add_signed(d)),
                    1 if !odd => f(c, c.wrapping_add_signed(d)),
                    1 => {}
                    _ => f(c, if odd { c - 1 } else { c + 1 }),
                }
            }
            i += 1;
        }
    }
}

/// scf: the simple case folding of `c` (CaseFolding.txt's C and S mappings).
pub(crate) fn fold(c: u32) -> u32 {
    run_lookup(tables::FOLD, c).unwrap_or(c)
}

fn orbits(unicode: bool) -> &'static [(u32, u32, i32, u8)] {
    if unicode { tables::ORBIT_UNICODE } else { tables::ORBIT_UCS2 }
}

/// The next character of `c`'s case class (`c` itself when it is alone in it): with `unicode`,
/// the class of characters with the same simple case folding; without, of the same
/// Canonicalize (toUppercase with its exceptions).
pub(crate) fn next_in_case_class(c: u32, unicode: bool) -> u32 {
    run_lookup(orbits(unicode), c).unwrap_or(c)
}

/// Whether Canonicalize makes `a` and `b` equal.
pub(crate) fn same_case_class(a: u32, b: u32, unicode: bool) -> bool {
    if a == b {
        return true;
    }
    if a < 0x80 && b < 0x80 {
        // ASCII letters pair with each other only (U+017F and U+212A are not ASCII).
        return (a | 0x20) == (b | 0x20) && (a | 0x20).wrapping_sub(b'a' as u32) < 26;
    }
    let mut n = next_in_case_class(a, unicode);
    while n != a {
        if n == b {
            return true;
        }
        n = next_in_case_class(n, unicode);
    }
    false
}

/// The characters of `c`'s case class, `c` first.
pub(crate) fn case_class(c: u32, unicode: bool) -> Vec<u32> {
    let mut v = vec![c];
    let mut n = next_in_case_class(c, unicode);
    while n != c {
        v.push(n);
        n = next_in_case_class(n, unicode);
    }
    v
}

/// The set with every character Canonicalize makes equal to one of its own: what a class
/// matches with `i` (a character matches when one of the class canonicalizes as it does).
pub(crate) fn close_over_case(set: &CharSet, unicode: bool) -> CharSet {
    let mut more = Vec::new();
    let table = orbits(unicode);
    run_each(table, set, |c, _| {
        let mut n = next_in_case_class(c, unicode);
        while n != c {
            more.push((n, n));
            n = next_in_case_class(n, unicode);
        }
    });
    if more.is_empty() {
        return set.clone();
    }
    more.extend_from_slice(set.ranges());
    CharSet::from_ranges(more)
}

/// MaybeSimpleCaseFolding of a set of single characters: each replaced by its simple case
/// folding (`v` with `i`).
pub(crate) fn fold_set(set: &CharSet) -> CharSet {
    let mut gone = Vec::new();
    let mut folded = Vec::new();
    run_each(tables::FOLD, set, |c, f| {
        gone.push((c, c));
        folded.push((f, f));
    });
    if gone.is_empty() {
        return set.clone();
    }
    let mut out = set.subtract(&CharSet::from_ranges(gone));
    out.add_set(&CharSet::from_ranges(folded));
    out
}

/// The characters simple case folding leaves alone: AllCharacters of `v` with `i`, what a
/// complement is taken in.
pub(crate) fn unfolded() -> &'static CharSet {
    static SET: OnceLock<CharSet> = OnceLock::new();
    SET.get_or_init(|| {
        let mut changed = Vec::new();
        run_each(tables::FOLD, &CharSet::range(0, MAX_CODE_POINT), |c, _| changed.push((c, c)));
        CharSet::range(0, MAX_CODE_POINT).subtract(&CharSet::from_ranges(changed))
    })
}

fn find<'a, T>(table: &'a [(&'static str, T)], name: &str) -> Option<&'a T> {
    table.binary_search_by(|e| e.0.cmp(name)).ok().map(|i| &table[i].1)
}

fn binary(name: &str) -> Option<CharSet> {
    let canonical = find(tables::BINARY_NAMES, name)?;
    find(tables::BINARY, canonical).map(|b| decode(b))
}

fn general_category(value: &str) -> Option<CharSet> {
    let short = find(tables::GENERAL_CATEGORY_NAMES, value)?;
    find(tables::GENERAL_CATEGORY, short).map(|b| decode(b))
}

fn script(value: &str, extensions: bool) -> Option<CharSet> {
    let short = *find(tables::SCRIPT_NAMES, value)?;
    let i = tables::SCRIPTS.binary_search_by(|e| e.0.cmp(short)).ok()?;
    let (_, sc, scx) = tables::SCRIPTS[i];
    Some(decode(if extensions { scx } else { sc }))
}

/// What a property escape names: a set of characters, or (a property of strings, `v` only) a
/// set of characters and the sequences of two or more.
pub(crate) enum Property {
    Chars(CharSet),
    Strings(CharSet, Vec<Vec<u32>>),
}

/// The property `\p{name}` (`value` none) or `\p{name=value}` names, by the names and aliases
/// ECMA-262 lists (exactly, no loose matching); the properties of strings when `strings`.
pub(crate) fn property(name: &str, value: Option<&str>, strings: bool) -> Option<Property> {
    match value {
        Some(v) => match name {
            "General_Category" | "gc" => general_category(v).map(Property::Chars),
            "Script" | "sc" => script(v, false).map(Property::Chars),
            "Script_Extensions" | "scx" => script(v, true).map(Property::Chars),
            _ => None,
        },
        None => {
            if let Some(s) = general_category(name).or_else(|| binary(name)) {
                return Some(Property::Chars(s));
            }
            if !strings {
                return None;
            }
            if name == "RGI_Emoji" {
                let mut set = CharSet::new();
                let mut seqs = Vec::new();
                for &(_, singles, sequences) in tables::STRING_PROPERTIES {
                    set.add_set(&decode(singles));
                    decode_sequences(sequences, &mut seqs);
                }
                return Some(Property::Strings(set, seqs));
            }
            let (_, singles, sequences) = *tables::STRING_PROPERTIES.iter().find(|e| e.0 == name)?;
            let mut seqs = Vec::new();
            decode_sequences(sequences, &mut seqs);
            Some(Property::Strings(decode(singles), seqs))
        }
    }
}

/// The sequences of a property of strings: each as the length it shares with the one before,
/// the length of the rest and the rest.
fn decode_sequences(bytes: &[u8], into: &mut Vec<Vec<u32>>) {
    let mut at = 0;
    let mut prev: Vec<u32> = Vec::new();
    while at < bytes.len() {
        let shared = leb(bytes, &mut at) as usize;
        let rest = leb(bytes, &mut at) as usize;
        let mut s = prev[..shared].to_vec();
        for _ in 0..rest {
            s.push(leb(bytes, &mut at));
        }
        into.push(s.clone());
        prev = s;
    }
}

fn id_set(name: &'static str, cell: &'static OnceLock<CharSet>) -> &'static CharSet {
    cell.get_or_init(|| binary(name).expect("the identifier properties are in the tables"))
}

/// Whether `c` can start a group name (RegExpIdentifierStart): ID_Start, `$`, `_`.
pub(crate) fn is_id_start(c: u32) -> bool {
    static SET: OnceLock<CharSet> = OnceLock::new();
    c == '$' as u32 || c == '_' as u32 || id_set("ID_Start", &SET).contains(c)
}

/// Whether `c` can continue a group name (RegExpIdentifierPart): ID_Continue, `$`, ZWNJ, ZWJ.
pub(crate) fn is_id_continue(c: u32) -> bool {
    static SET: OnceLock<CharSet> = OnceLock::new();
    c == '$' as u32 || c == 0x200c || c == 0x200d || id_set("ID_Continue", &SET).contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding() {
        assert_eq!(fold('A' as u32), 'a' as u32);
        assert_eq!(fold(0x17f), 's' as u32);
        assert_eq!(fold(0x212a), 'k' as u32);
        assert_eq!(fold(0x1e9e), 0xdf);
        assert_eq!(fold('a' as u32), 'a' as u32);
        assert_eq!(fold(0x10400), 0x10428);
    }

    #[test]
    fn classes() {
        // With u: s, S and U+017F fold alike; k, K and U+212A.
        assert!(same_case_class('s' as u32, 0x17f, true));
        assert!(same_case_class('K' as u32, 0x212a, true));
        // Without: toUppercase never takes a non-ASCII character to an ASCII one.
        assert!(!same_case_class('s' as u32, 0x17f, false));
        assert!(!same_case_class('k' as u32, 0x212a, false));
        assert!(same_case_class('k' as u32, 'K' as u32, false));
        // U+00DF uppercases to "SS" (two characters): alone without u; U+1E9E folds to it.
        assert_eq!(case_class(0xdf, false), vec![0xdf]);
        assert!(same_case_class(0xdf, 0x1e9e, true));
        // Greek sigma: three forms, one class either way.
        assert!(same_case_class(0x3c2, 0x3a3, false) && same_case_class(0x3c3, 0x3c2, true));
        let ab = close_over_case(&CharSet::range('a' as u32, 'b' as u32), false);
        assert_eq!(ab.ranges(), &[(0x41, 0x42), (0x61, 0x62)]);
    }

    #[test]
    fn properties() {
        let Some(Property::Chars(lu)) = property("Lu", None, false) else { panic!() };
        assert!(lu.contains('A' as u32) && !lu.contains('a' as u32));
        let Some(Property::Chars(greek)) = property("Script", Some("Greek"), false) else { panic!() };
        assert!(greek.contains(0x3b1));
        assert!(property("Script", Some("greek"), false).is_none());
        assert!(property("RGI_Emoji", None, false).is_none());
        let Some(Property::Strings(_, seqs)) = property("RGI_Emoji_Flag_Sequence", None, true) else { panic!() };
        assert!(seqs.contains(&vec![0x1f1fa, 0x1f1f8]));
        assert!(is_id_start('a' as u32) && !is_id_start('1' as u32) && is_id_continue('1' as u32));
    }
}
