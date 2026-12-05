//! `Set`: the constructor, `Set.prototype` and the set iterator (%SetIteratorPrototype%). The
//! methods that combine two sets (`union`, `intersection`, ...) are `set_ops.rs`.
//!
//! A set is a map without values: an object with native data (`SetData`) holding a
//! `collection::Table` whose values are undefined, borrowed and walked as `map.rs` describes.
//! `keys` is `values`, the same function object, and so is `[Symbol.iterator]`; `entries()`
//! yields `[value, value]`.

use crate::collection::{Table, adder, incompatible};
use crate::object::iterable_method;
use crate::set_ops;
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table as Methods, Throw};
use std::cell::Cell;
use std::rc::Rc;

pub static SET: Class = Class {
    name: "Set",
    constructor: set,
    length: 0,
    prototype: &PROTOTYPE,
    statics: &Methods { getters: &[("@@species", crate::species)], ..Methods::EMPTY },
    extends: None,
    intrinsic: None,
};

const PROTOTYPE: Methods = Methods {
    methods: &[
        ("add", add, 1),
        ("clear", clear, 0),
        ("delete", delete, 1),
        ("difference", set_ops::difference, 1),
        ("entries", entries, 0),
        ("forEach", for_each, 1),
        ("has", has, 1),
        ("intersection", set_ops::intersection, 1),
        ("isDisjointFrom", set_ops::is_disjoint_from, 1),
        ("isSubsetOf", set_ops::is_subset_of, 1),
        ("isSupersetOf", set_ops::is_superset_of, 1),
        ("symmetricDifference", set_ops::symmetric_difference, 1),
        ("union", set_ops::union, 1),
        ("values", values, 0),
    ],
    strings: &[("@@toStringTag", "Set")],
    aliases: &[("keys", "values"), ("@@iterator", "values")],
    getters: &[("size", size)],
    ..Methods::EMPTY
};

pub const ITERATOR_PROTOTYPE: Methods =
    Methods { methods: &[("next", iterator_next, 0)], strings: &[("@@toStringTag", "Set Iterator")], ..Methods::EMPTY };

/// A set's native data.
pub(crate) struct SetData(pub Table);

/// The values of `v`, when it is a set, in their order: what an inspector shows (`inspect`), read
/// without running JS.
pub(crate) fn values_of(cx: &mut Cx, v: &Handle) -> Option<Vec<Handle>> {
    cx.with_data(v, |s: &mut SetData| {
        let at = core::cell::Cell::new(0);
        let mut out = Vec::with_capacity(s.0.len());
        while let Some((k, _)) = s.0.next(&at) {
            out.push(k.clone());
        }
        out
    })
}

/// A set iterator's native data, as a map iterator's (`map.rs`).
struct SetIterator {
    set: Option<Handle>,
    cursor: Rc<Cell<usize>>,
    entries: bool,
}

impl tsundere_core::native::Trace for SetData {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        self.0.trace(visit)
    }
}

impl tsundere_core::native::Trace for SetIterator {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        if let Some(s) = &self.set {
            visit(s);
        }
    }
}

/// `new Set(iterable)`: a set of the values the iterable gives, added through the new set's
/// `add`.
pub fn set(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor Set requires 'new'"));
    }
    let s = cx.new_instance_with(&SET, SetData(Table::new()));
    let iterable = args.get(0);
    if iterable.is_nullish() {
        return Ok(s);
    }
    let add = adder(cx, &s, "add", "Set")?;
    let method = iterable_method(cx, iterable)?;
    cx.iterate(iterable, method, |cx, v| {
        cx.call(&add, &s, &[v])?;
        Ok(true)
    })?;
    Ok(s)
}

/// A new set with this table (`Set.prototype.union` and the others' result: a `Set`, whatever
/// the receiver's class).
pub(crate) fn new_set(cx: &mut Cx, t: Table) -> Handle {
    cx.new_instance_with(&SET, SetData(t))
}

