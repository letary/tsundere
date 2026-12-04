//! `RegExp`: the constructor, `exec`, `test`, `toString`, `compile` (Annex B), the accessors of
//! the flags and the source, and what the string methods and `RegExp.prototype`'s symbol methods
//! (`regexp_symbols.rs`) share: RegExpExec, RegExpBuiltinExec, the match result.
//!
//! A RegExp is an object with native data (`RegExpData`): the pattern as given (its `source`
//! before escaping), the flags, and the compiled program (`regexp_engine.rs`), with `lastIndex`
//! an own writable, non-enumerable data property, as in JS. Positions are UTF-16 code units
//! (`lastIndex`, `index`, `indices`), whatever the engine reads.
//!
//! RegExpExec calls the object's `exec` when it is a program's; when it is the realm's (the
//! native this file registers) it is RegExpBuiltinExec itself, which then makes no result array
//! where the caller needs only the positions (`test`, `replace`, `split`, `search`).
//!
//! Known differences: no `Symbol.species` (a subclass's `split` and `matchAll` make a
//! `RegExp`), no legacy statics (`RegExp.$1`, `RegExp.lastMatch`), `lastIndex` can be deleted
//! (JS makes it non-configurable).

use crate::message_text;
use crate::regexp_engine::{self, Match, Program, Syntax, TooLong};
use crate::string::units;
use tsundere_core::native::{Args, Class, Cx, ErrorKind, Handle, Name, StrBuf, Table, Throw, Units, WellKnown};
use std::rc::Rc;

pub static REGEXP: Class = Class {
    name: "RegExp",
    constructor: regexp,
    length: 2,
    prototype: &PROTOTYPE,
    statics: &Table { getters: &[("@@species", crate::species)], ..Table::EMPTY },
    extends: None,
    intrinsic: None,
};

const PROTOTYPE: Table = Table {
    methods: &[
        ("compile", compile, 2),
        ("exec", exec, 1),
        ("test", test, 1),
        ("toString", to_string, 0),
        ("@@match", crate::regexp_symbols::symbol_match, 1),
        ("@@matchAll", crate::regexp_symbols::symbol_match_all, 1),
        ("@@replace", crate::regexp_symbols::symbol_replace, 2),
        ("@@search", crate::regexp_symbols::symbol_search, 1),
        ("@@split", crate::regexp_symbols::symbol_split, 2),
    ],
    getters: &[
        ("dotAll", dot_all),
        ("flags", flags),
        ("global", global),
        ("hasIndices", has_indices),
        ("ignoreCase", ignore_case),
        ("multiline", multiline),
        ("source", source),
        ("sticky", sticky),
        ("unicode", unicode),
        ("unicodeSets", unicode_sets),
    ],
    ..Table::EMPTY
};

// ---------------------------------------------------------------------------------------------
// The data

/// The flags of a RegExp, `dgimsuvy`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    pub has_indices: bool,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
}

impl Flags {
    /// The flags a string names, each at most once, `u` and `v` not both; `None` otherwise.
    pub(crate) fn parse(u: Units) -> Option<Flags> {
        let mut f = Flags::default();
        for i in 0..u.len() {
            let slot = match u.at(i) {
                0x64 => &mut f.has_indices,
                0x67 => &mut f.global,
                0x69 => &mut f.ignore_case,
                0x6d => &mut f.multiline,
                0x73 => &mut f.dot_all,
                0x75 => &mut f.unicode,
                0x76 => &mut f.unicode_sets,
                0x79 => &mut f.sticky,
                _ => return None,
            };
            if *slot {
                return None;
            }
            *slot = true;
        }
        (!(f.unicode && f.unicode_sets)).then_some(f)
    }

    /// `u` or `v`: a surrogate pair is one character, and an empty match advances by one.
    pub(crate) fn full_unicode(self) -> bool {
        self.unicode || self.unicode_sets
    }

    /// Whether the two compile to the same program: the flags but `d`, `g` and `y` agree.
    pub(crate) fn same_syntax(self, other: Flags) -> bool {
        let strip = |f: Flags| Flags { has_indices: false, global: false, sticky: false, ..f };
        strip(self) == strip(other)
    }

    fn syntax(self) -> Syntax {
        Syntax {
            ignore_case: self.ignore_case,
            multiline: self.multiline,
            dot_all: self.dot_all,
            unicode: self.unicode,
            unicode_sets: self.unicode_sets,
        }
    }

