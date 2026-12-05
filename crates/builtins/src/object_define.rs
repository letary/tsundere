//! The `Object` statics that see property attributes, prototypes and closed objects:
//! `defineProperty`, `defineProperties`, `getOwnPropertyDescriptor(s)`, `getOwnPropertyNames`,
//! `create`, `setPrototypeOf`, `freeze` / `seal` / `preventExtensions` and their tests. The
//! meanings are the VM's (`Cx::own_property`, `define_property`, `close`, ...); here are the
//! spec's steps around them: ToPropertyDescriptor and FromPropertyDescriptor, the conversions,
//! the messages. `Reflect` (`reflect.rs`) shares the descriptor steps.
//!
//! Where the VM cannot represent what is asked, it is a TypeError that says so (`Cx::define_property`):
//! an array's `length` made read-only alone (a whole array is frozen, sealed or made
//! non-extensible), an element anything but writable, enumerable and configurable, an accessor as
//! an element.

use crate::{message_text, to_object};
use tsundere_core::native::{Args, Cx, Descriptor, Handle, Integrity, Throw};

/// The fields of a descriptor object, in the order ToPropertyDescriptor reads them.
const FIELDS: [&str; 6] = ["enumerable", "configurable", "value", "writable", "get", "set"];

/// ToPropertyDescriptor(attributes): the fields `attributes` has (own or inherited), read in the
/// spec's order; a getter or a setter must be callable or undefined, and an accessor cannot have
/// a value or `writable`.
pub(crate) fn to_descriptor(cx: &mut Cx, attributes: &Handle) -> Result<Descriptor, Throw> {
    if !attributes.is_object() {
        let text = message_text(cx, attributes)?;
        return Err(cx.type_error(&format!("Property description must be an object: {text}")));
    }
    let mut d = Descriptor::default();
    for field in FIELDS {
        let key = cx.string(field)?;
        if !cx.has_property(attributes, &key)? {
            continue;
        }
        let v = cx.get_key(attributes, &key)?;
        match field {
            "enumerable" => d.enumerable = Some(v.to_boolean()),
            "configurable" => d.configurable = Some(v.to_boolean()),
            "writable" => d.writable = Some(v.to_boolean()),
            "value" => d.value = Some(v),
            _ => {
                if !v.is_callable() && !v.is_undefined() {
                    let text = message_text(cx, &v)?;
                    let what = if field == "get" { "Getter" } else { "Setter" };
                    return Err(cx.type_error(&format!("{what} must be a function: {text}")));
                }
                if field == "get" {
                    d.get = Some(v);
                } else {
                    d.set = Some(v);
                }
            }
        }
    }
    if d.is_accessor() && d.is_data() {
        let tag = cx.object_tag(attributes);
        return Err(cx.type_error(&format!(
            "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute, {tag}"
        )));
    }
    Ok(d)
}

/// FromPropertyDescriptor(d): an object with the fields `d` has, in the spec's order (`value`,
/// `writable`, `get`, `set`, `enumerable`, `configurable`).
pub(crate) fn from_descriptor(cx: &mut Cx, d: Descriptor) -> Result<Handle, Throw> {
    let o = cx.object();
    let fields = [
        ("value", d.value),
        ("writable", d.writable.map(Handle::bool)),
        ("get", d.get),
        ("set", d.set),
        ("enumerable", d.enumerable.map(Handle::bool)),
        ("configurable", d.configurable.map(Handle::bool)),
    ];
    for (name, v) in fields {
        if let Some(v) = v {
            let key = cx.string(name)?;
            cx.create_data_property(&o, &key, &v)?;
        }
    }
    Ok(o)
}

/// `Object.defineProperty(o, key, attributes)`: `o`, with its property `key` defined as
/// `attributes` describes (DefinePropertyOrThrow).
pub fn define_property(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = args.get(0);
    if !o.is_object() {
        return Err(cx.type_error("Object.defineProperty called on non-object"));
    }
    let key = cx.to_property_key(args.get(1))?;
    let d = to_descriptor(cx, args.get(2))?;
    cx.define_property(o, &key, &d, true)?;
    Ok(o.clone())
}

/// `Object.defineProperties(o, properties)`: `o`, with each own enumerable property of
/// `properties` defined as its value describes (ObjectDefineProperties: every descriptor is
/// read before the first is applied).
pub fn define_properties(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = args.get(0);
    if !o.is_object() {
        return Err(cx.type_error("Object.defineProperties called on non-object"));
    }
    define_all(cx, o, args.get(1))?;
    Ok(o.clone())
}

