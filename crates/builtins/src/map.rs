//! `Map`: the constructor, `Map.groupBy`, `Map.prototype` and the map iterator
//! (%MapIteratorPrototype%).
//!
//! A map is an object with native data (`MapData`): its table (`collection::Table`), which keeps
//! the entries in insertion order and finds them by SameValueZero. Every method borrows the table
//! through `Cx::with_data`, which runs no JS while it is borrowed: a method that calls back
//! (`forEach`) takes the entry it needs out of the table, lets the borrow go, calls, and borrows
//! again. Its position in the table is a cursor the table moves when it compacts, so a callback
//! that adds or deletes entries leaves the walk where JS has it.
//!
//! An iterator (`entries()`, which is also `[Symbol.iterator]()`, `keys()`, `values()`) is an
//! object of %MapIteratorPrototype% with native data: the map (until the walk is done) and the
//! walk's cursor. Iterating one is the protocol: a `next` call and a result object per step.
//!
//! A subclass works as for any class (`class M extends Map`): the instance is made with the new
//! target's prototype, and the constructor fills it through the instance's own `set`, as JS does.

use crate::collection::{Table, adder, canonical, incompatible};
use crate::iterator::Kind;
use crate::object::{iterable_method, not_entry};
use crate::{coercible, message_text};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table as Methods, Throw};
use std::cell::Cell;
use std::rc::Rc;

pub static MAP: Class = Class {
    name: "Map",
    constructor: map,
    length: 0,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: None,
};

const PROTOTYPE: Methods = Methods {
    methods: &[
        ("clear", clear, 0),
        ("delete", delete, 1),
        ("entries", entries, 0),
        ("forEach", for_each, 1),
        ("get", get, 1),
        ("has", has, 1),
        ("keys", keys, 0),
        ("set", set, 2),
        ("values", values, 0),
    ],
    strings: &[("@@toStringTag", "Map")],
    aliases: &[("@@iterator", "entries")],
    getters: &[("size", size)],
    ..Methods::EMPTY
};

const STATICS: Methods = Methods { methods: &[("groupBy", group_by, 2)], getters: &[("@@species", crate::species)], ..Methods::EMPTY };

pub const ITERATOR_PROTOTYPE: Methods =
    Methods { methods: &[("next", iterator_next, 0)], strings: &[("@@toStringTag", "Map Iterator")], ..Methods::EMPTY };

/// A map's native data.
pub(crate) struct MapData(pub Table);

/// The entries of `v`, when it is a map, in their order: what an inspector shows (`inspect`),
/// read without running JS.
pub(crate) fn entries_of(cx: &mut Cx, v: &Handle) -> Option<Vec<(Handle, Handle)>> {
    cx.with_data(v, |m: &mut MapData| {
        let at = core::cell::Cell::new(0);
        let mut out = Vec::with_capacity(m.0.len());
        while let Some((k, v)) = m.0.next(&at) {
            out.push((k.clone(), v.clone()));
        }
        out
    })
}

/// A map iterator's native data: the map, `None` once the walk is done (it stays done), and the
/// walk's position in its table.
struct MapIterator {
    map: Option<Handle>,
    cursor: Rc<Cell<usize>>,
    kind: Kind,
}

impl tsundere_core::native::Trace for MapData {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        self.0.trace(visit)
    }
}

impl tsundere_core::native::Trace for MapIterator {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        if let Some(m) = &self.map {
            visit(m);
        }
    }
}

/// `new Map(iterable)`: a map with an entry for each `[key, value]` the iterable gives, added
/// through the new map's `set`.
pub fn map(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor Map requires 'new'"));
    }
    let m = cx.new_instance_with(&MAP, MapData(Table::new()));
    let iterable = args.get(0);
    if iterable.is_nullish() {
        return Ok(m);
    }
    let set = adder(cx, &m, "set", "Map")?;
    add_entries(cx, &m, iterable, &set)?;
    Ok(m)
}

/// AddEntriesFromIterable: `adder.call(target, entry[0], entry[1])` for each entry of `iterable`,
/// which must be an object; the iterator is closed when a step of it throws.
pub(crate) fn add_entries(cx: &mut Cx, target: &Handle, iterable: &Handle, adder: &Handle) -> Result<(), Throw> {
    let method = iterable_method(cx, iterable)?;
    cx.iterate(iterable, method, |cx, entry| {
        if !entry.is_object() {
            return Err(not_entry(cx, &entry));
        }
        let k = cx.get_index(&entry, 0)?;
        let v = cx.get_index(&entry, 1)?;
        cx.call(adder, target, &[k, v])?;
        Ok(true)
    })
}

/// `Map.groupBy(items, callbackfn)`: a map from each key `callbackfn(item, index)` gives (-0 as
/// +0) to the array of the items that gave it, the items in their order and the keys in the
/// order they first came.
pub fn group_by(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let items = coercible(cx, args.get(0), "Map.groupBy")?;
    let f = args.get(1);
    if !f.is_callable() {
        let text = message_text(cx, f)?;
        return Err(cx.type_error(&format!("{text} is not a function")));
    }
    let method = iterable_method(cx, items)?;
    let mut groups = Table::new();
    let mut k = 0;
    cx.iterate(items, method, |cx, v| {
        let key = cx.call(f, &Handle::undefined(), &[v.clone(), Handle::integer(k)])?;
        k += 1;
        let key = canonical(key);
        match groups.get(&key).cloned() {
            Some(list) => {
                cx.push(&list, &[v])?;
            }
            None => {
                let list = cx.array(vec![v]);
                if groups.set(key, list).is_err() {
                    return Err(cx.range_error("Map maximum size exceeded"));
                }
            }
        }
        Ok(true)
    })?;
    Ok(cx.new_instance_with(&MAP, MapData(groups)))
}

