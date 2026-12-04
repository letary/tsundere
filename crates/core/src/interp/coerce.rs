//! The operators on operands that are not numbers, and the opcodes of strings. The fast paths in
//! `numbers.rs` test for numbers and call these out of line for anything else. The meaning of a
//! conversion is not here: ToPrimitive, ToNumber, ToString, string comparison and concatenation
//! are the string module's (`string`, `string::convert`, `string::primitive`).
//!
//! An object operand converts through ToPrimitive, which can call the program's `valueOf` /
//! `toString` and raise: every slow path here takes the frame's `base` to find where to run JS
//! (`Js::frame`) and returns `EXCEPTION` when the conversion raised. The opcode tests that result
//! only on its slow branch.
//!
//! A BigInt is met here only, where an operand is no number: the numeric operators convert with
//! ToNumeric (`convert::to_numeric`), two BigInts compute a BigInt (`bigint.rs`), a BigInt with a
//! number is a TypeError (`MIX`), and the comparisons and `==` compare a BigInt with a number or a
//! string by their mathematical values.

use super::{Ctl, St, next, reg, set};
use crate::bigint;
use crate::js::Js;
use crate::number::to_int32;
use crate::object::decref_if_heap;
use crate::opcode::{a, b, c};
use crate::string::convert::Numeric;
use crate::string::primitive::{Hint, to_primitive};
use crate::string::{self, ConvError, convert};
use crate::value::Value;
use crate::vm::Vm;
use core::cmp::Ordering;

/// The TypeError of an operator given a BigInt and a number (V8's message).
pub(crate) const MIX: &str = "Cannot mix BigInt and other types, use explicit conversions";

// ---------------------------------------------------------------------------------------------
// Slow paths of the numeric operators