/// Runs `f` on the table of `this`, a set, or raises the TypeError of `method` called on
/// something else. `f` runs inside the borrow: it must not drop a handle the caller needs.
pub(crate) fn with_set<R>(cx: &mut Cx, this: &Handle, method: &str, f: impl FnOnce(&mut Table) -> R) -> Result<R, Throw> {
    match cx.with_data(this, |s: &mut SetData| f(&mut s.0)) {
        Some(r) => Ok(r),
        None => Err(incompatible(cx, method, this)),
    }
}

/// The next value of the walk at `cursor` over the set `s`.
pub(crate) fn next_value(cx: &mut Cx, s: &Handle, cursor: &Cell<usize>) -> Option<Handle> {
    cx.with_data(s, |d: &mut SetData| d.0.next(cursor).map(|(k, _)| k.clone())).flatten()
}

/// `add(value)`: the set, with `value` appended if it was not there.
pub fn add(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(0).clone();
    // A value the set has already keeps its place (its undefined is replaced by undefined).
    match with_set(cx, this, "Set.prototype.add", |t| t.set(v, Handle::undefined()))? {
        Ok(_) => Ok(this.clone()),
        Err(_) => Err(cx.range_error("Set maximum size exceeded")),
    }
}

/// `has(value)`.
pub fn has(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(with_set(cx, this, "Set.prototype.has", |t| t.has(args.get(0)))?))
}

/// `delete(value)`: whether the set had `value`, which is removed.
pub fn delete(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let removed = with_set(cx, this, "Set.prototype.delete", |t| t.delete(args.get(0)))?;
    Ok(Handle::bool(removed.is_some()))
}

/// `clear()`: removes every value.
pub fn clear(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let removed = with_set(cx, this, "Set.prototype.clear", |t| t.clear())?;
    drop(removed);
    Ok(Handle::undefined())
}

/// `get size`: the number of values.
pub fn size(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(with_set(cx, this, "get Set.prototype.size", |t| t.len())? as i64))
}

/// `forEach(callbackfn, thisArg)`: `callbackfn(value, value, set)` for each value, in order, as
/// JS walks it (`Map.prototype.forEach`).
pub fn for_each(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cursor = with_set(cx, this, "Set.prototype.forEach", |t| t.cursor())?;
    let f = crate::callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    while let Some(v) = next_value(cx, this, &cursor) {
        cx.call(f, this_arg, &[v.clone(), v, this.clone()])?;
    }
    Ok(Handle::undefined())
}

fn iterator(cx: &mut Cx, this: &Handle, entries: bool, method: &str) -> Result<Handle, Throw> {
    let cursor = with_set(cx, this, method, |t| t.cursor())?;
    Ok(cx.new_object_with(Intrinsic::SetIteratorPrototype, SetIterator { set: Some(this.clone()), cursor, entries }))
}

/// `values()`, also `keys()` and `[Symbol.iterator]()`: an iterator of the values.
pub fn values(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    iterator(cx, this, false, "Set.prototype.values")
}

/// `entries()`: an iterator of `[value, value]` arrays.
pub fn entries(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    iterator(cx, this, true, "Set.prototype.entries")
}

/// `%SetIteratorPrototype%.next()`: the next value or `[value, value]`; once past the last the
/// iterator lets go of the set and stays done.
pub fn iterator_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let state = cx.with_data(this, |it: &mut SetIterator| it.set.clone().map(|s| (s, it.cursor.clone(), it.entries)));
    let Some(state) = state else { return Err(incompatible(cx, "Set Iterator.prototype.next", this)) };
    let Some((set, cursor, entries)) = state else { return Ok(cx.iter_result(Handle::undefined(), true)) };
    match next_value(cx, &set, &cursor) {
        Some(v) if entries => {
            let pair = cx.array(vec![v.clone(), v]);
            Ok(cx.iter_result(pair, false))
        }
        Some(v) => Ok(cx.iter_result(v, false)),
        None => {
            let set = cx.with_data(this, |it: &mut SetIterator| it.set.take());
            drop(set);
            Ok(cx.iter_result(Handle::undefined(), true))
        }
    }
}
