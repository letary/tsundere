//! `WeakMap` and `WeakSet`, with no weak references: each instance has a name of its own that no
//! program can spell (`Cx::new_internal_name`, kept as its native data), and an entry is a
//! hidden property under that name **on the key object** (`Cx::define_hidden`; `get`, `has` and
//! `delete` read, test and delete it). So an entry dies with its key, which is what makes the
//! collection weak, and the collection holds nothing: a key can be freed whenever nothing else
//! holds it, and it releases the value then.
//!
//! What this costs, by design: an entry outlives a WeakMap that is gone for as long as its key
//! lives (it is a property no one can read any more), and the name is never freed (a symbol of
//! the VM's table, as every symbol). A key gets a new shape per collection it is in, and a value
//! that holds its own key is a cycle the reference counts do not free. A key is an object of any
//! kind (a function, an array, a typed array, a proxy: the entry is a named property of the
//! object's own, as a private field is, never the proxy's target's), or a symbol no registry
//! made: a symbol holds no property, so its entries are a list in the collection's own data,
//! which is no loss of weakness since no symbol is ever freed. `has`, `get` and `delete` of
//! anything else answer that there is no entry, as in JS.

use crate::collection::{adder, incompatible};
use crate::map::add_entries;
use crate::object::iterable_method;
use tsundere_core::native::{Args, Class, Cx, Handle, Name, Table, Throw};

pub static WEAK_MAP: Class = Class {
    name: "WeakMap",
    constructor: weak_map,
    length: 0,
    prototype: &WEAK_MAP_PROTOTYPE,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: None,
};

const WEAK_MAP_PROTOTYPE: Table = Table {
    methods: &[("delete", map_delete, 1), ("get", map_get, 1), ("has", map_has, 1), ("set", map_set, 2)],
    strings: &[("@@toStringTag", "WeakMap")],
    ..Table::EMPTY
};

pub static WEAK_SET: Class = Class {
    name: "WeakSet",
    constructor: weak_set,
    length: 0,
    prototype: &WEAK_SET_PROTOTYPE,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: None,
};

const WEAK_SET_PROTOTYPE: Table = Table {
    methods: &[("add", set_add, 1), ("delete", set_delete, 1), ("has", set_has, 1)],
    strings: &[("@@toStringTag", "WeakSet")],
    ..Table::EMPTY
};

/// A WeakMap's native data: the name its entries are under, and the entries whose key is a
/// symbol (no symbol is ever freed, so holding one changes nothing a program can see).
struct WeakMapData {
    name: Name,
    symbols: Vec<(Handle, Handle)>,
}

/// A WeakSet's.
struct WeakSetData {
    name: Name,
    symbols: Vec<Handle>,
}

impl tsundere_core::native::Trace for WeakMapData {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        for (_, v) in &self.symbols {
            visit(v);
        }
    }
}

impl tsundere_core::native::Trace for WeakSetData {}

/// "WeakMap" or "WeakSet" when `v` is one: what an inspector names (`inspect`).
pub(crate) fn weak_class(cx: &mut Cx, v: &Handle) -> Option<&'static str> {
    if cx.with_data(v, |_: &mut WeakMapData| ()).is_some() {
        return Some("WeakMap");
    }
    cx.with_data(v, |_: &mut WeakSetData| ()).map(|_| "WeakSet")
}

/// `new WeakMap(iterable)`: entries added through the new map's `set`.
pub fn weak_map(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor WeakMap requires 'new'"));
    }
    let name = cx.new_internal_name()?;
    let m = cx.new_instance_with(&WEAK_MAP, WeakMapData { name, symbols: Vec::new() });
    let iterable = args.get(0);
    if iterable.is_nullish() {
        return Ok(m);
    }
    let set = adder(cx, &m, "set", "WeakMap")?;
    add_entries(cx, &m, iterable, &set)?;
    Ok(m)
}

/// `new WeakSet(iterable)`: values added through the new set's `add`.
pub fn weak_set(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor WeakSet requires 'new'"));
    }
    let name = cx.new_internal_name()?;
    let s = cx.new_instance_with(&WEAK_SET, WeakSetData { name, symbols: Vec::new() });
    let iterable = args.get(0);
    if iterable.is_nullish() {
        return Ok(s);
    }
    let add = adder(cx, &s, "add", "WeakSet")?;
    let method = iterable_method(cx, iterable)?;
    cx.iterate(iterable, method, |cx, v| {
        cx.call(&add, &s, &[v])?;
        Ok(true)
    })?;
    Ok(s)
}

