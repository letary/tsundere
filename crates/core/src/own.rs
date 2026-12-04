//! Own properties as the builtins and `for..in` see them: the own enumerable keys in JS's order
//! (EnumerableOwnProperties: `Object.keys`, `JSON.stringify`, spread, an object pattern's rest;
//! every own key, hidden ones too, is `descriptor::own_property_keys`),
//! the symbols among the keys (`Object.getOwnPropertySymbols`, what a copy takes after the
//! names), HasOwnProperty, the keys `for..in` visits, and where a lookup continues
//! (`getPrototypeOf`).
//!
//! Enumerability is the shape's (`shape::HIDDEN`): what a builtin's table defines, a class's
//! methods and statics, a prototype's `constructor`, a constructor's `prototype` and an error's
//! `message` are hidden; everything a program adds by assignment or in a literal is not. An
//! array's elements and a string's units are enumerable, `length` is not, and a function's
//! `length` and `name` (read from the function, never stored) are not either.
//!
//! JS's order: the integer keys ascending, then the other names in the order they were added.

use crate::func;
use crate::js::Js;
use crate::object::{Array, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, Native, Obj, incref, is_function_kind, lookup};
use crate::realm;
use crate::rt::{self, ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE, HIDDEN, Shape};
use crate::string::{self, Units, convert};
use crate::value::Value;
use crate::shape::TOMBSTONE;

/// The index an atom names, when it is a canonical array index ("0", "12").
fn atom_index(atom: u32) -> Option<u32> {
    convert::index_of_units(Units::Narrow(rt::atom_wtf8(atom)))
}

/// The keys of a shape in JS's order (integer keys ascending, then the others as they were
/// added), each with whether it is enumerable.
pub(crate) unsafe fn ordered_keys(shape: *const Shape) -> Vec<(u32, bool)> {
    unsafe {
        let keys = &(*shape).keys;
        let mut ints: Vec<(u32, u32, bool)> = Vec::new();
        let mut named = Vec::with_capacity(keys.len());
        for (i, &k) in keys.iter().enumerate() {
            // A dictionary shape's deleted slots are no keys, and a symbol is not one of the
            // keys `Object.keys`, `for..in` and JSON list (a copy takes them after these:
            // `symbol_keys`).
            if k == TOMBSTONE || rt::is_symbol_key(k) {
                continue;
            }
            let enumerable = (*shape).flag(i) & HIDDEN == 0;
            match atom_index(k) {
                Some(n) => ints.push((n, k, enumerable)),
                None => named.push((k, enumerable)),
            }
        }
        if ints.is_empty() {
            return named;
        }
        ints.sort_unstable();
        ints.into_iter().map(|(_, k, e)| (k, e)).chain(named).collect()
    }
}

/// The symbol keys of a shape in the order they were added (they come after every string key
/// in JS's order of own keys), each with whether it is enumerable; the internal ones
/// (`rt::is_internal_key`) are no property a program can see and are left out.
pub(crate) unsafe fn symbol_keys(shape: *const Shape) -> Vec<(u32, bool)> {
    unsafe {
        let keys = &(*shape).keys;
        let mut out = Vec::new();
        for (i, &k) in keys.iter().enumerate() {
            if k != TOMBSTONE && rt::is_symbol_key(k) && !rt::is_internal_key(k) {
                out.push((k, (*shape).flag(i) & HIDDEN == 0));
            }
        }
        out
    }
}

/// The symbols that key `x`'s own properties (immediates: no counts), in the order they were
/// added; only the enumerable ones when `enumerable` (`Object.assign`, spread), all of them for
/// `Object.getOwnPropertySymbols`. A primitive has none.
pub(crate) unsafe fn own_symbols(x: Value, enumerable: bool) -> Vec<Value> {
    unsafe {
        let x = crate::proxy::target_of(x);
        if !x.is_object() {
            return Vec::new();
        }
        symbol_keys((*x.ptr::<Obj>()).shape).into_iter().filter(|(_, e)| *e || !enumerable).map(|(k, _)| Value::symbol(k)).collect()
    }
}

/// Whether a shape has a property `for..in` would visit.
unsafe fn has_enumerable(shape: *const Shape) -> bool {
    unsafe { (*shape).keys.iter().enumerate().any(|(i, k)| *k != TOMBSTONE && !rt::is_symbol_key(*k) && (*shape).flag(i) & HIDDEN == 0) }
}

/// How many indices `x` has as own properties: an array's elements, a string's units.
unsafe fn indices(x: Value) -> usize {
    unsafe {
        if x.is_string() {
            convert::length(x)
        } else if x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY {
            (*x.ptr::<Array>()).len as usize
        } else if let Some((_, len)) = crate::typedarray::info(x) {
            len
        } else {
            0
        }
    }
}

/// Whether index `i` (below `indices(x)`) is an array's hole: no property of it.
unsafe fn is_hole(x: Value, i: usize) -> bool {
    unsafe { x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY && !crate::object::array_has(x.ptr::<Array>(), i as u32) }
}

/// An index as a property key string (owned).
fn index_string(i: usize) -> Value {
    rt::atom_string(convert::number_key(i as f64))
}

