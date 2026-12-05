//! Properties beyond reading and writing a data slot: accessor properties (calling the getter or
//! the setter a slot holds), defining an own property (what a class, an object literal and a
//! class field do, which never calls a setter; refused as JS refuses it over a property that is
//! not configurable or on an object that is not extensible: `define_checked`), adding one,
//! deleting one, HasProperty (`in`), and the copy of own enumerable properties that object
//! spread makes. Attributes as the `Object` statics see them are `descriptor.rs`'s.
//!
//! An accessor property's slot holds an `object::Accessor` (the pair) and its shape says so
//! (`rt::ACCESSOR`); the inline caches cache data slots only, so the pair is read here and
//! nowhere else. Plain objects and functions have own properties (a function's are all in its
//! overflow array, at the same place as an object's: `object::Closure`).

use crate::error::describe_name;
use crate::js::Js;
use crate::object::{
    Accessor, Array, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, Native, Obj, Object, checked, decref, decref_if_heap,
    extra_cap, incref_if_heap, inline_slots, is_function_kind, lookup, new_accessor, slot_value, values_layout,
};
use crate::rt::{self, ACCESSOR, ATOM_CONSTRUCTOR, ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE, FIXED, HIDDEN, READONLY, Shape};
use crate::shape::DICT_LIMIT;
use crate::string::{self, convert};
use crate::value::Value;
use std::alloc::{alloc, dealloc, realloc};

/// Where slot `slot` of an object or a function is.
#[inline(always)]
pub(crate) unsafe fn slot_ptr(o: *mut Obj, slot: usize) -> *mut Value {
    unsafe {
        let cap = (*(*o).shape).inline_cap as usize;
        if slot < cap { inline_slots(o as *mut Object).add(slot) } else { (*(o as *mut Object)).extra.add(slot - cap) }
    }
}

/// The value of the property in `slot` of `holder`, read for `receiver`: a data property's value
/// with a count, or what its getter returns for `receiver` (undefined when it has none). Owned, or
/// `EXCEPTION`.
pub(crate) unsafe fn read_slot(js: Js, holder: *mut Obj, slot: usize, receiver: Value) -> Value {
    unsafe {
        let v = slot_value(holder, slot);
        if (*(*holder).shape).is_accessor(slot) {
            let get = (*v.ptr::<Accessor>()).get;
            return if get == Value::UNDEFINED { Value::UNDEFINED } else { js.call(get, receiver, &[]) };
        }
        incref_if_heap(v);
        v
    }
}

/// Writes `v` (borrowed) to an accessor property, whose pair is `pair`: its setter called with
/// `receiver` as `this`, or V8's TypeError when it has none. `UNDEFINED` or `EXCEPTION`.
pub(crate) unsafe fn write_accessor(js: Js, pair: Value, receiver: Value, atom: u32, v: Value) -> Value {
    unsafe {
        let set = (*pair.ptr::<Accessor>()).set;
        if set == Value::UNDEFINED {
            let msg = format!("Cannot set property {} of {} which has only a getter", describe_name(atom), object_tag(receiver));
            return js.type_error(&msg);
        }
        let r = js.call(set, receiver, &[v]);
        if r == Value::EXCEPTION {
            return r;
        }
        decref_if_heap(r);
        Value::UNDEFINED
    }
}

/// The accessor a write of `atom` meets on the prototype chain of `o` (which has no own `atom`):
/// the slot that holds the pair, when the first property of that name up the chain is an
/// accessor (`inherited_guard`'s `Ok`).
#[inline(always)]
pub(crate) unsafe fn inherited_accessor_slot(o: *mut Obj, atom: u32) -> Option<*mut Value> {
    unsafe { inherited_guard(o, atom).and_then(Result::ok) }
}

/// What a write of `atom` to `o` (which has no own `atom`) meets up the prototype chain when it
/// is not an add: the first property of that name there, when it is an accessor (`Ok`: the slot
/// that holds the pair, whose setter runs) or a read-only data property (`Err`: strict mode
/// makes the write a TypeError). Free while no shape has ever had either (`Runtime::accessors`).
#[inline(always)]
pub(crate) unsafe fn inherited_guard(o: *mut Obj, atom: u32) -> Option<Result<*mut Value, ()>> {
    unsafe {
        if !(*rt::rt()).accessors {
            return None;
        }
        let mut p = (*(*o).shape).proto;
        while !p.is_null() {
            let s = (*p).shape;
            if let Some(slot) = (*s).find(atom) {
                return match (*s).flag(slot) {
                    f if f & ACCESSOR != 0 => Some(Ok(slot_ptr(p, slot))),
                    f if f & READONLY != 0 => Some(Err(())),
                    _ => None,
                };
            }
            p = (*s).proto;
        }
        None
    }
}