fn map_name(cx: &mut Cx, this: &Handle, method: &str) -> Result<Name, Throw> {
    match cx.with_data(this, |d: &mut WeakMapData| d.name) {
        Some(n) => Ok(n),
        None => Err(incompatible(cx, &format!("WeakMap.prototype.{method}"), this)),
    }
}

fn set_name(cx: &mut Cx, this: &Handle, method: &str) -> Result<Name, Throw> {
    match cx.with_data(this, |d: &mut WeakSetData| d.name) {
        Some(n) => Ok(n),
        None => Err(incompatible(cx, &format!("WeakSet.prototype.{method}"), this)),
    }
}

/// CanBeHeldWeakly(v) (ECMA-262 9.13) for an entry to be added: an object, or a symbol no
/// registry made (`Symbol.for`'s are not); a TypeError with `message` for anything else.
fn check_key(cx: &mut Cx, v: &Handle, message: &str) -> Result<(), Throw> {
    if v.is_object() || (v.is_symbol() && cx.symbol_key_for(v).is_undefined()) {
        return Ok(());
    }
    Err(cx.type_error(message))
}

/// `set(key, value)`: the map, with `key`'s entry set to `value`.
pub fn map_set(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = map_name(cx, this, "set")?;
    let (key, value) = (args.get(0), args.get(1));
    check_key(cx, key, "Invalid value used as weak map key")?;
    if key.is_symbol() {
        let old = cx.with_data(this, |d: &mut WeakMapData| match d.symbols.iter_mut().find(|(k, _)| k.strict_equals(key)) {
            Some((_, v)) => Some(core::mem::replace(v, value.clone())),
            None => {
                d.symbols.push((key.clone(), value.clone()));
                None
            }
        });
        drop(old);
        return Ok(this.clone());
    }
    cx.define_hidden(key, name, value);
    Ok(this.clone())
}

/// `get(key)`: `key`'s value, undefined when it has no entry.
pub fn map_get(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = map_name(cx, this, "get")?;
    let key = args.get(0);
    if key.is_symbol() {
        let v = cx.with_data(this, |d: &mut WeakMapData| d.symbols.iter().find(|(k, _)| k.strict_equals(key)).map(|(_, v)| v.clone()));
        return Ok(v.flatten().unwrap_or_else(Handle::undefined));
    }
    Ok(cx.own_data(key, name).unwrap_or_else(Handle::undefined))
}

/// `has(key)`.
pub fn map_has(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = map_name(cx, this, "has")?;
    let key = args.get(0);
    if key.is_symbol() {
        let has = cx.with_data(this, |d: &mut WeakMapData| d.symbols.iter().any(|(k, _)| k.strict_equals(key)));
        return Ok(Handle::bool(has == Some(true)));
    }
    Ok(Handle::bool(cx.own_data(key, name).is_some()))
}

/// `delete(key)`: whether `key` had an entry, which is removed.
pub fn map_delete(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = map_name(cx, this, "delete")?;
    let key = args.get(0);
    if key.is_symbol() {
        let removed = cx.with_data(this, |d: &mut WeakMapData| d.symbols.iter().position(|(k, _)| k.strict_equals(key)).map(|i| d.symbols.remove(i)));
        return Ok(Handle::bool(removed.flatten().is_some()));
    }
    Ok(Handle::bool(cx.delete_hidden(key, name)))
}

/// `add(value)`: the set, with `value` in it.
pub fn set_add(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = set_name(cx, this, "add")?;
    let v = args.get(0);
    check_key(cx, v, "Invalid value used in weak set")?;
    if v.is_symbol() {
        cx.with_data(this, |d: &mut WeakSetData| {
            if !d.symbols.iter().any(|k| k.strict_equals(v)) {
                d.symbols.push(v.clone());
            }
        });
        return Ok(this.clone());
    }
    cx.define_hidden(v, name, &Handle::bool(true));
    Ok(this.clone())
}

/// `has(value)`.
pub fn set_has(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = set_name(cx, this, "has")?;
    let v = args.get(0);
    if v.is_symbol() {
        let has = cx.with_data(this, |d: &mut WeakSetData| d.symbols.iter().any(|k| k.strict_equals(v)));
        return Ok(Handle::bool(has == Some(true)));
    }
    Ok(Handle::bool(cx.own_data(v, name).is_some()))
}

/// `delete(value)`: whether the set had `value`, which is removed.
pub fn set_delete(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let name = set_name(cx, this, "delete")?;
    let v = args.get(0);
    if v.is_symbol() {
        let removed = cx.with_data(this, |d: &mut WeakSetData| d.symbols.iter().position(|k| k.strict_equals(v)).map(|i| d.symbols.remove(i)));
        return Ok(Handle::bool(removed.flatten().is_some()));
    }
    Ok(Handle::bool(cx.delete_hidden(v, name)))
}