    /// The flags as `flags` spells them: `dgimsuvy` order.
    fn text(self) -> String {
        let all = [
            (self.has_indices, 'd'),
            (self.global, 'g'),
            (self.ignore_case, 'i'),
            (self.multiline, 'm'),
            (self.dot_all, 's'),
            (self.unicode, 'u'),
            (self.unicode_sets, 'v'),
            (self.sticky, 'y'),
        ];
        all.iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect()
    }
}

/// The names a RegExp reads and writes on every match. A name is never freed, so they are
/// interned once (`keys`).
#[derive(Clone, Copy)]
pub(crate) struct Keys {
    pub last_index: Name,
    pub exec: Name,
    pub index: Name,
    pub input: Name,
    pub groups: Name,
}

thread_local! {
    static KEYS: core::cell::Cell<Option<Keys>> = const { core::cell::Cell::new(None) };
}

/// The names of `Keys`, interned the first time.
pub(crate) fn keys(cx: &mut Cx) -> Keys {
    if let Some(k) = KEYS.with(|k| k.get()) {
        return k;
    }
    let k = Keys { last_index: cx.name("lastIndex"), exec: cx.name("exec"), index: cx.name("index"), input: cx.name("input"), groups: cx.name("groups") };
    KEYS.with(|c| c.set(Some(k)));
    k
}

/// What a RegExp object carries.
pub(crate) struct RegExpData {
    /// [[OriginalSource]]: the pattern as given (a string).
    source: Handle,
    flags: Flags,
    /// The compiled pattern, shared with every RegExp of the same pattern and flags.
    program: std::sync::Arc<Program>,
    /// The names of the named groups, interned at the first match.
    names: Option<Rc<[Name]>>,
}

// It holds strings only, which hold nothing.
impl tsundere_core::native::Trace for RegExpData {}

impl RegExpData {
    /// RegExpInitialize's parse: the data for pattern `p` and flags `f` (strings), or the
    /// SyntaxError V8 raises.
    fn new(cx: &mut Cx, p: &Handle, f: &Handle) -> Result<RegExpData, Throw> {
        let Some(flags) = Flags::parse(units(f)) else {
            let text = cx.to_rust_string(f)?;
            return Err(cx.error(ErrorKind::Syntax, &format!("Invalid flags supplied to RegExp constructor '{text}'")));
        };
        match regexp_engine::compile(units(p), &flags.syntax()) {
            Ok(program) => Ok(RegExpData { source: p.clone(), flags, program, names: None }),
            Err(message) => {
                let (pt, ft) = (cx.to_rust_string(p)?, cx.to_rust_string(f)?);
                Err(cx.error(ErrorKind::Syntax, &format!("Invalid regular expression: /{pt}/{ft}: {message}")))
            }
        }
    }

    /// The first match in the string of units `u` at or after `start` (at `start` when sticky).
    fn exec(&self, u: Units, start: usize, sticky: bool) -> Result<Option<Match>, TooLong> {
        self.program.exec(u, start, sticky)
    }
}

/// Whether `v` is a RegExp object (has [[RegExpMatcher]]).
pub(crate) fn is_regexp_object(cx: &mut Cx, v: &Handle) -> bool {
    cx.with_data(v, |_: &mut RegExpData| ()).is_some()
}

/// The flags of a RegExp object.
pub(crate) fn flags_of(cx: &mut Cx, r: &Handle) -> Option<Flags> {
    cx.with_data(r, |d: &mut RegExpData| d.flags)
}


/// IsRegExp(v): an object whose `[Symbol.match]`, when defined, is truthy; else a RegExp object.
pub(crate) fn is_regexp(cx: &mut Cx, v: &Handle) -> Result<bool, Throw> {
    if !v.is_object() {
        return Ok(false);
    }
    let matcher = cx.get_key(v, &Handle::well_known(WellKnown::Match))?;
    if !matcher.is_undefined() {
        return Ok(matcher.to_boolean());
    }
    Ok(is_regexp_object(cx, v))
}

// ---------------------------------------------------------------------------------------------
// The constructor

/// `RegExp(pattern, flags)`, with or without `new`. A RegExp `pattern` gives its source (and its
/// flags when `flags` is undefined); one that only looks like one (IsRegExp) its `source` and
/// `flags` properties. Without `new` and without flags, a `pattern` whose `constructor` is
/// `RegExp` is returned as it is.
pub fn regexp(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let with_new = cx.is_construct();
    construct(cx, args.get(0), args.get(1), with_new)
}

