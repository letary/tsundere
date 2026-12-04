//! The opcodes of numbers: arithmetic and compare-and-jump. An operand that is not a number takes
//! the slow paths in `coerce.rs`, which convert through ToPrimitive and so can raise: each fast
//! path returns `None` for them, and only that branch tests for an exception. A BigInt is such an
//! operand: its operators are the slow paths' (`bigint.rs`).

use super::coerce::{Arith, Cmp, Unary, add_slow, arith_slow, compare_slow, double_int32, strict_eq_slow, unary_slow};
use super::{Ctl, St, branch, next, reg, set};
use crate::opcode::{Op as O, a, b, c, sc};
use crate::value::Value;

// ---------------------------------------------------------------------------------------------
// Arithmetic. An operand that is not a number takes the slow paths in `coerce.rs`.

/// The operands as doubles, when both are numbers. Kept inline for the mixed int32 / double pair
/// too: literals like `2` meet doubles all the time, and moving that pair out of line measured 9%
/// slower on Mandelbrot.
#[inline(always)]
pub(super) fn num2(x: Value, y: Value) -> Option<(f64, f64)> {
    match (x.to_f64(), y.to_f64()) {
        (Some(fx), Some(fy)) => Some((fx, fy)),
        _ => None,
    }
}

/// `x + y` on two numbers; `None` sends anything else to `add_slow`, which can raise (a
/// conversion's method, a concatenation past the string length limit), so its result is tested
/// apart (`add_op!`).
#[inline(always)]
pub(super) fn add_num(x: Value, y: Value) -> Option<Value> {
    if Value::both_int(x, y) {
        let (r, o) = x.as_int().overflowing_add(y.as_int());
        if !o {
            return Some(Value::int(r));
        }
    }
    match (x.to_f64(), y.to_f64()) {
        (Some(fx), Some(fy)) => Some(Value::double(fx + fy)),
        _ => None,
    }
}

#[inline(always)]
pub(super) fn sub(x: Value, y: Value) -> Option<Value> {
    if Value::both_int(x, y) {
        let (r, o) = x.as_int().overflowing_sub(y.as_int());
        if !o {
            return Some(Value::int(r));
        }
    }
    let (fx, fy) = num2(x, y)?;
    Some(Value::double(fx - fy))
}

#[inline(always)]
pub(super) fn mul(x: Value, y: Value) -> Option<Value> {
    if Value::both_int(x, y) {
        let (xi, yi) = (x.as_int(), y.as_int());
        let r = xi as i64 * yi as i64;
        // A zero product with a negative factor is -0, which is not an int32.
        if r as i32 as i64 == r && (r != 0 || (xi | yi) >= 0) {
            return Some(Value::int(r as i32));
        }
    }
    let (fx, fy) = num2(x, y)?;
    Some(Value::double(fx * fy))
}

#[inline(always)]
pub(super) fn div(x: Value, y: Value) -> Option<Value> {
    let (fx, fy) = num2(x, y)?;
    Some(Value::double(fx / fy))
}

#[inline(always)]
pub(super) fn rem(x: Value, y: Value) -> Option<Value> {
    if Value::both_int(x, y) {
        let (xi, yi) = (x.as_int(), y.as_int());
        if xi >= 0 && yi > 0 {
            return Some(Value::int(xi % yi));
        }
    }
    let (fx, fy) = num2(x, y)?;
    Some(rem_f(fx, fy))
}

#[inline(never)]
pub(super) fn rem_f(fx: f64, fy: f64) -> Value {
    Value::number(fx % fy)
}

/// `$rr A B C`: R[A] = R[B] op R[C]; `$rk`: the same with constant C. A non-number operand goes to
/// `arith_slow` (ToNumber, which can raise).
macro_rules! arith_op {
    ($rr:ident, $rk:ident, $f:ident, $op:expr) => {
        #[inline(always)]
        pub(super) unsafe fn $rr(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (x, y) = (*reg(s, b(i)), *reg(s, c(i)));
                let r = match $f(x, y) {
                    Some(r) => r,
                    None => check!(s, arith_slow(s.vm, s.base, $op, x, y)),
                };
                set(reg(s, a(i)), r);
                next(s)
            }
        }

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (x, y) = (*reg(s, b(i)), *s.k.add(c(i)));
                let r = match $f(x, y) {
                    Some(r) => r,
                    None => check!(s, arith_slow(s.vm, s.base, $op, x, y)),
                };
                set(reg(s, a(i)), r);
                next(s)
            }
        }
    };
}