/// How an object appears in V8's messages about one of its properties: an array as
/// `[object Array]`, a typed array by its tag (`[object Float32Array]`), any other as
/// `object_tag` names it.
pub(crate) unsafe fn receiver_tag(o: Value) -> String {
    unsafe {
        if o.is_object() && (*o.ptr::<Header>()).kind == KIND_ARRAY {
            return "[object Array]".to_string();
        }
        if let Some((elem, _)) = crate::typedarray::info(o) {
            return format!("[object {}]", elem.name());
        }
        object_tag(o)
    }
}

/// How an object appears in a message about it: `#<A>` for an object whose constructor (found as
/// a data property) is named `A`, `#<Object>` for one without.
pub(crate) unsafe fn object_tag(o: Value) -> String {
    unsafe {
        // A function: V8 shows its source, the VM its fixed text.
        if !o.is_object() || is_function_kind((*o.ptr::<Header>()).kind) {
            return crate::error::describe(o);
        }
        if let Some((h, slot)) = lookup(o.ptr(), ATOM_CONSTRUCTOR)
            && !(*(*h).shape).is_accessor(slot)
        {
            let c = slot_value(h, slot);
            if c.is_object() && is_function_kind((*c.ptr::<Header>()).kind) {
                let name = crate::func::function_name(c.ptr());
                let text = convert::display(name);
                decref(name);
                if !text.is_empty() {
                    return format!("#<{text}>");
                }
            }
        }
        "#<Object>".to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Adding and defining

/// Moves `o` to `shape`: its layout changed. For a prototype that moves the epoch (`shape.rs`,
/// "The prototype epoch"); every change of an existing object's shape goes through here, apart
/// from a cached add, which is never a prototype's.
#[inline]
pub(crate) unsafe fn reshape(o: *mut Obj, shape: *mut Shape) {
    unsafe {
        if (*(*o).shape).is_proto {
            crate::shape::bump_proto_epoch();
        }
        (*o).shape = shape;
    }
}

/// A dictionary shape was changed in place: for a prototype's that moves the epoch, as a change
/// of shape does (`reshape`).
#[inline]
pub(crate) unsafe fn dict_changed(shape: *const Shape) {
    unsafe {
        if (*shape).is_proto {
            crate::shape::bump_proto_epoch();
        }
    }
}

/// The fewest holes worth squeezing out of a dictionary object.
const SQUEEZE_MIN: usize = 32;

/// Deletes slot `slot` of a dictionary object: the slot stays as a hole, and when half of the
/// slots are holes they are squeezed out, so a run of deletes costs each one a constant.
unsafe fn dict_delete(o: *mut Obj, shape: *mut Shape, slot: usize) {
    unsafe {
        let removed = core::mem::replace(&mut *slot_ptr(o, slot), Value::UNDEFINED);
        (*shape).dict_delete(slot);
        dict_changed(shape);
        let n = (*shape).keys.len();
        let holes = (*shape).holes as usize;
        if holes >= SQUEEZE_MIN && holes * 2 >= n {
            let cap = (*shape).inline_cap as usize;
            let old = (*shape).dict_squeeze();
            let values: Vec<Value> = old.iter().map(|i| *slot_ptr(o, *i)).collect();
            let m = values.len();
            let obj = o as *mut Object;
            if n > cap {
                dealloc((*obj).extra as *mut u8, values_layout(extra_cap(n - cap)));
                (*obj).extra = core::ptr::null_mut();
            }
            if m > cap {
                let layout = values_layout(extra_cap(m - cap));
                (*obj).extra = checked(alloc(layout) as *mut Value, layout.size());
            }
            for (i, v) in values.into_iter().enumerate() {
                *slot_ptr(o, i) = v;
            }
            for i in m..cap {
                *inline_slots(obj).add(i) = Value::UNDEFINED;
            }
        }
        decref_if_heap(removed);
    }
}

/// Adds a property that `o` (a plain object, a function or an array) does not have: `v` is owned and goes
/// into the next slot, inline while there is room, else in the overflow array, and the object
/// moves to the child shape. The caller has refused the add when the object is not extensible
/// (`shape.rs`, "Closed objects"), unless the key is internal: no program sees it.
pub(crate) unsafe fn add(o: *mut Obj, atom: u32, v: Value, flags: u8) {
    unsafe {
        debug_assert!((*(*o).shape).extensible || rt::is_internal_key(atom), "an add to an object that is not extensible");
        // Every property a program gives an object is added here (a cached add replays a
        // transition made here first, and is never under a symbol): `Runtime::hooks`.
        if rt::is_symbol_key(atom) {
            rt::note_symbol_key(atom);
        } else if (o == (*rt::rt()).object_proto || (!(*rt::rt()).array_shape.is_null() && o == (*(*rt::rt()).array_shape).proto))
            && crate::string::convert::index_of_units(crate::string::Units::Narrow(rt::atom_wtf8(atom))).is_some()
        {
            (*rt::rt()).hooks |= rt::HOOK_INDEXED_PROTO;
        }
        let mut shape = (*o).shape as *mut Shape;
        // A table, not a record: from here its shape is its own (`shape.rs`, "Dictionary shapes").
        if !(*shape).dict && (*shape).keys.len() >= DICT_LIMIT {
            shape = Shape::to_dict(shape);
            reshape(o, shape);
        }
        let cap = (*shape).inline_cap as usize;
        let slot = (*shape).keys.len();
        if slot < cap {
            *inline_slots(o as *mut Object).add(slot) = v;
        } else {
            let obj = o as *mut Object;
            let n = slot - cap;
            if n == 0 {
                let layout = values_layout(extra_cap(1));
                (*obj).extra = checked(alloc(layout) as *mut Value, layout.size());
            } else if extra_cap(n + 1) != extra_cap(n) {
                let size = values_layout(extra_cap(n + 1)).size();
                (*obj).extra = checked(realloc((*obj).extra as *mut u8, values_layout(extra_cap(n)), size) as *mut Value, size);
            }
            *(*obj).extra.add(n) = v;
        }
        if (*shape).dict {
            (*shape).dict_add(atom, flags);
            dict_changed(shape);
        } else {
            reshape(o, if flags == 0 { Shape::child(shape, atom) } else { Shape::child_with(shape, atom, flags) });
        }
    }
}

/// What `define` makes of the property.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Def {
    Data,
    Getter,
    Setter,
}

/// Defines an own property of `o` (a plain object, a function or an array), as a class or an object literal
/// does: never through a setter. A data property gets `v` (borrowed); a getter or a setter becomes
/// that half of an accessor, keeping the other half when the property is an accessor already. What
/// was there is replaced: a data property redefined as an accessor (or the reverse) keeps its
/// slot, with its flags changed. `attrs`: `HIDDEN` (not enumerable), `READONLY` (for data),
/// `FIXED` (not configurable). Nothing is checked: a caller that defines what a program asks for
/// refuses first what JS refuses (`define_checked`, `descriptor.rs`).
pub(crate) unsafe fn define(o: *mut Obj, atom: u32, v: Value, def: Def, attrs: u8) {
    unsafe { define_found(o, atom, (*(*o).shape).find(atom), v, def, attrs) }
}

/// `define`, with the slot of `atom` in `o`'s shape already found (`None`: it has none).
unsafe fn define_found(o: *mut Obj, atom: u32, found: Option<usize>, v: Value, def: Def, attrs: u8) {
    unsafe {
        let flags = if def == Def::Data { attrs } else { ACCESSOR | (attrs & (HIDDEN | FIXED)) };
        incref_if_heap(v);
        let shape = (*o).shape as *mut Shape;
        let Some(slot) = found else {
            let value = match def {
                Def::Data => v,
                Def::Getter => new_accessor(v, Value::UNDEFINED),
                Def::Setter => new_accessor(Value::UNDEFINED, v),
            };
            add(o, atom, value, flags);
            return;
        };
        let p = slot_ptr(o, slot);
        let was_accessor = (*shape).is_accessor(slot);
        // A struct's field holds a number of its kind (`structs.rs`). No program's definition
        // reaches one (a field is `FIXED`: `define_checked` refuses it); a builtin's would store
        // a number, and anything else as ToNumber of a primitive gives it, NaN for the rest, no
        // code run.
        let field = if def == Def::Data { crate::structs::kind(shape, slot) } else { None };
        match def {
            Def::Data if field.is_some() => {
                let kind = field.unwrap();
                let n = match v.to_f64() {
                    Some(n) => n,
                    None if v.is_object() || v.is_symbol() || v.is_bigint() => f64::NAN,
                    None => convert::plain_number(v),
                };
                decref_if_heap(v);
                *p = crate::structs::of_kind(kind, n);
            }
            Def::Data => crate::interp::set(p, v),
            _ if was_accessor => {
                let pair = (*p).ptr::<Accessor>();
                crate::interp::set(if def == Def::Getter { &raw mut (*pair).get } else { &raw mut (*pair).set }, v);
            }
            Def::Getter => crate::interp::set(p, new_accessor(v, Value::UNDEFINED)),
            Def::Setter => crate::interp::set(p, new_accessor(Value::UNDEFINED, v)),
        }
        if (*shape).flag(slot) != flags {
            if (*shape).dict {
                (*shape).dict_reflag(slot, flags);
                dict_changed(shape);
            } else {
                reshape(o, Shape::reflag(shape, slot, flags));
            }
        }
    }
}

/// Why a definition a program asked for is refused: V8's TypeError for each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refused {
    /// The property is not configurable, and the definition would change it.
    Redefine,
    /// The property is new, and the object is not extensible.
    NotExtensible,
    /// A typed array's index past its length.
    BadIndex,
}