/// The constructor's steps, called with `new` or not.
pub(crate) fn construct(cx: &mut Cx, pattern: &Handle, flags: &Handle, with_new: bool) -> Result<Handle, Throw> {
    let pattern_is_regexp = is_regexp(cx, pattern)?;
    if !with_new && pattern_is_regexp && flags.is_undefined() {
        let ctor = cx.get(pattern, "constructor")?;
        if cx.is_native(&ctor, regexp) {
            return Ok(pattern.clone());
        }
    }
    let theirs = cx.with_data(pattern, |d: &mut RegExpData| (d.source.clone(), d.flags));
    let (p, f) = match theirs {
        Some((source, own)) => {
            let f = if flags.is_undefined() { cx.string(&own.text())? } else { flags.clone() };
            (source, f)
        }
        None if pattern_is_regexp => {
            let p = cx.get(pattern, "source")?;
            let f = if flags.is_undefined() { cx.get(pattern, "flags")? } else { flags.clone() };
            (p, f)
        }
        None => (pattern.clone(), flags.clone()),
    };
    let data = initialize(cx, &p, &f)?;
    Ok(allocate(cx, data))
}

/// A new RegExp object with this data and its own `lastIndex` (0), of the class `new` names.
fn allocate(cx: &mut Cx, data: RegExpData) -> Handle {
    let last_index = keys(cx).last_index;
    let r = cx.new_instance_with(&REGEXP, data);
    cx.define_hidden(&r, last_index, &Handle::int(0));
    r
}

/// RegExpInitialize's conversions and parse: the pattern and the flags as strings (undefined
/// is ""), then the data.
fn initialize(cx: &mut Cx, p: &Handle, f: &Handle) -> Result<RegExpData, Throw> {
    let p = if p.is_undefined() { cx.string("")? } else { cx.to_string(p)? };
    let f = if f.is_undefined() { cx.string("")? } else { cx.to_string(f)? };
    RegExpData::new(cx, &p, &f)
}

/// RegExpCreate(pattern, flags): a new RegExp of the realm's (what the string methods make of a
/// pattern that is no RegExp).
pub(crate) fn regexp_create(cx: &mut Cx, p: &Handle, f: &Handle) -> Result<Handle, Throw> {
    let data = initialize(cx, p, f)?;
    Ok(allocate(cx, data))
}

/// `compile(pattern, flags)` (Annex B): the object starts over with a new pattern and flags (a
/// RegExp `pattern` gives both, and then `flags` must be undefined); `lastIndex` is 0.
pub fn compile(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !is_regexp_object(cx, this) {
        return Err(incompatible(cx, "RegExp.prototype.compile", this));
    }
    let (pattern, flags) = (args.get(0), args.get(1));
    let theirs = cx.with_data(pattern, |d: &mut RegExpData| (d.source.clone(), d.flags));
    let data = match theirs {
        Some(_) if !flags.is_undefined() => return Err(cx.type_error("Cannot supply flags when constructing one RegExp from another")),
        Some((source, own)) => {
            let f = cx.string(&own.text())?;
            RegExpData::new(cx, &source, &f)?
        }
        None => initialize(cx, pattern, flags)?,
    };
    let last_index = keys(cx).last_index;
    cx.with_data(this, |d: &mut RegExpData| *d = data);
    cx.set(this, last_index, &Handle::int(0))?;
    Ok(this.clone())
}

// ---------------------------------------------------------------------------------------------
// Matching

/// `Method RegExp.prototype.exec called on incompatible receiver X` (V8's message).
pub(crate) fn incompatible(cx: &mut Cx, method: &str, this: &Handle) -> Throw {
    match message_text(cx, this) {
        Ok(text) => cx.type_error(&format!("Method {method} called on incompatible receiver {text}")),
        Err(t) => t,
    }
}

/// A match RegExpBuiltinExec made: the positions, the names of the named groups (interned, in
/// the order of `m.named`), and the RegExp's other names.
pub(crate) struct Found {
    pub m: Match,
    pub names: Rc<[Name]>,
    pub keys: Keys,
}

impl Found {
    pub(crate) fn start(&self) -> usize {
        self.m.start()
    }

    pub(crate) fn end(&self) -> usize {
        self.m.end()
    }
}

const fn is_lead(c: u16) -> bool {
    matches!(c, 0xd800..=0xdbff)
}

const fn is_trail(c: u16) -> bool {
    matches!(c, 0xdc00..=0xdfff)
}