/// Runs `f` on the table of `this`, a map, or raises the TypeError of `method` called on
/// something else. `f` runs inside the borrow: it must not drop a handle the caller needs.
fn with_map<R>(cx: &mut Cx, this: &Handle, method: &str, f: impl FnOnce(&mut Table) -> R) -> Result<R, Throw> {
    match cx.with_data(this, |m: &mut MapData| f(&mut m.0)) {
        Some(r) => Ok(r),
        None => Err(incompatible(cx, method, this)),
    }
}

/// `get(key)`: the value of `key`, undefined when the map has none.
pub fn get(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = with_map(cx, this, "Map.prototype.get", |t| t.get(args.get(0)).cloned())?;
    Ok(v.unwrap_or_else(Handle::undefined))
}

/// `set(key, value)`: the map, with `key`'s value replaced or a new entry at the end.
pub fn set(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (k, v) = (args.get(0).clone(), args.get(1).clone());
    // The value replaced is released here, after the borrow.
    match with_map(cx, this, "Map.prototype.set", |t| t.set(k, v))? {
        Ok(_replaced) => Ok(this.clone()),
        Err(_) => Err(cx.range_error("Map maximum size exceeded")),
    }
}

/// `has(key)`.
pub fn has(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(with_map(cx, this, "Map.prototype.has", |t| t.has(args.get(0)))?))
}

/// `delete(key)`: whether there was an entry for `key`, which is removed.
pub fn delete(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let removed = with_map(cx, this, "Map.prototype.delete", |t| t.delete(args.get(0)))?;
    Ok(Handle::bool(removed.is_some()))
}

/// `clear()`: removes every entry.
pub fn clear(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let removed = with_map(cx, this, "Map.prototype.clear", |t| t.clear())?;
    drop(removed);
    Ok(Handle::undefined())
}

/// `get size`: the number of entries.
pub fn size(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(with_map(cx, this, "get Map.prototype.size", |t| t.len())? as i64))
}

/// `forEach(callbackfn, thisArg)`: `callbackfn(value, key, map)` for each entry, in order, as
/// JS walks it: an entry the callback adds is visited, one it deletes before the walk gets
/// there is not.
pub fn for_each(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cursor = with_map(cx, this, "Map.prototype.forEach", |t| t.cursor())?;
    let f = crate::callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    loop {
        let entry = cx.with_data(this, |m: &mut MapData| m.0.next(&cursor).map(|(k, v)| (k.clone(), v.clone())));
        let Some(Some((k, v))) = entry else { return Ok(Handle::undefined()) };
        cx.call(f, this_arg, &[v, k, this.clone()])?;
    }
}

/// A new iterator over the map `this`.
fn iterator(cx: &mut Cx, this: &Handle, kind: Kind, method: &str) -> Result<Handle, Throw> {
    let cursor = with_map(cx, this, method, |t| t.cursor())?;
    Ok(cx.new_object_with(Intrinsic::MapIteratorPrototype, MapIterator { map: Some(this.clone()), cursor, kind }))
}

/// `entries()`, also `[Symbol.iterator]()`: an iterator of `[key, value]` arrays.
pub fn entries(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    iterator(cx, this, Kind::Entries, "Map.prototype.entries")
}

/// `keys()`: an iterator of the keys.
pub fn keys(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    iterator(cx, this, Kind::Keys, "Map.prototype.keys")
}

/// `values()`: an iterator of the values.
pub fn values(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    iterator(cx, this, Kind::Values, "Map.prototype.values")
}

/// `%MapIteratorPrototype%.next()`: the next key, value or `[key, value]`; once past the last
/// entry the iterator lets go of the map and stays done.
pub fn iterator_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let state = cx.with_data(this, |it: &mut MapIterator| it.map.clone().map(|m| (m, it.cursor.clone(), it.kind)));
    let Some(state) = state else { return Err(incompatible(cx, "Map Iterator.prototype.next", this)) };
    let Some((map, cursor, kind)) = state else { return Ok(cx.iter_result(Handle::undefined(), true)) };
    let step = cx.with_data(&map, |m: &mut MapData| {
        m.0.next(&cursor).map(|(k, v)| match kind {
            Kind::Keys => (k.clone(), None),
            Kind::Values => (v.clone(), None),
            Kind::Entries => (k.clone(), Some(v.clone())),
        })
    });
    match step.flatten() {
        Some((v, None)) => Ok(cx.iter_result(v, false)),
        Some((k, Some(v))) => {
            let pair = cx.array(vec![k, v]);
            Ok(cx.iter_result(pair, false))
        }
        None => {
            let map = cx.with_data(this, |it: &mut MapIterator| it.map.take());
            drop(map);
            Ok(cx.iter_result(Handle::undefined(), true))
        }
    }
}