/// CreateDataPropertyOrThrow / DefinePropertyOrThrow of a property as a class field, a literal's
/// member and the builtins' CreateDataProperty define one (`define`, with `attrs`): refused when
/// the object has the property and it is not configurable (whatever the definition, it would
/// make it configurable), or does not and is not extensible. `None` once defined.
pub(crate) unsafe fn define_checked(o: *mut Obj, atom: u32, v: Value, def: Def, attrs: u8) -> Option<Refused> {
    unsafe {
        let shape = (*o).shape;
        let found = (*shape).find(atom);
        match found {
            Some(slot) if (*shape).flag(slot) & FIXED != 0 => return Some(Refused::Redefine),
            None if !(*shape).extensible && !rt::is_internal_key(atom) => return Some(Refused::NotExtensible),
            _ => {}
        }
        define_found(o, atom, found, v, def, attrs);
        None
    }
}

/// The TypeError of a refused definition of `atom` (V8's messages), `EXCEPTION`.
#[cold]
pub(crate) fn refused(js: Js, why: Refused, atom: u32) -> Value {
    let name = describe_name(atom);
    js.type_error(&match why {
        Refused::Redefine => format!("Cannot redefine property: {name}"),
        Refused::NotExtensible => format!("Cannot define property {name}, object is not extensible"),
        Refused::BadIndex => "Invalid typed array index".to_string(),
    })
}

