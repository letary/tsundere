//! `Function.prototype`: `call`, `apply`, `bind`, `toString`, `[Symbol.hasInstance]`. The
//! prototype is an intrinsic the VM makes first (`Intrinsic::FunctionPrototype`, a function
//! itself, as in JS), so that every function inherits from it, these included. A bound function
//! is the VM's own kind of function (`Cx::bind`).

use tsundere_core::native::{Args, Cx, FUNCTION_TEXT, Handle, Table, Throw};

/// The global `Function`: there for `Function.prototype` and `f instanceof Function`. Called,
/// it would compile its arguments as a function's source, which this engine does not do at run
/// time (no `eval` either): an error that says so.
pub static FUNCTION: tsundere_core::native::Class = tsundere_core::native::Class {
    name: "Function",
    constructor: function,
    length: 1,
    prototype: &Table::EMPTY,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: Some(tsundere_core::native::Intrinsic::FunctionPrototype),
};

pub fn function(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Err(cx.error(tsundere_core::native::ErrorKind::Error, "Function(): making a function from source text at run time is not supported"))
}

pub const PROTOTYPE: Table = Table {
    methods: &[
        ("call", call, 1),
        ("apply", apply, 2),
        ("bind", bind, 1),
        ("toString", to_string, 0),
        ("@@hasInstance", has_instance, 1),
    ],
    ..Table::EMPTY
};

/// `[Symbol.hasInstance](v)`: OrdinaryHasInstance(this, v), what `instanceof` does when the
/// right-hand side has no method of its own (the VM checks without calling this one).
pub fn has_instance(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.ordinary_has_instance(this, args.get(0))?))
}

/// `toString()`: JS gives a function's source text, which the VM does not keep: a fixed text
/// (`str-function-tostring`). What ToString of a function (ToPrimitive) calls.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !this.is_callable() {
        return Err(cx.type_error("Function.prototype.toString requires that 'this' be a Function"));
    }
    cx.string(FUNCTION_TEXT)
}

/// The TypeError of `call` / `apply` on something that cannot be called (V8's message).
fn not_callable(cx: &mut Cx, method: &str) -> Throw {
    cx.type_error(&format!("Function.prototype.{method} was called on a value that is not a function"))
}

/// `call(thisArg, ...args)`: `this` called with `thisArg` and the rest of the arguments.
pub fn call(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_callable() {
        return Err(not_callable(cx, "call"));
    }
    let rest = args.as_slice().get(1..).unwrap_or(&[]);
    cx.call(this, args.get(0), rest)
}

/// `apply(thisArg, argArray)`: `this` called with `thisArg` and the elements of `argArray`
/// (CreateListFromArrayLike; undefined or null: none).
pub fn apply(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_callable() {
        return Err(not_callable(cx, "apply"));
    }
    let list = args.get(1);
    if list.is_nullish() {
        return cx.call(this, args.get(0), &[]);
    }
    if !list.is_object() {
        return Err(cx.type_error("CreateListFromArrayLike called on non-object"));
    }
    let n = cx.length_of_array_like(list)?;
    // The arguments go on the register stack: more than it could ever hold are refused before
    // they are gathered (JS engines draw this line too, each at its own number).
    if n > 1 << 20 {
        return Err(cx.range_error("Maximum call stack size exceeded"));
    }
    let mut items = Vec::with_capacity(n as usize);
    for k in 0..n {
        items.push(cx.get_index(list, k)?);
    }
    cx.call(this, args.get(0), &items)
}

/// `bind(thisArg, ...args)`: a bound function.
pub fn bind(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let rest = args.as_slice().get(1..).unwrap_or(&[]);
    cx.bind(this, args.get(0), rest)
}
