//! Property attributes as JS sees them, for the `Object` and `Reflect` statics (the doors are
//! `Cx`'s, `native/cx_define.rs`): an own property's descriptor ([[GetOwnProperty]]), a
//! definition checked as JS checks it ([[DefineOwnProperty]], ValidateAndApplyPropertyDescriptor),
//! every own key ([[OwnPropertyKeys]]), and a write for a receiver other than the object
//! (OrdinarySet: `set_with_receiver`). Closing an object and changing its prototype are
//! `closing.rs`'s.
//!
//! An ordinary property's attributes are its slot's flags (`shape.rs`): `HIDDEN` is not
//! enumerable, `READONLY` not writable, `FIXED` not configurable; the shape's `extensible` is the
//! object's. What a kind of object has without a slot is described as JS describes it:
//!
//! - a string's units (read-only, enumerable, not configurable) and its `length` (read-only,
//!   hidden, not configurable);
//! - an array's elements (writable, enumerable, configurable) and its `length` (writable, hidden,
//!   not configurable). Its elements and `length` keep those attributes but for an array closed
//!   whole (frozen, sealed, not extensible: `closing.rs`): a definition that would change them on
//!   one element, or make `length` alone read-only, is a TypeError (`error::unsupported`), since
//!   the element paths read and write without asking;
//! - a typed array's elements (writable, enumerable, configurable, the only attributes JS lets
//!   them have);
//! - a function's `length` and `name` (read-only, hidden, configurable) and a native
//!   constructor's `prototype` (read-only, hidden, not configurable). Defining `length` or
//!   `name`, and closing a function, first makes them slots holding what they read as, so their
//!   attributes can change; a constructor closure's `prototype`, made on first need (`func.rs`),
//!   is made then too. A closed function therefore has all three as slots, and nothing is added
//!   to it afterwards.
//!
//! A proxy is its target here, with no trap (`proxy.rs`).

use crate::func::{self, CTOR, GENERATOR};
use crate::js::Js;
use crate::native::Handle;
use crate::object::{
    Accessor, Array, Closure, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, Native, Obj, decref_if_heap,
    incref_if_heap, is_function_kind, new_accessor, slot_value,
};
use crate::property::{Def, Refused, add, define, dict_changed, reshape, slot_ptr};
use crate::proxy::target_of;
use crate::rt::{self, ACCESSOR, ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE, FIXED, HIDDEN, READONLY, Shape};
use crate::string::{self, convert};
use crate::typedarray::{self, KIND_TYPED};
use crate::value::Value;

/// A property descriptor: the fields a definition gives (a missing one is left as it is, or
/// takes JS's default for a new property), or all of a property's (a data property's `value`
/// and `writable`, an accessor's `get` and `set`, and both kinds' `enumerable` and
/// `configurable`). `get` and `set` are functions or undefined.
#[derive(Default, Clone, Debug)]
pub struct Descriptor {
    pub value: Option<Handle>,
    pub get: Option<Handle>,
    pub set: Option<Handle>,
    pub writable: Option<bool>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
}

impl Descriptor {
    /// IsAccessorDescriptor: it has `get` or `set`.
    pub fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }

    /// IsDataDescriptor: it has `value` or `writable`.
    pub fn is_data(&self) -> bool {
        self.value.is_some() || self.writable.is_some()
    }

    /// A data property's whole descriptor.
    fn data(value: Handle, writable: bool, enumerable: bool, configurable: bool) -> Descriptor {
        Descriptor { value: Some(value), writable: Some(writable), enumerable: Some(enumerable), configurable: Some(configurable), ..Descriptor::default() }
    }
}

/// A borrowed value as a handle of its own.
unsafe fn handle(v: Value) -> Handle {
    unsafe { incref_if_heap(v) };
    Handle::from_raw(v)
}

/// The descriptor of slot `slot` of `o`.
unsafe fn slot_descriptor(o: *mut Obj, slot: usize) -> Descriptor {
    unsafe {
        let f = (*(*o).shape).flag(slot);
        let v = slot_value(o, slot);
        let (enumerable, configurable) = (f & HIDDEN == 0, f & FIXED == 0);
        if f & ACCESSOR != 0 {
            let pair = v.ptr::<Accessor>();
            return Descriptor {
                get: Some(handle((*pair).get)),
                set: Some(handle((*pair).set)),
                enumerable: Some(enumerable),
                configurable: Some(configurable),
                ..Descriptor::default()
            };
        }
        Descriptor::data(handle(v), f & READONLY == 0, enumerable, configurable)
    }
}

