//! `RegExp.prototype`'s symbol methods, which the string methods hand a RegExp argument to:
//! `[Symbol.match]`, `[Symbol.matchAll]` (and the iterator it returns), `[Symbol.replace]` (and
//! GetSubstitution, which `String.prototype.replace` uses too), `[Symbol.search]`,
//! `[Symbol.split]`.
//!
//! Each follows the spec's steps on any object: `flags`, `lastIndex` and `exec` are read and
//! written as properties (`regexp::regexp_exec`). Where the realm's `exec` does the matching, a
//! match is positions in the string (`Exec::Builtin`), never an array: `replace` with a template
//! copies the parts straight from the string, `split` searches with the RegExp's own program
//! instead of making the sticky splitter the spec makes (a search from `q` finds the first
//! position at or after it where the sticky splitter would match, so the parts are the same).
//!
//! The matchAll iterator is a plain object of %RegExpStringIteratorPrototype% with its state in
//! hidden properties under internal names, as the array iterator keeps its (`iterator.rs`).

use crate::message_text;
use crate::regexp::{Exec, Flags, REGEXP, advance, groups_object, incompatible, regexp_exec, regexp_exec_value};
use crate::regexp_engine::Match;
use crate::string::{part, units};
use tsundere_core::native::{Args, Cx, Handle, Intrinsic, Name, StrBuf, Table, Throw, Units};

// ---------------------------------------------------------------------------------------------
// Shared steps

/// ToString(Get(rx, "flags")).
fn flags_text(cx: &mut Cx, rx: &Handle) -> Result<Handle, Throw> {
    let f = cx.get(rx, "flags")?;
    cx.to_string(&f)
}

/// Whether a flags string has the letter `c`.
fn has(f: &Handle, c: u8) -> bool {
    let u = units(f);
    (0..u.len()).any(|i| u.at(i) == c as u16)
}

/// `this` of a symbol method: an object, else V8's TypeError naming `@@name`.
fn receiver<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if this.is_object() { Ok(this) } else { Err(incompatible(cx, method, this)) }
}

/// ToString(Get(result, "0")): the matched text of a program's `exec` result.
fn matched_of(cx: &mut Cx, o: &Handle) -> Result<Handle, Throw> {
    let m = cx.get_index(o, 0)?;
    cx.to_string(&m)
}

/// After an empty match of a global search: `rx.lastIndex` = AdvanceStringIndex(s, ToLength(
/// rx.lastIndex), unicode).
fn step_over_empty(cx: &mut Cx, rx: &Handle, s: &Handle, unicode: bool) -> Result<(), Throw> {
    let li = cx.name("lastIndex");
    let this_index = cx.get(rx, li)?;
    let this_index = cx.to_length(&this_index)?;
    let next = advance(units(s), this_index, unicode);
    cx.set(rx, li, &Handle::integer(next as i64))
}

/// The splitter or the matchAll matcher: `new C(pattern, flags)` with `C` the species
/// constructor (`species`: `None` for the realm's RegExp, made directly).
fn construct(cx: &mut Cx, species: Option<&Handle>, pattern: &Handle, flags: &Handle) -> Result<Handle, Throw> {
    match species {
        Some(c) => cx.construct(c, &[pattern.clone(), flags.clone()], c),
        None => crate::regexp::construct(cx, pattern, flags, true),
    }
}

/// SpeciesConstructor(rx, %RegExp%): `None` for the realm's RegExp (the default, or itself as
/// the species).
fn species(cx: &mut Cx, rx: &Handle) -> Result<Option<Handle>, Throw> {
    Ok(crate::species_constructor(cx, rx)?.filter(|c| !cx.is_native(c, crate::regexp::regexp)))
}

// ---------------------------------------------------------------------------------------------
// GetSubstitution

/// The captures of a match as GetSubstitution reads them.
pub(crate) enum Captures<'a> {
    /// None: a string pattern's match.
    None,
    /// A match of the realm's `exec` (ranges of the string) and its named groups' names.
    Ranges { m: &'a Match, names: &'a [Name] },
    /// What a program's `exec` result gave: each capture ToString'd (or undefined), and its
    /// `groups` as an object (or undefined).
    Values { captures: &'a [Handle], groups: &'a Handle },
}

