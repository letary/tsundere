//! `BigInt`: the function that converts to a BigInt (not a constructor: `new BigInt()` is a
//! TypeError, as in JS), `BigInt.asIntN` / `BigInt.asUintN`, and `BigInt.prototype`, where a
//! BigInt receiver finds its methods. The values and their arithmetic are the VM's: these are the
//! spec's steps around `Cx::to_bigint`, `number_to_bigint`, `bigint_as_n` and `bigint_to_string`.

use tsundere_core::native::{Args, Class, Cx, Handle, Hint, Intrinsic, Table, Throw};

pub static BIGINT: Class = Class {
    name: "BigInt",
    constructor: bigint,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::BigIntPrototype),
};

const STATICS: Table = Table { methods: &[("asIntN", as_int_n, 2), ("asUintN", as_uint_n, 2)], ..Table::EMPTY };

pub const PROTOTYPE: Table = Table {
    methods: &[("toString", to_string, 0), ("toLocaleString", to_locale_string, 0), ("valueOf", value_of, 0)],
    strings: &[("@@toStringTag", "BigInt")],
    ..Table::EMPTY
};

/// `BigInt(value)`: ToPrimitive with the hint number, then a number through NumberToBigInt (a
/// RangeError for one that is no integer), anything else through ToBigInt.
pub fn bigint(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if cx.is_construct() {
        return Err(cx.type_error("BigInt is not a constructor"));
    }
    let v = args.get(0);
    let prim = if v.is_object() { cx.to_primitive(v, Hint::Number)? } else { v.clone() };
    match prim.as_f64() {
        Some(f) => cx.number_to_bigint(f),
        None => cx.to_bigint(&prim),
    }
}

/// ToIndex: an integer in 0 ..= 2^53 - 1, a RangeError for anything else (V8's message).
fn to_index(cx: &mut Cx, v: &Handle) -> Result<u64, Throw> {
    let i = cx.to_integer_or_infinity(v)?;
    if !(0.0..=9007199254740991.0).contains(&i) {
        return Err(cx.range_error("Invalid value: not (convertible to) a safe integer"));
    }
    Ok(i as u64)
}

/// `BigInt.asIntN(bits, bigint)`: ToIndex(bits), then ToBigInt(bigint) modulo 2^bits, in the
/// signed range.
pub fn as_int_n(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let bits = to_index(cx, args.get(0))?;
    let b = cx.to_bigint(args.get(1))?;
    cx.bigint_as_n(bits, &b, true)
}

/// `BigInt.asUintN(bits, bigint)`: the same, in 0 .. 2^bits.
pub fn as_uint_n(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let bits = to_index(cx, args.get(0))?;
    let b = cx.to_bigint(args.get(1))?;
    cx.bigint_as_n(bits, &b, false)
}

/// thisBigIntValue(this): a BigInt, or the one a BigInt wrapper holds (`Object(1n)`), with V8's
/// message naming `method`.
fn this_bigint(cx: &mut Cx, this: &Handle, method: &str) -> Result<Handle, Throw> {
    if this.is_bigint() {
        return Ok(this.clone());
    }
    match crate::wrapper::unbox(cx, this) {
        Some(b) if b.is_bigint() => Ok(b),
        _ => Err(cx.type_error(&format!("{method} requires that 'this' be a BigInt"))),
    }
}

/// `toString(radix)`: the digits in radix 2..=36 (10 when it is undefined), `-` first for a
/// negative value.
pub fn to_string(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = this_bigint(cx, this, "BigInt.prototype.toString")?;
    let r = args.get(0);
    let radix = if r.is_undefined() { 10.0 } else { cx.to_integer_or_infinity(r)? };
    if !(2.0..=36.0).contains(&radix) {
        return Err(cx.range_error("toString() radix argument must be between 2 and 36"));
    }
    Ok(cx.bigint_to_string(&x, radix as u32))
}

/// `toLocaleString()`: the decimal text (no locale data in the engine).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let x = this_bigint(cx, this, "BigInt.prototype.toLocaleString")?;
    Ok(cx.bigint_to_string(&x, 10))
}

/// `valueOf()`: the BigInt.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    this_bigint(cx, this, "BigInt.prototype.valueOf")
}