/// The length of an array or a typed array: its indices are its own properties.
pub(crate) unsafe fn indexed_len(o: *mut Obj) -> Option<u32> {
    unsafe {
        match (*o).hdr.kind {
            KIND_ARRAY => Some((*(o as *mut Array)).len),
            KIND_TYPED => typedarray::info(Value::object(o as *const Header)).map(|(_, n)| n as u32),
            _ => None,
        }
    }
}

/// A constructor closure (or a generator function) whose `prototype` is not made yet: made now
/// (`func::make_prototype`), so that it is a slot.
pub(crate) unsafe fn make_lazy_prototype(o: *mut Obj) {
    unsafe {
        if (*o).hdr.kind == KIND_CLOSURE
            && !(*(o as *mut Closure)).proto.is_null()
            && func::flags(o) & (CTOR | GENERATOR) != 0
            && (*(*o).shape).find(ATOM_PROTOTYPE).is_none()
        {
            decref_if_heap(func::make_prototype(o));
        }
    }
}

/// A function's `length`, `name` and (a constructor's) `prototype` as slots, before it is closed:
/// what they read as, with the attributes JS gives them.
pub(crate) unsafe fn make_function_slots(o: *mut Obj) {
    unsafe {
        make_lazy_prototype(o);
        for atom in [ATOM_LENGTH, ATOM_NAME] {
            make_function_slot(o, atom);
        }
    }
}

/// A function's `length` or `name` as a slot (read-only, hidden), when it is not one yet.
unsafe fn make_function_slot(o: *mut Obj, atom: u32) {
    unsafe {
        if (*(*o).shape).find(atom).is_some() || func::gone(o, atom) {
            return;
        }
        let v = if atom == ATOM_LENGTH { func::function_length(o) } else { func::function_name(o) };
        define(o, atom, v, Def::Data, HIDDEN | READONLY);
        decref_if_heap(v);
    }
}

// ---------------------------------------------------------------------------------------------
// [[GetOwnProperty]]

/// The descriptor of `x`'s own property `key` (a property key: a string or a symbol, or an
/// index), `None` when it has none. A primitive other than a string has none.
pub(crate) unsafe fn own_property(js: Js, x: Value, key: Value) -> Result<Option<Descriptor>, convert::Stop> {
    unsafe {
        let x = target_of(x);
        if x.is_string() {
            let n = convert::length(x);
            if let Some(i) = convert::array_index(key) {
                return Ok(((i as usize) < n).then(|| Descriptor::data(Handle::from_raw(string::unit_string(x.ptr(), i as usize)), false, true, false)));
            }
            let length = convert::existing_key(js, key)? == Some(ATOM_LENGTH);
            return Ok(length.then(|| Descriptor::data(Handle::integer(n as i64), false, false, false)));
        }
        if !x.is_object() {
            return Ok(None);
        }
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        // A number that is no index of a typed array is no property of it.
        if kind == KIND_TYPED && typedarray::numeric_key(key) == Some(None) {
            return Ok(None);
        }
        if let Some(len) = indexed_len(o)
            && let Some(i) = convert::array_index(key)
        {
            if i >= len {
                return Ok(None);
            }
            let v = if kind == KIND_ARRAY {
                let v = *(*(o as *mut Array)).elems.add(i as usize);
                if v == Value::HOLE {
                    return Ok(None);
                }
                handle(v)
            } else {
                Handle::from_raw(typedarray::get_elem(o as *const typedarray::Typed, Value::int(i as i32)).unwrap_or(Value::UNDEFINED))
            };
            // A closed array's elements: not configurable once sealed, not writable once frozen.
            let closed = if kind == KIND_ARRAY { crate::object::array_closed(o as *const Array) } else { 0 };
            return Ok(Some(Descriptor::data(v, closed & crate::object::READ_ONLY == 0, true, closed & crate::object::SEALED == 0)));
        }
        let Some(atom) = convert::existing_key(js, key)? else { return Ok(None) };
        if kind == KIND_ARRAY && atom == ATOM_LENGTH {
            let writable = crate::object::array_closed(o as *const Array) & crate::object::READ_ONLY == 0;
            return Ok(Some(Descriptor::data(Handle::integer((*(o as *mut Array)).len as i64), writable, false, false)));
        }
        if atom == ATOM_PROTOTYPE {
            make_lazy_prototype(o);
        }
        if let Some(slot) = (*(*o).shape).find(atom) {
            return Ok(Some(slot_descriptor(o, slot)));
        }
        if is_function_kind(kind) {
            match atom {
                ATOM_LENGTH if !func::gone(o, atom) => return Ok(Some(Descriptor::data(Handle::from_raw(func::function_length(o)), false, false, true))),
                ATOM_NAME if !func::gone(o, atom) => return Ok(Some(Descriptor::data(Handle::from_raw(func::function_name(o)), false, false, true))),
                ATOM_PROTOTYPE if kind == KIND_NATIVE && (*(o as *mut Native)).prototype != Value::UNDEFINED => {
                    return Ok(Some(Descriptor::data(handle((*(o as *mut Native)).prototype), false, false, false)));
                }
                _ => {}
            }
        }
        Ok(None)
    }
}

