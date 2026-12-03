//! The operators of the rest of the expression language: `**`, `==` / `!=` (IsLooselyEqual) and
//! the nullish tests that `??`, `?.` and `x == null` compile to.

use super::coerce::{Arith, arith_slow};
use super::numbers::num2;
use super::{Ctl, St, branch, next, reg, set};
use crate::js::Js;
use crate::number::exponentiate;
use crate::object::decref_if_heap;
use crate::opcode::{Op as O, a, b, c, len};
use crate::string::primitive::{Hint, to_primitive};
use crate::string::{self, convert};
use crate::value::Value;
use crate::vm::Vm;

const _: () = assert!(
    len(O::JLooseEq) == super::JUMP_WORDS
        && len(O::JLooseNe) == super::JUMP_WORDS
        && len(O::JmpNil) == super::JUMP_WORDS
        && len(O::JmpNotNil) == super::JUMP_WORDS
);

/// `Pow A B C`: R[A] = R[B] ** R[C] (ToNumber of both, which can run an object's `valueOf`,
/// then Number::exponentiate).
#[inline(always)]
pub(super) unsafe fn op_pow(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (x, y) = (*reg(s, b(i)), *reg(s, c(i)));
        let r = match num2(x, y) {
            Some((fx, fy)) => Value::literal(exponentiate(fx, fy)),
            None => check!(s, arith_slow(s.vm, s.base, Arith::Pow, x, y)),
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// undefined or null.
#[inline(always)]
fn nil(v: Value) -> bool {
    v == Value::UNDEFINED || v == Value::NULL
}

/// `JmpNil A` + AUX: jumps when R[A] is undefined or null.
#[inline(always)]
pub(super) unsafe fn op_jmpnil(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, nil(*reg(s, a(i)))) }
}

/// `JmpNotNil A` + AUX: jumps when R[A] is neither undefined nor null.
#[inline(always)]
pub(super) unsafe fn op_jmpnotnil(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, !nil(*reg(s, a(i)))) }
}

/// `JLooseEq A B` + AUX: jumps when R[A] == R[B].
#[inline(always)]
pub(super) unsafe fn op_jlooseeq(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (x, y) = (*reg(s, a(i)), *reg(s, b(i)));
        let t = if Value::both_int(x, y) { x == y } else { check!(s, loose_eq(s.vm, s.base, x, y)) == Value::TRUE };
        branch(s, t)
    }
}

/// `JLooseNe A B` + AUX: jumps when R[A] != R[B].
#[inline(always)]
pub(super) unsafe fn op_jloosene(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (x, y) = (*reg(s, a(i)), *reg(s, b(i)));
        let t = if Value::both_int(x, y) { x == y } else { check!(s, loose_eq(s.vm, s.base, x, y)) == Value::TRUE };
        branch(s, !t)
    }
}

/// IsLooselyEqual: `TRUE`, `FALSE`, or `EXCEPTION`. An object against a primitive other than
/// undefined and null converts through ToPrimitive (the default hint: `valueOf` first), which can
/// run JS and raise, then compares again.
#[inline(never)]
unsafe fn loose_eq(vm: *mut Vm, base: *mut Value, x: Value, y: Value) -> Value {
    unsafe {
        let objects = x.is_object() != y.is_object() && !nil(x) && !nil(y);
        if !objects {
            return Value::bool(loose_eq_primitive(x, y));
        }
        let js = Js::frame(vm, base);
        let (o, other) = if x.is_object() { (x, y) } else { (y, x) };
        let Ok(p) = to_primitive(js, o, Hint::Default) else { return Value::EXCEPTION };
        // IsLooselyEqual is symmetric, which the order of the operands does not change.
        let r = loose_eq_primitive(p, other);
        decref_if_heap(p);
        Value::bool(r)
    }
}

/// IsLooselyEqual on two values neither of which needs ToPrimitive (two objects compare by
/// identity, an object against undefined or null is false).
pub(super) fn loose_eq_primitive(x: Value, y: Value) -> bool {
    let boolean = |v: Value| v == Value::TRUE || v == Value::FALSE;
    if let (Some(fx), Some(fy)) = (x.to_f64(), y.to_f64()) {
        return fx == fy;
    }
    if x.is_string() && y.is_string() {
        return unsafe { string::equals(x.ptr(), y.ptr()) };
    }
    if nil(x) || nil(y) {
        return nil(x) && nil(y);
    }
    // A symbol equals itself only.
    if x.is_symbol() || y.is_symbol() {
        return x == y;
    }
    if x.is_object() && y.is_object() {
        return x == y;
    }
    if boolean(x) && boolean(y) {
        return x == y;
    }
    // A boolean compares as its number, then again.
    if boolean(x) {
        return loose_eq_primitive(Value::int((x == Value::TRUE) as i32), y);
    }
    if boolean(y) {
        return loose_eq_primitive(x, Value::int((y == Value::TRUE) as i32));
    }
    if x.is_object() || y.is_object() {
        return false;
    }
    // A number and a string: the string as a number.
    convert::plain_number(x) == convert::plain_number(y)
}
