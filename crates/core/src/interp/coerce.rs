//! The operators on operands that are not numbers, and the opcodes of strings. The fast paths in
//! `numbers.rs` test for numbers and call these out of line for anything else. The meaning of a
//! conversion is not here: ToPrimitive, ToNumber, ToString, string comparison and concatenation
//! are the string module's (`string`, `string::convert`, `string::primitive`).
//!
//! An object operand converts through ToPrimitive, which can call the program's `valueOf` /
//! `toString` and raise: every slow path here takes the frame's `base` to find where to run JS
//! (`Js::frame`) and returns `EXCEPTION` when the conversion raised. The opcode tests that result
//! only on its slow branch.

use super::{Ctl, St, next, reg, set};
use crate::js::Js;
use crate::object::decref_if_heap;
use crate::opcode::{a, b, c};
use crate::string::primitive::{Hint, to_primitive};
use crate::string::{self, ConvError, convert};
use crate::value::Value;
use crate::vm::Vm;

// ---------------------------------------------------------------------------------------------
// Slow paths of the numeric operators

/// The binary operators whose operands convert with ToNumber (`arith_slow`).
#[derive(Clone, Copy)]
pub(super) enum Arith {
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
}

/// `x op y` when one operand is not a number: ToNumber of each, left first, then the operator.
#[cold]
#[inline(never)]
pub(super) unsafe fn arith_slow(vm: *mut Vm, base: *mut Value, op: Arith, x: Value, y: Value) -> Value {
    unsafe {
        let js = Js::frame(vm, base);
        let Ok(fx) = convert::to_number(js, x) else { return Value::EXCEPTION };
        let Ok(fy) = convert::to_number(js, y) else { return Value::EXCEPTION };
        match op {
            Arith::Sub => Value::number(fx - fy),
            Arith::Mul => Value::number(fx * fy),
            Arith::Div => Value::number(fx / fy),
            Arith::Rem => Value::number(fx % fy),
            Arith::Pow => Value::literal(crate::number::exponentiate(fx, fy)),
        }
    }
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
            match (convert::primitive_number(vm, x), convert::primitive_number(vm, y)) {
                (Ok(fx), Ok(fy)) => Value::number(fx + fy),
                _ => Value::EXCEPTION,
            }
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

/// ToNumber of one operand (unary `-`, `+`, the bitwise operators): the number as a value, or
/// `EXCEPTION`.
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

/// ToInt32 of an operand that is not an int32: an int32 value, or `EXCEPTION`.
#[cold]
#[inline(never)]
pub(super) unsafe fn int32_slow(vm: *mut Vm, base: *mut Value, v: Value) -> Value {
    unsafe {
        let f = match v.to_f64() {
            Some(f) => f,
            None => match convert::to_number(Js::frame(vm, base), v) {
                Ok(f) => f,
                Err(_) => return Value::EXCEPTION,
            },
        };
        Value::int(crate::number::to_int32(f))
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
            let o = string::compare(px.ptr(), py.ptr());
            match op {
                Cmp::Lt => o.is_lt(),
                Cmp::Le => o.is_le(),
            }
        } else {
            let (Ok(fx), Ok(fy)) = (convert::primitive_number(vm, px), convert::primitive_number(vm, py)) else {
                decref_if_heap(p1);
                decref_if_heap(p2);
                return Value::EXCEPTION;
            };
            match op {
                Cmp::Lt => fx < fy,
                Cmp::Le => fx <= fy,
            }
        };
        decref_if_heap(p1);
        decref_if_heap(p2);
        Value::bool(r)
    }
}

/// `===` unless both are int32: strings by contents, numbers by value, the rest by identity.
#[inline(never)]
pub(super) fn strict_eq_slow(x: Value, y: Value) -> bool {
    if x.is_string() && y.is_string() {
        return unsafe { string::equals(x.ptr(), y.ptr()) };
    }
    match (x.to_f64(), y.to_f64()) {
        (Some(fx), Some(fy)) => fx == fy,
        _ => x.0 == y.0,
    }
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
    } else {
        v.is_heap() || v.is_symbol()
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