// ---------------------------------------------------------------------------------------------
// [[Set]] for a receiver

/// `o.[[Set]](key, v, receiver)` as OrdinarySet does it (ECMA-262 10.1.9.2): whether the write was
/// done. The property is looked up on `o` and up its chain (a proxy there is its target, as
/// everywhere here); a data property found (or none) is written to the receiver, whose own
/// property is overwritten when it is a writable data property and made when it has none; an
/// accessor's setter is called with the receiver. `key` is a property key; `Err` when JS threw.
pub(crate) unsafe fn set_with_receiver(js: Js, o: Value, key: Value, v: Value, receiver: Value) -> Result<bool, convert::Stop> {
    unsafe {
        let mut at = handle(o);
        let found = loop {
            if let Some(d) = own_property(js, at.raw(), key)? {
                break Some(d);
            }
            match crate::own::prototype_of(at.raw()) {
                Some(p) => at = Handle::from_raw(p),
                None => break None,
            }
        };
        drop(at);
        let d = found.unwrap_or_else(|| Descriptor::data(Handle::undefined(), true, true, true));
        if d.is_accessor() {
            let Some(set) = d.set.filter(|s| !s.is_undefined()) else { return Ok(false) };
            let r = js.call(set.raw(), receiver, &[v]);
            if r == Value::EXCEPTION {
                return Err(convert::Stop);
            }
            decref_if_heap(r);
            return Ok(true);
        }
        if d.writable == Some(false) || !receiver.is_object() {
            return Ok(false);
        }
        let new = match own_property(js, receiver, key)? {
            Some(e) if e.is_accessor() || e.writable == Some(false) => return Ok(false),
            Some(_) => Descriptor { value: Some(handle(v)), ..Descriptor::default() },
            None => Descriptor::data(handle(v), true, true, true),
        };
        Ok(define_own(js, receiver, key, &new)?.is_none())
    }
}

// ---------------------------------------------------------------------------------------------
// [[OwnPropertyKeys]]

/// Every own key of `x` (owned): the indices ascending, then the other names in the order they
/// were added, then the symbols (no internal one); a function's `length`, `name` and
/// `prototype` come first among the names, as they are made first in JS. A primitive other
/// than a string has none.
pub(crate) unsafe fn own_property_keys(x: Value) -> Vec<Value> {
    unsafe {
        let x = target_of(x);
        let index = |i: u32| rt::atom_string(convert::number_key(i as f64));
        if x.is_string() {
            let mut out: Vec<Value> = (0..convert::length(x) as u32).map(index).collect();
            out.push(rt::atom_string(ATOM_LENGTH));
            return out;
        }
        if !x.is_object() {
            return Vec::new();
        }
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        let present = |i: &u32| kind != KIND_ARRAY || crate::object::array_has(o as *const Array, *i);
        let mut out: Vec<Value> = (0..indexed_len(o).unwrap_or(0)).filter(present).map(index).collect();
        if kind == KIND_ARRAY {
            out.push(rt::atom_string(ATOM_LENGTH));
        }
        make_lazy_prototype(o);
        let shape = (*o).shape;
        let names = crate::own::ordered_keys(shape);
        if is_function_kind(kind) {
            let first = [ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE];
            let is_int = |k: u32| convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(k))).is_some();
            out.extend(names.iter().filter(|(k, _)| is_int(*k)).map(|(k, _)| rt::atom_string(*k)));
            // One that was deleted and defined again is an ordinary property, listed where it
            // was added.
            for atom in [ATOM_LENGTH, ATOM_NAME] {
                if !func::gone(o, atom) {
                    out.push(rt::atom_string(atom));
                }
            }
            let first = first.map(|k| if k != ATOM_PROTOTYPE && func::gone(o, k) { u32::MAX } else { k });
            if (*shape).find(ATOM_PROTOTYPE).is_some() || (kind == KIND_NATIVE && (*(o as *mut Native)).prototype != Value::UNDEFINED) {
                out.push(rt::atom_string(ATOM_PROTOTYPE));
            }
            out.extend(names.iter().filter(|(k, _)| !is_int(*k) && !first.contains(k)).map(|(k, _)| rt::atom_string(*k)));
        } else {
            out.extend(names.iter().map(|(k, _)| rt::atom_string(*k)));
        }
        out.extend(crate::own::symbol_keys(shape).into_iter().map(|(k, _)| Value::symbol(k)));
        out
    }
}

