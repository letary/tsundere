//! The operators of the rest of the expression language: `**`, `==` / `!=` (IsLooselyEqual), the
//! nullish tests that `??`, `?.` and `x == null` compile to, and `typeof x === "number"` as a test
//! of the value's tag (`JTypeOf`).

use super::coerce::{Arith, arith_slow};
use super::numbers::num2;
use super::{Ctl, St, branch, next, reg, set};
use crate::js::Js;
use crate::number::exponentiate;
use crate::object::{decref_if_heap, is_callable};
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
        && len(O::JTypeOf) == super::JUMP_WORDS
        && len(O::JNTypeOf) == super::JUMP_WORDS
);

/// What `typeof` gives, by the operand B of `JTypeOf` / `JNTypeOf`: a comparison of `typeof x` with
/// one of these strings is a test of `x`'s tag, no string made (a comparison with any other string
/// is false, which the compiler folds).
pub const TYPEOF_NAMES: [&str; 8] = ["undefined", "object", "boolean", "number", "string", "symbol", "function", "bigint"];
pub const TYPEOF_UNDEFINED: u32 = 0;
pub const TYPEOF_OBJECT: u32 = 1;
pub const TYPEOF_BOOLEAN: u32 = 2;
pub const TYPEOF_NUMBER: u32 = 3;
pub const TYPEOF_STRING: u32 = 4;
pub const TYPEOF_SYMBOL: u32 = 5;
pub const TYPEOF_FUNCTION: u32 = 6;
pub const TYPEOF_BIGINT: u32 = 7;

/// Whether `typeof v` is `TYPEOF_NAMES[t]`: what `convert::type_of` decides, without the string.
/// `v` is a register's value (no cell: the verifier's `Val`).
#[inline(always)]
pub(crate) fn type_is(v: Value, t: u32) -> bool {
    match t {
        TYPEOF_UNDEFINED => v == Value::UNDEFINED,
        TYPEOF_OBJECT => v == Value::NULL || (v.is_object() && !unsafe { is_callable(v.ptr()) }),
        TYPEOF_BOOLEAN => v == Value::TRUE || v == Value::FALSE,
        TYPEOF_NUMBER => v.is_int() || v.is_double(),
        TYPEOF_STRING => v.is_string(),
        TYPEOF_SYMBOL => v.is_symbol(),
        TYPEOF_FUNCTION => v.is_object() && unsafe { is_callable(v.ptr()) },
        TYPEOF_BIGINT => v.is_bigint(),
        _ => false,
    }
}

/// `JTypeOf A B` + AUX: jumps when `typeof R[A]` is `TYPEOF_NAMES[B]`.
#[inline(always)]
pub(super) unsafe fn op_jtypeof(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, type_is(*reg(s, a(i)), b(i) as u32)) }
}

/// `JNTypeOf A B` + AUX: jumps when `typeof R[A]` is not `TYPEOF_NAMES[B]`.
#[inline(always)]
pub(super) unsafe fn op_jntypeof(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, !type_is(*reg(s, a(i)), b(i) as u32)) }
}

/// `Pow A B C`: R[A] = R[B] ** R[C] (ToNumeric of both, which can run an object's `valueOf`,
/// then Number::exponentiate, or BigInt::exponentiate of two BigInts).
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
    if x.is_bigint() || y.is_bigint() {
        return loose_eq_bigint(x, y);
    }
    // A number and a string: the string as a number.
    convert::plain_number(x) == convert::plain_number(y)
}

/// IsLooselyEqual of a BigInt and a number, a string or another BigInt (the earlier cases took
/// the rest; a boolean became a number): another BigInt by value, a number by its mathematical
/// value, a string through StringToBigInt (a text that is none equals nothing).
#[cold]
#[inline(never)]
fn loose_eq_bigint(x: Value, y: Value) -> bool {
    let (b, o) = if x.is_bigint() { (x, y) } else { (y, x) };
    unsafe {
        if o.is_bigint() {
            return crate::bigint::equals(b, o);
        }
        let f = if o == Value::TRUE || o == Value::FALSE { Some((o == Value::TRUE) as i32 as f64) } else { o.to_f64() };
        if let Some(f) = f {
            return crate::bigint::compare_f64(b, f) == Some(core::cmp::Ordering::Equal);
        }
        if o.is_string() {
            return match convert::string_to_bigint(o) {
                Some(p) => {
                    let r = crate::bigint::equals(b, p);
                    crate::object::decref(p);
                    r
                }
                None => false,
            };
        }
        false
    }
}
