//! The error constructors: `Error`, `TypeError`, `RangeError`, `ReferenceError`, `SyntaxError`,
//! `EvalError`, `URIError` and `AggregateError`. Each is a class (`tsundere_core::native::Class`): the
//! constructor, and the prototype the VM makes from its table, with `name` and `message` (""),
//! inheriting from `Error.prototype` (and the constructor from `Error`). The prototypes of the
//! kinds are also the VM's intrinsics: the errors the VM raises itself inherit from them.
//!
//! `Error.prototype.stack` is an accessor (the error-stack-accessor proposal): the engine keeps no
//! source positions, so an error's stack is its `name: message`.
//!
//! `Error(m)` and `new Error(m)` are the same in JS, so the constructors do not ask
//! `Cx::is_construct`; the message is ToString of the argument unless it is undefined, and an
//! options object with a `cause` gives the error an own `cause`.

use crate::object::iterable_method;
use tsundere_core::native::{Args, Class, Cx, ErrorKind, Handle, Intrinsic, Name, StrBuf, Table, Throw};

/// The prototype of one kind: its `name`, and an empty `message`.
macro_rules! prototype {
    ($name:literal) => {
        Table { strings: &[("name", $name), ("message", "")], ..Table::EMPTY }
    };
}

/// `Error.prototype`: its `name` and `message`, and `toString`, which the other kinds inherit.
const ERROR_PROTOTYPE: Table = Table {
    methods: &[("toString", to_string, 0)],
    strings: &[("name", "Error"), ("message", "")],
    accessors: &[("stack", get_stack, set_stack)],
    ..Table::EMPTY
};

pub static ERROR: Class = Class {
    name: "Error",
    constructor: error,
    length: 1,
    prototype: &ERROR_PROTOTYPE,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: Some(Intrinsic::ErrorPrototype(ErrorKind::Error)),
};

/// A kind of error besides `Error`: its prototype inherits from `Error.prototype`.
macro_rules! kind {
    ($class:ident, $f:ident, $name:literal, $kind:ident) => {
        pub static $class: Class = Class {
            name: $name,
            constructor: $f,
            length: 1,
            prototype: &prototype!($name),
            statics: &Table::EMPTY,
            extends: Some(Intrinsic::ErrorPrototype(ErrorKind::Error)),
            intrinsic: Some(Intrinsic::ErrorPrototype(ErrorKind::$kind)),
        };

        pub fn $f(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
            construct(cx, &$class, args.get(0), args.get(1))
        }
    };
}

kind!(TYPE_ERROR, type_error, "TypeError", Type);
kind!(RANGE_ERROR, range_error, "RangeError", Range);
kind!(REFERENCE_ERROR, reference_error, "ReferenceError", Reference);
kind!(SYNTAX_ERROR, syntax_error, "SyntaxError", Syntax);
kind!(EVAL_ERROR, eval_error, "EvalError", Eval);
kind!(URI_ERROR, uri_error, "URIError", URI);

/// `AggregateError`: not a kind the VM raises (its own prototype, no intrinsic), with `errors`.
pub static AGGREGATE_ERROR: Class = Class {
    name: "AggregateError",
    constructor: aggregate_error,
    length: 2,
    prototype: &prototype!("AggregateError"),
    statics: &Table::EMPTY,
    extends: Some(Intrinsic::ErrorPrototype(ErrorKind::Error)),
    intrinsic: None,
};

pub fn error(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    construct(cx, &ERROR, args.get(0), args.get(1))
}

/// The steps of the error constructors: OrdinaryCreateFromConstructor, then an own `message`
/// when the argument is not undefined, not enumerable (`Object.keys(new Error("m"))` is empty),
/// then InstallErrorCause.
fn construct(cx: &mut Cx, class: &'static Class, message: &Handle, options: &Handle) -> Result<Handle, Throw> {
    let e = cx.new_instance(class);
    if !message.is_undefined() {
        let s = cx.to_string(message)?;
        cx.define_hidden(&e, Name::MESSAGE, &s);
    }
    install_cause(cx, &e, options)?;
    Ok(e)
}

