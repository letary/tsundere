//! The opcodes of the declared types f64 / i32.

use super::coerce::{int32_slow, number_slow};
use super::{Ctl, St, branch, next, reg, set};
use crate::number::to_int32;
use crate::opcode::{Op as O, a, b, c, sc};
use crate::value::Value;

// ---------------------------------------------------------------------------------------------
// Typed forms: the operands are known to be doubles (`..F`) or int32 (`..W`), so no tag is
// tested. What stays is what the semantics need: the overflow test of an int32 result.
//
// The compiler emits them for the declared types `f64` / `i32`, which it proves. See
// docs/language.md, "Declared types".

#[inline(always)]
pub(super) fn addf(x: Value, y: Value) -> Value {
    Value::double(x.as_double() + y.as_double())
}

#[inline(always)]
pub(super) fn subf(x: Value, y: Value) -> Value {
    Value::double(x.as_double() - y.as_double())
}

#[inline(always)]
pub(super) fn mulf(x: Value, y: Value) -> Value {
    Value::double(x.as_double() * y.as_double())
}

#[inline(always)]
pub(super) fn divf(x: Value, y: Value) -> Value {
    Value::double(x.as_double() / y.as_double())
}

/// `ModF`: also the slow path compiled code calls (crates/jit).
#[inline(always)]
pub fn remf(x: Value, y: Value) -> Value {
    Value::number(x.as_double() % y.as_double())
}

#[inline(always)]
pub(super) fn divw(x: Value, y: Value) -> Value {
    Value::double(x.as_int() as f64 / y.as_int() as f64)
}

arith!(op_addf, op_addkf, addf);
arith!(op_subf, op_subkf, subf);
arith!(op_mulf, op_mulkf, mulf);
arith!(op_divf, op_divkf, divf);
arith!(op_modf, op_modkf, remf);
/// `DivW A B C`: int32 / int32, a double.
#[inline(always)]
pub(super) unsafe fn op_divw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = divw(*reg(s, b(i)), *reg(s, c(i)));
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `AddIW A B sC`: R[A] = R[B] + sC, the step of a loop counter the compiler proved stays an
/// int32 (`compile/counter.rs`). The proof takes a bound's `length` for one below 2^31, which an
/// object of the program's can break (`{ length: 2 ** 32 }`): the step past 2^31 - 1 is then a
/// RangeError (`counter_overflow`), since an `i32` cannot go on where JS's number would.
#[inline(always)]
pub(super) unsafe fn op_addiw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let Some(r) = (*reg(s, b(i))).as_int().checked_add(sc(i)) else { return counter_overflow(s) };
        set(reg(s, a(i)), Value::int(r));
        next(s)
    }
}

/// `SubIW A B sC`: R[A] = R[B] - sC, as `AddIW`.
#[inline(always)]
pub(super) unsafe fn op_subiw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let Some(r) = (*reg(s, b(i))).as_int().checked_sub(sc(i)) else { return counter_overflow(s) };
        set(reg(s, a(i)), Value::int(r));
        next(s)
    }
}

/// The RangeError of a proved counter's step out of the int32 range, raised at the step.
#[cold]
#[inline(never)]
unsafe fn counter_overflow(s: &mut St) -> Ctl {
    unsafe {
        (*s.vm).throw_range_error(&crate::error::unsupported("an i32 loop counter stepped out of the int32 range"));
        super::throw::throw(s)
    }
}

macro_rules! bitopw {
    ($name:ident, |$x:ident, $y:ident| $e:expr) => {
        #[inline(always)]
        pub(super) unsafe fn $name(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let $x = (*reg(s, b(i))).as_int();
                let $y = (*reg(s, c(i))).as_int();
                set(reg(s, a(i)), Value::int($e));
                next(s)
            }
        }
    };
}

bitopw!(op_bitandw, |x, y| x & y);
bitopw!(op_bitorw, |x, y| x | y);
bitopw!(op_bitxorw, |x, y| x ^ y);
bitopw!(op_shlw, |x, y| x.wrapping_shl(y as u32));
bitopw!(op_shrw, |x, y| x.wrapping_shr(y as u32));