/// RegExpBuiltinExec(r, s) up to the result array: ToLength(r.lastIndex) (0 unless `g` or `y`),
/// the match at or after it (at it with `y`), `lastIndex` set to its end (to 0 when there is
/// none) with `g` or `y`. `r` is a RegExp object, `s` a string. With `u` or `v` a `lastIndex`
/// inside a surrogate pair starts at the pair, as V8 does.
pub(crate) fn builtin_exec(cx: &mut Cx, r: &Handle, s: &Handle) -> Result<Option<Found>, Throw> {
    let keys = keys(cx);
    let last_index = keys.last_index;
    let li = match cx.own_data(r, last_index) {
        Some(v) => v,
        None => cx.get(r, last_index)?,
    };
    let li = cx.to_length(&li)?;
    // The flags are read after the conversion, which can run `compile`.
    let flags = flags_of(cx, r).expect("builtin_exec of a RegExp");
    let moves = flags.global || flags.sticky;
    let u = units(s);
    let mut start = if moves { li } else { 0 };
    if start > u.len() as u64 {
        if moves {
            cx.set(r, last_index, &Handle::int(0))?;
        }
        return Ok(None);
    }
    if flags.full_unicode() && start > 0 && (start as usize) < u.len() && is_trail(u.at(start as usize)) && is_lead(u.at(start as usize - 1)) {
        start -= 1;
    }
    let result = cx
        .with_data(r, |d: &mut RegExpData| {
            let Some(m) = d.exec(u, start as usize, flags.sticky)? else { return Ok::<_, TooLong>(None) };
            // The names are interned once, outside, at the first match.
            let names = match &d.names {
                Some(n) => Ok(n.clone()),
                None => Err(d.program.names().to_vec()),
            };
            Ok(Some((m, names)))
        })
        .expect("builtin_exec of a RegExp");
    let Ok(result) = result else {
        return Err(cx.error(ErrorKind::Error, regexp_engine::TOO_LONG));
    };
    let Some((m, names)) = result else {
        if moves {
            cx.set(r, last_index, &Handle::int(0))?;
        }
        return Ok(None);
    };
    let names = match names {
        Ok(n) => n,
        Err(text) => {
            let n: Rc<[Name]> = text.iter().map(|t| cx.name(t)).collect();
            let keep = n.clone();
            cx.with_data(r, |d: &mut RegExpData| d.names = Some(keep));
            n
        }
    };
    let found = Found { m, names, keys };
    if moves {
        cx.set(r, last_index, &Handle::integer(found.end() as i64))?;
    }
    Ok(Some(found))
}

/// The substring of `s` a group matched, undefined when it took no part.
fn part(cx: &mut Cx, s: &Handle, g: Option<(usize, usize)>) -> Handle {
    match g {
        Some((a, b)) => cx.substring(s, a, b),
        None => Handle::undefined(),
    }
}

/// The `groups` object of a match: the named groups' substrings (null prototype), undefined
/// when the pattern has none.
pub(crate) fn groups_object(cx: &mut Cx, s: &Handle, f: &Found) -> Handle {
    if f.names.is_empty() {
        return Handle::undefined();
    }
    let o = cx.object_without_prototype();
    for (k, name) in f.names.iter().enumerate() {
        let v = part(cx, s, f.m.named(k));
        cx.define_data(&o, *name, &v);
    }
    o
}

/// The array RegExpBuiltinExec returns for a match in `s`: the match and the captures, `index`,
/// `input`, `groups`, and with `d` `indices` (a `[start, end]` pair per group, with its own
/// `groups`).
pub(crate) fn match_array(cx: &mut Cx, s: &Handle, f: &Found, has_indices: bool) -> Handle {
    let items: Vec<Handle> = (0..f.m.len()).map(|i| part(cx, s, f.m.group(i))).collect();
    let a = cx.array(items);
    let (index, input, groups) = (f.keys.index, f.keys.input, f.keys.groups);
    cx.define_data(&a, index, &Handle::integer(f.start() as i64));
    cx.define_data(&a, input, s);
    let g = groups_object(cx, s, f);
    cx.define_data(&a, groups, &g);
    if has_indices {
        let pair = |cx: &mut Cx, g: Option<(usize, usize)>| match g {
            Some((x, y)) => cx.array(vec![Handle::integer(x as i64), Handle::integer(y as i64)]),
            None => Handle::undefined(),
        };
        let pairs: Vec<Handle> = (0..f.m.len()).map(|i| pair(cx, f.m.group(i))).collect();
        let indices = cx.array(pairs);
        let ig = if f.names.is_empty() {
            Handle::undefined()
        } else {
            let o = cx.object_without_prototype();
            for (k, name) in f.names.iter().enumerate() {
                let v = pair(cx, f.m.named(k));
                cx.define_data(&o, *name, &v);
            }
            o
        };
        cx.define_data(&indices, groups, &ig);
        let name = cx.name("indices");
        cx.define_data(&a, name, &indices);
    }
    a
}

