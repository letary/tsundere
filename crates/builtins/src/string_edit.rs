//! The `String.prototype` methods that build a new string: `concat`, `padStart` / `padEnd`,
//! `repeat`, the `trim`s, the case mappings, `toWellFormed`, `split`, `replace` and `replaceAll`.
//! The last three hand an argument with a `[Symbol.split]` / `[Symbol.replace]` (a RegExp) to
//! that method (`string_regexp::dispatch`); what is here is their string path.

use crate::coercible;
use crate::regexp_symbols::{Captures, substitute};
use crate::string::{find, lone_surrogate, part, this_string, units};
use crate::string_regexp::{dispatch, may_dispatch, require_global};
use tsundere_core::native::{Args, Cx, Handle, StrBuf, Throw, Units, WellKnown, is_space};
use tsundere_core::number::to_integer_or_infinity;

/// V8's message for a string past the length limit (what `Cx::string_from` raises too).
const INVALID_LENGTH: &str = "Invalid string length";

/// The length limit of a string, in units.
fn max_len() -> usize {
    StrBuf::default().limit()
}

/// `n` copies of `u`, appended a piece of up to `PIECE` units at a time: the builder grows as it
/// would for a long join, and stops (`is_over`) where the limit or the memory ends, with no copy
/// of the whole result made first.
fn push_repeated(b: &mut StrBuf, u: Units, n: usize) {
    const PIECE: usize = 4096;
    let per = (PIECE / u.len().max(1)).clamp(1, n.max(1));
    let mut left = n;
    match u {
        Units::Narrow(x) => {
            let piece = x.repeat(per);
            while left > 0 && !b.is_over() {
                let k = left.min(per);
                b.push_latin1(&piece[..k * x.len()]);
                left -= k;
            }
        }
        Units::Wide(w) => {
            let piece = w.repeat(per);
            while left > 0 && !b.is_over() {
                let k = left.min(per);
                b.push_units(Units::Wide(&piece[..k * w.len()]));
                left -= k;
            }
        }
    }
}

/// `concat(...strings)`: the string followed by ToString of each argument.
pub fn concat(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.concat")?;
    if args.is_empty() {
        return Ok(s);
    }
    let mut b = StrBuf::default();
    b.push_units(units(&s));
    for a in args.iter() {
        cx.append_string(&mut b, a)?;
    }
    cx.string_from(&b)
}

// ---------------------------------------------------------------------------------------------
// padStart, padEnd, repeat

pub fn pad_start(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    pad(cx, this, args, "String.prototype.padStart", true)
}

pub fn pad_end(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    pad(cx, this, args, "String.prototype.padEnd", false)
}

/// StringPaddingBuiltinsImpl: the string grown to ToLength(maxLength) units with copies of
/// `fillString` (" " when undefined; the last copy cut short) before it or after it. Nothing is
/// added when the string is that long already, or when the filler is empty.
fn pad(cx: &mut Cx, this: &Handle, args: Args, method: &str, at_start: bool) -> Result<Handle, Throw> {
    let s = this_string(cx, this, method)?;
    let max = cx.to_length(args.get(0))?;
    let len = units(&s).len();
    if max <= len as u64 {
        return Ok(s);
    }
    let filler = if args.get(1).is_undefined() { cx.string(" ")? } else { cx.to_string(args.get(1))? };
    let f = units(&filler);
    if f.is_empty() {
        return Ok(s);
    }
    if max > max_len() as u64 {
        return Err(cx.range_error(INVALID_LENGTH));
    }
    let fill = max as usize - len;
    // Both Latin-1: the result's length is known, so it is written where it will live.
    if let (Units::Narrow(text), Units::Narrow(filler)) = (units(&s), f) {
        return cx.latin1_string(max as usize, |out| {
            let (pad, rest) = if at_start {
                out.split_at_mut(fill)
            } else {
                let (text_part, pad) = out.split_at_mut(len);
                (pad, text_part)
            };
            rest.copy_from_slice(text);
            for (o, c) in pad.iter_mut().zip(filler.iter().cycle()) {
                *o = *c;
            }
        });
    }
    let mut b = StrBuf::default();
    if !at_start {
        b.push_units(units(&s));
    }
    push_repeated(&mut b, f, fill / f.len());
    b.push_units(part(f, 0, fill % f.len()));
    if at_start {
        b.push_units(units(&s));
    }
    cx.string_from(&b)
}

/// `repeat(count)`: the string `count` times; a RangeError for a negative or infinite count
/// (V8 shows the count as ToNumber made it) and for a result past the length limit.
pub fn repeat(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.repeat")?;
    let num = cx.to_number(args.get(0))?;
    let n = to_integer_or_infinity(num);
    if n < 0.0 || n == f64::INFINITY {
        let text = cx.to_rust_string(&Handle::number(num))?;
        return Err(cx.range_error(&format!("Invalid count value: {text}")));
    }
    let u = units(&s);
    if n == 0.0 || u.is_empty() {
        return cx.string("");
    }
    if n == 1.0 {
        return Ok(s);
    }
    if u.len() as f64 * n > max_len() as f64 {
        return Err(cx.range_error(INVALID_LENGTH));
    }
    let mut b = StrBuf::default();
    push_repeated(&mut b, u, n as usize);
    cx.string_from(&b)
}