/// ObjectDefineProperties(o, properties).
fn define_all(cx: &mut Cx, o: &Handle, properties: &Handle) -> Result<(), Throw> {
    let props = to_object(cx, properties)?;
    let mut list = Vec::new();
    for key in cx.own_property_keys(props) {
        if let Some(d) = cx.own_property(props, &key)?
            && d.enumerable == Some(true)
        {
            let attributes = cx.get_key(props, &key)?;
            list.push((key, to_descriptor(cx, &attributes)?));
        }
    }
    for (key, d) in list {
        cx.define_property(o, &key, &d, true)?;
    }
    Ok(())
}

/// `Object.getOwnPropertyDescriptor(o, key)`: the descriptor object of `o`'s own property `key`
/// (ToObject, then ToPropertyKey), undefined when it has none.
pub fn get_own_property_descriptor(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let key = cx.to_property_key(args.get(1))?;
    match cx.own_property(o, &key)? {
        Some(d) => from_descriptor(cx, d),
        None => Ok(Handle::undefined()),
    }
}

/// `Object.getOwnPropertyDescriptors(o)`: an object with a descriptor object for each of `o`'s
/// own keys.
pub fn get_own_property_descriptors(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let out = cx.object();
    for key in cx.own_property_keys(o) {
        if let Some(d) = cx.own_property(o, &key)? {
            let d = from_descriptor(cx, d)?;
            cx.create_data_property(&out, &key, &d)?;
        }
    }
    Ok(out)
}

/// `Object.getOwnPropertyNames(o)`: every own string key of `o`, enumerable or not, in JS's
/// order.
pub fn get_own_property_names(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, args.get(0))?;
    let names = cx.own_property_keys(o).into_iter().filter(Handle::is_string).collect();
    Ok(cx.array(names))
}

/// The TypeError of a prototype that is neither an object nor null.
pub(crate) fn bad_prototype(cx: &mut Cx, proto: &Handle) -> Throw {
    match message_text(cx, proto) {
        Ok(text) => cx.type_error(&format!("Object prototype may only be an Object or null: {text}")),
        Err(t) => t,
    }
}

/// `Object.create(proto, properties)`: a new object whose prototype is `proto` (an object or
/// null), with `properties` defined on it as `defineProperties` would.
pub fn create(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let proto = args.get(0);
    if !proto.is_object() && !proto.is_null() {
        return Err(bad_prototype(cx, proto));
    }
    let o = cx.object_with_prototype(proto);
    if !args.get(1).is_undefined() {
        define_all(cx, &o, args.get(1))?;
    }
    Ok(o)
}

/// `Object.setPrototypeOf(o, proto)`: `o`, whose prototype is now `proto` (an object or null). A
/// primitive is returned as it is.
pub fn set_prototype_of(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (o, proto) = (args.get(0), args.get(1));
    if o.is_nullish() {
        return Err(cx.type_error("Object.setPrototypeOf called on null or undefined"));
    }
    if !proto.is_object() && !proto.is_null() {
        return Err(bad_prototype(cx, proto));
    }
    if o.is_object() {
        cx.set_prototype_of(o, proto, true)?;
    }
    Ok(o.clone())
}

/// `Object.freeze`, `seal`, `preventExtensions`: `o`, closed to `level` (a primitive is returned
/// as it is).
fn close(cx: &mut Cx, args: Args, level: Integrity) -> Result<Handle, Throw> {
    let o = args.get(0);
    cx.close(o, level)?;
    Ok(o.clone())
}

pub fn freeze(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    close(cx, args, Integrity::Frozen)
}

pub fn seal(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    close(cx, args, Integrity::Sealed)
}

pub fn prevent_extensions(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    close(cx, args, Integrity::NoAdds)
}

/// `Object.isFrozen(o)`: true for a primitive.
pub fn is_frozen(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.is_closed(args.get(0), Integrity::Frozen)))
}

/// `Object.isSealed(o)`: true for a primitive.
pub fn is_sealed(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.is_closed(args.get(0), Integrity::Sealed)))
}

/// `Object.isExtensible(o)`: false for a primitive.
pub fn is_extensible(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = args.get(0);
    Ok(Handle::bool(o.is_object() && !cx.is_closed(o, Integrity::NoAdds)))
}