/// What RegExpExec gave: a match of the realm's `exec` (positions), or the object a program's
/// `exec` returned.
pub(crate) enum Exec {
    Builtin(Found),
    Object(Handle),
}

/// The first match of `r`'s program in `s` at or after `from` (at `from` when `sticky`), with
/// no `lastIndex` read or written: `split`'s search. `r` is a RegExp object.
pub(crate) fn search(cx: &mut Cx, r: &Handle, s: &Handle, from: usize, sticky: bool) -> Result<Option<Match>, Throw> {
    let u = units(s);
    match cx.with_data(r, |d: &mut RegExpData| d.exec(u, from, sticky)).expect("search of a RegExp") {
        Ok(m) => Ok(m),
        Err(TooLong) => Err(cx.error(ErrorKind::Error, regexp_engine::TOO_LONG)),
    }
}

/// RegExpExec(r, s): `r.exec(s)`, which must be an object or null; the realm's `exec` is
/// RegExpBuiltinExec without the array. `r` is an object, `s` a string.
pub(crate) fn regexp_exec(cx: &mut Cx, r: &Handle, s: &Handle) -> Result<Option<Exec>, Throw> {
    let name = keys(cx).exec;
    let f = cx.get(r, name)?;
    if f.is_callable() {
        if cx.is_native(&f, exec) && is_regexp_object(cx, r) {
            return Ok(builtin_exec(cx, r, s)?.map(Exec::Builtin));
        }
        let result = cx.call(&f, r, &[s.clone()])?;
        if result.is_null() {
            return Ok(None);
        }
        if !result.is_object() {
            return Err(cx.type_error("RegExp exec method returned something other than an Object or null"));
        }
        return Ok(Some(Exec::Object(result)));
    }
    if !is_regexp_object(cx, r) {
        return Err(incompatible(cx, "RegExp.prototype.exec", r));
    }
    Ok(builtin_exec(cx, r, s)?.map(Exec::Builtin))
}

/// RegExpExec with the result as JS sees it: a match array, or null.
pub(crate) fn regexp_exec_value(cx: &mut Cx, r: &Handle, s: &Handle) -> Result<Handle, Throw> {
    match regexp_exec(cx, r, s)? {
        None => Ok(Handle::null()),
        Some(Exec::Object(o)) => Ok(o),
        Some(Exec::Builtin(f)) => {
            let d = flags_of(cx, r).is_some_and(|f| f.has_indices);
            Ok(match_array(cx, s, &f, d))
        }
    }
}

/// `exec(string)`: the match array of the first match (at or after `lastIndex` with `g` or `y`),
/// or null.
pub fn exec(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !is_regexp_object(cx, this) {
        return Err(incompatible(cx, "RegExp.prototype.exec", this));
    }
    let s = cx.to_string(args.get(0))?;
    match builtin_exec(cx, this, &s)? {
        None => Ok(Handle::null()),
        Some(f) => {
            let d = flags_of(cx, this).is_some_and(|f| f.has_indices);
            Ok(match_array(cx, &s, &f, d))
        }
    }
}

/// `test(string)`: whether RegExpExec finds a match.
pub fn test(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(incompatible(cx, "RegExp.prototype.test", this));
    }
    let s = cx.to_string(args.get(0))?;
    Ok(Handle::bool(regexp_exec(cx, this, &s)?.is_some()))
}

/// AdvanceStringIndex(s, index, unicode): the next index, past a whole surrogate pair when
/// `unicode`.
pub(crate) fn advance(u: Units, index: u64, unicode: bool) -> u64 {
    let i = index as usize;
    if unicode && i + 1 < u.len() && is_lead(u.at(i)) && is_trail(u.at(i + 1)) { index + 2 } else { index + 1 }
}

// ---------------------------------------------------------------------------------------------
// The text of a RegExp

/// `toString()`: `/source/flags`, both read as properties.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(incompatible(cx, "RegExp.prototype.toString", this));
    }
    let p = cx.get(this, "source")?;
    let f = cx.get(this, "flags")?;
    let mut b = StrBuf::default();
    b.push_unit(b'/' as u16);
    cx.append_string(&mut b, &p)?;
    b.push_unit(b'/' as u16);
    cx.append_string(&mut b, &f)?;
    cx.string_from(&b)
}

