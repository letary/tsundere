//! `Number`: the constructor (`Number(x)` is ToNumber), its functions and constants, and
//! `Number.prototype`, where a number receiver finds its methods. `new Number(x)` would make a
//! wrapper object, which the VM does not have: it ends the program.
//!
//! The methods take the number from `this` (thisNumberValue: a number, since there are no
//! wrappers) and format it with `number_format`, which matches V8's output digit for digit.

use crate::global;
use crate::number_format::{self, Decimal};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Table, Throw, Units};

pub static NUMBER: Class = Class {
    name: "Number",
    constructor: number,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::NumberPrototype),
};

pub const PROTOTYPE: Table = Table {
    methods: &[
        ("toExponential", to_exponential, 1),
        ("toFixed", to_fixed, 1),
        ("toLocaleString", to_locale_string, 0),
        ("toPrecision", to_precision, 1),
        ("toString", to_string, 1),
        ("valueOf", value_of, 0),
    ],
    ..Table::EMPTY
};

/// `Number.parseFloat` and `Number.parseInt` are the global functions (JS makes them the same
/// objects; here each is a function of its own: see the README's limits).
const STATICS: Table = Table {
    methods: &[
        ("isFinite", is_finite, 1),
        ("isInteger", is_integer, 1),
        ("isNaN", is_nan, 1),
        ("isSafeInteger", is_safe_integer, 1),
        ("parseFloat", global::parse_float, 1),
        ("parseInt", global::parse_int, 2),
    ],
    numbers: &[
        ("EPSILON", f64::EPSILON),
        ("MAX_SAFE_INTEGER", MAX_SAFE_INTEGER),
        ("MAX_VALUE", f64::MAX),
        ("MIN_SAFE_INTEGER", -MAX_SAFE_INTEGER),
        ("MIN_VALUE", 5e-324),
        ("NaN", f64::NAN),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ("POSITIVE_INFINITY", f64::INFINITY),
    ],
    ..Table::EMPTY
};

const MAX_SAFE_INTEGER: f64 = 9007199254740991.0;

/// `Number(value)`: ToNumber of the argument, +0 without one.
pub fn number(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    // ToNumeric: a BigInt (an object's primitive too) becomes the number nearest to it.
    let v = args.get(0);
    let n = if args.is_empty() {
        0.0
    } else if let Some(f) = v.bigint_to_f64() {
        f
    } else if v.is_object() {
        let p = cx.to_numeric(v)?;
        p.bigint_to_f64().or(p.as_f64()).unwrap_or(f64::NAN)
    } else {
        cx.to_number(v)?
    };
    if cx.is_construct() {
        return Ok(cx.new_instance_with(&NUMBER, crate::wrapper::Boxed(Handle::number(n))));
    }
    Ok(Handle::number(n))
}

// ---------------------------------------------------------------------------------------------
// Number.isFinite / isInteger / isNaN / isSafeInteger: no conversion, anything but a number is
// false.

pub fn is_finite(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(args.get(0).as_f64().is_some_and(f64::is_finite)))
}

/// IsIntegralNumber: finite, with no fraction.
fn integral(x: f64) -> bool {
    x.is_finite() && x.trunc() == x
}

pub fn is_integer(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(args.get(0).as_f64().is_some_and(integral)))
}

pub fn is_nan(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(args.get(0).as_f64().is_some_and(f64::is_nan)))
}

pub fn is_safe_integer(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(args.get(0).as_f64().is_some_and(|x| integral(x) && x.abs() <= MAX_SAFE_INTEGER)))
}

// ---------------------------------------------------------------------------------------------
// Number.prototype

/// thisNumberValue(this), with V8's message for `method`. `Number.prototype` is itself a Number
/// wrapper of 0 in JS: the one wrapper the VM has, so it answers 0.
fn this_number(cx: &mut Cx, this: &Handle, method: &str) -> Result<f64, Throw> {
    match this.as_f64() {
        Some(x) => Ok(x),
        None if this.strict_equals(&cx.class_prototype(&NUMBER)) => Ok(0.0),
        None if let Some(x) = crate::wrapper::unbox(cx, this).and_then(|p| p.as_f64()) => Ok(x),
        None => Err(cx.type_error(&format!("{method} requires that 'this' be a Number"))),
    }
}

