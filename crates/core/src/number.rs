//! ECMAScript's operations on numbers that more than one part of the engine needs: the
//! interpreter, the compiler (constant folding of the typed gates), the JIT's slow paths and the
//! builtins call these, so each meaning is written once.

/// ToInt32 on a double.
pub fn to_int32(f: f64) -> i32 {
    if !f.is_finite() {
        return 0;
    }
    // Within i64 the low 32 bits of the truncated value are the answer. Beyond it the cast would
    // saturate, so the double is reduced modulo 2^32 first (exact: `%` on doubles is).
    if f.abs() < 9.0e18 { f as i64 as i32 } else { (f.trunc() % 4294967296.0) as i64 as i32 }
}

/// ToIntegerOrInfinity of a number: NaN is 0, the rest is truncated toward zero, -0 becomes 0
/// (`+ 0.0` does that), the infinities stay.
pub fn to_integer_or_infinity(f: f64) -> f64 {
    if f.is_nan() { 0.0 } else { f.trunc() + 0.0 }
}

/// ToLength of a number: an integer in 0 ..= 2^53 - 1.
pub fn to_length(f: f64) -> u64 {
    let n = to_integer_or_infinity(f);
    if n <= 0.0 { 0 } else { n.min(9007199254740991.0) as u64 }
}

/// Number::exponentiate (`**`, `Math.pow`): C's `pow` except where JS differs from IEEE 754, a
/// NaN exponent (C: `pow(1, NaN)` is 1) and ±1 to an infinite power (C: 1); both are NaN in JS.
pub fn exponentiate(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() || (base.abs() == 1.0 && exponent.is_infinite()) { f64::NAN } else { base.powf(exponent) }
}

/// The array index a number is: an integer in 0 ..= 2^32 - 2 (-0 is 0).
pub fn array_index(f: f64) -> Option<u32> {
    (f >= 0.0 && f < 4294967295.0 && f == f.trunc()).then_some(f as u32)
}
