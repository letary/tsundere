//! Named properties without a cache: a read for a receiver (what a getter gets as `this`), a
//! read on a primitive, a write to a plain object, a function or a typed array, and a write on
//! anything else (an array's names, a proxy, a primitive). The cached paths (`props.rs`) fall to
//! these when what they meet proves nothing, and so do the builtins' doors (`natives.rs`).

use super::props::{function_own, missing, proto_set};
use super::set;
use crate::error::{self, describe, describe_name};
use crate::func;
use crate::js::Js;
use crate::object::{Array, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, KIND_OBJECT, KIND_PROXY, Obj, incref_if_heap, is_function_kind};
use crate::property::{Def, add, define, read_slot, slot_ptr, write_accessor};
use crate::realm;
use crate::rt::{self, ATOM_LENGTH, ATOM_NAME, ATOM_PROTO, ATOM_PROTOTYPE, FIXED, HIDDEN, READONLY};
use crate::string::{self, convert};
use crate::value::Value;

/// `o[atom]` without a cache, read for `receiver` (what a getter gets as `this`: `o` itself, or the
/// primitive whose prototype `o` is). Owned, or `EXCEPTION`.
pub(super) unsafe fn get_named(js: Js, o: *mut Obj, atom: u32, receiver: Value) -> Value {
    unsafe {
        let kind = (*o).hdr.kind;
        if kind == KIND_PROXY {
            return crate::proxy::get_atom(js, Value::object(o as *const Header), atom, receiver);
        }
        if kind == crate::typedarray::KIND_TYPED
            && let Some(v) = crate::typedarray::named(o as *const crate::typedarray::Typed, atom)
        {
            return v;
        }
        if kind == KIND_ARRAY && atom == ATOM_LENGTH {
            return Value::int((*(o as *mut Array)).len as i32);
        }
        if let Some(slot) = (*(*o).shape).find(atom) {
            return read_slot(js, o, slot, receiver);
        }
        if let Some(v) = function_own(o, kind, atom) {
            return v;
        }
        match crate::object::lookup((*(*o).shape).proto, atom) {
            Some((holder, slot)) => read_slot(js, holder, slot, receiver),
            None => missing(o, kind, atom, receiver),
        }
    }
}

/// `x[atom]` on a value that is not an object. A string has its `length`, and String.prototype's
/// properties after it (its methods); a number has Number.prototype's, a boolean
/// Boolean.prototype's. Of undefined and null it is a TypeError.
#[cold]
#[inline(never)]
pub(super) unsafe fn get_primitive(js: Js, x: Value, atom: u32) -> Value {
    if x.is_string() {
        if atom == ATOM_LENGTH {
            return Value::int(convert::length(x) as i32);
        }
        let p = realm::string_prototype();
        return if p.is_null() { Value::UNDEFINED } else { unsafe { get_named(js, p, atom, x) } };
    }
    if x == Value::UNDEFINED || x == Value::NULL {
        let msg = format!("Cannot read properties of {} (reading '{}')", describe(x), describe_name(atom));
        return js.type_error(&msg);
    }
    if x.is_cell() {
        error::cell_leak();
    }
    // A symbol's description is its own; its methods are Symbol.prototype's.
    if x.is_symbol() && atom == rt::ATOM_DESCRIPTION {
        return match rt::symbol_description(x.symbol_key()) {
            Some(d) => crate::build::string(&d),
            None => Value::UNDEFINED,
        };
    }
    // A number, a boolean, a symbol or a BigInt: as for a string, uncached (a primitive has no
    // shape to guard on).
    let p = realm::number_or_boolean_prototype(x);
    if p.is_null() { Value::UNDEFINED } else { unsafe { get_named(js, p, atom, x) } }
}

/// `o[atom] = v` (borrowed) on a plain object or a function, without a cache: an own data property
/// is overwritten, an own accessor's setter called; else an inherited accessor's setter is called,
/// or the object gets a new data property. A read-only property raises a TypeError (strict mode),
/// own or inherited: one so marked (a class's `prototype`, a frozen object's), a function's
/// `length` and `name`, a native's `prototype`; so does an add to an object that is not
/// extensible. `UNDEFINED`, or `EXCEPTION`.
pub(super) unsafe fn set_named(js: Js, o: *mut Obj, atom: u32, v: Value) -> Value {
    unsafe {
        let x = Value::object(o as *const Header);
        let shape = (*o).shape;
        if let Some(slot) = (*shape).find(atom) {
            if (*shape).is_accessor(slot) {
                return write_accessor(js, *slot_ptr(o, slot), x, atom, v);
            }
            if (*shape).flag(slot) & READONLY != 0 {
                return read_only(js, x, atom);
            }
            // A struct's field (`structs.rs`) holds a number of its kind: anything else is
            // converted first (ToNumber can run the program's code, which may have changed the
            // object), then written again as the number.
            if let Some(kind) = crate::structs::kind(shape, slot) {
                return match crate::structs::value_of_kind(kind, v) {
                    Some(n) => {
                        *slot_ptr(o, slot) = n;
                        Value::UNDEFINED
                    }
                    None => match convert::to_number(js, v) {
                        Ok(n) => set_named(js, o, atom, Value::number(n)),
                        Err(_) => Value::EXCEPTION,
                    },
                };
            }
            incref_if_heap(v);
            set(slot_ptr(o, slot), v);
            return Value::UNDEFINED;
        }
        let kind = (*o).hdr.kind;
        if is_function_kind(kind) {
            if atom == ATOM_LENGTH || atom == ATOM_NAME || (kind == KIND_NATIVE && atom == ATOM_PROTOTYPE) {
                return read_only(js, x, atom);
            }
            // A constructor's own `prototype`, not made yet: it is hidden and not configurable,
            // like the one it replaces (a closed function has made it: `closing.rs`).
            if kind == KIND_CLOSURE && atom == ATOM_PROTOTYPE && func::is_constructor(x) {
                define(o, atom, v, Def::Data, HIDDEN | FIXED);
                return Value::UNDEFINED;
            }
        }
        match crate::property::inherited_guard(o, atom) {
            Some(Ok(pair)) => return write_accessor(js, *pair, x, atom, v),
            Some(Err(())) => return read_only(js, x, atom),
            None => {}
        }
        if atom == ATOM_PROTO
            && let Some(r) = proto_set(js, o, x, v)
        {
            return r;
        }
        if !(*shape).extensible {
            return not_extensible(js, atom);
        }
        incref_if_heap(v);
        add(o, atom, v, 0);
        Value::UNDEFINED
    }
}

