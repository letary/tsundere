//! Dense arrays (docs/language.md, "Dense arrays"): an array of the dense kind `f64` or `i32` (the
//! bit `object::DENSE_F64` / `DENSE_I32` of its header's `a`) holds numbers of that kind only, each
//! a double (`F64`) or an int32 (`I32`) in its element's `Value`, with no hole, from the moment it
//! gets the kind (`make`) to its end. Everything else about it is an ordinary array's: its
//! prototype, its named properties, `length`, iteration, every method.
//!
//! That invariant is what the guarded element instructions read by (`interp/elements.rs`: an
//! element of an array of the kind is read as a raw double / int32), so every store into one, from
//! any code, converts first, as a `Float64Array` element's does: `+x` for `F64`, `x | 0` for `I32`
//! (`store`). The stores, and where each converts:
//!
//! - an element write (`interp::set_element`: `a[i] = x`, `Reflect.set`, the builtins' and the C
//!   API's `set_index`, `defineProperty` of a value): ToNumber first (it can run the program's
//!   `valueOf`), then the write with the number, the array looked at again;
//! - `SetElem`'s fast path: a number below the length, converted in place;
//! - `push` (`Cx::push`): a number appended converted, anything else through the write above;
//! - the typed instructions (`SetElemF` / `SetElemW`): a value of the kind already.
//!
//! What would make a hole is a TypeError that names the index and the length: a write past the end
//! with a gap, `length` made longer, `delete` of an element. A write at the length appends, and
//! `length` made shorter, `pop`, `shift` and `splice` remove elements from the end (the builtins
//! that move elements delete only the last one, which `pop` removes: `builtins/array.rs`). What
//! cannot keep the kind takes the array out of it, for good, into an ordinary array whose elements
//! are still numbers: `freeze`, `seal` and `preventExtensions` (`object::close_array`). Nothing else
//! does: an array never leaves its kind by itself.
//!
//! An ordinary array gets a kind where the program stores it into a place it declared `f64[]` /
//! `i32[]` (`ToDense`, `make`), in place, so every holder of it sees the same array: its elements
//! converted with no code run (a number as its kind holds it, a hole 0, another primitive as
//! ToNumber gives it, an object or a symbol NaN / 0) — what a program that keeps the annotation
//! never meets. A closed array, and one of the other kind, are left as they are.

use crate::js::Js;
use crate::object::{Array, DENSE, DENSE_F64, DENSE_I32, HOLEY, Header, KIND_ARRAY, array_closed, array_push, decref_if_heap};
use crate::string::convert;
use crate::structs::{of_kind, value_of_kind};
use crate::value::Value;
use crate::vm::{Ty, Vm};

/// The header bit of a kind.
#[inline(always)]
pub(crate) fn bit(kind: Ty) -> u8 {
    if kind == Ty::I32 { DENSE_I32 } else { DENSE_F64 }
}

/// The dense kind of an array, if it has one.
///
/// # Safety
///
/// `a` is a live array.
#[inline(always)]
pub(crate) unsafe fn kind(a: *const Array) -> Option<Ty> {
    match unsafe { (*a).obj.hdr.a } & DENSE {
        0 => None,
        DENSE_I32 => Some(Ty::I32),
        _ => Some(Ty::F64),
    }
}

/// The name of a kind's arrays in a message.
fn name(kind: Ty) -> &'static str {
    if kind == Ty::I32 { "an i32[]" } else { "an f64[]" }
}

/// What an element `v` of an ordinary array becomes when the array gets the kind (`make`): no code
/// runs.
fn element(kind: Ty, v: Value) -> Value {
    let n = match v.to_f64() {
        Some(n) => n,
        None if v == Value::HOLE => 0.0,
        // ToNumber of these would throw: as an object's, which runs nothing here.
        None if v.is_object() || v.is_symbol() || v.is_bigint() => f64::NAN,
        None => convert::plain_number(v),
    };
    of_kind(kind, n)
}

