//! The global functions: the host's `print` and `now`, and JS's `parseInt`, `parseFloat`,
//! `isNaN`, `isFinite` (`Number.parseInt` and `Number.parseFloat` are the same functions), and
//! an `eval` that runs no code.

use crate::string::units;
use tsundere_core::native::{Args, Cx, Handle, Throw, Units, is_space};
use std::sync::OnceLock;
use std::time::Instant;

/// `print(...args)`: `String(x)` of each argument (a symbol's `Symbol(description)`), joined by a
/// space, as a line of UTF-8 (a lone surrogate as U+FFFD), like node's `console.log` of strings.
pub fn print(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut line = String::new();
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        if a.is_symbol() {
            let s = cx.symbol_string(a);
            line.push_str(&cx.to_rust_string(&s)?);
        } else {
            line.push_str(&cx.to_rust_string(a)?);
        }
    }
    // Not `println!`: it panics when the reader has gone (`tsun ... | head`), and a panic aborts.
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
    Ok(Handle::undefined())
}

/// The global `eval`, there as `Function` is (a function value programs pass around and test):
/// `eval(x)` is `x` when it is no string (PerformEval's first step, ECMA-262 19.2.1.1); a
/// string would be compiled as code, which this engine does not do at run time: an error that
/// says so.
pub fn eval(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let x = args.get(0);
    if !x.is_string() {
        return Ok(x.clone());
    }
    Err(cx.error(tsundere_core::native::ErrorKind::Error, "eval(): running code from source text at run time is not supported"))
}

/// `now()`: milliseconds since the first call, from a monotonic clock.
pub fn now(_cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    static START: OnceLock<Instant> = OnceLock::new();
    Ok(Handle::number(START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0))
}

/// `gc()`: collects the objects that only keep each other alive, now (not JS: what d8 and
/// QuickJS's shell also call `gc`). Returns how many cells it freed.
pub fn gc(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let (_, freed) = cx.collect();
    Ok(Handle::integer(freed as i64))
}

/// `isNaN(number)`: whether ToNumber of the argument is NaN.
pub fn is_nan(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.to_number(args.get(0))?.is_nan()))
}

/// `isFinite(number)`: whether ToNumber of the argument is finite.
pub fn is_finite(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.to_number(args.get(0))?.is_finite()))
}

/// `parseFloat(string)`: the longest prefix of ToString(string), after white space, that is a
/// decimal literal (`Infinity` included, no `0x`, no separators); NaN when there is none.
pub fn parse_float(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = cx.to_string(args.get(0))?;
    Ok(Handle::number(parse_float_units(units(&s))))
}

/// `parseInt(string, radix)`: the integer that the digits of ToString(string) after white space
/// and a sign spell in `radix` (ToInt32; 0 or absent: 10, or 16 after a `0x` prefix), up to the
/// first character that is not a digit; NaN when there is none.
pub fn parse_int(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let s = cx.to_string(args.get(0))?;
    let radix = cx.to_int32(args.get(1))?;
    Ok(Handle::number(parse_int_units(units(&s), radix)))
}

/// The value of an ASCII digit in `radix`, if it is one.
fn digit(c: u16, radix: u32) -> Option<u32> {
    char::from_u32(c as u32)?.to_digit(radix)
}

/// The text of units known to be ASCII.
fn ascii(u: Units, from: usize, to: usize) -> String {
    (from..to).map(|i| u.at(i) as u8 as char).collect()
}