// ---------------------------------------------------------------------------------------------
// trim, trimStart, trimEnd

pub fn trim(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    trim_where(cx, this, "String.prototype.trim", true, true)
}

pub fn trim_start(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    trim_where(cx, this, "String.prototype.trimStart", true, false)
}

pub fn trim_end(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    trim_where(cx, this, "String.prototype.trimEnd", false, true)
}

/// TrimString: without the WhiteSpace and LineTerminator units at the start, the end or both.
fn trim_where(cx: &mut Cx, this: &Handle, method: &str, start: bool, end: bool) -> Result<Handle, Throw> {
    let s = this_string(cx, this, method)?;
    let u = units(&s);
    let (mut a, mut b) = (0, u.len());
    while start && a < b && is_space(u.at(a)) {
        a += 1;
    }
    while end && b > a && is_space(u.at(b - 1)) {
        b -= 1;
    }
    Ok(cx.substring(&s, a, b))
}

// ---------------------------------------------------------------------------------------------
// Case

/// `toLowerCase()`: the full Unicode mapping (`İ` becomes two units), with the final sigma
/// (`Σ` at the end of a word becomes `ς`).
pub fn to_lower_case(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.toLowerCase")?;
    map_case(cx, &s, false)
}

/// `toUpperCase()`: the full Unicode mapping of each code point (`ß` becomes `SS`).
pub fn to_upper_case(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.toUpperCase")?;
    map_case(cx, &s, true)
}

/// Unicode's default case conversion, which is Rust's for `str`, run on each well-formed stretch
/// of the string; a lone surrogate stays as it is. It is neither cased nor case-ignorable, so the
/// final-sigma context stops at it exactly as at the end of the text.
///
/// A string already in the asked case is its own result: the same string, which keeps the atom
/// it may have as a key (strings cannot be told apart by identity).
fn map_case(cx: &mut Cx, s: &Handle, upper: bool) -> Result<Handle, Throw> {
    let u = units(s);
    // ASCII: one pass to the first unit that changes or is not ASCII (that one needs the Unicode
    // mapping: `ÿ` and `µ` have wide capitals, `ß` is two letters). None: the string itself.
    let stops = |c: &u8| *c >= 0x80 || if upper { c.is_ascii_lowercase() } else { c.is_ascii_uppercase() };
    if let Units::Narrow(b) = u {
        let first = b.iter().position(stops).unwrap_or(b.len());
        if first == b.len() {
            return Ok(s.clone());
        }
        if b[first..].is_ascii() {
            return cx.latin1_string(b.len(), |out| {
                out[..first].copy_from_slice(&b[..first]);
                for (o, c) in out[first..].iter_mut().zip(&b[first..]) {
                    *o = if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
                }
            });
        }
    }
    let mut out = StrBuf::default();
    let mut run = String::new();
    let flush = |out: &mut StrBuf, run: &mut String| {
        out.push_str(&if upper { run.to_uppercase() } else { run.to_lowercase() });
        run.clear();
    };
    for c in char::decode_utf16((0..u.len()).map(|i| u.at(i))) {
        match c {
            Ok(c) => run.push(c),
            Err(lone) => {
                flush(&mut out, &mut run);
                out.push_unit(lone.unpaired_surrogate());
            }
        }
    }
    flush(&mut out, &mut run);
    if same_units(out.units(), u) {
        return Ok(s.clone());
    }
    cx.string_from(&out)
}

fn same_units(a: Units, b: Units) -> bool {
    a.len() == b.len() && (0..a.len()).all(|i| a.at(i) == b.at(i))
}

/// `toWellFormed()`: each lone surrogate replaced by U+FFFD.
pub fn to_well_formed(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype.toWellFormed")?;
    let u = units(&s);
    let mut at = lone_surrogate(u, 0);
    if at.is_none() {
        return Ok(s);
    }
    let mut b = StrBuf::default();
    let mut from = 0;
    while let Some(i) = at {
        b.push_units(part(u, from, i));
        b.push_unit(0xfffd);
        from = i + 1;
        at = lone_surrogate(u, from);
    }
    b.push_units(part(u, from, u.len()));
    cx.string_from(&b)
}

// ---------------------------------------------------------------------------------------------
// split

