//! Wrapper objects: `new Number(1)`, `new String("a")`, `new Boolean(false)`, `Object("a")`,
//! `Object(Symbol())`, `Object(1n)`.
//!
//! A wrapper is an instance of its class that carries the primitive as native data (`Boxed`).
//! It is an ordinary object in every other way: `typeof` says "object", it is truthy, and a
//! conversion goes through its `valueOf` / `toString`, which are the prototype's and read the
//! primitive back (`unbox`). Programs almost never make one on purpose; they are here so that
//! code written to the letter of the language (and test262) runs.
//!
//! What a wrapper of a string does not have yet: its characters as index properties
//! (`new String("ab")[0]` is undefined; its `length` is there). ToObject inside the builtins
//! still passes a primitive through as it is (`to_object`): what they read of it, its wrapper
//! would give.

use crate::string;
use tsundere_core::native::{Cx, Descriptor, Handle, Trace};

/// A wrapper's data: the primitive it wraps.
pub(crate) struct Boxed(pub Handle);

impl Trace for Boxed {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.0);
    }
}

/// The primitive inside `v`, when `v` is a wrapper object.
pub(crate) fn unbox(cx: &mut Cx, v: &Handle) -> Option<Handle> {
    if !v.is_object() {
        return None;
    }
    cx.with_data(v, |b: &mut Boxed| b.0.clone())
}

/// A wrapper of the string `s`, an instance of whatever is being constructed (`new String`).
pub(crate) fn new_string(cx: &mut Cx, s: Handle) -> Handle {
    let len = s.as_units().map_or(0, |u| u.len());
    let w = cx.new_instance_with(&string::STRING, Boxed(s));
    define_length(cx, &w, len);
    w
}

/// A String wrapper's `length`: read-only, hidden and fixed, as a String object's is.
fn define_length(cx: &mut Cx, w: &Handle, len: usize) {
    let desc = Descriptor {
        value: Some(Handle::integer(len as i64)),
        writable: Some(false),
        enumerable: Some(false),
        configurable: Some(false),
        ..Descriptor::default()
    };
    // A new object takes any property: nothing can fail (the key is a string made here).
    if let Ok(key) = cx.string("length") {
        let _ = cx.define_property(w, &key, &desc, false);
    }
}

/// ToObject of a primitive: a number, a string, a boolean, a symbol or a BigInt. `None` for
/// anything else (an object is itself, undefined and null have none).
pub(crate) fn wrap(cx: &mut Cx, v: &Handle) -> Option<Handle> {
    if v.is_number() {
        Some(cx.new_object_with(tsundere_core::native::Intrinsic::NumberPrototype, Boxed(v.clone())))
    } else if v.is_bool() {
        Some(cx.new_object_with(tsundere_core::native::Intrinsic::BooleanPrototype, Boxed(v.clone())))
    } else if v.is_symbol() {
        Some(cx.new_object_with(tsundere_core::native::Intrinsic::SymbolPrototype, Boxed(v.clone())))
    } else if v.is_bigint() {
        Some(cx.new_object_with(tsundere_core::native::Intrinsic::BigIntPrototype, Boxed(v.clone())))
    } else if v.is_string() {
        let len = v.as_units().map_or(0, |u| u.len());
        let w = cx.new_object_with(tsundere_core::native::Intrinsic::StringPrototype, Boxed(v.clone()));
        define_length(cx, &w, len);
        Some(w)
    } else {
        None
    }
}