/// The binary operators whose operands convert with ToNumeric (`arith_slow`).
#[derive(Clone, Copy)]
pub(super) enum Arith {
    Sub,
    /// `Incr`'s `x - y` (y the step's int32): a BigInt `x` steps by the BigInt of -y.
    Step,
    Mul,
    Div,
    Rem,
    Pow,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

/// `x op y` when one operand is not a number: ToNumeric of each, left first, then the operator on
/// two numbers or two BigInts, and a TypeError for one of each.
#[cold]
#[inline(never)]
pub(super) unsafe fn arith_slow(vm: *mut Vm, base: *mut Value, op: Arith, x: Value, y: Value) -> Value {
    unsafe {
        if x.is_bigint() && y.is_bigint() {
            return bigint_op(vm, op, x, y);
        }
        let js = Js::frame(vm, base);
        let Ok(nx) = convert::to_numeric(js, x) else { return Value::EXCEPTION };
        let ny = match convert::to_numeric(js, y) {
            Ok(n) => n,
            Err(_) => {
                nx.release();
                return Value::EXCEPTION;
            }
        };
        let r = match (nx, ny) {
            (Numeric::Num(fx), Numeric::Num(fy)) => number_op(op, fx, fy),
            (Numeric::Big(a), Numeric::Num(fy)) if matches!(op, Arith::Step) => bigint::add_small(vm, a, -(fy as i64)),
            (Numeric::Big(a), Numeric::Big(b)) => bigint_op(vm, op, a, b),
            _ => (*vm).throw_type_error(MIX),
        };
        nx.release();
        ny.release();
        r
    }
}

/// ToInt32 of a double (a bitwise operator's operand): out of line, as the int32's path is inline.
#[inline(never)]
pub(super) fn double_int32(v: Value) -> i32 {
    to_int32(v.as_double())
}

/// `x op y` of two numbers.
fn number_op(op: Arith, fx: f64, fy: f64) -> Value {
    let (x, y) = (to_int32(fx), to_int32(fy));
    match op {
        Arith::Sub | Arith::Step => Value::number(fx - fy),
        Arith::Mul => Value::number(fx * fy),
        Arith::Div => Value::number(fx / fy),
        Arith::Rem => Value::number(fx % fy),
        Arith::Pow => Value::literal(crate::number::exponentiate(fx, fy)),
        Arith::And => Value::int(x & y),
        Arith::Or => Value::int(x | y),
        Arith::Xor => Value::int(x ^ y),
        Arith::Shl => Value::int(x.wrapping_shl(y as u32)),
        Arith::Shr => Value::int(x.wrapping_shr(y as u32)),
        Arith::UShr => {
            let r = (x as u32).wrapping_shr(y as u32);
            if r <= i32::MAX as u32 { Value::int(r as i32) } else { Value::number(r as f64) }
        }
    }
}

/// `x op y` of two BigInts (borrowed): the BigInt, or `EXCEPTION`.
unsafe fn bigint_op(vm: *mut Vm, op: Arith, x: Value, y: Value) -> Value {
    let op = match op {
        Arith::Sub | Arith::Step => bigint::Op::Sub,
        Arith::Mul => bigint::Op::Mul,
        Arith::Div => bigint::Op::Div,
        Arith::Rem => bigint::Op::Rem,
        Arith::Pow => bigint::Op::Pow,
        Arith::And => bigint::Op::And,
        Arith::Or => bigint::Op::Or,
        Arith::Xor => bigint::Op::Xor,
        Arith::Shl => bigint::Op::Shl,
        Arith::Shr => bigint::Op::Shr,
        Arith::UShr => return unsafe { (*vm).throw_type_error("BigInts have no unsigned right shift, use >> instead") },
    };
    unsafe { bigint::binary(vm, op, x, y) }
}

/// `x + y` unless both are numbers: ToPrimitive of each (the default hint: `valueOf` first), then
/// a concatenation when either is a string, else a sum of their numbers. A result past the string
/// length limit raises a RangeError.
///
/// `into_x`: the result goes into the register `x` is read from (`s += e`, `s = s + e`), so a
/// string `x` is appended to (`string::append`: in its own cell when that register holds its only
/// count). Only `x` as the register holds it qualifies: a value a conversion made does not.
#[cold]
#[inline(never)]
pub(super) unsafe fn add_slow(vm: *mut Vm, base: *mut Value, x: Value, y: Value, into_x: bool) -> Value {
    unsafe {
        if x.is_string() && y.is_string() {
            let r = if into_x { string::append(x.ptr(), y.ptr()) } else { string::concat2(x.ptr(), y.ptr()) };
            return string_or_raise(vm, r);
        }
        if !x.is_object() && !y.is_object() {
            return add_primitives(vm, Js::frame(vm, base), x, y, into_x);
        }
        let js = Js::frame(vm, base);
        let Ok(px) = to_primitive(js, x, Hint::Default) else { return Value::EXCEPTION };
        let py = match to_primitive(js, y, Hint::Default) {
            Ok(p) => p,
            Err(_) => {
                decref_if_heap(px);
                return Value::EXCEPTION;
            }
        };
        let r = add_primitives(vm, js, px, py, false);
        decref_if_heap(px);
        decref_if_heap(py);
        r
    }
}

/// `+` on two primitives: no JS runs. `into_x` as for `add_slow`.
unsafe fn add_primitives(vm: *mut Vm, js: Js, x: Value, y: Value, into_x: bool) -> Value {
    unsafe {
        if x.is_string() || y.is_string() {
            // ToString of a primitive runs nothing; only a symbol's fails. A string `x` is used
            // as it is, not through a copy with its own count, so that `append` sees the
            // register's count.
            let Ok(sy) = convert::to_string(js, y) else { return Value::EXCEPTION };
            let r = if x.is_string() {
                if into_x { string::append(x.ptr(), sy.ptr()) } else { string::concat2(x.ptr(), sy.ptr()) }
            } else {
                let Ok(sx) = convert::to_string(js, x) else {
                    decref_if_heap(sy);
                    return Value::EXCEPTION;
                };
                let r = string::concat2(sx.ptr(), sy.ptr());
                decref_if_heap(sx);
                r
            };
            decref_if_heap(sy);
            string_or_raise(vm, r)
        } else {
            if x.is_bigint() && y.is_bigint() {
                return bigint::binary(vm, bigint::Op::Add, x, y);
            }
            // ToNumeric of each: a primitive's runs no JS.
            let Ok(nx) = convert::to_numeric(js, x) else { return Value::EXCEPTION };
            let ny = match convert::to_numeric(js, y) {
                Ok(n) => n,
                Err(_) => {
                    nx.release();
                    return Value::EXCEPTION;
                }
            };
            let r = match (nx, ny) {
                (Numeric::Num(fx), Numeric::Num(fy)) => Value::number(fx + fy),
                (Numeric::Big(a), Numeric::Big(b)) => bigint::binary(vm, bigint::Op::Add, a, b),
                _ => (*vm).throw_type_error(MIX),
            };
            nx.release();
            ny.release();
            r
        }
    }
}

/// A string a conversion or a concatenation made, or the RangeError JS raises when it failed
/// (too long, nested too deep).
pub(super) unsafe fn string_or_raise(vm: *mut Vm, r: Result<Value, ConvError>) -> Value {
    match r {
        Ok(v) => v,
        Err(e) => unsafe { (*vm).throw_conv(e) },
    }
}

/// ToNumber of one operand (unary `+`, `f64(x)`): the number as a value, or `EXCEPTION` (a
/// BigInt's is a TypeError).
#[cold]
#[inline(never)]
pub(super) unsafe fn number_slow(vm: *mut Vm, base: *mut Value, x: Value) -> Value {
    unsafe {
        match convert::to_number(Js::frame(vm, base), x) {
            Ok(f) => Value::number(f),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// ToInt32 of an operand that is not an int32, as `x | 0` converts it (`i32(x)`): an int32
/// value, or `EXCEPTION` (a BigInt with the number 0 is `MIX`'s TypeError).
#[cold]
#[inline(never)]
pub(super) unsafe fn int32_slow(vm: *mut Vm, base: *mut Value, v: Value) -> Value {
    unsafe {
        let f = match v.to_f64() {
            Some(f) => f,
            None => match convert::to_numeric(Js::frame(vm, base), v) {
                Ok(Numeric::Num(f)) => f,
                Ok(big) => {
                    big.release();
                    return (*vm).throw_type_error(MIX);
                }
                Err(_) => return Value::EXCEPTION,
            },
        };
        Value::int(to_int32(f))
    }
}

/// The unary operators on an operand that is no number (`-x`, `~x`): ToNumeric, then the
/// operator on the number or the BigInt. The value, or `EXCEPTION`.
#[derive(Clone, Copy)]
pub(super) enum Unary {
    Neg,
    Not,
    /// ToNumeric alone (the old value of `x++`).
    Numeric,
}

#[cold]
#[inline(never)]
pub(super) unsafe fn unary_slow(vm: *mut Vm, base: *mut Value, op: Unary, x: Value) -> Value {
    unsafe {
        let n = if x.is_bigint() {
            Numeric::Big(x)
        } else {
            match convert::to_numeric(Js::frame(vm, base), x) {
                Ok(Numeric::Big(b)) => {
                    // Owned: computed, then given back.
                    let r = unary_slow(vm, base, op, b);
                    crate::object::decref(b);
                    return r;
                }
                Ok(n) => n,
                Err(_) => return Value::EXCEPTION,
            }
        };
        match (op, n) {
            (Unary::Neg, Numeric::Num(f)) => Value::number(-f),
            (Unary::Not, Numeric::Num(f)) => Value::int(!to_int32(f)),
            (Unary::Numeric, Numeric::Num(f)) => Value::number(f),
            (Unary::Neg, Numeric::Big(b)) => bigint::neg(b),
            (Unary::Not, Numeric::Big(b)) => bigint::not(b),
            (Unary::Numeric, Numeric::Big(b)) => {
                crate::object::incref(b);
                b
            }
        }
    }
}

/// The comparisons of `compare_slow`.
#[derive(Clone, Copy)]
pub(super) enum Cmp {
    Lt,
    Le,
}

/// `x < y` / `x <= y` unless both are numbers: ToPrimitive of each with the hint number, then two
/// strings compare by code unit, anything else as numbers. `swapped`: the instruction's operands
/// are the source's in reverse (`a > b` is `b < a`), and JS converts the source's left operand
/// first. `TRUE`, `FALSE` or `EXCEPTION`.
#[cold]
#[inline(never)]
pub(super) unsafe fn compare_slow(vm: *mut Vm, base: *mut Value, op: Cmp, x: Value, y: Value, swapped: bool) -> Value {
    unsafe {
        // Two strings are their own primitives: nothing to convert, no counts to take.
        if x.is_string() && y.is_string() {
            let o = string::compare(x.ptr(), y.ptr());
            return Value::bool(match op {
                Cmp::Lt => o.is_lt(),
                Cmp::Le => o.is_le(),
            });
        }
        compare_other(vm, base, op, x, y, swapped)
    }
}

/// `compare_slow` of operands that are not two strings. Out of line: the strings' path keeps
/// the small frame it had.
#[inline(never)]
unsafe fn compare_other(vm: *mut Vm, base: *mut Value, op: Cmp, x: Value, y: Value, swapped: bool) -> Value {
    unsafe {
        // Two BigInts are their own primitives too.
        if x.is_bigint() && y.is_bigint() {
            return Value::bool(holds(op, Some(bigint::compare(x, y))));
        }
        let js = Js::frame(vm, base);
        let (first, second) = if swapped { (y, x) } else { (x, y) };
        let Ok(p1) = to_primitive(js, first, Hint::Number) else { return Value::EXCEPTION };
        let p2 = match to_primitive(js, second, Hint::Number) {
            Ok(p) => p,
            Err(_) => {
                decref_if_heap(p1);
                return Value::EXCEPTION;
            }
        };
        let (px, py) = if swapped { (p2, p1) } else { (p1, p2) };
        let r = if px.is_string() && py.is_string() {
            Ok(Some(string::compare(px.ptr(), py.ptr())))
        } else {
            compare_primitives(js, px, py)
        };
        decref_if_heap(p1);
        decref_if_heap(p2);
        match r {
            Ok(o) => Value::bool(holds(op, o)),
            Err(()) => Value::EXCEPTION,
        }
    }
}

/// Whether the order `o` of two values (`None`: unordered, a NaN) makes `op` true.
#[inline]
fn holds(op: Cmp, o: Option<Ordering>) -> bool {
    match op {
        Cmp::Lt => o == Some(Ordering::Less),
        Cmp::Le => matches!(o, Some(Ordering::Less | Ordering::Equal)),
    }
}

/// IsLessThan's order of two primitives that are not both strings: a BigInt against a string
/// through StringToBigInt (a text that is none is unordered), else ToNumeric of each (a symbol's
/// is a TypeError) and the numbers' or the BigInts' order, a BigInt and a number by their
/// mathematical values.
unsafe fn compare_primitives(js: Js, x: Value, y: Value) -> Result<Option<Ordering>, ()> {
    unsafe {
        if x.is_bigint() && y.is_string() {
            return Ok(convert::string_to_bigint(y).map(|b| {
                let o = bigint::compare(x, b);
                crate::object::decref(b);
                o
            }));
        }
        if x.is_string() && y.is_bigint() {
            return Ok(convert::string_to_bigint(x).map(|b| {
                let o = bigint::compare(b, y);
                crate::object::decref(b);
                o
            }));
        }
        let nx = convert::to_numeric(js, x).map_err(|_| ())?;
        let ny = match convert::to_numeric(js, y) {
            Ok(n) => n,
            Err(_) => {
                nx.release();
                return Err(());
            }
        };
        let o = match (nx, ny) {
            (Numeric::Num(fx), Numeric::Num(fy)) => fx.partial_cmp(&fy),
            (Numeric::Big(a), Numeric::Big(b)) => Some(bigint::compare(a, b)),
            (Numeric::Big(a), Numeric::Num(f)) => bigint::compare_f64(a, f),
            (Numeric::Num(f), Numeric::Big(b)) => bigint::compare_f64(b, f).map(Ordering::reverse),
        };
        nx.release();
        ny.release();
        Ok(o)
    }
}

/// `===` unless both are int32: strings by contents, numbers and BigInts by value, the rest by
/// identity.
#[inline(never)]
pub(super) fn strict_eq_slow(x: Value, y: Value) -> bool {
    // Two strings or two BigInts compare their contents: one branch for both, so that only it
    // needs a frame (the numbers' and the identities' paths keep none).
    if (x.is_string() && y.is_string()) || (x.is_bigint() && y.is_bigint()) {
        return if x.is_string() { unsafe { string::equals(x.ptr(), y.ptr()) } } else { bigint_equals(x, y) };
    }
    match (x.to_f64(), y.to_f64()) {
        (Some(fx), Some(fy)) => fx == fy,
        _ => x.0 == y.0,
    }
}

#[inline(never)]
fn bigint_equals(x: Value, y: Value) -> bool {
    unsafe { bigint::equals(x, y) }
}

#[inline(never)]
pub(super) fn truthy_slow(v: Value) -> bool {
    if v.is_int() {
        v.as_int() != 0
    } else if v.is_double() {
        let f = v.as_double();
        f != 0.0 && !f.is_nan()
    } else if v.is_string() {
        convert::length(v) != 0
    } else if v.0 < crate::value::TAG_BIGINT {
        // An object (the tags below the BigInt's are the object's, the string's and the cell's).
        true
    } else {
        match v.0 >> 48 {
            0xFFFB => !unsafe { bigint::is_zero(v) },
            0xFFFD => true,
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Opcodes

/// `TypeOf A B`: R[A] = `typeof R[B]`.
#[inline(always)]
pub(super) unsafe fn op_typeof(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = convert::type_of(*reg(s, b(i)));
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `ToStr A B`: R[A] = ToString(R[B]). A template literal converts a substitution with it when a
/// later one could see what the conversion did.
#[inline(always)]
pub(super) unsafe fn op_tostr(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, tostr(s.vm, s.base, *reg(s, b(i))));
        set(reg(s, a(i)), r);
        next(s)
    }
}

#[inline(never)]
pub(super) unsafe fn tostr(vm: *mut Vm, base: *mut Value, x: Value) -> Value {
    unsafe { convert::to_string(Js::frame(vm, base), x).unwrap_or(Value::EXCEPTION) }
}

/// `ToNum A B`: R[A] = ToNumber(R[B]), the unary `+`.
#[inline(always)]
pub(super) unsafe fn op_tonum(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = if x.to_f64().is_some() { x } else { check!(s, number_slow(s.vm, s.base, x)) };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `ToNumeric A B`: R[A] = ToNumeric(R[B]): a number or a BigInt (the old value of `x++`).
#[inline(always)]
pub(super) unsafe fn op_tonumeric(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = if x.to_f64().is_some() { x } else { check!(s, unary_slow(s.vm, s.base, Unary::Numeric, x)) };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `StrCat A B C`: R[A] = ToString of the C values from R[B], concatenated (a template literal).
#[inline(always)]
pub(super) unsafe fn op_strcat(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, strcat(s.vm, s.base, reg(s, b(i)), c(i)));
        set(reg(s, a(i)), r);
        next(s)
    }
}

#[inline(never)]
pub(super) unsafe fn strcat(vm: *mut Vm, base: *mut Value, parts: *const Value, n: usize) -> Value {
    unsafe {
        // The JS a conversion runs works above this frame (`Js::frame`): the registers this slice
        // borrows do not change under it.
        let parts = core::slice::from_raw_parts(parts, n);
        convert::concat(Js::frame(vm, base), parts).unwrap_or(Value::EXCEPTION)
    }
}