// ---------------------------------------------------------------------------------------------
// Deleting

/// Removes the own property `atom` of `o` (a plain object, a function or an array), if it has one: the object
/// moves to the shape without it (`Shape::without`) and the slots after it move down; a
/// dictionary object's slot becomes a hole (`dict_delete`).
pub(crate) unsafe fn delete_own(o: *mut Obj, atom: u32) {
    unsafe {
        if let Some(slot) = (*(*o).shape).find(atom) {
            delete_slot(o, slot);
        }
    }
}

/// `delete_own` of the property in slot `slot` of `o`.
pub(crate) unsafe fn delete_slot(o: *mut Obj, slot: usize) {
    unsafe {
        let shape = (*o).shape as *mut Shape;
        if (*shape).dict {
            return dict_delete(o, shape, slot);
        }
        let n = (*shape).keys.len();
        let cap = (*shape).inline_cap as usize;
        let mut values: Vec<Value> = (0..n).map(|i| *slot_ptr(o, i)).collect();
        let removed = values.remove(slot);
        let obj = o as *mut Object;
        if n > cap {
            dealloc((*obj).extra as *mut u8, values_layout(extra_cap(n - cap)));
            (*obj).extra = core::ptr::null_mut();
        }
        if n - 1 > cap {
            let layout = values_layout(extra_cap(n - 1 - cap));
            (*obj).extra = checked(alloc(layout) as *mut Value, layout.size());
        }
        reshape(o, Shape::without(shape, slot));
        for (i, v) in values.into_iter().enumerate() {
            *slot_ptr(o, i) = v;
        }
        for i in (n - 1)..cap {
            *inline_slots(obj).add(i) = Value::UNDEFINED;
        }
        decref_if_heap(removed);
    }
}