pub(crate) fn parse_float_units(u: Units) -> f64 {
    let n = u.len();
    let mut i = 0;
    while i < n && is_space(u.at(i)) {
        i += 1;
    }
    let start = i;
    let negative = i < n && u.at(i) == b'-' as u16;
    if i < n && (negative || u.at(i) == b'+' as u16) {
        i += 1;
    }
    if (0..8).all(|k| i + k < n && u.at(i + k) == b"Infinity"[k] as u16) {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let count = |mut j: usize| {
        let from = j;
        while j < n && digit(u.at(j), 10).is_some() {
            j += 1;
        }
        j - from
    };
    let int = count(i);
    i += int;
    let mut frac = 0;
    if i < n && u.at(i) == b'.' as u16 {
        frac = count(i + 1);
        // "5." is a literal, "." is not.
        if int + frac > 0 {
            i += 1 + frac;
        }
    }
    if int + frac == 0 {
        return f64::NAN;
    }
    if i < n && u.at(i) | 0x20 == b'e' as u16 {
        let mut j = i + 1;
        if j < n && (u.at(j) == b'+' as u16 || u.at(j) == b'-' as u16) {
            j += 1;
        }
        let e = count(j);
        if e > 0 {
            i = j + e;
        }
    }
    // The prefix is a StrDecimalLiteral, which Rust's parser reads, correctly rounded.
    ascii(u, start, i).parse().unwrap_or(f64::NAN)
}

pub(crate) fn parse_int_units(u: Units, radix: i32) -> f64 {
    let n = u.len();
    let mut i = 0;
    while i < n && is_space(u.at(i)) {
        i += 1;
    }
    let negative = i < n && u.at(i) == b'-' as u16;
    if i < n && (negative || u.at(i) == b'+' as u16) {
        i += 1;
    }
    let mut r = radix as u32;
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return f64::NAN;
        }
        strip_prefix = radix == 16;
    } else {
        r = 10;
    }
    if strip_prefix && i + 1 < n && u.at(i) == b'0' as u16 && u.at(i + 1) | 0x20 == b'x' as u16 {
        i += 2;
        r = 16;
    }
    let mut start = i;
    while i < n && digit(u.at(i), r).is_some() {
        i += 1;
    }
    if i == start {
        return f64::NAN;
    }
    // Leading zeros add nothing, and V8 groups the digits of an odd radix from the first nonzero.
    while start < i && u.at(start) == b'0' as u16 {
        start += 1;
    }
    let v = match r {
        _ if start == i => 0.0,
        10 => ascii(u, start, i).parse().unwrap_or(f64::NAN),
        2 | 4 | 8 | 16 | 32 => pow2_radix(u, start, i, r),
        _ => other_radix(u, start, i, r),
    };
    if negative { -v } else { v }
}

/// The digits in a power-of-two radix, rounded to the nearest double (a tie to even) as V8
/// rounds them: the leading bits exactly, the rest as a binary exponent and a sticky bit.
fn pow2_radix(u: Units, from: usize, to: usize, r: u32) -> f64 {
    let shift = r.trailing_zeros();
    let (mut m, mut exp, mut sticky) = (0u64, 0i32, false);
    for i in from..to {
        let d = digit(u.at(i), r).expect("a digit") as u64;
        if m >> 56 == 0 {
            m = m << shift | d;
        } else {
            exp += shift as i32;
            sticky |= d != 0;
        }
    }
    // More than 56 bits are kept whenever a digit is dropped, so the sticky bit sits below the
    // rounding position of the conversion, which rounds to nearest even.
    if sticky {
        m |= 1;
    }
    m as f64 * 2f64.powi(exp)
}

/// The digits in a radix that is neither 10 nor a power of two: V8's accumulation, which the spec
/// allows to be approximate. Digits are taken in groups whose multiplier fits 32 bits, and each
/// group is folded into the double (`result * multiplier + part`), so the result is V8's to the
/// last bit.
fn other_radix(u: Units, from: usize, to: usize, r: u32) -> f64 {
    let mut result = 0.0f64;
    let mut i = from;
    loop {
        let (mut part, mut multiplier) = (0u32, 1u32);
        let mut done = false;
        loop {
            let m = multiplier * r;
            if m > u32::MAX / 36 {
                break;
            }
            part = part * r + digit(u.at(i), r).expect("a digit");
            multiplier = m;
            i += 1;
            if i == to {
                done = true;
                break;
            }
        }
        result = result * multiplier as f64 + part as f64;
        if done {
            return result;
        }
    }
}