/// InstallErrorCause(e, options): when `options` is an object that has a `cause` (an inherited
/// one too), `e` gets it as its own, not enumerable.
fn install_cause(cx: &mut Cx, e: &Handle, options: &Handle) -> Result<(), Throw> {
    if !options.is_object() {
        return Ok(());
    }
    let key = cx.string("cause")?;
    if cx.has_property(options, &key)? {
        let cause = cx.get(options, "cause")?;
        cx.define_hidden(e, "cause", &cause);
    }
    Ok(())
}

/// `AggregateError(errors, message, options)`: an error whose own `errors` (not enumerable) is
/// an array of what the iterable `errors` gives, read after the message and the cause.
pub fn aggregate_error(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let e = construct(cx, &AGGREGATE_ERROR, args.get(1), args.get(2))?;
    let errors = args.get(0);
    if errors.is_nullish() {
        let what = cx.describe(errors);
        return Err(cx.type_error(&format!("{what} is not iterable (cannot read property Symbol(Symbol.iterator))")));
    }
    let method = iterable_method(cx, errors)?;
    let mut list = Vec::new();
    cx.iterate(errors, method, |_, v| {
        list.push(v);
        Ok(true)
    })?;
    let list = cx.array(list);
    cx.define_hidden(&e, "errors", &list);
    Ok(e)
}

/// `Error.prototype.toString()`: `name: message`, `name` alone when the message is empty, the
/// message alone when the name is; an undefined `name` is "Error", an undefined message "". What
/// ToString of an error (ToPrimitive) calls.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(cx.type_error("Error.prototype.toString requires that 'this' be an Object"));
    }
    let name = cx.get(this, Name::NAME)?;
    let name = if name.is_undefined() { cx.string("Error")? } else { cx.to_string(&name)? };
    let msg = cx.get(this, Name::MESSAGE)?;
    let msg = if msg.is_undefined() { cx.string("")? } else { cx.to_string(&msg)? };
    let (n, m) = (name.as_units().map_or(0, |u| u.len()), msg.as_units().map_or(0, |u| u.len()));
    if n == 0 {
        return Ok(msg);
    }
    if m == 0 {
        return Ok(name);
    }
    let mut b = StrBuf::default();
    cx.append_string(&mut b, &name)?;
    b.push_str(": ");
    cx.append_string(&mut b, &msg)?;
    cx.string_from(&b)
}

/// `get Error.prototype.stack` (the error-stack-accessor proposal, as test262 has it): of an
/// error, a text of the engine's own choosing, which keeps no source positions: what a message
/// shows of the error, `name: message`, read without running JS; undefined for another object.
pub fn get_stack(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        let what = cx.describe(this);
        return Err(cx.type_error(&format!("Error.prototype.stack getter called on {what}")));
    }
    if !this.is_error() {
        return Ok(Handle::undefined());
    }
    let text = crate::message_text(cx, this)?;
    cx.string(&text)
}

/// `set Error.prototype.stack`: a string becomes the receiver's own `stack`
/// (SetterThatIgnoresPrototypeProperties: defined where it has none, assigned where it has one;
/// `Error.prototype` itself refuses).
pub fn set_stack(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        let what = cx.describe(this);
        return Err(cx.type_error(&format!("Error.prototype.stack setter called on {what}")));
    }
    let v = args.get(0);
    if !v.is_string() {
        return Err(cx.type_error("Error.prototype.stack setter requires a string"));
    }
    let home = cx.class_prototype(&ERROR);
    if this.strict_equals(&home) {
        return Err(cx.type_error("Cannot set stack on Error.prototype"));
    }
    let key = cx.string("stack")?;
    if cx.own_property(this, &key)?.is_none() {
        cx.create_data_property(this, &key, v)?;
    } else {
        cx.set_key(this, &key, v)?;
    }
    Ok(Handle::undefined())
}