impl Captures<'_> {
    /// How many captures there are (`$n` names one of 1..=count).
    fn count(&self) -> usize {
        match self {
            Captures::None => 0,
            Captures::Ranges { m, .. } => m.len() - 1,
            Captures::Values { captures, .. } => captures.len(),
        }
    }

    /// Whether `$<name>` names anything: there are named groups.
    fn has_names(&self) -> bool {
        match self {
            Captures::None => false,
            Captures::Ranges { names, .. } => !names.is_empty(),
            Captures::Values { groups, .. } => !groups.is_undefined(),
        }
    }
}

/// GetSubstitution(matched, s, position, captures, namedCaptures, template), appended to `b`:
/// `$$` is "$", `$&` the match, `` $` `` what precedes it, `$'` what follows it, `$n` / `$nn`
/// a capture (1..=99, two digits when that names one, undefined as ""), `$<name>` a named group
/// (ToString of what `groups[name]` is, "" when undefined; there being no groups, `$<` is
/// itself); anything else is itself.
pub(crate) fn substitute(cx: &mut Cx, b: &mut StrBuf, s: Units, matched: Units, position: usize, caps: &Captures, t: &Handle) -> Result<(), Throw> {
    let tu = units(t);
    let n = tu.len();
    let (mut i, mut literal) = (0, 0);
    let digit = |c: u16| (b'0' as u16..=b'9' as u16).contains(&c).then(|| (c - b'0' as u16) as usize);
    while i + 1 < n {
        if tu.at(i) != b'$' as u16 {
            i += 1;
            continue;
        }
        let c = tu.at(i + 1);
        // What the reference at `i` stands for, and how many units it takes.
        let (taken, len) = match c {
            0x24 => (Taken::Units(Units::Narrow(b"$")), 2),
            0x26 => (Taken::Units(matched), 2),
            0x60 => (Taken::Units(part(s, 0, position.min(s.len()))), 2),
            0x27 => {
                let tail = (position + matched.len()).min(s.len());
                (Taken::Units(part(s, tail, s.len())), 2)
            }
            _ if digit(c).is_some() => {
                let d1 = digit(c).unwrap();
                let count = caps.count();
                let (index, len) = match (i + 2 < n).then(|| digit(tu.at(i + 2))).flatten() {
                    Some(d2) if d1 * 10 + d2 <= count => (d1 * 10 + d2, 3),
                    _ => (d1, 2),
                };
                if (1..=count).contains(&index) { (Taken::Capture(index), len) } else { (Taken::Itself, len) }
            }
            0x3c if caps.has_names() => {
                let gt = (i + 2..n).find(|&j| tu.at(j) == b'>' as u16);
                match gt {
                    Some(gt) => (Taken::Name(i + 2, gt), gt + 1 - i),
                    None => (Taken::Itself, 2),
                }
            }
            _ => (Taken::Itself, 1),
        };
        if !matches!(taken, Taken::Itself) {
            b.push_units(part(tu, literal, i));
            match taken {
                Taken::Units(u) => b.push_units(u),
                Taken::Capture(k) => match caps {
                    Captures::Ranges { m, .. } => {
                        if let Some((x, y)) = m.group(k) {
                            b.push_units(part(s, x, y));
                        }
                    }
                    Captures::Values { captures, .. } => {
                        if let Some(u) = captures[k - 1].as_units() {
                            b.push_units(u);
                        }
                    }
                    Captures::None => {}
                },
                Taken::Name(from, to) => push_named(cx, b, s, caps, t, from, to)?,
                Taken::Itself => {}
            }
            literal = i + len;
        }
        i += len;
    }
    b.push_units(part(tu, literal, n));
    Ok(())
}

/// What a `$` reference stands for.
enum Taken<'a> {
    Units(Units<'a>),
    Capture(usize),
    /// `$<name>`: the name is units `from..to` of the template.
    Name(usize, usize),
    Itself,
}