/// The digit count argument of `toFixed` / `toExponential` / `toPrecision`, checked against
/// `lo..=100` with V8's `message`.
fn digits_in_range(cx: &mut Cx, f: f64, lo: f64, message: &str) -> Result<usize, Throw> {
    if f < lo || f > 100.0 {
        return Err(cx.range_error(message));
    }
    Ok(f as usize)
}

/// `valueOf()`: the number.
pub fn value_of(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(Handle::number(this_number(cx, this, "Number.prototype.valueOf")?))
}

/// `toString(radix)`: ToString for radix 10 (or none); another radix from 2 to 36 prints the
/// digits V8 prints, fraction included.
pub fn to_string(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = this_number(cx, this, "Number.prototype.toString")?;
    let r = if args.get(0).is_undefined() { 10.0 } else { cx.to_integer_or_infinity(args.get(0))? };
    if !(2.0..=36.0).contains(&r) {
        return Err(cx.range_error("toString() radix argument must be between 2 and 36"));
    }
    if r == 10.0 || !x.is_finite() {
        return cx.to_string(&Handle::number(x));
    }
    cx.string(&number_format::radix(x, r as u32))
}

/// `toLocaleString()`: `toString()`'s text, as an engine without `Intl` gives it (no locale
/// data: no grouping, every digit).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let x = this_number(cx, this, "Number.prototype.toLocaleString")?;
    cx.to_string(&Handle::number(x))
}

/// `toFixed(fractionDigits)`: the value rounded to that many decimals (0 to 100), a tie away from
/// zero, from the double's exact value (`(1.005).toFixed(2)` is "1.00": the double is below
/// 1.005). From 10^21 on it is ToString.
pub fn to_fixed(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = this_number(cx, this, "Number.prototype.toFixed")?;
    let f = cx.to_integer_or_infinity(args.get(0))?;
    let f = digits_in_range(cx, f, 0.0, "toFixed() digits argument must be between 0 and 100")?;
    if !x.is_finite() || x.abs() >= 1e21 {
        return cx.to_string(this);
    }
    let digits = number_format::fixed(x.abs(), f);
    cx.string(&if x < 0.0 { format!("-{digits}") } else { digits })
}

/// `toExponential(fractionDigits)`: one digit, the point and `fractionDigits` digits (0 to 100),
/// then the exponent; without the argument, as many digits as ToString's shortest round trip.
pub fn to_exponential(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = this_number(cx, this, "Number.prototype.toExponential")?;
    let fd = args.get(0);
    let f = cx.to_integer_or_infinity(fd)?;
    if !x.is_finite() {
        return cx.to_string(this);
    }
    let f = digits_in_range(cx, f, 0.0, "toExponential() argument must be between 0 and 100")?;
    let mut shortest = None;
    if fd.is_undefined() && x != 0.0 {
        let text = cx.to_string(&Handle::number(x.abs()))?;
        shortest = Some(match text.as_units() {
            Some(Units::Narrow(b)) => Decimal::parse(b),
            _ => unreachable!("ToString of a number is Latin-1"),
        });
    }
    let digits = number_format::exponential(x.abs(), (!fd.is_undefined()).then_some(f), shortest);
    cx.string(&if x < 0.0 { format!("-{digits}") } else { digits })
}

/// `toPrecision(precision)`: `precision` significant digits (1 to 100), in fixed notation unless
/// the exponent is below -6 or not below `precision`; ToString without the argument.
pub fn to_precision(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = this_number(cx, this, "Number.prototype.toPrecision")?;
    if args.get(0).is_undefined() {
        return cx.to_string(this);
    }
    let p = cx.to_integer_or_infinity(args.get(0))?;
    if !x.is_finite() {
        return cx.to_string(this);
    }
    let p = digits_in_range(cx, p, 1.0, "toPrecision() argument must be between 1 and 100")?;
    let digits = number_format::precision(x.abs(), p);
    cx.string(&if x < 0.0 { format!("-{digits}") } else { digits })
}
