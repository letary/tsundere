//! `String`: the constructor (`String(x)` is ToString; `new String(x)` would make a wrapper
//! object, which the VM does not have: it ends the program), `String.fromCharCode` and
//! `String.fromCodePoint`, and `String.prototype`. The methods that read a string (access,
//! search, comparison) are here; the ones that build a new string from it are in
//! `string_edit.rs`.
//!
//! Each method starts with ToString(RequireObjectCoercible(this)), so it works on anything it is
//! called on, as in JS; a string `this` converts to itself. Positions are UTF-16 code units: an
//! astral character is two, and a method may split a pair.

use crate::string_edit::*;
use crate::{coercible, relative_index};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, StrBuf, Table, Throw, Units};
use tsundere_core::number::to_integer_or_infinity;

pub static STRING: Class = Class {
    name: "String",
    constructor: string,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::StringPrototype),
};

pub const PROTOTYPE: Table = Table {
    methods: &[
        ("at", at, 1),
        ("charAt", char_at, 1),
        ("charCodeAt", char_code_at, 1),
        ("codePointAt", code_point_at, 1),
        ("concat", concat, 1),
        ("endsWith", ends_with, 1),
        ("includes", includes, 1),
        ("indexOf", index_of, 1),
        ("isWellFormed", is_well_formed, 0),
        ("lastIndexOf", last_index_of, 1),
        ("localeCompare", locale_compare, 1),
        ("match", crate::string_regexp::match_, 1),
        ("matchAll", crate::string_regexp::match_all, 1),
        ("normalize", crate::string_normalize::normalize, 0),
        ("padEnd", pad_end, 1),
        ("padStart", pad_start, 1),
        ("repeat", repeat, 1),
        ("replace", replace, 2),
        ("replaceAll", replace_all, 2),
        ("search", crate::string_regexp::search, 1),
        ("slice", slice, 2),
        ("split", split, 2),
        ("startsWith", starts_with, 1),
        ("substr", substr, 2),
        ("substring", substring, 2),
        // No locale data: the locale forms are the plain ones (as with no `Intl`).
        ("toLocaleLowerCase", to_lower_case, 0),
        ("toLocaleUpperCase", to_upper_case, 0),
        ("toLowerCase", to_lower_case, 0),
        ("toString", to_string, 0),
        ("toUpperCase", to_upper_case, 0),
        ("toWellFormed", to_well_formed, 0),
        ("trim", trim, 0),
        ("trimEnd", trim_end, 0),
        ("trimStart", trim_start, 0),
        ("valueOf", value_of, 0),
        ("@@iterator", crate::iterator::string_iterator, 0),
    ],
    numbers: &[("length", 0.0)],
    ..Table::EMPTY
};

const STATICS: Table =
    Table { methods: &[("fromCharCode", from_char_code, 1), ("fromCodePoint", from_code_point, 1), ("raw", raw, 1)], ..Table::EMPTY };

// ---------------------------------------------------------------------------------------------
// Helpers shared with string_edit.rs

/// ToString(RequireObjectCoercible(this)).
pub(crate) fn this_string(cx: &mut Cx, this: &Handle, method: &str) -> Result<Handle, Throw> {
    let this = coercible(cx, this, method)?;
    cx.to_string(this)
}

/// The units of a value `to_string` made.
pub(crate) fn units(s: &Handle) -> Units<'_> {
    s.as_units().expect("ToString makes a string")
}