arith_op!(op_sub, op_subk, sub, Arith::Sub);
arith_op!(op_mul, op_mulk, mul, Arith::Mul);
arith_op!(op_div, op_divk, div, Arith::Div);
arith_op!(op_mod, op_modk, rem, Arith::Rem);

/// `Add`, `AddK`, `AddI`: R[A] = R[B] + the right operand. With A = B (`s += e`) a string R[B]
/// can be appended to in place (`add_slow`).
macro_rules! add_op {
    ($name:ident, |$s:ident, $i:ident| $y:expr) => {
        #[inline(always)]
        pub(super) unsafe fn $name($s: &mut St, $i: u32) -> Ctl {
            unsafe {
                let x = *reg($s, b($i));
                let y = $y;
                let r = match add_num(x, y) {
                    Some(r) => r,
                    None => check!($s, add_slow($s.vm, $s.base, x, y, a($i) == b($i))),
                };
                set(reg($s, a($i)), r);
                next($s)
            }
        }
    };
}

add_op!(op_add, |s, i| *reg(s, c(i)));
add_op!(op_addk, |s, i| *s.k.add(c(i)));
add_op!(op_addi, |s, i| Value::int(sc(i)));

/// `Incr A B C`: `++` / `--`, R[A] = ToNumeric(R[B]) - C, C signed as `SubI`'s (-1 for `++`, 1
/// for `--`): a BigInt stepped by the BigInt of -C. On numbers it is `SubI` (`x - (-1)`, which
/// converts a string as `++` does, where `+ 1` would concatenate); it differs from it on a BigInt,
/// which `- (-1)` meets with a TypeError.
#[inline(always)]
pub(super) unsafe fn op_incr(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (x, y) = (*reg(s, b(i)), Value::int(sc(i)));
        let r = match sub(x, y) {
            Some(r) => r,
            None => check!(s, arith_slow(s.vm, s.base, Arith::Step, x, y)),
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_subi(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (x, y) = (*reg(s, b(i)), Value::int(sc(i)));
        let r = match sub(x, y) {
            Some(r) => r,
            None => check!(s, arith_slow(s.vm, s.base, Arith::Sub, x, y)),
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// ToInt32 of a number operand: inline for an int32, out of line for a double (`double_int32`);
/// `None` for anything else.
#[inline(always)]
fn int32_of(v: Value) -> Option<i32> {
    if v.is_int() {
        Some(v.as_int())
    } else if v.is_double() {
        Some(double_int32(v))
    } else {
        None
    }
}

/// A bitwise operator: two int32s inline; two numbers converted with ToInt32 (a double out of line,
/// `double_int32`); anything else `arith_slow` (ToNumeric, which can run JS and raise; two BigInts'
/// operator).
macro_rules! bitop {
    ($name:ident, $op:expr, |$x:ident, $y:ident| $e:expr) => {
        #[inline(always)]
        pub(super) unsafe fn $name(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (vx, vy) = (*reg(s, b(i)), *reg(s, c(i)));
                let r = if Value::both_int(vx, vy) {
                    let ($x, $y) = (vx.as_int(), vy.as_int());
                    $e
                } else {
                    match (int32_of(vx), int32_of(vy)) {
                        (Some($x), Some($y)) => $e,
                        _ => check!(s, arith_slow(s.vm, s.base, $op, vx, vy)),
                    }
                };
                set(reg(s, a(i)), r);
                next(s)
            }
        }
    };
}

bitop!(op_bitand, Arith::And, |x, y| Value::int(x & y));
bitop!(op_bitor, Arith::Or, |x, y| Value::int(x | y));
bitop!(op_bitxor, Arith::Xor, |x, y| Value::int(x ^ y));
bitop!(op_shl, Arith::Shl, |x, y| Value::int(x.wrapping_shl(y as u32)));
bitop!(op_shr, Arith::Shr, |x, y| Value::int(x.wrapping_shr(y as u32)));
bitop!(op_ushr, Arith::UShr, |x, y| {
    let r = (x as u32).wrapping_shr(y as u32);
    if r <= i32::MAX as u32 { Value::int(r as i32) } else { Value::double(r as f64) }
});

#[inline(always)]
pub(super) unsafe fn op_neg(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = if x.is_int() && x.as_int() != 0 && x.as_int() != i32::MIN {
            Value::int(-x.as_int())
        } else {
            match x.to_f64() {
                Some(f) => Value::double(-f),
                None => check!(s, unary_slow(s.vm, s.base, Unary::Neg, x)),
            }
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_bitnot(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = match int32_of(x) {
            Some(x) => Value::int(!x),
            None => check!(s, unary_slow(s.vm, s.base, Unary::Not, x)),
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

// ---------------------------------------------------------------------------------------------
// Compare and jump

/// `x < y` on two numbers; `None` for anything else (`compare_slow`).
#[inline(always)]
pub(super) fn lt(x: Value, y: Value) -> Option<bool> {
    if Value::both_int(x, y) { Some(x.as_int() < y.as_int()) } else { num2(x, y).map(|(fx, fy)| fx < fy) }
}

#[inline(always)]
pub(super) fn le(x: Value, y: Value) -> Option<bool> {
    if Value::both_int(x, y) { Some(x.as_int() <= y.as_int()) } else { num2(x, y).map(|(fx, fy)| fx <= fy) }
}

/// IsStrictlyEqual (`===`); also `Handle::strict_equals`.
#[inline(always)]
pub(crate) fn strict_eq(x: Value, y: Value) -> bool {
    if Value::both_int(x, y) { x.0 == y.0 } else { strict_eq_slow(x, y) }
}

/// A relational compare-and-jump: `$fast(x, y)` on numbers, `compare_slow` (ToPrimitive, which can
/// raise) for anything else; `$neg` jumps when the comparison is false. Of two registers, C = 1
/// says the compiler swapped them (`a > b` is `b < a`), which the conversion order follows.
macro_rules! cmp_op {
    ($rr_op:ident => $rr:ident, $rk_op:ident => $rk:ident, $fast:ident, $cmp:expr, $neg:literal) => {
        const _: () = assert!(
            crate::opcode::len(O::$rr_op) == super::JUMP_WORDS && crate::opcode::len(O::$rk_op) == super::JUMP_WORDS
        );

        #[inline(always)]
        pub(super) unsafe fn $rr(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (x, y) = (*reg(s, a(i)), *reg(s, b(i)));
                let t = match $fast(x, y) {
                    Some(t) => t,
                    None => check!(s, compare_slow(s.vm, s.base, $cmp, x, y, c(i) != 0)) == Value::TRUE,
                };
                branch(s, t != $neg)
            }
        }

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (x, y) = (*reg(s, a(i)), *s.k.add(b(i)));
                let t = match $fast(x, y) {
                    Some(t) => t,
                    None => check!(s, compare_slow(s.vm, s.base, $cmp, x, y, false)) == Value::TRUE,
                };
                branch(s, t != $neg)
            }
        }
    };
}

/// `x > k` is `k < x`: the constant on the left (it converts to itself, so the order is moot).
macro_rules! cmp_k {
    ($rk_op:ident => $rk:ident, $fast:ident, $cmp:expr, $neg:literal) => {
        const _: () = assert!(crate::opcode::len(O::$rk_op) == super::JUMP_WORDS);

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let (x, y) = (*reg(s, a(i)), *s.k.add(b(i)));
                let t = match $fast(y, x) {
                    Some(t) => t,
                    None => check!(s, compare_slow(s.vm, s.base, $cmp, y, x, true)) == Value::TRUE,
                };
                branch(s, t != $neg)
            }
        }
    };
}

cmp_op!(JLt => op_jlt, JLtK => op_jltk, lt, Cmp::Lt, false);
cmp_op!(JLe => op_jle, JLeK => op_jlek, le, Cmp::Le, false);
cmp_op!(JNLt => op_jnlt, JNLtK => op_jnltk, lt, Cmp::Lt, true);
cmp_op!(JNLe => op_jnle, JNLeK => op_jnlek, le, Cmp::Le, true);
cmpjump!(JEq => op_jeq, JEqK => op_jeqk, |x, y| strict_eq(x, y));
cmpjump!(JNe => op_jne, JNeK => op_jnek, |x, y| !strict_eq(x, y));

cmp_k!(JGtK => op_jgtk, lt, Cmp::Lt, false);
cmp_k!(JGeK => op_jgek, le, Cmp::Le, false);
cmp_k!(JNGtK => op_jngtk, lt, Cmp::Lt, true);
cmp_k!(JNGeK => op_jngek, le, Cmp::Le, true);