// ---------------------------------------------------------------------------------------------
// [[DefineOwnProperty]]

/// Defines `x`'s own property `key` (a property key) as `d` says, as ValidateAndApplyPropertyDescriptor
/// does: `Ok(None)` once defined, `Ok(Some(why))` when JS refuses the definition, `Err` when
/// converting the key or a value threw. `x` is an object.
pub(crate) unsafe fn define_own(js: Js, x: Value, key: Value, d: &Descriptor) -> Result<Option<Refused>, convert::Stop> {
    unsafe {
        let x = target_of(x);
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        if kind == KIND_ARRAY
            && let Some(i) = convert::array_index(key)
        {
            return define_element(js, x, i, d);
        }
        if kind == KIND_TYPED
            && let Some(n) = typedarray::numeric_key(key)
        {
            // A number that is no index of it cannot be defined.
            let Some(i) = n else { return Ok(Some(Refused::BadIndex)) };
            return define_typed(js, x, i, d);
        }
        let atom = convert::property_key(js, key)?;
        if kind == KIND_ARRAY && atom == ATOM_LENGTH {
            return define_array_length(js, x, d);
        }
        if is_function_kind(kind) {
            if atom == ATOM_PROTOTYPE && kind == KIND_NATIVE && (*(o as *mut Native)).prototype != Value::UNDEFINED {
                // Read-only and not configurable: only what changes nothing is accepted.
                let current = Descriptor::data(handle((*(o as *mut Native)).prototype), false, false, false);
                return Ok(if compatible_with(&current, d) { None } else { Some(Refused::Redefine) });
            }
            if atom == ATOM_PROTOTYPE {
                make_lazy_prototype(o);
            } else if atom == ATOM_LENGTH || atom == ATOM_NAME {
                make_function_slot(o, atom);
            }
        }
        // A struct's field takes a number of its kind (`structs.rs`): a value is converted first
        // (ToNumber can run the program's code, which may have changed the object), then the
        // definition is made again with the number.
        if let Some(v) = &d.value
            && v.raw().to_f64().is_none()
            && let Some(slot) = (*(*o).shape).find(atom)
            && crate::structs::kind((*o).shape, slot).is_some()
        {
            let n = convert::to_number(js, v.raw())?;
            let d = Descriptor { value: Some(handle(Value::number(n))), ..d.clone() };
            return define_own(js, x, key, &d);
        }
        Ok(define_slot(o, atom, d))
    }
}

