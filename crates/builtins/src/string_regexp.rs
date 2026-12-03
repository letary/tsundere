//! The `String.prototype` methods that take a regular expression: `match`, `matchAll` and
//! `search` (here), `replace`, `replaceAll` and `split` (`string_edit.rs`, which keep their
//! string path). Each hands an argument that is neither undefined nor null to that argument's
//! own method under the well-known symbol (`re[Symbol.split](s, limit)`) when it has one, as JS
//! does, so a RegExp's `RegExp.prototype` method does the work (`regexp_symbols.rs`); `match`,
//! `matchAll` and `search` make a RegExp of any other argument first.

use crate::coercible;
use crate::regexp::{is_regexp, regexp_create};
use tsundere_core::native::{Args, Cx, Handle, Throw, WellKnown};

/// Whether the string methods ask `value` for a method under a regular expression symbol: only
/// an object is asked (a primitive's prototype is not, even when a program gave it one: the
/// spec since ES2025; V8 still asks). The test before `dispatch`, inlined.
#[inline(always)]
pub(crate) fn may_dispatch(value: &Handle) -> bool {
    value.is_object()
}

/// GetMethod(value, symbol) and its call: `Some(value[symbol](...args))` when `value` (not
/// undefined or null) has such a method, `None` when it has none; a TypeError when what it
/// has is not callable.
pub(crate) fn dispatch(cx: &mut Cx, value: &Handle, symbol: WellKnown, args: &[Handle]) -> Result<Option<Handle>, Throw> {
    if !may_dispatch(value) {
        return Ok(None);
    }
    let method = cx.get_key(value, &Handle::well_known(symbol))?;
    if method.is_nullish() {
        return Ok(None);
    }
    let f = crate::callback(cx, &method)?;
    Ok(Some(cx.call(f, value, args)?))
}

/// The TypeError of `matchAll` and `replaceAll` for a RegExp without `g` (IsRegExp, then its
/// `flags`, which must not be undefined or null).
pub(crate) fn require_global(cx: &mut Cx, value: &Handle, method: &str) -> Result<(), Throw> {
    if value.is_nullish() || !is_regexp(cx, value)? {
        return Ok(());
    }
    let flags = cx.get(value, "flags")?;
    if flags.is_nullish() {
        return Err(cx.type_error(&format!("The .flags property of the argument to {method} cannot be null or undefined")));
    }
    let f = cx.to_string(&flags)?;
    let u = f.as_units().expect("ToString makes a string");
    if !(0..u.len()).any(|i| u.at(i) == b'g' as u16) {
        return Err(cx.type_error(&format!("{method} called with a non-global RegExp argument")));
    }
    Ok(())
}

/// The TypeError of `startsWith`, `endsWith` and `includes` for a regular expression (IsRegExp:
/// only an object can be one).
#[inline(always)]
pub(crate) fn reject_regexp(cx: &mut Cx, value: &Handle, method: &str) -> Result<(), Throw> {
    if value.is_object() && is_regexp(cx, value)? {
        return Err(cx.type_error(&format!("First argument to {method} must not be a regular expression")));
    }
    Ok(())
}

/// Invoke(rx, symbol, «s»): the new RegExp's method, as a program could have replaced it.
fn invoke(cx: &mut Cx, rx: &Handle, symbol: WellKnown, s: &Handle) -> Result<Handle, Throw> {
    let method = cx.get_key(rx, &Handle::well_known(symbol))?;
    let f = crate::callback(cx, &method)?;
    cx.call(f, rx, &[s.clone()])
}

/// `match(regexp)`: `regexp[Symbol.match](s)`, or that of `new RegExp(regexp)`.
pub fn match_(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.match")?;
    let regexp = args.get(0);
    if let Some(r) = dispatch(cx, regexp, WellKnown::Match, &[o.clone()])? {
        return Ok(r);
    }
    let s = cx.to_string(o)?;
    let rx = regexp_create(cx, regexp, &Handle::undefined())?;
    invoke(cx, &rx, WellKnown::Match, &s)
}

/// `matchAll(regexp)`: `regexp[Symbol.matchAll](s)` (a TypeError for a RegExp without `g`), or
/// that of `new RegExp(regexp, "g")`.
pub fn match_all(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.matchAll")?;
    let regexp = args.get(0);
    require_global(cx, regexp, "String.prototype.matchAll")?;
    if let Some(r) = dispatch(cx, regexp, WellKnown::MatchAll, &[o.clone()])? {
        return Ok(r);
    }
    let s = cx.to_string(o)?;
    let g = cx.string("g")?;
    let rx = regexp_create(cx, regexp, &g)?;
    invoke(cx, &rx, WellKnown::MatchAll, &s)
}

/// `search(regexp)`: `regexp[Symbol.search](s)`, or that of `new RegExp(regexp)`.
pub fn search(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "String.prototype.search")?;
    let regexp = args.get(0);
    if let Some(r) = dispatch(cx, regexp, WellKnown::Search, &[o.clone()])? {
        return Ok(r);
    }
    let s = cx.to_string(o)?;
    let rx = regexp_create(cx, regexp, &Handle::undefined())?;
    invoke(cx, &rx, WellKnown::Search, &s)
}
