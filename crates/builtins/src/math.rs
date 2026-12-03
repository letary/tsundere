//! `Math`. Every function converts its arguments with ToNumber first; the arithmetic is Rust's
//! IEEE 754, which is JS's except where `exponentiate` says otherwise (the VM's, which `**` will
//! share).
//!
//! The spec leaves the transcendental functions' last bit to the implementation; node is the
//! oracle, so they are V8's algorithms: fdlibm, from `fdlibm.rs` where V8's copy differs from the
//! `libm` crate's and from that crate where they agree. `sin` and `cos` are the exception (V8
//! takes them from glibc; see `fdlibm.rs`). `hypot` is V8's own summation.

use crate::fdlibm;
use tsundere_core::native::{Args, Cx, Handle, Table, Throw};
use tsundere_core::number::{exponentiate, to_int32};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MATH: Table = Table {
    methods: &[
        ("abs", abs, 1),
        ("acos", acos, 1),
        ("acosh", acosh, 1),
        ("asin", asin, 1),
        ("asinh", asinh, 1),
        ("atan", atan, 1),
        ("atan2", atan2, 2),
        ("atanh", atanh, 1),
        ("cbrt", cbrt, 1),
        ("ceil", ceil, 1),
        ("clz32", clz32, 1),
        ("cos", cos, 1),
        ("cosh", cosh, 1),
        ("exp", exp, 1),
        ("expm1", expm1, 1),
        ("f16round", f16round, 1),
        ("floor", floor, 1),
        ("fround", fround, 1),
        ("hypot", hypot, 2),
        ("imul", imul, 2),
        ("log", log, 1),
        ("log10", log10, 1),
        ("log1p", log1p, 1),
        ("log2", log2, 1),
        ("max", max, 2),
        ("min", min, 2),
        ("pow", pow, 2),
        ("random", random, 0),
        ("round", round, 1),
        ("sign", sign, 1),
        ("sin", sin, 1),
        ("sinh", sinh, 1),
        ("sqrt", sqrt, 1),
        ("tan", tan, 1),
        ("tanh", tanh, 1),
        ("trunc", trunc, 1),
    ],
    numbers: &[
        ("E", core::f64::consts::E),
        ("LN10", core::f64::consts::LN_10),
        ("LN2", core::f64::consts::LN_2),
        ("LOG10E", core::f64::consts::LOG10_E),
        ("LOG2E", core::f64::consts::LOG2_E),
        ("PI", core::f64::consts::PI),
        ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
        ("SQRT2", core::f64::consts::SQRT_2),
    ],
    strings: &[("@@toStringTag", "Math")],
    ..Table::EMPTY
};

/// ToNumber of the first argument. Inlined: for a number it is a tag test, so a call with a
/// number argument stays free of out-of-line work.
#[inline(always)]
fn arg0(cx: &mut Cx, args: Args) -> Result<f64, Throw> {
    cx.to_number(args.get(0))
}

/// A function of one number.
macro_rules! unary {
    ($($(#[$doc:meta])* $name:ident = $f:expr;)*) => {$(
        $(#[$doc])*
        pub fn $name(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
            let f: fn(f64) -> f64 = $f;
            Ok(Handle::number(f(arg0(cx, args)?)))
        }
    )*};
}

unary! {
    abs = f64::abs;
    ceil = f64::ceil;
    floor = f64::floor;
    sqrt = f64::sqrt;
    /// Toward zero; -0.5 gives -0.
    trunc = f64::trunc;
    /// -1, +1, or the argument itself when it is ±0 or NaN.
    sign = |x| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x };
    /// The nearest integer, a tie toward +∞ (-2.5 gives -2), and -0 for -0.5 ≤ x < 0. Not
    /// `floor(x + 0.5)`, whose addition rounds: 0.49999999999999994 would give 1.
    round = |x| {
        let r = x.floor();
        let r = if x - r >= 0.5 { r + 1.0 } else { r };
        if r == 0.0 && x < 0.0 { -0.0 } else { r }
    };
    /// The nearest float32.
    fround = |x| x as f32 as f64;
    /// The nearest binary16 (round to nearest, a tie to even), as a double.
    f16round = f16_round;
    acos = libm::acos;
    acosh = fdlibm::acosh;
    asin = libm::asin;
    asinh = fdlibm::asinh;
    atan = libm::atan;
    atanh = libm::atanh;
    cbrt = fdlibm::cbrt;
    cos = libm::cos;
    cosh = fdlibm::cosh;
    exp = fdlibm::exp;
    expm1 = libm::expm1;
    log = fdlibm::log;
    log10 = fdlibm::log10;
    log1p = fdlibm::log1p;
    log2 = libm::log2;
    sin = libm::sin;
    sinh = fdlibm::sinh;
    tan = libm::tan;
    tanh = fdlibm::tanh;
}

/// Rounds to binary16: 11 significant bits, exponents down to -14 (subnormals below, in steps of
/// 2^-24), infinity from 65520 on (the first value that rounds past the largest, 65504).
fn f16_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let a = x.abs();
    if a >= 65520.0 {
        return f64::INFINITY.copysign(x);
    }
    // The spacing of binary16 values around `a`: 2^(e - 10) for a in [2^e, 2^(e+1)), and 2^-24
    // below 2^-14.
    let e = ((a.to_bits() >> 52 & 0x7ff) as i32 - 1023).max(-14);
    let ulp = 2f64.powi(e - 10);
    // Exact: a / ulp is a scaling by a power of two. `round_ties_even` is the rounding.
    ((a / ulp).round_ties_even() * ulp).copysign(x)
}