/// `$<name>`: the named group's text.
fn push_named(cx: &mut Cx, b: &mut StrBuf, s: Units, caps: &Captures, t: &Handle, from: usize, to: usize) -> Result<(), Throw> {
    match caps {
        Captures::Ranges { m, names } => {
            let text: String = char::decode_utf16((from..to).map(|i| units(t).at(i))).map(|c| c.unwrap_or('\u{fffd}')).collect();
            let name = cx.name(&text);
            if let Some(Some((x, y))) = names.iter().position(|n| *n == name).map(|k| m.named(k)) {
                b.push_units(part(s, x, y));
            }
            Ok(())
        }
        Captures::Values { groups, .. } => {
            let key = cx.substring(t, from, to);
            let v = cx.get_key(groups, &key)?;
            if !v.is_undefined() {
                cx.append_string(b, &v)?;
            }
            Ok(())
        }
        Captures::None => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// [Symbol.replace]

/// `[Symbol.replace](string, replaceValue)`: the first match (every match with `g`) replaced by
/// what `replaceValue` returns when called with the match, its captures, its position, the
/// string and the named groups (when there are any), or by the template with its `$`
/// references substituted. All the matches are found before the first replacement is made.
pub fn symbol_replace(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let rx = receiver(cx, this, "RegExp.prototype.@@replace")?;
    let s = cx.to_string(args.get(0))?;
    let replace_value = args.get(1);
    let template = if replace_value.is_callable() { None } else { Some(cx.to_string(replace_value)?) };
    let flags = flags_text(cx, rx)?;
    let global = has(&flags, b'g');
    let full_unicode = global && (has(&flags, b'u') || has(&flags, b'v'));
    if global {
        let li = cx.name("lastIndex");
        cx.set(rx, li, &Handle::int(0))?;
    }
    let mut results = Vec::new();
    while let Some(r) = regexp_exec(cx, rx, &s)? {
        let empty = match &r {
            Exec::Builtin(f) => f.start() == f.end(),
            Exec::Object(o) => units(&matched_of(cx, o)?).is_empty(),
        };
        results.push(r);
        if !global {
            break;
        }
        if empty {
            step_over_empty(cx, rx, &s, full_unicode)?;
        }
    }
    let su = units(&s);
    let mut b = StrBuf::default();
    let mut next = 0;
    for r in &results {
        match r {
            Exec::Builtin(f) => {
                let (start, end) = (f.start(), f.end());
                let caps = Captures::Ranges { m: &f.m, names: &f.names };
                match &template {
                    Some(t) => {
                        if start >= next {
                            b.push_units(part(su, next, start));
                            substitute(cx, &mut b, su, part(su, start, end), start, &caps, t)?;
                            next = end;
                        }
                    }
                    None => {
                        let mut call_args: Vec<Handle> = (0..f.m.len()).map(|i| piece(cx, &s, f.m.group(i))).collect();
                        call_args.push(Handle::integer(start as i64));
                        call_args.push(s.clone());
                        if !f.names.is_empty() {
                            call_args.push(groups_object(cx, &s, f));
                        }
                        let v = cx.call(replace_value, &Handle::undefined(), &call_args)?;
                        let v = cx.to_string(&v)?;
                        if start >= next {
                            b.push_units(part(su, next, start));
                            b.push_units(units(&v));
                            next = end;
                        }
                    }
                }
            }
            Exec::Object(o) => {
                let (position, len) = replace_object(cx, &mut b, &s, o, replace_value, template.as_ref(), next)?;
                if position >= next {
                    next = position + len;
                }
            }
        }
    }
    if next < su.len() {
        b.push_units(part(su, next, su.len()));
    }
    cx.string_from(&b)
}

/// The substring of `s` a group matched, undefined when it took no part.
fn piece(cx: &mut Cx, s: &Handle, g: Option<(usize, usize)>) -> Handle {
    match g {
        Some((a, b)) => cx.substring(s, a, b),
        None => Handle::undefined(),
    }
}

/// One result of a program's `exec` in `[Symbol.replace]`, read as the spec reads it: its
/// length, `0`, `index` (clamped to the string), each capture, `groups`; then the replacement,
/// appended to `b` with the text before it when the match starts at or after `next`. Returns
/// the position and the matched length.
fn replace_object(
    cx: &mut Cx,
    b: &mut StrBuf,
    s: &Handle,
    o: &Handle,
    replace_value: &Handle,
    template: Option<&Handle>,
    next: usize,
) -> Result<(usize, usize), Throw> {
    let su = units(s);
    let n = cx.length_of_array_like(o)?;
    let captures_n = n.saturating_sub(1);
    let matched = matched_of(cx, o)?;
    let index = cx.get(o, "index")?;
    let position = cx.to_integer_or_infinity(&index)?.clamp(0.0, su.len() as f64) as usize;
    let mut captures = Vec::new();
    for k in 1..=captures_n {
        let c = cx.get_index(o, k)?;
        captures.push(if c.is_undefined() { c } else { cx.to_string(&c)? });
    }
    let groups = cx.get(o, "groups")?;
    let replacement = match template {
        None => {
            let mut call_args = vec![matched.clone()];
            call_args.extend(captures.iter().cloned());
            call_args.push(Handle::integer(position as i64));
            call_args.push(s.clone());
            if !groups.is_undefined() {
                call_args.push(groups.clone());
            }
            let v = cx.call(replace_value, &Handle::undefined(), &call_args)?;
            cx.to_string(&v)?
        }
        Some(t) => {
            let groups = if groups.is_undefined() { groups } else { crate::to_object(cx, &groups)?.clone() };
            let mut r = StrBuf::default();
            let caps = Captures::Values { captures: &captures, groups: &groups };
            substitute(cx, &mut r, su, units(&matched), position, &caps, t)?;
            cx.string_from(&r)?
        }
    };
    let len = units(&matched).len();
    if position >= next {
        b.push_units(part(su, next, position));
        b.push_units(units(&replacement));
    }
    Ok((position, len))
}

// ---------------------------------------------------------------------------------------------
// [Symbol.match], [Symbol.search]

/// `[Symbol.match](string)`: without `g`, RegExpExec's result; with it, the array of every
/// match's text (null when there is none), an empty match stepping `lastIndex` on by one.
pub fn symbol_match(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let rx = receiver(cx, this, "RegExp.prototype.@@match")?;
    let s = cx.to_string(args.get(0))?;
    let flags = flags_text(cx, rx)?;
    if !has(&flags, b'g') {
        return regexp_exec_value(cx, rx, &s);
    }
    let full_unicode = has(&flags, b'u') || has(&flags, b'v');
    let li = cx.name("lastIndex");
    cx.set(rx, li, &Handle::int(0))?;
    let mut all = Vec::new();
    while let Some(r) = regexp_exec(cx, rx, &s)? {
        let m = match r {
            Exec::Builtin(f) => cx.substring(&s, f.start(), f.end()),
            Exec::Object(o) => matched_of(cx, &o)?,
        };
        if units(&m).is_empty() {
            step_over_empty(cx, rx, &s, full_unicode)?;
        }
        all.push(m);
    }
    Ok(if all.is_empty() { Handle::null() } else { cx.array(all) })
}

/// `[Symbol.search](string)`: the index of the first match from the start, or -1; `lastIndex`
/// is left as it was.
pub fn symbol_search(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let rx = receiver(cx, this, "RegExp.prototype.@@search")?;
    let s = cx.to_string(args.get(0))?;
    let li = cx.name("lastIndex");
    let previous = cx.get(rx, li)?;
    let zero = Handle::int(0);
    if !previous.same_value(&zero) {
        cx.set(rx, li, &zero)?;
    }
    let result = regexp_exec(cx, rx, &s)?;
    let current = cx.get(rx, li)?;
    if !current.same_value(&previous) {
        cx.set(rx, li, &previous)?;
    }
    match result {
        None => Ok(Handle::int(-1)),
        Some(Exec::Builtin(f)) => Ok(Handle::integer(f.start() as i64)),
        Some(Exec::Object(o)) => cx.get(&o, "index"),
    }
}

// ---------------------------------------------------------------------------------------------
// [Symbol.split]

/// `[Symbol.split](string, limit)`: the parts of the string between the matches, each match's
/// captures after its part, at most ToUint32(limit) items. A match that is empty where the last
/// part ended, or at the end of the string, splits nothing.
pub fn symbol_split(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let rx = receiver(cx, this, "RegExp.prototype.@@split")?;
    let s = cx.to_string(args.get(0))?;
    let c = species(cx, rx)?;
    let flags = flags_text(cx, rx)?;
    let unicode = has(&flags, b'u') || has(&flags, b'v');
    // The realm's `exec` on a RegExp whose flags read as its own: the search is its program's.
    let proto = cx.class_prototype(&REGEXP);
    let proto_exec = cx.get(&proto, "exec")?;
    let own = crate::regexp::flags_of(cx, rx);
    let read = Flags::parse(units(&flags));
    let direct =
        c.is_none() && cx.is_native(&proto_exec, crate::regexp::exec) && matches!((own, read), (Some(a), Some(b)) if a.same_syntax(b));
    if direct {
        let lim = limit(cx, args.get(1))?;
        return split_direct(cx, rx, &s, lim, unicode);
    }
    let new_flags = if has(&flags, b'y') {
        flags.clone()
    } else {
        let mut b = StrBuf::default();
        b.push_units(units(&flags));
        b.push_unit(b'y' as u16);
        cx.string_from(&b)?
    };
    let splitter = construct(cx, c.as_ref(), rx, &new_flags)?;
    let lim = limit(cx, args.get(1))?;
    split_through(cx, &splitter, &s, lim, unicode)
}

/// ToUint32(limit), 2^32 - 1 when undefined.
fn limit(cx: &mut Cx, v: &Handle) -> Result<usize, Throw> {
    Ok(if v.is_undefined() { u32::MAX } else { cx.to_int32(v)? as u32 } as usize)
}

/// `split` with RegExpExec on the sticky splitter at each position, as the spec has it.
fn split_through(cx: &mut Cx, splitter: &Handle, s: &Handle, lim: usize, unicode: bool) -> Result<Handle, Throw> {
    let mut parts = Vec::new();
    if lim == 0 {
        return Ok(cx.array(parts));
    }
    let size = units(s).len();
    if size == 0 {
        return Ok(if regexp_exec(cx, splitter, s)?.is_some() { cx.array(parts) } else { cx.array(vec![s.clone()]) });
    }
    let li = cx.name("lastIndex");
    let (mut p, mut q) = (0, 0);
    while q < size {
        cx.set(splitter, li, &Handle::integer(q as i64))?;
        let Some(z) = regexp_exec(cx, splitter, s)? else {
            q = advance(units(s), q as u64, unicode) as usize;
            continue;
        };
        let e = cx.get(splitter, li)?;
        let e = (cx.to_length(&e)? as usize).min(size);
        if e == p {
            q = advance(units(s), q as u64, unicode) as usize;
            continue;
        }
        parts.push(cx.substring(s, p, q));
        if parts.len() == lim {
            return Ok(cx.array(parts));
        }
        p = e;
        let captures: Vec<Handle> = match &z {
            Exec::Builtin(f) => (1..f.m.len()).map(|i| piece(cx, s, f.m.group(i))).collect(),
            Exec::Object(o) => {
                let n = cx.length_of_array_like(o)?.saturating_sub(1);
                let mut c = Vec::new();
                for k in 1..=n {
                    c.push(cx.get_index(o, k)?);
                }
                c
            }
        };
        for c in captures {
            parts.push(c);
            if parts.len() == lim {
                return Ok(cx.array(parts));
            }
        }
        q = p;
    }
    parts.push(cx.substring(s, p, size));
    Ok(cx.array(parts))
}

/// `split` with `rx`'s own program: a search from `q` stands for the sticky attempts at `q`,
/// `q + 1`, ... up to the first that matches.
fn split_direct(cx: &mut Cx, rx: &Handle, s: &Handle, lim: usize, unicode: bool) -> Result<Handle, Throw> {
    let mut parts = Vec::new();
    if lim == 0 {
        return Ok(cx.array(parts));
    }
    let u = units(s);
    let size = u.len();
    let search = |cx: &mut Cx, from: usize, sticky: bool| crate::regexp::search(cx, rx, s, from, sticky);
    if size == 0 {
        return Ok(if search(cx, 0, true)?.is_some() { cx.array(parts) } else { cx.array(vec![s.clone()]) });
    }
    let (mut p, mut q) = (0, 0);
    while q < size {
        let Some(m) = search(cx, q, false)? else { break };
        let (start, end) = (m.start(), m.end());
        if start >= size {
            break;
        }
        let e = end.min(size);
        if e == p {
            q = advance(u, start as u64, unicode) as usize;
            continue;
        }
        parts.push(cx.substring(s, p, start));
        if parts.len() == lim {
            return Ok(cx.array(parts));
        }
        p = e;
        for i in 1..m.len() {
            let c = piece(cx, s, m.group(i));
            parts.push(c);
            if parts.len() == lim {
                return Ok(cx.array(parts));
            }
        }
        q = p;
    }
    parts.push(cx.substring(s, p, size));
    Ok(cx.array(parts))
}

// ---------------------------------------------------------------------------------------------
// [Symbol.matchAll] and its iterator

pub const STRING_ITERATOR_PROTOTYPE: Table =
    Table { methods: &[("next", iterator_next, 0)], strings: &[("@@toStringTag", "RegExp String Iterator")], ..Table::EMPTY };

/// The iterator's state: the matcher (undefined once done), the string, and `g` / `u` as bits.
const MATCHER: Name = Name::internal(0);
const STRING: Name = Name::internal(1);
const MODE: Name = Name::internal(2);
const GLOBAL: i32 = 1;
const UNICODE: i32 = 2;

/// `[Symbol.matchAll](string)`: an iterator over the matches of a copy of the RegExp (same
/// flags, same `lastIndex`): every match with `g`, the first one without.
pub fn symbol_match_all(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let r = receiver(cx, this, "RegExp.prototype.@@matchAll")?;
    let s = cx.to_string(args.get(0))?;
    let c = species(cx, r)?;
    let flags = flags_text(cx, r)?;
    let matcher = construct(cx, c.as_ref(), r, &flags)?;
    let li = cx.name("lastIndex");
    let last = cx.get(r, li)?;
    let last = cx.to_length(&last)?;
    cx.set(&matcher, li, &Handle::integer(last as i64))?;
    let mode = if has(&flags, b'g') { GLOBAL } else { 0 } | if has(&flags, b'u') || has(&flags, b'v') { UNICODE } else { 0 };
    let it = cx.new_object_from(Intrinsic::RegExpStringIteratorPrototype);
    cx.define_hidden(&it, MATCHER, &matcher);
    cx.define_hidden(&it, STRING, &s);
    cx.define_hidden(&it, MODE, &Handle::int(mode));
    Ok(it)
}

/// `%RegExpStringIteratorPrototype%.next()`: the next match array; done after the last (after
/// the first without `g`).
pub fn iterator_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let Some(mode) = cx.own_data(this, MODE) else {
        let text = message_text(cx, this)?;
        return Err(cx.type_error(&format!("Method %RegExpStringIterator%.prototype.next called on incompatible receiver {text}")));
    };
    let r = cx.own_data(this, MATCHER).unwrap_or_else(Handle::undefined);
    if r.is_undefined() {
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    let s = cx.own_data(this, STRING).unwrap_or_else(Handle::undefined);
    let mode = mode.as_i32().unwrap_or(0);
    let m = regexp_exec_value(cx, &r, &s)?;
    if m.is_null() {
        cx.define_hidden(this, MATCHER, &Handle::undefined());
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    if mode & GLOBAL != 0 {
        if units(&matched_of(cx, &m)?).is_empty() {
            step_over_empty(cx, &r, &s, mode & UNICODE != 0)?;
        }
    } else {
        cx.define_hidden(this, MATCHER, &Handle::undefined());
    }
    Ok(cx.iter_result(m, false))
}