/// The receiver of an accessor: a RegExp object's data, or `Err(Some(undefined))` for
/// `RegExp.prototype` itself (whose flags are undefined), else V8's TypeError.
fn accessor_receiver<T>(cx: &mut Cx, this: &Handle, what: &str, read: impl FnOnce(&mut RegExpData) -> T) -> Result<Option<T>, Throw> {
    if !this.is_object() {
        let text = message_text(cx, this)?;
        return Err(cx.type_error(&format!("RegExp.prototype.{what} getter called on non-object {text}")));
    }
    if let Some(v) = cx.with_data(this, read) {
        return Ok(Some(v));
    }
    if this.strict_equals(&cx.class_prototype(&REGEXP)) {
        return Ok(None);
    }
    Err(cx.type_error(&format!("RegExp.prototype.{what} getter called on non-RegExp object")))
}

/// RegExpHasFlag: the flag of a RegExp, undefined for `RegExp.prototype`.
fn has_flag(cx: &mut Cx, this: &Handle, what: &str, flag: fn(Flags) -> bool) -> Result<Handle, Throw> {
    Ok(match accessor_receiver(cx, this, what, |d| flag(d.flags))? {
        Some(b) => Handle::bool(b),
        None => Handle::undefined(),
    })
}

pub fn has_indices(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "hasIndices", |f| f.has_indices)
}

pub fn global(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "global", |f| f.global)
}

pub fn ignore_case(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "ignoreCase", |f| f.ignore_case)
}

pub fn multiline(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "multiline", |f| f.multiline)
}

pub fn dot_all(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "dotAll", |f| f.dot_all)
}

pub fn unicode(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "unicode", |f| f.unicode)
}

pub fn unicode_sets(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "unicodeSets", |f| f.unicode_sets)
}

pub fn sticky(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    has_flag(cx, this, "sticky", |f| f.sticky)
}

/// `flags`: the letters of the flags whose properties are truthy, read in the order
/// `hasIndices`, `global`, `ignoreCase`, `multiline`, `dotAll`, `unicode`, `unicodeSets`,
/// `sticky`; on any object.
pub fn flags(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        let text = message_text(cx, this)?;
        return Err(cx.type_error(&format!("RegExp.prototype.flags getter called on non-object {text}")));
    }
    let mut out = String::new();
    for (name, c) in [
        ("hasIndices", 'd'),
        ("global", 'g'),
        ("ignoreCase", 'i'),
        ("multiline", 'm'),
        ("dotAll", 's'),
        ("unicode", 'u'),
        ("unicodeSets", 'v'),
        ("sticky", 'y'),
    ] {
        if cx.get(this, name)?.to_boolean() {
            out.push(c);
        }
    }
    cx.string(&out)
}

/// `source`: the pattern as a literal would show it (EscapeRegExpPattern, as V8 does it: a `/`
/// outside a class and not escaped becomes `\/`, a line terminator its escape); `(?:)` for an
/// empty pattern and for `RegExp.prototype`.
pub fn source(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let Some(src) = accessor_receiver(cx, this, "source", |d| d.source.clone())? else { return cx.string("(?:)") };
    let u = units(&src);
    if u.is_empty() {
        return cx.string("(?:)");
    }
    let needs = (0..u.len()).any(|i| matches!(u.at(i), 0x2f | 0x0a | 0x0d | 0x2028 | 0x2029));
    if !needs {
        return Ok(src);
    }
    let mut b = StrBuf::default();
    let (mut in_class, mut escaped) = (false, false);
    for i in 0..u.len() {
        let c = u.at(i);
        let line = match c {
            0x0a => Some("n"),
            0x0d => Some("r"),
            0x2028 => Some("u2028"),
            0x2029 => Some("u2029"),
            _ => None,
        };
        if let Some(text) = line {
            if !escaped {
                b.push_unit(b'\\' as u16);
            }
            b.push_str(text);
            escaped = false;
            continue;
        }
        if c == b'/' as u16 && !escaped && !in_class {
            b.push_str("\\/");
        } else {
            if !escaped && c == b'[' as u16 {
                in_class = true;
            } else if !escaped && c == b']' as u16 {
                in_class = false;
            }
            b.push_unit(c);
        }
        escaped = c == b'\\' as u16 && !escaped;
    }
    cx.string_from(&b)
}
