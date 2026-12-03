//! `Boolean`: the constructor (`Boolean(x)` is ToBoolean) and `Boolean.prototype`, where a
//! boolean receiver finds `toString` and `valueOf`. `new Boolean(x)` would make a wrapper object,
//! which the VM does not have: it ends the program.

use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table, Throw};

pub static BOOLEAN: Class = Class {
    name: "Boolean",
    constructor: boolean,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: Some(Intrinsic::BooleanPrototype),
};

pub const PROTOTYPE: Table = Table { methods: &[("toString", to_string, 0), ("valueOf", value_of, 0)], ..Table::EMPTY };

/// `Boolean(value)`: ToBoolean of the argument (false without one).
pub fn boolean(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let b = args.get(0).to_boolean();
    if cx.is_construct() {
        return Ok(cx.new_instance_with(&BOOLEAN, crate::wrapper::Boxed(Handle::bool(b))));
    }
    Ok(Handle::bool(b))
}

/// thisBooleanValue(this), with V8's message for `method`. `Boolean.prototype` is itself a
/// Boolean wrapper of false in JS: the one wrapper the VM has, so it answers false.
fn this_boolean(cx: &mut Cx, this: &Handle, method: &str) -> Result<bool, Throw> {
    match this.as_bool() {
        Some(b) => Ok(b),
        None if this.strict_equals(&cx.class_prototype(&BOOLEAN)) => Ok(false),
        None if let Some(b) = crate::wrapper::unbox(cx, this).and_then(|p| p.as_bool()) => Ok(b),
        None => Err(cx.type_error(&format!("{method} requires that 'this' be a Boolean"))),
    }
}

/// `toString()`: "true" or "false".
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let b = this_boolean(cx, this, "Boolean.prototype.toString")?;
    cx.string(if b { "true" } else { "false" })
}

/// `valueOf()`: the boolean.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(this_boolean(cx, this, "Boolean.prototype.valueOf")?))
}