/// `split(separator, limit)`: `separator[Symbol.split](this, limit)` when it has one; else the
/// parts between the occurrences of ToString(separator), at most ToUint32(limit) of them; an
/// empty separator splits into code units, an undefined one gives the whole string.
pub fn split(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.split")?;
    if may_dispatch(args.get(0))
        && let Some(r) = dispatch(cx, args.get(0), WellKnown::Split, &[o.clone(), args.get(1).clone()])?
    {
        return Ok(r);
    }
    let s = cx.to_string(o)?;
    // ToUint32: the integer modulo 2^32, which ToInt32's bits are.
    let lim = if args.get(1).is_undefined() { u32::MAX } else { cx.to_int32(args.get(1))? as u32 } as usize;
    let sep = cx.to_string(args.get(0))?;
    if lim == 0 {
        return Ok(cx.array(Vec::new()));
    }
    if args.get(0).is_undefined() {
        return Ok(cx.array(vec![s]));
    }
    let (su, ru) = (units(&s), units(&sep));
    let mut parts = Vec::new();
    if ru.is_empty() {
        for i in 0..su.len().min(lim) {
            parts.push(cx.substring(&s, i, i + 1));
        }
        return Ok(cx.array(parts));
    }
    if su.is_empty() {
        return Ok(cx.array(vec![s.clone()]));
    }
    let mut i = 0;
    let mut j = find(su, ru, 0);
    while let Some(p) = j {
        parts.push(cx.substring(&s, i, p));
        if parts.len() == lim {
            return Ok(cx.array(parts));
        }
        i = p + ru.len();
        j = find(su, ru, i);
    }
    parts.push(cx.substring(&s, i, su.len()));
    Ok(cx.array(parts))
}

// ---------------------------------------------------------------------------------------------
// replace, replaceAll

/// The replacement of one match: a function's result (called with the match, its position and
/// the string; ToString of what it returns), or the template with its `$` patterns substituted.
struct Replacer<'a> {
    f: &'a Handle,
    template: Option<Handle>,
    /// The template has a `$`: it is substituted, not copied.
    patterns: bool,
}

impl<'a> Replacer<'a> {
    /// IsCallable(replaceValue), else ToString(replaceValue): converted once, before the search.
    fn new(cx: &mut Cx, f: &'a Handle) -> Result<Replacer<'a>, Throw> {
        let template = if f.is_callable() { None } else { Some(cx.to_string(f)?) };
        let patterns = template.as_ref().is_some_and(|t| {
            let u = units(t);
            (0..u.len()).any(|i| u.at(i) == b'$' as u16)
        });
        Ok(Replacer { f, template, patterns })
    }

    #[inline(always)]
    fn push(&self, cx: &mut Cx, b: &mut StrBuf, s: &Handle, matched: &Handle, pos: usize) -> Result<(), Throw> {
        match &self.template {
            None => {
                let r = cx.call(self.f, &Handle::undefined(), &[matched.clone(), Handle::integer(pos as i64), s.clone()])?;
                cx.append_string(b, &r)
            }
            // GetSubstitution with no captures: `$1` and `$<` are themselves.
            Some(t) if self.patterns => substitute(cx, b, units(s), units(matched), pos, &Captures::None, t),
            Some(t) => {
                b.push_units(units(t));
                Ok(())
            }
        }
    }
}

/// `replace(searchValue, replaceValue)`: `searchValue[Symbol.replace](this, replaceValue)` when
/// it has one; else the first occurrence of ToString(searchValue) replaced.
pub fn replace(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.replace")?;
    if may_dispatch(args.get(0))
        && let Some(r) = dispatch(cx, args.get(0), WellKnown::Replace, &[o.clone(), args.get(1).clone()])?
    {
        return Ok(r);
    }
    let s = cx.to_string(o)?;
    let search = cx.to_string(args.get(0))?;
    let replacer = Replacer::new(cx, args.get(1))?;
    let (su, nu) = (units(&s), units(&search));
    let Some(pos) = find(su, nu, 0) else { return Ok(s) };
    let mut b = StrBuf::default();
    b.push_units(part(su, 0, pos));
    replacer.push(cx, &mut b, &s, &search, pos)?;
    b.push_units(part(su, pos + nu.len(), su.len()));
    cx.string_from(&b)
}

/// `replaceAll(searchValue, replaceValue)`: `searchValue[Symbol.replace](this, replaceValue)`
/// when it has one (a RegExp must have `g`); else every occurrence replaced, found before any
/// replacement is made (an empty pattern occurs between every two units and at both ends).
pub fn replace_all(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.replaceAll")?;
    if may_dispatch(args.get(0)) {
        require_global(cx, args.get(0), "String.prototype.replaceAll")?;
        if let Some(r) = dispatch(cx, args.get(0), WellKnown::Replace, &[o.clone(), args.get(1).clone()])? {
            return Ok(r);
        }
    }
    let s = cx.to_string(o)?;
    let search = cx.to_string(args.get(0))?;
    let replacer = Replacer::new(cx, args.get(1))?;
    let (su, nu) = (units(&s), units(&search));
    let advance = nu.len().max(1);
    let mut positions = Vec::new();
    let mut at = find(su, nu, 0);
    while let Some(p) = at {
        positions.push(p);
        at = find(su, nu, p + advance);
    }
    if positions.is_empty() {
        return Ok(s);
    }
    let mut b = StrBuf::default();
    let mut end = 0;
    for p in positions {
        b.push_units(part(su, end, p));
        replacer.push(cx, &mut b, &s, &search, p)?;
        end = p + nu.len();
    }
    b.push_units(part(su, end, su.len()));
    cx.string_from(&b)
}