/// `define_own` of an index of an array: a definition that keeps the element writable,
/// enumerable and configurable, of an element or of an index that has none (a hole, or past the
/// length: the array grows, with holes between). Any other is a TypeError (`unsupported`: an
/// accessor as an element, an element with other attributes), which the array's element paths
/// could not keep: they read and write elements without asking.
unsafe fn define_element(js: Js, x: Value, i: u32, d: &Descriptor) -> Result<Option<Refused>, convert::Stop> {
    unsafe {
        let fresh = !crate::object::array_has(x.ptr::<Array>(), i);
        // A closed array: nothing new, and of what is there only what changes nothing (a sealed
        // one's element can still take a value).
        let closed = crate::object::array_closed(x.ptr::<Array>());
        if closed != 0 {
            use crate::object::{READ_ONLY, SEALED};
            if fresh {
                return Ok(Some(Refused::NotExtensible));
            }
            if closed & SEALED != 0 {
                let frozen = closed & READ_ONLY != 0;
                let current = Descriptor::data(handle(*(*x.ptr::<Array>()).elems.add(i as usize)), !frozen, true, false);
                if !compatible_with(&current, d) {
                    return Ok(Some(Refused::Redefine));
                }
                if frozen || d.value.is_none() {
                    return Ok(None);
                }
                // Sealed and writable: only the value is new.
                if crate::interp::set_elem_slow(js, x, Value::int(i as i32), d.value.as_ref().unwrap().raw()) == Value::EXCEPTION {
                    return Err(convert::Stop);
                }
                return Ok(None);
            }
        }
        if d.is_accessor() {
            (*js.vm).throw_unsupported("an accessor as an array's element");
            return Err(convert::Stop);
        }
        // A new element takes false for an attribute the definition leaves out.
        let kept = |b: Option<bool>| b.unwrap_or(!fresh);
        if !kept(d.writable) || !kept(d.enumerable) || !kept(d.configurable) {
            (*js.vm).throw_unsupported("an array's element that is not writable, enumerable and configurable");
            return Err(convert::Stop);
        }
        let v = match &d.value {
            Some(v) => v.raw(),
            None if fresh => Value::UNDEFINED,
            None => return Ok(None),
        };
        if crate::interp::set_elem_slow(js, x, Value::int(i as i32), v) == Value::EXCEPTION {
            return Err(convert::Stop);
        }
        Ok(None)
    }
}

/// `define_own` of an array's `length`: writable, hidden and not configurable it stays; a value
/// is set as an assignment sets it (ArraySetLength). A non-writable length on an array that is
/// not frozen is a TypeError (`unsupported`), and nothing of the definition is applied.
unsafe fn define_array_length(js: Js, x: Value, d: &Descriptor) -> Result<Option<Refused>, convert::Stop> {
    unsafe {
        if d.is_accessor() || d.configurable == Some(true) || d.enumerable == Some(true) {
            return Ok(Some(Refused::Redefine));
        }
        let frozen = crate::object::array_closed(x.ptr::<Array>()) & crate::object::READ_ONLY != 0;
        if frozen {
            // Only what changes nothing.
            let same = d.value.as_ref().is_none_or(|v| v.as_f64() == Some((*x.ptr::<Array>()).len as f64));
            return Ok(if d.writable != Some(true) && same { None } else { Some(Refused::Redefine) });
        }
        if d.writable == Some(false) {
            (*js.vm).throw_unsupported("an array's `length` made read-only while its elements are not (freeze the array)");
            return Err(convert::Stop);
        }
        if let Some(v) = &d.value
            && crate::interp::set_atom(js, x, ATOM_LENGTH, v.raw()) == Value::EXCEPTION
        {
            return Err(convert::Stop);
        }
        Ok(None)
    }
}

/// `define_own` of an index of a typed array (TypedArray's [[DefineOwnProperty]]): an element
/// below the length, written when the definition has a value, and refused any attribute but
/// writable, enumerable and configurable.
unsafe fn define_typed(js: Js, x: Value, i: u32, d: &Descriptor) -> Result<Option<Refused>, convert::Stop> {
    unsafe {
        let t = x.ptr::<typedarray::Typed>();
        if i >= (*t).len {
            return Ok(Some(Refused::BadIndex));
        }
        if d.configurable == Some(false) || d.enumerable == Some(false) || d.writable == Some(false) || d.is_accessor() {
            return Ok(Some(Refused::Redefine));
        }
        if let Some(v) = &d.value
            && typedarray::set_elem(js, t, Value::int(i as i32), v.raw()) == Some(Value::EXCEPTION)
        {
            return Err(convert::Stop);
        }
        Ok(None)
    }
}

