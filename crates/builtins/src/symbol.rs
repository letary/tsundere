//! `Symbol`: the function that makes symbols, the registry (`Symbol.for`, `Symbol.keyFor`), the
//! well-known symbols as its properties, and `Symbol.prototype`, where a symbol receiver finds its
//! methods (its `description` is the VM's: `interp::props`). `new Symbol()` is a TypeError, as in
//! JS. A symbol is never freed, registered or not (the VM's table, `rt.rs`).

use crate::message_text;
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table, Throw, WellKnown};

pub static SYMBOL: Class = Class {
    name: "Symbol",
    constructor: symbol,
    length: 0,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::SymbolPrototype),
};

const STATICS: Table = Table {
    methods: &[("for", symbol_for, 1), ("keyFor", key_for, 1)],
    symbols: &[
        ("iterator", WellKnown::Iterator),
        ("asyncIterator", WellKnown::AsyncIterator),
        ("hasInstance", WellKnown::HasInstance),
        ("toPrimitive", WellKnown::ToPrimitive),
        ("toStringTag", WellKnown::ToStringTag),
        ("match", WellKnown::Match),
        ("matchAll", WellKnown::MatchAll),
        ("replace", WellKnown::Replace),
        ("search", WellKnown::Search),
        ("split", WellKnown::Split),
        ("species", WellKnown::Species),
        ("isConcatSpreadable", WellKnown::IsConcatSpreadable),
        ("unscopables", WellKnown::Unscopables),
    ],
    ..Table::EMPTY
};

pub const PROTOTYPE: Table = Table {
    methods: &[("toString", to_string, 0), ("valueOf", value_of, 0), ("@@toPrimitive", to_primitive, 1)],
    strings: &[("@@toStringTag", "Symbol")],
    getters: &[("description", description)],
    ..Table::EMPTY
};

/// `get description`: the symbol's description, undefined when it has none. (A read of
/// `sym.description` is the VM's, which gives the same; this is the getter called as one.)
fn description(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let sym = this_symbol(cx, this, "Symbol.prototype.description")?;
    Ok(cx.symbol_description(&sym))
}

/// `Symbol(description)`: a new symbol; the description is ToString of the argument, none when
/// it is undefined.
pub fn symbol(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if cx.is_construct() {
        return Err(cx.type_error("Symbol is not a constructor"));
    }
    let d = args.get(0);
    if d.is_undefined() {
        return Ok(cx.symbol(None));
    }
    let d = cx.to_string(d)?;
    Ok(cx.symbol(Some(&d)))
}

/// `Symbol.for(key)`: the registry's symbol for ToString(key), made on first use with that
/// description.
pub fn symbol_for(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let key = cx.to_string(args.get(0))?;
    Ok(cx.symbol_for(&key))
}

/// `Symbol.keyFor(sym)`: the key `sym` is registered under, undefined for a symbol not made by
/// `Symbol.for`; a TypeError for anything but a symbol.
pub fn key_for(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let sym = args.get(0);
    if !sym.is_symbol() {
        let text = message_text(cx, sym)?;
        return Err(cx.type_error(&format!("{text} is not a symbol")));
    }
    Ok(cx.symbol_key_for(sym))
}

/// thisSymbolValue(this): a symbol, or the one a Symbol wrapper holds (`Object(sym)`), with
/// V8's message naming `method`.
fn this_symbol(cx: &mut Cx, this: &Handle, method: &str) -> Result<Handle, Throw> {
    if this.is_symbol() {
        return Ok(this.clone());
    }
    match crate::wrapper::unbox(cx, this) {
        Some(s) if s.is_symbol() => Ok(s),
        _ => Err(cx.type_error(&format!("{method} requires that 'this' be a Symbol"))),
    }
}

/// `toString()`: `Symbol(description)`.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let sym = this_symbol(cx, this, "Symbol.prototype.toString")?;
    Ok(cx.symbol_string(&sym))
}

/// `valueOf()`: the symbol.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    this_symbol(cx, this, "Symbol.prototype.valueOf")
}

/// `[Symbol.toPrimitive](hint)`: the symbol, whatever the hint.
pub fn to_primitive(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    this_symbol(cx, this, "Symbol.prototype [ @@toPrimitive ]")
}