/// Units `from..to` of `u`.
pub(crate) fn part(u: Units<'_>, from: usize, to: usize) -> Units<'_> {
    match u {
        Units::Narrow(b) => Units::Narrow(&b[from..to]),
        Units::Wide(w) => Units::Wide(&w[from..to]),
    }
}

/// StringIndexOf: the first index at or after `from` where `needle` occurs in `hay`. The empty
/// string occurs at `from` itself while that is inside the string or at its end.
pub(crate) fn find(hay: Units, needle: Units, from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    let last = hay.len().checked_sub(needle.len())?;
    if from > last {
        return None;
    }
    match (hay, needle) {
        (Units::Narrow(h), Units::Narrow(n)) => find_bytes(&h[from..], n).map(|i| from + i),
        _ => (from..=last).find(|&i| (0..needle.len()).all(|j| hay.at(i + j) == needle.at(j))),
    }
}

/// The first index where `n` (not empty) occurs in `h`: a scan for its first byte (`memchr`),
/// then the rest compared in place.
fn find_bytes(h: &[u8], n: &[u8]) -> Option<usize> {
    let (first, rest) = (n[0], &n[1..]);
    let last = h.len().checked_sub(n.len())?;
    let mut i = 0;
    while i <= last {
        i += memchr(first, &h[i..=last])?;
        if h[i + 1..].iter().zip(rest).all(|(a, b)| a == b) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The first index of `c` in `h`, eight bytes at a time: a byte of `w ^ c * 0x01..01` is zero
/// where `c` is, and the lowest flagged byte of the zero-byte test is always a true one.
fn memchr(c: u8, h: &[u8]) -> Option<usize> {
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    let pattern = LO * c as u64;
    let mut words = h.chunks_exact(8);
    let mut at = 0;
    for w in &mut words {
        let x = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]) ^ pattern;
        let zero = x.wrapping_sub(LO) & !x & HI;
        if zero != 0 {
            return Some(at + (zero.trailing_zeros() / 8) as usize);
        }
        at += 8;
    }
    words.remainder().iter().position(|&b| b == c).map(|i| at + i)
}

/// Whether units `at..at + needle.len()` of `hay` are `needle` (inside `hay`).
fn matches_at(hay: Units, needle: Units, at: usize) -> bool {
    match (hay, needle) {
        (Units::Narrow(h), Units::Narrow(n)) => h[at..at + n.len()] == *n,
        _ => (0..needle.len()).all(|j| hay.at(at + j) == needle.at(j)),
    }
}

/// The last index at or before `start` where `needle` occurs in `hay` (`start + needle.len()`
/// inside `hay`): for Latin-1, each position tested on its first unit before the rest.
fn rfind(hay: Units, needle: Units, start: usize) -> Option<usize> {
    match (hay, needle) {
        (Units::Narrow(h), Units::Narrow(n)) if !n.is_empty() => {
            let (first, rest) = (n[0], &n[1..]);
            (0..=start).rev().find(|&i| h[i] == first && h[i + 1..].iter().zip(rest).all(|(a, b)| a == b))
        }
        _ => (0..=start).rev().find(|&i| matches_at(hay, needle, i)),
    }
}

const fn is_lead(c: u16) -> bool {
    matches!(c, 0xd800..=0xdbff)
}

const fn is_trail(c: u16) -> bool {
    matches!(c, 0xdc00..=0xdfff)
}

/// The end of the lone surrogate at or after `from`, if there is one: its index.
pub(crate) fn lone_surrogate(u: Units, from: usize) -> Option<usize> {
    let mut i = from;
    while i < u.len() {
        let c = u.at(i);
        if is_lead(c) && i + 1 < u.len() && is_trail(u.at(i + 1)) {
            i += 2;
        } else if is_lead(c) || is_trail(c) {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The constructor and its functions

/// `String(value)`: ToString of the argument, "" without one; a symbol's `Symbol(description)`.
pub fn string(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(0);
    // A symbol is the one value `String(x)` converts where ToString would throw.
    if v.is_symbol() && !cx.is_construct() {
        return Ok(cx.symbol_string(v));
    }
    let s = if args.is_empty() { cx.string("")? } else { cx.to_string(v)? };
    if cx.is_construct() {
        return Ok(crate::wrapper::new_string(cx, s));
    }
    Ok(s)
}

/// `String.fromCharCode(...codeUnits)`: a unit for each argument, ToUint16 of its ToNumber.
pub fn from_char_code(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut b = StrBuf::default();
    for a in args.iter() {
        // ToUint16: the low 16 bits of the integer modulo 2^32, which ToInt32 keeps.
        b.push_unit(cx.to_int32(a)? as u16);
    }
    cx.string_from(&b)
}

/// `String.raw(template, ...substitutions)`: the raw strings of a template (`template.raw`, an
/// array-like) with the substitutions between them: the tag that undoes a template's escapes.
pub fn raw(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cooked = crate::to_object(cx, args.get(0))?;
    let raw = cx.get(cooked, "raw")?;
    let raw = crate::to_object(cx, &raw)?;
    let len = cx.length_of_array_like(raw)?;
    let mut b = StrBuf::default();
    for i in 0..len {
        let part = cx.get_index(raw, i)?;
        cx.append_string(&mut b, &part)?;
        if i + 1 < len && (i as usize) + 1 < args.len() {
            cx.append_string(&mut b, args.get(i as usize + 1))?;
        }
    }
    cx.string_from(&b)
}

/// `String.fromCodePoint(...codePoints)`: the code point of each argument (one unit, or a
/// surrogate pair past U+FFFF); a RangeError for anything but an integer up to U+10FFFF.
pub fn from_code_point(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut b = StrBuf::default();
    for a in args.iter() {
        let cp = cx.to_number(a)?;
        if !(cp.trunc() == cp && (0.0..=1114111.0).contains(&cp)) {
            let text = cx.to_rust_string(&Handle::number(cp))?;
            return Err(cx.range_error(&format!("Invalid code point {text}")));
        }
        let cp = cp as u32;
        if cp < 0x10000 {
            b.push_unit(cp as u16);
        } else {
            b.push_unit((0xd800 + ((cp - 0x10000) >> 10)) as u16);
            b.push_unit((0xdc00 + ((cp - 0x10000) & 0x3ff)) as u16);
        }
    }
    cx.string_from(&b)
}

// ---------------------------------------------------------------------------------------------
// Access by position

/// `charAt(pos)`: the unit at `pos` as a string, "" outside the string.
pub fn char_at(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.charAt")?;
    let pos = cx.to_integer_or_infinity(args.get(0))?;
    let len = units(&s).len();
    if pos < 0.0 || pos >= len as f64 {
        return cx.string("");
    }
    Ok(cx.substring(&s, pos as usize, pos as usize + 1))
}

/// `charCodeAt(pos)`: the code unit at `pos`, NaN outside the string.
pub fn char_code_at(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.charCodeAt")?;
    let pos = cx.to_integer_or_infinity(args.get(0))?;
    let u = units(&s);
    if pos < 0.0 || pos >= u.len() as f64 {
        return Ok(Handle::number(f64::NAN));
    }
    Ok(Handle::int(u.at(pos as usize) as i32))
}

/// `at(index)`: the unit at `index`, from the end when negative, as a string; undefined
/// outside the string.
pub fn at(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.at")?;
    let len = units(&s).len() as f64;
    let rel = cx.to_integer_or_infinity(args.get(0))?;
    let k = if rel >= 0.0 { rel } else { len + rel };
    if k < 0.0 || k >= len {
        return Ok(Handle::undefined());
    }
    Ok(cx.substring(&s, k as usize, k as usize + 1))
}

/// `codePointAt(pos)`: the code point that starts at `pos` (a lone surrogate is its own),
/// undefined outside the string.
pub fn code_point_at(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.codePointAt")?;
    let pos = cx.to_integer_or_infinity(args.get(0))?;
    let u = units(&s);
    if pos < 0.0 || pos >= u.len() as f64 {
        return Ok(Handle::undefined());
    }
    let i = pos as usize;
    let first = u.at(i);
    if is_lead(first) && i + 1 < u.len() && is_trail(u.at(i + 1)) {
        let cp = 0x10000 + ((first as i32 - 0xd800) << 10) + (u.at(i + 1) as i32 - 0xdc00);
        return Ok(Handle::int(cp));
    }
    Ok(Handle::int(first as i32))
}

// ---------------------------------------------------------------------------------------------
// Search

/// `indexOf(searchString, position)`: the first index at or after `position` (clamped to the
/// string) where `searchString` occurs, or -1. The empty string occurs at `position` itself.
pub fn index_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.indexOf")?;
    let search = cx.to_string(args.get(0))?;
    let pos = cx.to_integer_or_infinity(args.get(1))?;
    let (hay, needle) = (units(&s), units(&search));
    let start = pos.clamp(0.0, hay.len() as f64) as usize;
    Ok(Handle::integer(find(hay, needle, start).map_or(-1, |i| i as i64)))
}

/// `lastIndexOf(searchString, position)`: the last index at or before `position` (NaN or absent:
/// the end) where `searchString` occurs, or -1.
pub fn last_index_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.lastIndexOf")?;
    let search = cx.to_string(args.get(0))?;
    let num = cx.to_number(args.get(1))?;
    let pos = if num.is_nan() { f64::INFINITY } else { to_integer_or_infinity(num) };
    let (hay, needle) = (units(&s), units(&search));
    let Some(last) = hay.len().checked_sub(needle.len()) else { return Ok(Handle::int(-1)) };
    let start = pos.clamp(0.0, last as f64) as usize;
    Ok(Handle::integer(rfind(hay, needle, start).map_or(-1, |i| i as i64)))
}

/// `includes(searchString, position)`: whether `searchString` occurs at or after `position`.
pub fn includes(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.includes")?;
    crate::string_regexp::reject_regexp(cx, args.get(0), "String.prototype.includes")?;
    let search = cx.to_string(args.get(0))?;
    let pos = cx.to_integer_or_infinity(args.get(1))?;
    let (hay, needle) = (units(&s), units(&search));
    let start = pos.clamp(0.0, hay.len() as f64) as usize;
    Ok(Handle::bool(find(hay, needle, start).is_some()))
}

/// `startsWith(searchString, position)`: whether `searchString` occurs at `position` (clamped).
pub fn starts_with(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.startsWith")?;
    crate::string_regexp::reject_regexp(cx, args.get(0), "String.prototype.startsWith")?;
    let search = cx.to_string(args.get(0))?;
    let pos = cx.to_integer_or_infinity(args.get(1))?;
    let (hay, needle) = (units(&s), units(&search));
    let start = pos.clamp(0.0, hay.len() as f64) as usize;
    Ok(Handle::bool(start + needle.len() <= hay.len() && matches_at(hay, needle, start)))
}

/// `endsWith(searchString, endPosition)`: whether `searchString` ends at `endPosition`
/// (clamped; absent: the end).
pub fn ends_with(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.endsWith")?;
    crate::string_regexp::reject_regexp(cx, args.get(0), "String.prototype.endsWith")?;
    let search = cx.to_string(args.get(0))?;
    let len = units(&s).len() as f64;
    let pos = if args.get(1).is_undefined() { len } else { cx.to_integer_or_infinity(args.get(1))? };
    let (hay, needle) = (units(&s), units(&search));
    let end = pos.clamp(0.0, len) as usize;
    Ok(Handle::bool(end >= needle.len() && matches_at(hay, needle, end - needle.len())))
}

// ---------------------------------------------------------------------------------------------
// Parts

/// `slice(start, end)`: the units from `start` to `end`, each relative to the end when negative;
/// an undefined `end` is the length; empty when `start` is not before `end`.
pub fn slice(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.slice")?;
    let len = units(&s).len() as u64;
    let from = relative_index(cx, args.get(0), len)?;
    let to = if args.get(1).is_undefined() { len } else { relative_index(cx, args.get(1), len)? };
    Ok(cx.substring(&s, from as usize, to.max(from) as usize))
}

/// `substring(start, end)`: the units between the two positions, each clamped to the string (a
/// negative one is 0), in either order; an undefined `end` is the length.
pub fn substring(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.substring")?;
    let len = units(&s).len() as f64;
    let start = cx.to_integer_or_infinity(args.get(0))?;
    let end = if args.get(1).is_undefined() { len } else { cx.to_integer_or_infinity(args.get(1))? };
    let (a, b) = (start.clamp(0.0, len) as usize, end.clamp(0.0, len) as usize);
    Ok(cx.substring(&s, a.min(b), a.max(b)))
}

/// `substr(start, length)` (Annex B): `length` units from `start`, which counts from the end
/// when negative.
pub fn substr(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.substr")?;
    let size = units(&s).len() as f64;
    let start = cx.to_integer_or_infinity(args.get(0))?;
    let start = if start < 0.0 { (size + start).max(0.0) } else { start.min(size) };
    let length = if args.get(1).is_undefined() { size } else { cx.to_integer_or_infinity(args.get(1))? };
    let end = (start + length.clamp(0.0, size)).min(size);
    if start >= end {
        return cx.string("");
    }
    Ok(cx.substring(&s, start as usize, end as usize))
}

// ---------------------------------------------------------------------------------------------
// Comparison and the value

/// `localeCompare(that)`: -1, 0 or 1 by code unit order. JS leaves the order to the locale
/// (node uses ICU's collation, where "a" < "B"); with no locale data this engine compares units,
/// which agrees with a collation only on strings of the same case and script (README).
pub fn locale_compare(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.localeCompare")?;
    let that = cx.to_string(args.get(0))?;
    let (a, b) = (units(&s), units(&that));
    let order = (0..a.len().min(b.len())).map(|i| a.at(i).cmp(&b.at(i))).find(|o| o.is_ne()).unwrap_or(a.len().cmp(&b.len()));
    Ok(Handle::int(order as i32))
}

/// thisStringValue(this), with V8's message for `method`. `String.prototype` is itself a String
/// wrapper of "" in JS: the one wrapper the VM has, so it answers "" (its `length` is 0, a
/// property of its table).
fn this_string_value(cx: &mut Cx, this: &Handle, method: &str) -> Result<Handle, Throw> {
    if this.is_string() {
        return Ok(this.clone());
    }
    if this.strict_equals(&cx.class_prototype(&STRING)) {
        return cx.string("");
    }
    if let Some(s) = crate::wrapper::unbox(cx, this).filter(|p| p.is_string()) {
        return Ok(s);
    }
    Err(cx.type_error(&format!("{method} requires that 'this' be a String")))
}

/// `toString()`: the string.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    this_string_value(cx, this, "String.prototype.toString")
}

/// `valueOf()`: the string.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    this_string_value(cx, this, "String.prototype.valueOf")
}

/// `isWellFormed()`: whether the string has no lone surrogate.
pub fn is_well_formed(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.isWellFormed")?;
    Ok(Handle::bool(lone_surrogate(units(&s), 0).is_none()))
}