/// ValidateAndApplyPropertyDescriptor on a property in a slot (or a new one) of a plain object,
/// a function or an array's names.
unsafe fn define_slot(o: *mut Obj, atom: u32, d: &Descriptor) -> Option<Refused> {
    unsafe {
        let shape = (*o).shape as *mut Shape;
        let Some(slot) = (*shape).find(atom) else {
            if !(*shape).extensible {
                return Some(Refused::NotExtensible);
            }
            // A new property: what the definition leaves out is false (undefined for a value).
            let attrs = attrs(d.enumerable.unwrap_or(false), d.configurable.unwrap_or(false));
            let (v, flags) = if d.is_accessor() {
                (new_accessor(owned(&d.get), owned(&d.set)), ACCESSOR | attrs)
            } else {
                (owned(&d.value), attrs | if d.writable.unwrap_or(false) { 0 } else { READONLY })
            };
            add(o, atom, v, flags);
            return None;
        };
        let current = slot_descriptor(o, slot);
        if !compatible_with(&current, d) {
            return Some(Refused::Redefine);
        }
        // A definition can replace what the realm made under a symbol that changes an operation
        // (`Date.prototype[Symbol.toPrimitive]` is read-only but configurable): from now on the
        // operation looks for it, as after an add (`Runtime::hooks`).
        if rt::is_symbol_key(atom) {
            rt::note_symbol_key(atom);
        }
        let cur = (*shape).flag(slot);
        let mut flags = cur;
        if let Some(e) = d.enumerable {
            flags = if e { flags & !HIDDEN } else { flags | HIDDEN };
        }
        if let Some(c) = d.configurable {
            flags = if c { flags & !FIXED } else { flags | FIXED };
        }
        let p = slot_ptr(o, slot);
        if d.is_accessor() && cur & ACCESSOR == 0 {
            // A data property becomes an accessor: what the definition leaves out is undefined.
            crate::interp::set(p, new_accessor(owned(&d.get), owned(&d.set)));
            flags = (flags & !READONLY) | ACCESSOR;
        } else if d.is_data() && cur & ACCESSOR != 0 {
            // An accessor becomes a data property: undefined, read-only unless said otherwise.
            crate::interp::set(p, owned(&d.value));
            flags = (flags & !ACCESSOR) | if d.writable == Some(true) { 0 } else { READONLY };
        } else if cur & ACCESSOR != 0 {
            let pair = (*p).ptr::<Accessor>();
            if d.get.is_some() {
                crate::interp::set(&raw mut (*pair).get, owned(&d.get));
            }
            if d.set.is_some() {
                crate::interp::set(&raw mut (*pair).set, owned(&d.set));
            }
        } else {
            if d.value.is_some() {
                match crate::structs::kind(shape, slot) {
                    // A struct's field: `define_own` converted the value to a number.
                    Some(kind) => *p = crate::structs::value_of_kind(kind, owned(&d.value)).unwrap_or(crate::structs::zero(kind)),
                    None => crate::interp::set(p, owned(&d.value)),
                }
            }
            if let Some(w) = d.writable {
                flags = if w { flags & !READONLY } else { flags | READONLY };
            }
        }
        if flags != cur {
            if (*shape).dict {
                (*shape).dict_reflag(slot, flags);
                dict_changed(shape);
            } else {
                reshape(o, Shape::reflag(shape, slot, flags));
            }
        }
        None
    }
}

/// The value of an optional field (owned): undefined when absent.
fn owned(v: &Option<Handle>) -> Value {
    v.clone().map_or(Value::UNDEFINED, Handle::into_raw)
}

/// The flags of what is enumerable and configurable.
fn attrs(enumerable: bool, configurable: bool) -> u8 {
    (if enumerable { 0 } else { HIDDEN }) | if configurable { 0 } else { FIXED }
}

/// Whether ValidateAndApplyPropertyDescriptor accepts `d` over the property `current` (a whole
/// descriptor): anything goes on a configurable property; a non-configurable one may only become
/// non-writable, or keep what it is.
fn compatible_with(current: &Descriptor, d: &Descriptor) -> bool {
    if current.configurable != Some(false) {
        return true;
    }
    if d.configurable == Some(true) || d.enumerable.is_some_and(|e| Some(e) != current.enumerable) {
        return false;
    }
    let same = |a: &Option<Handle>, b: &Option<Handle>| match (a, b) {
        (Some(a), Some(b)) => a.same_value(b),
        _ => true,
    };
    if current.is_accessor() {
        return !d.is_data() && same(&d.get, &current.get) && same(&d.set, &current.set);
    }
    if d.is_accessor() {
        return false;
    }
    current.writable == Some(true) || (d.writable != Some(true) && same(&d.value, &current.value))
}