/// Every argument is converted, in order, even after a NaN; -0 is below +0.
pub fn max(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut r = f64::NEG_INFINITY;
    let mut nan = false;
    for a in args.iter() {
        let x = cx.to_number(a)?;
        if x.is_nan() {
            nan = true;
        } else if x > r || (x == 0.0 && r == 0.0 && r.is_sign_negative()) {
            r = x;
        }
    }
    Ok(Handle::number(if nan { f64::NAN } else { r }))
}

/// Every argument is converted, in order, even after a NaN; -0 is below +0.
pub fn min(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut r = f64::INFINITY;
    let mut nan = false;
    for a in args.iter() {
        let x = cx.to_number(a)?;
        if x.is_nan() {
            nan = true;
        } else if x < r || (x == 0.0 && r == 0.0 && x.is_sign_negative()) {
            r = x;
        }
    }
    Ok(Handle::number(if nan { f64::NAN } else { r }))
}

pub fn pow(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let base = cx.to_number(args.get(0))?;
    let exponent = cx.to_number(args.get(1))?;
    Ok(Handle::number(exponentiate(base, exponent)))
}

pub fn atan2(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let y = cx.to_number(args.get(0))?;
    let x = cx.to_number(args.get(1))?;
    Ok(Handle::number(fdlibm::atan2(y, x)))
}

/// `imul(a, b)`: the low 32 bits of the product of ToUint32 of each, as an int32.
pub fn imul(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let a = cx.to_int32(args.get(0))?;
    let b = cx.to_int32(args.get(1))?;
    Ok(Handle::int(a.wrapping_mul(b)))
}

/// `clz32(x)`: the leading zero bits of ToUint32(x).
pub fn clz32(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::int(to_int32(arg0(cx, args)?).leading_zeros() as i32))
}

/// `hypot(...values)`: V8's algorithm, so that the last bit is node's: every argument converted
/// first; an infinity wins over a NaN; otherwise each value is scaled by the largest and the
/// squares summed with Kahan's compensation.
pub fn hypot(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mut abs = Vec::with_capacity(args.len());
    let mut nan = false;
    let mut max = 0.0f64;
    for a in args.iter() {
        let x = cx.to_number(a)?;
        if x.is_nan() {
            nan = true;
            abs.push(0.0);
        } else {
            abs.push(x.abs());
            max = max.max(x.abs());
        }
    }
    if max == f64::INFINITY {
        return Ok(Handle::number(f64::INFINITY));
    }
    if nan {
        return Ok(Handle::number(f64::NAN));
    }
    if max == 0.0 {
        return Ok(Handle::int(0));
    }
    let (mut sum, mut compensation) = (0.0f64, 0.0f64);
    for x in abs {
        let n = x / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    Ok(Handle::number(sum.sqrt() * max))
}

/// The generator's state: process-wide, like the VM's heap, and seeded with a fixed value, so a
/// run is reproducible (a research engine's choice; JS asks only for an approximately uniform
/// distribution). SplitMix64.
static RANDOM: AtomicU64 = AtomicU64::new(0x2545_f491_4f6c_dd1d);

/// `random()`: a double in [0, 1) from the top 53 bits of the next SplitMix64 output.
pub fn random(_cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = RANDOM.load(Ordering::Relaxed).wrapping_add(0x9e37_79b9_7f4a_7c15);
    RANDOM.store(s, Ordering::Relaxed);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    Ok(Handle::number((z >> 11) as f64 * (1.0 / (1u64 << 53) as f64)))
}
