//! `Object`: the constructor, its statics (`keys`, `values`, `entries`, `assign`,
//! `fromEntries`, `groupBy`, `getOwnPropertySymbols`, `getPrototypeOf`, `hasOwn`, `is`; the ones
//! that see attributes, prototypes and closed objects are `object_define.rs`'s) and
//! `Object.prototype` (`hasOwnProperty`, `isPrototypeOf`, `propertyIsEnumerable`, `toString`,
//! `valueOf`). A key is ToPropertyKey of its argument: a string, or a symbol as it is. The ones
//! that take an iterable (`fromEntries`, `groupBy`) drive it with `Cx::iterate`.
//!
//! `Object.prototype` is the realm's root (`Intrinsic::ObjectPrototype`): plain objects, arrays,
//! functions, class instances and the other prototypes inherit from it, so `({}).hasOwnProperty`
//! and `String(o)` find these methods as JS does. ToObject of a primitive returns it as it is
//! where only its properties are read (`to_object`), and makes its wrapper object
//! (`wrapper.rs`) where the object itself is the result (`Object(1)`, `Object.assign` onto one).

use crate::{array, coercible, message_text, object_define, to_object};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, StrBuf, Table, Throw, WellKnown};

pub static OBJECT: Class = Class {
    name: "Object",
    constructor: object,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::ObjectPrototype),
};

pub const STATICS: Table = Table {
    methods: &[
        ("assign", assign, 2),
        ("create", object_define::create, 2),
        ("defineProperties", object_define::define_properties, 2),
        ("defineProperty", object_define::define_property, 3),
        ("entries", entries, 1),
        ("freeze", object_define::freeze, 1),
        ("fromEntries", from_entries, 1),
        ("getOwnPropertyDescriptor", object_define::get_own_property_descriptor, 2),
        ("getOwnPropertyDescriptors", object_define::get_own_property_descriptors, 1),
        ("getOwnPropertyNames", object_define::get_own_property_names, 1),
        ("getOwnPropertySymbols", get_own_property_symbols, 1),
        ("getPrototypeOf", get_prototype_of, 1),
        ("groupBy", group_by, 2),
        ("hasOwn", has_own, 2),
        ("is", is, 2),
        ("isExtensible", object_define::is_extensible, 1),
        ("isFrozen", object_define::is_frozen, 1),
        ("isSealed", object_define::is_sealed, 1),
        ("keys", keys, 1),
        ("preventExtensions", object_define::prevent_extensions, 1),
        ("seal", object_define::seal, 1),
        ("setPrototypeOf", object_define::set_prototype_of, 2),
        ("values", values, 1),
    ],
    ..Table::EMPTY
};

pub const PROTOTYPE: Table = Table {
    methods: &[
        ("hasOwnProperty", has_own_property, 1),
        ("isPrototypeOf", is_prototype_of, 1),
        ("propertyIsEnumerable", property_is_enumerable, 1),
        ("toLocaleString", to_locale_string, 0),
        ("toString", to_string, 0),
        ("valueOf", value_of, 0),
    ],
    ..Table::EMPTY
};

/// ToObject where the result is the object itself: a primitive's wrapper (`wrapper.rs`). Every
/// caller passes a primitive that is neither undefined nor null, which has one.
fn wrapper(cx: &mut Cx, v: &Handle, what: &str) -> Handle {
    crate::wrapper::wrap(cx, v).unwrap_or_else(|| panic!("{what}: no wrapper object for {v:?}"))
}

/// `Object(value)` and `new Object(value)`: a new plain object for undefined or null, the value
/// itself when it is an object.
pub fn object(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    // A subclass's `super()`: a new object with the subclass's prototype, whatever is passed.
    if cx.is_construct() {
        let nt = cx.new_target();
        if !cx.is_native(&nt, object) {
            return Ok(cx.new_instance(&OBJECT));
        }
    }
    let v = args.get(0);
    if v.is_nullish() {
        return Ok(cx.object());
    }
    if !v.is_object() {
        return Ok(wrapper(cx, v, "Object()"));
    }
    Ok(v.clone())
}

// ---------------------------------------------------------------------------------------------
// The statics

/// `Object.keys(o)`: the names of its own enumerable properties, in JS's order.
pub fn keys(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let keys = cx.own_keys(o);
    Ok(cx.array(keys))
}

/// The values of `o`'s own enumerable properties, with their names when `pairs`.
fn own_values(cx: &mut Cx, o: &Handle, pairs: bool) -> Result<Handle, Throw> {
    let keys = cx.own_keys(o);
    let mut out = Vec::with_capacity(keys.len());
    for k in keys {
        // A getter run for an earlier key may have deleted this one or made it non-enumerable.
        let Some(v) = cx.get_own_enumerable(o, &k)? else { continue };
        out.push(if pairs { cx.array(vec![k, v]) } else { v });
    }
    Ok(cx.array(out))
}