cmpjump!(JLtF => op_jltf, JLtKF => op_jltkf, |x, y| x.as_double() < y.as_double());
cmpjump!(JLeF => op_jlef, JLeKF => op_jlekf, |x, y| x.as_double() <= y.as_double());
cmpjump!(JNLtF => op_jnltf, JNLtKF => op_jnltkf, |x, y| !(x.as_double() < y.as_double()));
cmpjump!(JNLeF => op_jnlef, JNLeKF => op_jnlekf, |x, y| !(x.as_double() <= y.as_double()));
cmpjump!(JEqF => op_jeqf, JEqKF => op_jeqkf, |x, y| x.as_double() == y.as_double());
cmpjump!(JNeF => op_jnef, JNeKF => op_jnekf, |x, y| x.as_double() != y.as_double());
cmpjump_k!(JGtKF => op_jgtkf, |x, y| y.as_double() < x.as_double());
cmpjump_k!(JGeKF => op_jgekf, |x, y| y.as_double() <= x.as_double());
cmpjump_k!(JNGtKF => op_jngtkf, |x, y| !(y.as_double() < x.as_double()));
cmpjump_k!(JNGeKF => op_jngekf, |x, y| !(y.as_double() <= x.as_double()));

cmpjump!(JLtW => op_jltw, JLtKW => op_jltkw, |x, y| x.as_int() < y.as_int());
cmpjump!(JLeW => op_jlew, JLeKW => op_jlekw, |x, y| x.as_int() <= y.as_int());
cmpjump!(JNLtW => op_jnltw, JNLtKW => op_jnltkw, |x, y| x.as_int() >= y.as_int());
cmpjump!(JNLeW => op_jnlew, JNLeKW => op_jnlekw, |x, y| x.as_int() > y.as_int());
cmpjump!(JEqW => op_jeqw, JEqKW => op_jeqkw, |x, y| x.0 == y.0);
cmpjump!(JNeW => op_jnew, JNeKW => op_jnekw, |x, y| x.0 != y.0);
cmpjump_k!(JGtKW => op_jgtkw, |x, y| x.as_int() > y.as_int());
cmpjump_k!(JGeKW => op_jgekw, |x, y| x.as_int() >= y.as_int());
cmpjump_k!(JNGtKW => op_jngtkw, |x, y| x.as_int() <= y.as_int());
cmpjump_k!(JNGeKW => op_jngekw, |x, y| x.as_int() < y.as_int());

// Conversions and wrapping forms of the declared types. `ToF64` / `ToI32` are the gates `f64(x)`
// / `i32(x)`: the only instructions that check a value's type for typed code.

/// `UShrW A B C`: `x >>> y` on int32 operands. The result can pass 2^31, so it is a double.
#[inline(always)]
pub(super) unsafe fn op_ushrw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = (*reg(s, b(i))).as_int() as u32;
        let y = (*reg(s, c(i))).as_int() as u32;
        set(reg(s, a(i)), Value::double(x.wrapping_shr(y) as f64));
        next(s)
    }
}

/// `WToF A B`: R[A] = the int32 R[B] as a double (exact).
#[inline(always)]
pub(super) unsafe fn op_wtof(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = (*reg(s, b(i))).as_int();
        set(reg(s, a(i)), Value::double(x as f64));
        next(s)
    }
}

// A gate on something that is not a number converts it as its JS form does (`+x`, `x | 0`):
// ToNumber, which can run the program's `valueOf` and raise (`coerce.rs`). So a gate gives what
// the SDK's function of that name gives in a browser, and typed code what its untyped text does.

/// `ToF64 A B`: `f64(x)`, which is `+x`: an int32 or a double as a double, anything else
/// converted.
#[inline(always)]
pub(super) unsafe fn op_tof64(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = if x.is_double() {
            x
        } else if x.is_int() {
            Value::double(x.as_int() as f64)
        } else {
            // A double: `number_slow` makes it with `Value::number`, never an int32.
            check!(s, number_slow(s.vm, s.base, x))
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `ToI32 A B`: `i32(x)`, which is `x | 0`: an int32 as it is, anything else through ToInt32.
#[inline(always)]
pub(super) unsafe fn op_toi32(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, b(i));
        let r = if v.is_int() { v } else { check!(s, int32_slow(s.vm, s.base, v)) };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `(x * y) | 0` as JS computes it: the product is a double, so past 2^53 it is rounded before
/// the wrap. Up to 2^53 the double is exact and the wrap is its low 32 bits. Compiled code inlines
/// the exact case and calls this for the rest (crates/jit).
#[inline(always)]
pub fn mul_wrap(x: i32, y: i32) -> i32 {
    let p = x as i64 * y as i64;
    if p.unsigned_abs() <= 1 << 53 { p as i32 } else { to_int32(x as f64 * y as f64) }
}

// `i32(a op b)` on int32 operands, which is `(a op b) | 0`. A sum or a difference is exact in a
// double, so its wrap is the wrapping add / sub.
bitopw!(op_addwrap, |x, y| x.wrapping_add(y));
bitopw!(op_subwrap, |x, y| x.wrapping_sub(y));
bitopw!(op_mulwrap, |x, y| mul_wrap(x, y));
