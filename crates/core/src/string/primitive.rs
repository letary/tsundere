//! ToPrimitive: an object where a primitive is needed calls its `[Symbol.toPrimitive]` method
//! with the hint's name ("default", "number", "string") when it has one, and otherwise the
//! program's `toString` / `valueOf` (OrdinaryToPrimitive): `valueOf` first for a number (and for
//! `+`, the default hint), `toString` first for a string. The first one that is callable and
//! returns a primitive gives the result; a method that returns an object is passed over; none at
//! all is a TypeError. What `[Symbol.toPrimitive]` returns must be a primitive.
//!
//! `[Symbol.toPrimitive]` is looked for only once a program has given some object one
//! (`Runtime::hooks`), so a conversion of an object costs what it did until then. The lookup
//! could find only the realm's, on `Symbol.prototype`, which is on the chain of no object but
//! `Symbol.prototype` itself (and one a program makes with it as its prototype): converting
//! that goes to its `valueOf` instead (a known difference: the TypeError names `valueOf`).
//!
//! The realm's `Object.prototype.toString` / `valueOf`, `Array.prototype.toString`,
//! `Error.prototype.toString`, ... are found like the program's own methods and called. A realm
//! without `Object.prototype` (an embedder's) has no `toString` for a plain object: there an
//! absent `toString` is the object's fixed text (`Prim::Default`, which `convert` writes:
//! `[object Object]`, an array's join, a function's text, `Error.prototype.toString`), and an
//! absent `valueOf` is passed over. With `Object.prototype`, an object that finds neither (its
//! prototype null) is a TypeError, as in JS.

use super::convert::{self, Stop};
use crate::js::Js;
use crate::object::{Header, Obj, decref, decref_if_heap, is_function_kind, lookup};
use crate::property::read_slot;
use crate::rt::{self, ATOM_TO_STRING, ATOM_VALUE_OF};
use crate::value::Value;

/// What the conversion asks for: ToPrimitive's hint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// `+`, which concatenates or adds: valueOf first.
    Default,
    Number,
    String,
}

/// An object's primitive value.
pub(crate) enum Prim {
    /// The primitive a method returned (owned).
    Value(Value),
    /// `toString` is the realm's default: the object's fixed text.
    Default,
}

/// Whether `v` can be called: a function of any kind.
pub(crate) fn callable(v: Value) -> bool {
    v.is_object() && is_function_kind(unsafe { (*v.ptr::<Header>()).kind })
}

/// ToPrimitive(o, hint) of an object: its `[Symbol.toPrimitive]` method's result, or
/// OrdinaryToPrimitive. `Err`: an exception is pending.
///
/// # Safety
///
/// `o` is a live object (the caller keeps it alive across the calls).
#[inline]
pub(crate) unsafe fn from_object(js: Js, o: Value, hint: Hint) -> Result<Prim, Stop> {
    unsafe {
        // A proxy's `get` trap can answer for the symbol without any object having it.
        if (rt::hooked(rt::HOOK_TO_PRIMITIVE) || crate::proxy::is_proxy(o))
            && let Some(p) = exotic(js, o, hint)?
        {
            return Ok(Prim::Value(p));
        }
        ordinary(js, o, hint)
    }
}

/// ToPrimitive's own step: `o[Symbol.toPrimitive](hint)` when the method is there (undefined and
/// null are its absence), which must be callable and return a primitive (owned).
#[cold]
#[inline(never)]
unsafe fn exotic(js: Js, o: Value, hint: Hint) -> Result<Option<Value>, Stop> {
    unsafe {
        // A proxy answers through its `get` trap; any other object by its own chain.
        let f = if crate::proxy::is_proxy(o) {
            crate::interp::get_atom(js, o, rt::SYM_TO_PRIMITIVE)
        } else {
            let Some((holder, slot)) = lookup(o.ptr::<Obj>(), rt::SYM_TO_PRIMITIVE) else { return Ok(None) };
            read_slot(js, holder, slot, o)
        };
        if f == Value::EXCEPTION {
            return Err(Stop);
        }
        if f == Value::UNDEFINED || f == Value::NULL {
            return Ok(None);
        }
        if !callable(f) {
            let msg = format!("{} is not a function", crate::error::describe_typed(f));
            decref_if_heap(f);
            js.type_error(&msg);
            return Err(Stop);
        }
        let name = rt::atom_string(rt::intern(match hint {
            Hint::Default => "default",
            Hint::Number => "number",
            Hint::String => "string",
        }));
        let r = js.call(f, o, &[name]);
        decref(name);
        decref(f);
        if r == Value::EXCEPTION {
            return Err(Stop);
        }
        if r.is_object() {
            decref(r);
            js.type_error("Cannot convert object to primitive value");
            return Err(Stop);
        }
        Ok(Some(r))
    }
}

/// OrdinaryToPrimitive(o, hint). `Err`: an exception is pending.
///
/// # Safety
///
/// `o` is a live object (the caller keeps it alive across the calls).
pub(crate) unsafe fn ordinary(js: Js, o: Value, hint: Hint) -> Result<Prim, Stop> {
    unsafe {
        let names = if hint == Hint::String { [ATOM_TO_STRING, ATOM_VALUE_OF] } else { [ATOM_VALUE_OF, ATOM_TO_STRING] };
        for atom in names {
            // Owned: a proxy's answer (its `get` trap), a getter's result, or the slot's value
            // with a count (the call may change the slot).
            let f = if crate::proxy::is_proxy(o) {
                crate::interp::get_atom(js, o, atom)
            } else {
                let Some((holder, slot)) = lookup(o.ptr::<Obj>(), atom) else {
                    if atom == ATOM_TO_STRING && (*crate::rt::rt()).object_proto.is_null() {
                        return Ok(Prim::Default);
                    }
                    continue;
                };
                read_slot(js, holder, slot, o)
            };
            if f == Value::EXCEPTION {
                return Err(Stop);
            }
            if !callable(f) {
                decref_if_heap(f);
                continue;
            }
            let r = js.call(f, o, &[]);
            decref(f);
            if r == Value::EXCEPTION {
                return Err(Stop);
            }
            if !r.is_object() {
                return Ok(Prim::Value(r));
            }
            decref(r);
        }
        js.type_error("Cannot convert object to primitive value");
        Err(Stop)
    }
}

/// ToPrimitive(v, hint): `v` itself when it is not an object, else what `from_object` finds (the
/// default text made into a string). Owned.
pub(crate) unsafe fn to_primitive(js: Js, v: Value, hint: Hint) -> Result<Value, Stop> {
    unsafe {
        if !v.is_object() {
            crate::object::incref_if_heap(v);
            return Ok(v);
        }
        match from_object(js, v, hint)? {
            Prim::Value(p) => Ok(p),
            Prim::Default => convert::default_string(js, v),
        }
    }
}