/// The TypeError of a write to a read-only property (V8's message).
#[cold]
pub(super) unsafe fn read_only(js: Js, x: Value, atom: u32) -> Value {
    let msg = format!("Cannot assign to read only property '{}' of {}", describe_name(atom), unsafe { describe_object(x) });
    js.type_error(&msg)
}

/// The TypeError of an add to an object that is not extensible (V8's message).
#[cold]
pub(super) fn not_extensible(js: Js, atom: u32) -> Value {
    js.type_error(&format!("Cannot add property {}, object is not extensible", describe_name(atom)))
}

/// An object in a message about one of its properties: V8 quotes a function's text, and names
/// another object as `property::receiver_tag` does.
unsafe fn describe_object(x: Value) -> String {
    unsafe {
        if is_function_kind((*x.ptr::<Header>()).kind) {
            format!("function '{}'", describe(x))
        } else {
            format!("object '{}'", crate::property::receiver_tag(x))
        }
    }
}

/// `x[atom] = v` on anything but a plain object or an array's element: a function or a typed
/// array (`set_named`), an array's `length` (`elems::set_array_named`); a primitive raises a
/// TypeError (modules are strict code; V8's messages).
#[cold]
#[inline(never)]
pub(super) unsafe fn set_other(js: Js, x: Value, atom: u32, v: Value) -> Value {
    unsafe {
        if x.is_cell() {
            error::cell_leak();
        }
        if x.is_object() {
            let kind = (*x.ptr::<Header>()).kind;
            if kind == KIND_ARRAY {
                return super::elems::set_array_named(js, x.ptr(), atom, v);
            }
            if kind == KIND_PROXY {
                return crate::proxy::set_atom(js, x, atom, v);
            }
            if kind == KIND_OBJECT || is_function_kind(kind) {
                return set_named(js, x.ptr(), atom, v);
            }
            // A typed array's `length` & co. are its prototype's getters in JS (V8's message);
            // a number's text is an element (or nothing); any other name is a property of its
            // own.
            if kind == crate::typedarray::KIND_TYPED {
                if let Some(n) = crate::typedarray::numeric_atom(atom) {
                    let key = match n {
                        Some(i) => Value::integer(i as i64),
                        None => Value::number(f64::NAN),
                    };
                    return crate::typedarray::set_elem(js, x.ptr(), key, v).unwrap_or(Value::UNDEFINED);
                }
                if crate::typedarray::is_named(atom) {
                    let msg = format!("Cannot set property {} of [object Object] which has only a getter", describe_name(atom));
                    return js.type_error(&msg);
                }
                return set_named(js, x.ptr(), atom, v);
            }
        }
        // `Object.prototype.__proto__`'s setter, called with a primitive: it does nothing.
        if atom == ATOM_PROTO
            && !x.is_object()
            && let Some(p) = crate::own::prototype_of(x)
        {
            let found = crate::realm::inherits_object_prototype(p.ptr());
            crate::object::decref(p);
            if found {
                return Value::UNDEFINED;
            }
        }
        let name = describe_name(atom);
        // A string's units and its `length` exist and are read-only; anything else would be a
        // new property, which a primitive cannot take.
        let own = x.is_string()
            && (atom == ATOM_LENGTH
                || convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(atom))).is_some_and(|n| (n as usize) < convert::length(x)));
        let msg = if x == Value::UNDEFINED || x == Value::NULL {
            format!("Cannot set properties of {} (setting '{name}')", describe(x))
        } else if own {
            format!("Cannot assign to read only property '{name}' of string '{}'", describe(x))
        } else {
            let kind = if x.is_string() {
                "string"
            } else if x.is_symbol() {
                "symbol"
            } else if x.is_bigint() {
                "bigint"
            } else if x == Value::TRUE || x == Value::FALSE {
                "boolean"
            } else {
                "number"
            };
            format!("Cannot create property '{name}' on {kind} '{}'", describe(x))
        };
        js.type_error(&msg)
    }
}