/// `Object.values(o)`: the values of its own enumerable properties.
pub fn values(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    own_values(cx, o, false)
}

/// `Object.entries(o)`: `[name, value]` for each of its own enumerable properties.
pub fn entries(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    own_values(cx, o, true)
}

/// `Object.assign(target, ...sources)`: copies each source's own enumerable properties onto
/// `target` (a Set each, so an array target takes elements), the symbol-keyed ones after the
/// others; undefined and null sources are skipped. Returns `target`.
pub fn assign(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let to = to_object(cx, args.get(0))?;
    let wrapped;
    let to = if to.is_object() {
        to
    } else {
        wrapped = wrapper(cx, to, "Object.assign");
        &wrapped
    };
    for from in args.iter().skip(1) {
        if from.is_nullish() {
            continue;
        }
        let mut keys = cx.own_keys(from);
        keys.extend(cx.own_symbols(from, true));
        for k in keys {
            let Some(v) = cx.get_own_enumerable(from, &k)? else { continue };
            cx.set_key(to, &k, &v)?;
        }
    }
    Ok(to.clone())
}

/// `Object.fromEntries(iterable)`: an object with a property for each `[key, value]` entry the
/// iterable gives (`Cx::iterate`, which closes it when an entry is no object or reading one
/// throws).
pub fn from_entries(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let it = args.get(0);
    if it.is_nullish() {
        // V8's text, for null too.
        return Err(cx.type_error("undefined is not iterable"));
    }
    let method = iterable_method(cx, it)?;
    let o = cx.object();
    cx.iterate(it, method, |cx, entry| {
        if !entry.is_object() {
            return Err(not_entry(cx, &entry));
        }
        let key = cx.get_index(&entry, 0)?;
        let value = cx.get_index(&entry, 1)?;
        // ToPropertyKey, then CreateDataPropertyOrThrow: a definition, which runs no setter
        // Object.prototype could have and makes `__proto__` an own property.
        let key = cx.to_property_key(&key)?;
        cx.create_data_property(&o, &key, &value)?;
        Ok(true)
    })?;
    Ok(o)
}

/// The iterator method of `items` (an iterable argument), or V8's TypeError when it has none.
pub(crate) fn iterable_method(cx: &mut Cx, items: &Handle) -> Result<Handle, Throw> {
    let method = cx.get_key(items, &Handle::well_known(WellKnown::Iterator))?;
    if !method.is_callable() {
        let what = cx.describe(items);
        return Err(cx.type_error(&format!("{what} is not iterable (cannot read property Symbol(Symbol.iterator))")));
    }
    Ok(method)
}

/// `Object.groupBy(items, callbackfn)`: an object without a prototype whose property `k` is the
/// array of the items for which `callbackfn(item, index)` gave the key `k` (ToPropertyKey), the
/// items in their order and the keys in the order they first came (integer keys ascending, as an
/// object orders them).
pub fn group_by(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let items = coercible(cx, args.get(0), "Object.groupBy")?;
    let f = args.get(1);
    if !f.is_callable() {
        let text = message_text(cx, f)?;
        return Err(cx.type_error(&format!("{text} is not a function")));
    }
    let method = iterable_method(cx, items)?;
    let groups = cx.object_without_prototype();
    let mut k = 0;
    cx.iterate(items, method, |cx, v| {
        let key = cx.call(f, &Handle::undefined(), &[v.clone(), Handle::integer(k)])?;
        k += 1;
        let key = cx.to_property_key(&key)?;
        if cx.has_own(&groups, &key)? {
            let list = cx.get_key(&groups, &key)?;
            cx.push(&list, &[v])?;
        } else {
            let list = cx.array(vec![v]);
            cx.create_data_property(&groups, &key, &list)?;
        }
        Ok(true)
    })?;
    Ok(groups)
}

/// `Object.getOwnPropertySymbols(o)`: the symbols among its own keys, enumerable or not, in the
/// order they were added (ToObject first: a primitive has none).
pub fn get_own_property_symbols(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let symbols = cx.own_symbols(o, false);
    Ok(cx.array(symbols))
}

pub(crate) fn not_entry(cx: &mut Cx, v: &Handle) -> Throw {
    match message_text(cx, v) {
        Ok(text) => cx.type_error(&format!("Iterator value {text} is not an entry object")),
        Err(t) => t,
    }
}

/// `Object.getPrototypeOf(o)`: ToObject, then its prototype (a primitive's is its class's),
/// null for `Object.prototype`.
pub fn get_prototype_of(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    Ok(cx.prototype_of(o).unwrap_or_else(Handle::null))
}

/// `Object.hasOwn(o, key)`: whether `o` has an own property named `key` (ToObject first, then
/// ToPropertyKey).
pub fn has_own(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let key = cx.to_property_key(args.get(1))?;
    Ok(Handle::bool(cx.has_own(o, &key)?))
}

/// `Object.is(a, b)`: SameValue (NaN is NaN, -0 is not 0).
pub fn is(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(args.get(0).same_value(args.get(1))))
}