/// `ToDense`: an ordinary array `x` that is not closed becomes a dense array of `kind`, in place
/// (see the module comment); anything else is left as it is.
///
/// # Safety
///
/// `x` is a valid value.
pub(crate) unsafe fn make(x: Value, kind: Ty) {
    unsafe {
        if !x.is_object() || (*x.ptr::<Header>()).kind != KIND_ARRAY {
            return;
        }
        let a = x.ptr::<Array>();
        if array_closed(a) != 0 || (*a).obj.hdr.a & DENSE != 0 {
            return;
        }
        // Every element a number as the kind holds it already (a copy of a dense array, a literal of
        // doubles): only the kind changes.
        let same = |v: Value| match kind {
            Ty::I32 => v.is_int(),
            _ => v.is_double() && (!v.as_double().is_nan() || v == Value::number(f64::NAN)),
        };
        if (*a).holes == 0 && (0..(*a).len as usize).all(|j| same(*(*a).elems.add(j))) {
            (*a).obj.hdr.a = ((*a).obj.hdr.a & !HOLEY) | bit(kind);
            return;
        }
        for j in 0..(*a).len as usize {
            let p = (*a).elems.add(j);
            let old = *p;
            // A number as the kind holds it already stays (a copy of a dense array, a literal of
            // numbers), an int32 into an `f64[]` widens: what `element` gives them, at once.
            *p = match kind {
                Ty::I32 if old.is_int() => continue,
                Ty::F64 if old.is_double() && (!old.as_double().is_nan() || old == Value::number(f64::NAN)) => continue,
                Ty::F64 if old.is_int() => Value::double(old.as_int() as f64),
                _ => element(kind, old),
            };
            decref_if_heap(old);
        }
        (*a).holes = 0;
        (*a).obj.hdr.a = ((*a).obj.hdr.a & !HOLEY) | bit(kind);
    }
}

/// `arr[n] = v` (borrowed) on a dense array (`interp::set_element`): `v` converted to the kind (a
/// number with no code run; anything else through ToNumber, after which the array is looked at
/// again, since the program's `valueOf` may have changed it), then an element replaced, or the
/// next one appended; an index past that is a TypeError. `UNDEFINED`, or `EXCEPTION`.
///
/// # Safety
///
/// `arr` is a live dense array, `js` the place to run code.
pub(crate) unsafe fn store(js: Js, arr: *mut Array, n: u32, v: Value) -> Value {
    unsafe {
        let kind = kind(arr).unwrap_or(Ty::F64);
        let num = match value_of_kind(kind, v) {
            Some(num) => num,
            None => match convert::to_number(js, v) {
                Ok(f) => of_kind(kind, f),
                Err(_) => return Value::EXCEPTION,
            },
        };
        // The conversion ran code: the array may have left its kind (closed) or changed length.
        if self::kind(arr) != Some(kind) {
            return crate::interp::set_elem_slow(js, Value::object(arr as *const Header), Value::integer(n as i64), num);
        }
        let len = (*arr).len;
        if n < len {
            *(*arr).elems.add(n as usize) = num;
        } else if n == len {
            if let Err(e) = array_push(arr, num) {
                return e.throw(js.vm);
            }
        } else {
            return hole(js.vm, arr, &format!("write index {n}"));
        }
        Value::UNDEFINED
    }
}

/// The TypeError of what would make a hole in a dense array: `what` (e.g. "delete index 3") named
/// with the array's kind and length. `EXCEPTION`.
///
/// # Safety
///
/// `arr` is a live dense array.
#[cold]
pub(crate) unsafe fn hole(vm: *mut Vm, arr: *const Array, what: &str) -> Value {
    unsafe {
        let kind = kind(arr).unwrap_or(Ty::F64);
        (*vm).throw_type_error(&format!("Cannot {what} of {} array of length {}: a dense array has no holes", name(kind), (*arr).len))
    }
}
