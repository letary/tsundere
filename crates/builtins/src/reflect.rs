//! `Reflect`: the object operations as functions. Each checks that its target is an object
//! (V8's "Reflect.x called on non-object") and is then the operation itself: the `Object`
//! statics' doors (`object_define.rs` for descriptors), a call, a construction.
//!
//! Known differences: `Reflect.set` with the target as its receiver answers false only where the
//! property itself refuses the write (an own read-only property, an own accessor without a
//! setter); a write refused further away (a read-only property up the chain, an add to an
//! object that is not extensible) raises the TypeError an assignment raises. With another
//! receiver it is OrdinarySet to the letter (`Cx::set_with_receiver`).

use crate::object_define::{bad_prototype, from_descriptor, to_descriptor};
use tsundere_core::native::{Args, Cx, Handle, Integrity, Table, Throw};

pub const REFLECT: Table = Table {
    methods: &[
        ("apply", apply, 3),
        ("construct", construct, 2),
        ("defineProperty", define_property, 3),
        ("deleteProperty", delete_property, 2),
        ("get", get, 2),
        ("getOwnPropertyDescriptor", get_own_property_descriptor, 2),
        ("getPrototypeOf", get_prototype_of, 1),
        ("has", has, 2),
        ("isExtensible", is_extensible, 1),
        ("ownKeys", own_keys, 1),
        ("preventExtensions", prevent_extensions, 1),
        ("set", set, 3),
        ("setPrototypeOf", set_prototype_of, 2),
    ],
    strings: &[("@@toStringTag", "Reflect")],
    ..Table::EMPTY
};

/// The target, or V8's TypeError for `Reflect.<method>` on a primitive.
fn target<'a>(cx: &mut Cx, v: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if v.is_object() {
        return Ok(v);
    }
    Err(cx.type_error(&format!("Reflect.{method} called on non-object")))
}

/// CreateListFromArrayLike(list): its elements `0..length`.
fn list(cx: &mut Cx, list: &Handle) -> Result<Vec<Handle>, Throw> {
    if !list.is_object() {
        return Err(cx.type_error("CreateListFromArrayLike called on non-object"));
    }
    let n = cx.length_of_array_like(list)?;
    (0..n).map(|i| cx.get_index(list, i)).collect()
}

/// `Reflect.apply(f, thisArg, args)`: `f` called with `thisArg` and the elements of `args`.
pub fn apply(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let f = args.get(0);
    if !f.is_callable() {
        let text = crate::message_text(cx, f)?;
        let kind = if f.is_undefined() {
            "a undefined"
        } else if f.is_null() {
            "null"
        } else if f.is_string() {
            "a string"
        } else if f.is_number() {
            "a number"
        } else if f.is_bool() {
            "a boolean"
        } else if f.is_symbol() {
            "a symbol"
        } else {
            "an object"
        };
        return Err(cx.type_error(&format!("Function.prototype.apply was called on {text}, which is {kind} and not a function")));
    }
    let values = list(cx, args.get(2))?;
    cx.call(f, args.get(1), &values)
}

/// `Reflect.construct(f, args, newTarget = f)`: `new f(...args)` with `newTarget` as the new
/// target (the prototype of what is made is its `prototype`).
pub fn construct(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let f = args.get(0);
    let nt = if args.len() > 2 { args.get(2) } else { f };
    // The constructors are checked before the list is read, as in JS.
    if !cx.is_constructor(f) || !cx.is_constructor(nt) {
        let bad = if cx.is_constructor(f) { nt } else { f };
        let text = crate::message_text(cx, bad)?;
        return Err(cx.type_error(&format!("{text} is not a constructor")));
    }
    let values = list(cx, args.get(1))?;
    cx.construct(f, &values, nt)
}

/// `Reflect.defineProperty(o, key, attributes)`: whether the property was defined.
pub fn define_property(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "defineProperty")?;
    let key = cx.to_property_key(args.get(1))?;
    let d = to_descriptor(cx, args.get(2))?;
    Ok(Handle::bool(cx.define_property(o, &key, &d, false)?))
}

/// `Reflect.deleteProperty(o, key)`: whether the property is gone (false when it is not
/// configurable).
pub fn delete_property(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "deleteProperty")?;
    let key = cx.to_property_key(args.get(1))?;
    Ok(Handle::bool(cx.delete_property(o, &key)?))
}

/// `Reflect.get(o, key, receiver = o)`: `o[key]`, a getter called with `receiver` as `this`.
pub fn get(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "get")?;
    let key = cx.to_property_key(args.get(1))?;
    let receiver = if args.len() > 2 { args.get(2) } else { o };
    cx.get_with_receiver(o, &key, receiver)
}

/// `Reflect.getOwnPropertyDescriptor(o, key)`: as `Object.getOwnPropertyDescriptor`, on an
/// object only.
pub fn get_own_property_descriptor(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "getOwnPropertyDescriptor")?;
    let key = cx.to_property_key(args.get(1))?;
    match cx.own_property(o, &key)? {
        Some(d) => from_descriptor(cx, d),
        None => Ok(Handle::undefined()),
    }
}

/// `Reflect.getPrototypeOf(o)`: its prototype, or null.
pub fn get_prototype_of(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "getPrototypeOf")?;
    Ok(cx.prototype_of(o).unwrap_or_else(Handle::null))
}

/// `Reflect.has(o, key)`: `key in o`.
pub fn has(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "has")?;
    let key = cx.to_property_key(args.get(1))?;
    Ok(Handle::bool(cx.has_property(o, &key)?))
}

/// `Reflect.isExtensible(o)`.
pub fn is_extensible(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "isExtensible")?;
    Ok(Handle::bool(!cx.is_closed(o, Integrity::NoAdds)))
}

/// `Reflect.ownKeys(o)`: every own key, the strings in JS's order, then the symbols.
pub fn own_keys(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "ownKeys")?;
    let keys = cx.own_property_keys(o);
    Ok(cx.array(keys))
}

/// `Reflect.preventExtensions(o)`: true.
pub fn prevent_extensions(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "preventExtensions")?;
    cx.close(o, Integrity::NoAdds)?;
    Ok(Handle::bool(true))
}

/// `Reflect.set(o, key, v, receiver = o)`: `o[key] = v`, and whether it was written (see the
/// module comment for what answers false).
pub fn set(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "set")?;
    let key = cx.to_property_key(args.get(1))?;
    if args.len() > 3 && !args.get(3).strict_equals(o) {
        return Ok(Handle::bool(cx.set_with_receiver(o, &key, args.get(2), args.get(3))?));
    }
    if let Some(d) = cx.own_property(o, &key)?
        && (d.writable == Some(false) || (d.is_accessor() && d.set.as_ref().is_none_or(Handle::is_undefined)))
    {
        return Ok(Handle::bool(false));
    }
    cx.set_key(o, &key, args.get(2))?;
    Ok(Handle::bool(true))
}

/// `Reflect.setPrototypeOf(o, proto)`: whether the prototype was set.
pub fn set_prototype_of(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = target(cx, args.get(0), "setPrototypeOf")?;
    let proto = args.get(1);
    if !proto.is_object() && !proto.is_null() {
        return Err(bad_prototype(cx, proto));
    }
    Ok(Handle::bool(cx.set_prototype_of(o, proto, false)?))
}