// ---------------------------------------------------------------------------------------------
// HasProperty

/// HasProperty(o, atom) on an object: an own property or one up the prototype chain; an array's
/// elements and `length`; a function's `length`, `name` and (a constructor's) `prototype`, which
/// exist from its start even where the VM makes them on first read; `Object.prototype`'s
/// `__proto__` accessor, which has no slot (`interp/props.rs`).
pub(crate) unsafe fn has_property(o: *mut Obj, atom: u32) -> bool {
    unsafe {
        let kind = (*o).hdr.kind;
        if kind == KIND_ARRAY {
            if atom == ATOM_LENGTH {
                return true;
            }
            if let Some(i) = convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(atom))) {
                return crate::object::array_has(o as *mut Array, i) || lookup(o, atom).is_some();
            }
        }
        if is_function_kind(kind) && (atom == ATOM_LENGTH || atom == ATOM_NAME) {
            return true;
        }
        if atom == ATOM_PROTOTYPE
            && ((kind == KIND_NATIVE && (*(o as *mut Native)).prototype != Value::UNDEFINED)
                || (kind == KIND_CLOSURE && crate::func::is_constructor(Value::object(o as *const Header))))
        {
            return true;
        }
        let found = lookup(o, atom).is_some();
        if !found && atom == rt::ATOM_PROTO {
            return crate::realm::inherits_object_prototype(o);
        }
        found
    }
}

// ---------------------------------------------------------------------------------------------
// Object spread

/// CopyDataProperties(target, src, skip): every own enumerable property of `src` but the `skip`
/// keys defined on `target` (a new plain object) as a data property, in JS's order (integer keys
/// ascending, then the other names as they were added, then the symbols as they were added); a
/// getter runs. A string's units are its properties, an array's elements; undefined and null
/// have none. The keys are taken first: a getter that deletes a later property makes it
/// skipped. `UNDEFINED` or `EXCEPTION`.
pub(crate) unsafe fn copy_props(js: Js, target: *mut Obj, src: Value, skip: &[u32]) -> Value {
    unsafe {
        // A proxy's properties are copied from its target, without its traps (`proxy.rs`).
        let src = crate::proxy::target_of(src);
        if src.is_string() {
            let s = src.ptr::<string::Str>();
            for i in 0..string::len(s) {
                let key = convert::number_key(i as f64);
                if skip.contains(&key) {
                    continue;
                }
                let unit = string::unit_string(s, i);
                define(target, key, unit, Def::Data, 0);
                decref(unit);
            }
            return Value::UNDEFINED;
        }
        if !src.is_object() {
            return Value::UNDEFINED;
        }
        let o = src.ptr::<Obj>();
        if (*o).hdr.kind == KIND_ARRAY {
            let a = o as *mut Array;
            let n = (*a).len as usize;
            for i in 0..n {
                let key = convert::number_key(i as f64);
                // An element that is still there (a getter run by this copy may shorten the
                // array) and is no hole.
                if crate::object::array_has(a, i as u32) && !skip.contains(&key) {
                    let e = *(*a).elems.add(i);
                    define(target, key, e, Def::Data, 0);
                }
            }
        }
        let shape = (*o).shape;
        let keys = crate::own::ordered_keys(shape).into_iter().chain(crate::own::symbol_keys(shape));
        for (atom, _) in keys.filter(|(k, e)| *e && !skip.contains(k)) {
            let s = (*o).shape;
            let Some(slot) = (*s).find(atom) else { continue };
            if (*s).flag(slot) & HIDDEN != 0 {
                continue;
            }
            let v = read_slot(js, o, slot, src);
            if v == Value::EXCEPTION {
                return v;
            }
            define(target, atom, v, Def::Data, 0);
            decref_if_heap(v);
        }
        Value::UNDEFINED
    }
}