// ---------------------------------------------------------------------------------------------
// Object.prototype

/// `hasOwnProperty(key)`: `Object.hasOwn(this, key)`, with the key converted before `this`.
pub fn has_own_property(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let key = cx.to_property_key(args.get(0))?;
    let o = to_object(cx, this)?;
    Ok(Handle::bool(cx.has_own(o, &key)?))
}

/// `isPrototypeOf(v)`: whether `this` is on `v`'s prototype chain (false for a primitive `v`,
/// before `this` is checked).
pub fn is_prototype_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(0);
    if !v.is_object() {
        return Ok(Handle::bool(false));
    }
    let o = to_object(cx, this)?.clone();
    let mut p = cx.prototype_of(v);
    while let Some(q) = p {
        if q.strict_equals(&o) {
            return Ok(Handle::bool(true));
        }
        p = cx.prototype_of(&q);
    }
    Ok(Handle::bool(false))
}

/// `propertyIsEnumerable(key)`: whether `this` has an own enumerable property named `key` (the
/// key converted before `this`).
pub fn property_is_enumerable(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let key = cx.to_property_key(args.get(0))?;
    let o = to_object(cx, this)?;
    let keys = if key.is_symbol() { cx.own_symbols(o, true) } else { cx.own_keys(o) };
    Ok(Handle::bool(keys.iter().any(|k| k.strict_equals(&key))))
}

/// `toLocaleString()`: `this.toString()` (Invoke: the method read from `this`, a primitive's from
/// its prototype).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let this = coercible(cx, this, "Object.prototype.toLocaleString")?;
    let f = cx.get(this, tsundere_core::native::Name::TO_STRING)?;
    if !f.is_callable() {
        let what = cx.describe(&f);
        return Err(cx.type_error(&format!("{what} is not a function")));
    }
    cx.call(&f, this, &[])
}

/// `toString()`: `[object Tag]`: the value's `[Symbol.toStringTag]` when that is a string, else
/// the tag of what `this` is ("Undefined", "Null", "Array", "Function", "Error", the primitives'
/// "String", "Number", "Boolean", "Date", else "Object").
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    tag_string(cx, this)
}

/// `[object Tag]` for `this` (Object.prototype.toString's steps; Array.prototype.toString falls
/// back on it).
pub(crate) fn tag_string(cx: &mut Cx, this: &Handle) -> Result<Handle, Throw> {
    let builtin = if this.is_undefined() {
        return cx.string("[object Undefined]");
    } else if this.is_null() {
        return cx.string("[object Null]");
    } else if matches!(this.proxy_target(), Some((_, true))) {
        // IsArray of a revoked proxy, in V8's words for this method.
        return Err(cx.type_error("Cannot perform 'Object.prototype.toString' on a proxy that has been revoked"));
    } else if cx.is_array(this)? {
        "Array"
    } else if this.is_callable() {
        "Function"
    } else if this.is_error() {
        "Error"
    } else if this.is_string() {
        "String"
    } else if this.is_number() {
        "Number"
    } else if this.is_bool() {
        "Boolean"
    } else if crate::date::is_date(cx, this) {
        "Date"
    } else if let Some(p) = crate::wrapper::unbox(cx, this) {
        if p.is_string() {
            "String"
        } else if p.is_number() {
            "Number"
        } else if p.is_bool() {
            "Boolean"
        } else {
            "Object"
        }
    } else {
        builtin_tag(cx, this)
    };
    let tag = cx.get_key(this, &Handle::well_known(WellKnown::ToStringTag))?;
    let mut b = StrBuf::default();
    b.push_str("[object ");
    match tag.as_units() {
        Some(u) => b.push_units(u),
        None => b.push_str(builtin),
    }
    b.push_str("]");
    cx.string_from(&b)
}

/// The tag an object has without a `[Symbol.toStringTag]`: "Object", except for some of the
/// realm's prototypes. `Array.prototype` is an array in JS, `String.prototype`,
/// `Number.prototype` and `Boolean.prototype` wrappers of "", 0 and false, which they are not in
/// the VM.
fn builtin_tag(cx: &mut Cx, o: &Handle) -> &'static str {
    if !o.is_builtin() {
        return if crate::regexp::is_regexp_object(cx, o) { "RegExp" } else { "Object" };
    }
    if o.strict_equals(&cx.class_prototype(&array::ARRAY)) {
        return "Array";
    }
    for (class, tag) in [(&crate::string::STRING, "String"), (&crate::number::NUMBER, "Number"), (&crate::boolean::BOOLEAN, "Boolean")] {
        if o.strict_equals(&cx.class_prototype(class)) {
            return tag;
        }
    }
    "Object"
}

/// `valueOf()`: ToObject(this), which is `this` for an object.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    if !o.is_object() {
        return Ok(wrapper(cx, o, "Object.prototype.valueOf"));
    }
    Ok(o.clone())
}