/// The names of `x`'s own enumerable properties, as strings (owned), in JS's order: an array's
/// or a string's indices, then (an object's, a function's) its properties that are not hidden. A
/// number or a boolean has none.
pub(crate) unsafe fn own_keys(x: Value) -> Vec<Value> {
    unsafe {
        // A proxy's keys are its target's (`proxy.rs`).
        let x = crate::proxy::target_of(x);
        let mut out: Vec<Value> = (0..indices(x)).filter(|i| !is_hole(x, *i)).map(index_string).collect();
        if x.is_object() {
            out.extend(ordered_keys((*x.ptr::<Obj>()).shape).into_iter().filter(|(_, e)| *e).map(|(k, _)| rt::atom_string(k)));
        }
        out
    }
}

/// HasOwnProperty(x, ToPropertyKey(key)), on the value as it is (ToObject is the caller's step):
/// an array's or a string's indices and `length`, an object's or a function's properties, a
/// function's `length` and `name`, a constructor's `prototype` (made or not). `Err`: the key's
/// conversion raised.
pub(crate) unsafe fn has_own(js: Js, x: Value, key: Value) -> Result<bool, convert::Stop> {
    unsafe {
        let x = crate::proxy::target_of(x);
        let n = indices(x);
        if n > 0 || x.is_string() || (x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY) {
            if let Some(i) = convert::array_index(key) {
                return Ok((i as usize) < n && !is_hole(x, i as usize));
            }
        }
        // A number that is no index of a typed array is no property of it.
        if crate::typedarray::info(x).is_some() && crate::typedarray::numeric_key(key) == Some(None) {
            return Ok(false);
        }
        // A key never interned is no property's (`existing_key`).
        let Some(atom) = convert::existing_key(js, key)? else { return Ok(false) };
        if !x.is_object() {
            return Ok(x.is_string() && atom == ATOM_LENGTH);
        }
        let o = x.ptr::<Obj>();
        if (*(*o).shape).find(atom).is_some() {
            return Ok(true);
        }
        let kind = (*o).hdr.kind;
        Ok(match kind {
            KIND_ARRAY => atom == ATOM_LENGTH,
            _ if is_function_kind(kind) && (atom == ATOM_LENGTH || atom == ATOM_NAME) => !func::gone(o, atom),
            KIND_NATIVE => atom == ATOM_PROTOTYPE && (*(o as *mut Native)).prototype != Value::UNDEFINED,
            KIND_CLOSURE => atom == ATOM_PROTOTYPE && func::is_constructor(x),
            _ => false,
        })
    }
}

/// The object a property lookup on `x` continues with after `x`'s own properties (owned): an
/// object's or a function's prototype, String / Number / Boolean.prototype for a primitive;
/// `None` when there is none (an object with a null prototype, undefined, null).
pub(crate) unsafe fn prototype_of(x: Value) -> Option<Value> {
    unsafe {
        let x = crate::proxy::target_of(x);
        let p = if x.is_string() {
            realm::string_prototype()
        } else if x.is_object() {
            (*(*x.ptr::<Obj>()).shape).proto
        } else if x.to_f64().is_some() || x == Value::TRUE || x == Value::FALSE || x.is_symbol() || x.is_bigint() {
            realm::number_or_boolean_prototype(x)
        } else {
            core::ptr::null_mut()
        };
        if p.is_null() {
            return None;
        }
        let v = Value::object(p as *const Header);
        incref(v);
        Some(v)
    }
}

/// The keys `for..in` visits, as strings (owned): the own enumerable ones, then those of each
/// prototype that no object before it on the chain had, enumerable or not (a hidden property
/// shadows one further up, as in JS).
pub(crate) unsafe fn for_in_keys(x: Value) -> Vec<Value> {
    unsafe {
        let x = crate::proxy::target_of(x);
        let mut out: Vec<Value> = (0..indices(x)).filter(|i| !is_hole(x, *i)).map(index_string).collect();
        if !x.is_object() {
            return out;
        }
        let start = x.ptr::<Obj>();
        let mut holder = start;
        while !holder.is_null() {
            let shape = (*holder).shape;
            // The builtin prototypes at the end of every chain have nothing to visit.
            if holder == start || has_enumerable(shape) {
                for (atom, enumerable) in ordered_keys(shape) {
                    if enumerable && !shadowed(start, holder, atom) {
                        out.push(rt::atom_string(atom));
                    }
                }
            }
            holder = (*shape).proto;
        }
        out
    }
}

/// Whether an object before `holder` on the chain from `start` has the property `atom`.
unsafe fn shadowed(start: *mut Obj, holder: *mut Obj, atom: u32) -> bool {
    unsafe {
        let mut o = start;
        while o != holder {
            if (*(*o).shape).find(atom).is_some() {
                return true;
            }
            o = (*(*o).shape).proto;
        }
        false
    }
}

/// Whether `x` still has the property `k` (a key string `for_in_keys` made) on itself or its
/// chain: `delete` or a shorter array can take one away while the loop runs.
pub(crate) unsafe fn still_has(x: Value, k: Value) -> bool {
    unsafe {
        let x = crate::proxy::target_of(x);
        if !x.is_object() {
            return true;
        }
        let o = x.ptr::<Obj>();
        if (*o).hdr.kind == KIND_ARRAY
            && let Some(n) = convert::array_index(k)
        {
            return n < (*(o as *mut Array)).len;
        }
        if let Some((_, len)) = crate::typedarray::info(x)
            && let Some(n) = convert::array_index(k)
        {
            return (n as usize) < len;
        }
        string::find_atom(k.ptr()).is_some_and(|atom| lookup(o, atom).is_some())
    }
}
