//! The guarded element instructions (docs/language.md, "Dense arrays"): a read or a write of an
//! element of an array the compiler predicted dense (`f64[]` / `i32[]`) or a typed array, an
//! array's length, an element of an array of objects; and `ToDense`, which gives an ordinary
//! array its kind where the program stores it into a place it declared so.
//!
//!   GetElemF / GetElemW / GetElemV    A B C [miss]   R[A] = R[B][R[C]]
//!   SetElemF / SetElemW               A B C [miss]   R[A][R[B]] = R[C]
//!   GetTypedF / GetTypedW             A B C [miss]   R[A] = R[B][R[C]], R[B] a typed array
//!   SetTypedF / SetTypedW             A B C [miss]   R[A][R[B]] = R[C], R[A] a typed array
//!   GetLenW                           A B   [miss]   R[A] = R[B].length, R[B] an array
//!
//! The AUX word is the offset of the miss, from the next instruction. The guard is the receiver's
//! kind (an array of the dense kind, a typed array, an array without holes) and the index: an
//! int32, or a double that is one (an index a typed operation computed), below the length. Then
//! the element is read or written with no test of the value: a dense array's elements are numbers
//! of its kind (`dense.rs`), a typed array's are bytes of its element type, an `..F` / `..W`
//! register holds a double / an int32 (the verifier proves it). Otherwise the instruction jumps to
//! its miss, the code as written. Neither path raises or runs any code of the program: the miss is
//! the compiler's to take. A write past the length misses (an append is the generic write's).
//!
//! A typed array is read as the element type it has, whatever the program predicted: `GetTypedF`
//! as a double (every type of numbers), `GetTypedW` as an int32 (the types whose values fit one:
//! not `Uint32`, `Float32`, `Float64`, which miss); a write converts as the element type does. A
//! `BigInt64Array` or `BigUint64Array`, whose elements are no numbers, misses every one of them
//! (and `SetNumF` / `SetNumW` take the generic write): the code as written meets the BigInt.
//!
//! A gate of an element, `f64(a[i])` / `i32(a[i])`, is one instruction, which needs no prediction
//! and no region: it means `+a[i]` / `a[i] | 0` whatever `a` is, the element read and converted
//! where it is a number of an array without holes or of a typed array, the generic read and the
//! gate's conversion (which can run the program's code) otherwise.
//!
//!   GetNumF / GetNumW     A B C     R[A] = f64(R[B][R[C]]) / i32(R[B][R[C]])
//!   GetNumFI / GetNumWI   A B C     the same, C a small integer index
//!   GetNumsF              A B C     R[A + k] = f64(R[B][s + k]) for k < n, C = s | (n - 1) << 4:
//!                                   consecutive elements into consecutive registers (`Mat4`'s
//!                                   sixteen), the elements of a dense `f64[]` array or a typed
//!                                   array that has them all read at once, anything else one
//!                                   after the other as `GetNumFI` reads each
//!
//! A typed value written to an element, `a[i] = x` where `x` is an `f64` / `i32` with nothing
//! guarded in it (a typed local, a literal, arithmetic on them), is one instruction too, with no
//! miss: an element below the length of an open array without holes (the number as it is), of a
//! dense array (converted to its kind, as `SetElem` converts) or of a typed array (as its element
//! type converts) is written at once, anything else takes the generic write of the same value,
//! which can run the program's code (a setter, a proxy) and raise.
//!
//!   SetNumF / SetNumW     A B C     R[A][R[B]] = R[C], a double / an int32

use super::{Ctl, St, next, reg, set};
use crate::object::{Array, DENSE_F64, DENSE_I32, Header, KIND_ARRAY, incref_if_heap};
use crate::structs::value_of_kind;
use crate::opcode::{Op as O, a, b, c, len};
use crate::typedarray;
use crate::value::Value;
use crate::vm::Ty;

/// The words of a guarded element instruction: the instruction and the miss.
const ELEM_LEN: usize = len(O::GetElemF);
const _: () = assert!(
    len(O::GetElemW) == ELEM_LEN
        && len(O::GetElemV) == ELEM_LEN
        && len(O::SetElemF) == ELEM_LEN
        && len(O::SetElemW) == ELEM_LEN
        && len(O::GetLenW) == ELEM_LEN
        && len(O::GetTypedF) == ELEM_LEN
        && len(O::GetTypedW) == ELEM_LEN
        && len(O::SetTypedF) == ELEM_LEN
        && len(O::SetTypedW) == ELEM_LEN
);

/// Past the instruction, or to its miss.
#[inline(always)]
unsafe fn go(s: &mut St, hit: bool) -> Ctl {
    unsafe {
        let off = if hit { 0 } else { *s.pc.add(1) as i32 as isize };
        s.pc = s.pc.offset(ELEM_LEN as isize + off);
    }
    Ctl::Next
}

/// The index `ix` is: an int32 from 0, or a double that is one (else `u32::MAX`, past every
/// length).
#[inline(always)]
fn index(ix: Value) -> u32 {
    if ix.is_int() {
        return ix.as_int() as u32;
    }
    if ix.is_double() {
        let d = ix.as_double();
        let n = d as i32;
        if n as f64 == d {
            return n as u32;
        }
    }
    u32::MAX
}

/// The dense array of the kind bit `bits` that `x` is, and the element `ix` names when it is below
/// its length.
#[inline(always)]
unsafe fn dense(x: Value, bits: u8, ix: Value) -> Option<*mut Value> {
    unsafe {
        let want = u16::from_ne_bytes([KIND_ARRAY, bits]);
        if !x.is_object() || (&raw const (*x.ptr::<Header>()).kind as *const u16).read_unaligned() != want {
            return None;
        }
        let arr = x.ptr::<Array>();
        let n = index(ix);
        (n < (*arr).len).then(|| (*arr).elems.add(n as usize))
    }
}

/// `ToDense A B`: R[A], when it is an ordinary array, becomes a dense array of kind B (0 `F64`,
/// 1 `I32`) in place (`dense::make`).
#[inline(always)]
pub(super) unsafe fn op_todense(s: &mut St, i: u32) -> Ctl {
    unsafe {
        crate::dense::make(*reg(s, a(i)), if b(i) == 1 { Ty::I32 } else { Ty::F64 });
        next(s)
    }
}

/// `GetElemF A B C` + miss: R[A] = the double R[B][R[C]] of an `f64[]` array.
#[inline(always)]
pub(super) unsafe fn op_getelemf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = dense(*reg(s, b(i)), DENSE_F64, *reg(s, c(i)));
        if let Some(p) = hit {
            set(reg(s, a(i)), *p);
        }
        go(s, hit.is_some())
    }
}

/// `GetElemW A B C` + miss: R[A] = the int32 R[B][R[C]] of an `i32[]` array.
#[inline(always)]
pub(super) unsafe fn op_getelemw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = dense(*reg(s, b(i)), DENSE_I32, *reg(s, c(i)));
        if let Some(p) = hit {
            set(reg(s, a(i)), *p);
        }
        go(s, hit.is_some())
    }
}

/// `SetElemF A B C` + miss: R[A][R[B]] = the double R[C], an element of an `f64[]` array below
/// its length. Nothing is released or counted: both are numbers.
#[inline(always)]
pub(super) unsafe fn op_setelemf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = dense(*reg(s, a(i)), DENSE_F64, *reg(s, b(i)));
        if let Some(p) = hit {
            *p = *reg(s, c(i));
        }
        go(s, hit.is_some())
    }
}

/// `SetElemW A B C` + miss: R[A][R[B]] = the int32 R[C], an element of an `i32[]` array.
#[inline(always)]
pub(super) unsafe fn op_setelemw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = dense(*reg(s, a(i)), DENSE_I32, *reg(s, b(i)));
        if let Some(p) = hit {
            *p = *reg(s, c(i));
        }
        go(s, hit.is_some())
    }
}

/// `GetElemV A B C` + miss: R[A] = R[B][R[C]], an element of an array without holes (any kind)
/// below its length: an element of an array of objects, a member receiver of a guarded read.
#[inline(always)]
pub(super) unsafe fn op_getelemv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let mut hit = false;
        if x.is_object() && crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            let n = index(*reg(s, c(i)));
            if n < (*arr).len {
                let v = *(*arr).elems.add(n as usize);
                incref_if_heap(v);
                set(reg(s, a(i)), v);
                hit = true;
            }
        }
        go(s, hit)
    }
}

/// `GetLenW A B` + miss: R[A] = the int32 length of the array R[B] (any array whose length is an
/// int32), of the typed array or of the string (in units) it is.
#[inline(always)]
pub(super) unsafe fn op_getlenw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let hit = x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY && (*x.ptr::<Array>()).len <= i32::MAX as u32;
        if hit {
            set(reg(s, a(i)), Value::int((*x.ptr::<Array>()).len as i32));
            return go(s, true);
        }
        if x.is_string() {
            set(reg(s, a(i)), Value::int(crate::string::len(x.ptr()) as i32));
            return go(s, true);
        }
        match typed_len(x) {
            Some(n) => {
                set(reg(s, a(i)), Value::int(n));
                go(s, true)
            }
            None => go(s, false),
        }
    }
}

/// A typed array's length (below `MAX_LENGTH`): `GetLenW`'s other hit.
#[inline(never)]
unsafe fn typed_len(x: Value) -> Option<i32> {
    unsafe { typedarray::as_typed(x).map(|t| (*t).len as i32) }
}

/// The typed array `x` is and the index `ix` names in it, when it is one and below its length.
#[inline(always)]
unsafe fn typed(x: Value, ix: Value) -> Option<(*mut typedarray::Typed, u32)> {
    unsafe {
        let t = typedarray::as_typed(x)?;
        let n = index(ix);
        (n < (*t).len).then_some((t, n))
    }
}

/// The number at index `ix` of `x`, when `x` is an array without holes or a typed array of
/// numbers that has one there: a gate of an element's fast path (`GetNumF`, `GetNumW`). A BigInt's
/// element is none: the generic read and the gate's conversion meet it (ToNumber's TypeError).
#[inline(always)]
unsafe fn number_at(x: Value, ix: Value) -> Option<f64> {
    unsafe {
        if !x.is_object() || !ix.is_int() {
            return None;
        }
        let n = ix.as_int() as u32;
        if crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            return if n < (*arr).len { (*(*arr).elems.add(n as usize)).to_f64() } else { None };
        }
        let t = typedarray::as_typed(x)?;
        if n < (*t).len { typedarray::load_f64(t, n as usize) } else { None }
    }
}

/// R[A] = `f64(x[ix])` (`int`: `i32(x[ix])`): the number of `number_at`, else the generic read
/// and the gate's conversion.
#[inline(always)]
unsafe fn get_num(s: &mut St, i: u32, ix: Value, int: bool) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let r = match number_at(x, ix) {
            Some(f) if int => Value::int(crate::number::to_int32(f)),
            Some(f) => Value::number(f),
            None => check!(s, get_num_slow(s.vm, s.base, x, ix, int)),
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// The generic element read, then the gate's conversion: ToNumber (`+x`) for `f64`, `x | 0` for
/// `int` (ToNumeric, where a BigInt is the TypeError of mixing it with the 0, then ToInt32): a
/// number value as the gate gives it, or `EXCEPTION`.
#[inline(never)]
unsafe fn get_num_slow(vm: *mut crate::vm::Vm, base: *mut Value, x: Value, ix: Value, int: bool) -> Value {
    unsafe {
        let v = super::elems::get_elem_op(vm, base, x, ix);
        if v == Value::EXCEPTION {
            return v;
        }
        let r = match v.to_f64() {
            Some(f) if int => Value::int(crate::number::to_int32(f)),
            Some(f) => Value::number(f),
            None if int => super::coerce::int32_slow(vm, base, v),
            None => match crate::string::convert::to_number(crate::js::Js::frame(vm, base), v) {
                Ok(f) => Value::number(f),
                Err(_) => Value::EXCEPTION,
            },
        };
        crate::object::decref_if_heap(v);
        r
    }
}

/// `GetNumF A B C`: R[A] = `f64(R[B][R[C]])`.
#[inline(always)]
pub(super) unsafe fn op_getnumf(s: &mut St, i: u32) -> Ctl {
    unsafe { get_num(s, i, *reg(s, c(i)), false) }
}

/// `GetNumFI A B C`: R[A] = `f64(R[B][C])`, C a small integer.
#[inline(always)]
pub(super) unsafe fn op_getnumfi(s: &mut St, i: u32) -> Ctl {
    unsafe { get_num(s, i, Value::int(crate::opcode::sc(i)), false) }
}

/// `GetNumsF A B C`: R[A + k] = `f64(R[B][s + k])` for each k below n, where C = s | (n - 1) << 4
/// (the verifier keeps R[B] out of the registers it writes). A dense `f64[]` array or a typed array
/// with all n is read at once; anything else element after element as `GetNumFI` reads each: the
/// number of an array without holes or a typed array, else the generic read and the conversion,
/// which can run the program's code and raise (the registers before that element's are written
/// then).
#[inline(always)]
pub(super) unsafe fn op_getnumsf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let (start, n) = (c(i) & 15, (c(i) >> 4) + 1);
        let dst = reg(s, a(i));
        if !dense_run(x, start, n, dst) {
            for k in 0..n {
                let ix = Value::int((start + k) as i32);
                let r = match number_at(x, ix) {
                    Some(f) => Value::number(f),
                    None => check!(s, get_num_slow(s.vm, s.base, x, ix, false)),
                };
                set(dst.add(k), r);
            }
        }
        next(s)
    }
}

/// `GetNumsF`'s fast path: the elements `start..start + n` of `x` into `dst..` when `x` is a dense
/// `f64[]` array or a typed array of numbers that has them all (each a double: as `Value::number`
/// gives it, the canonical NaN). A typed array of BigInts takes the element-by-element path.
#[inline(always)]
unsafe fn dense_run(x: Value, start: usize, n: usize, dst: *mut Value) -> bool {
    unsafe {
        let want = u16::from_ne_bytes([KIND_ARRAY, DENSE_F64]);
        if !x.is_object() {
            return false;
        }
        if (&raw const (*x.ptr::<Header>()).kind as *const u16).read_unaligned() != want {
            let Some(t) = typedarray::as_typed(x) else { return false };
            if start + n > (*t).len as usize || typedarray::elem_of(t).is_bigint() {
                return false;
            }
            for k in 0..n {
                set(dst.add(k), Value::number(typedarray::load_f64(t, start + k).unwrap_or(f64::NAN)));
            }
            return true;
        }
        let arr = x.ptr::<Array>();
        if start + n > (*arr).len as usize {
            return false;
        }
        for k in 0..n {
            set(dst.add(k), Value::number((*(*arr).elems.add(start + k)).as_double()));
        }
        true
    }
}

/// `GetNumW A B C`: R[A] = `i32(R[B][R[C]])`.
#[inline(always)]
pub(super) unsafe fn op_getnumw(s: &mut St, i: u32) -> Ctl {
    unsafe { get_num(s, i, *reg(s, c(i)), true) }
}

/// `GetNumWI A B C`: R[A] = `i32(R[B][C])`, C a small integer.
#[inline(always)]
pub(super) unsafe fn op_getnumwi(s: &mut St, i: u32) -> Ctl {
    unsafe { get_num(s, i, Value::int(crate::opcode::sc(i)), true) }
}

/// `GetTypedF A B C` + miss: R[A] = the element R[B][R[C]] of a typed array of numbers, as a
/// double; a typed array of BigInts misses.
#[inline(always)]
pub(super) unsafe fn op_gettypedf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = typed(*reg(s, b(i)), *reg(s, c(i))).and_then(|(t, n)| typedarray::load_f64(t, n as usize));
        if let Some(f) = hit {
            set(reg(s, a(i)), Value::number(f));
        }
        go(s, hit.is_some())
    }
}

/// `GetTypedW A B C` + miss: R[A] = the element R[B][R[C]] of a typed array whose values are
/// int32s, as one; any other element type misses.
#[inline(always)]
pub(super) unsafe fn op_gettypedw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = typed(*reg(s, b(i)), *reg(s, c(i))).and_then(|(t, n)| typedarray::load_i32(t, n as usize));
        if let Some(v) = hit {
            set(reg(s, a(i)), Value::int(v));
        }
        go(s, hit.is_some())
    }
}

/// `SetTypedF A B C` + miss: the element R[A][R[B]] of a typed array of numbers = the double
/// R[C], converted as its element type converts; a typed array of BigInts misses (the code as
/// written raises ToBigInt's TypeError).
#[inline(always)]
pub(super) unsafe fn op_settypedf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = match typed(*reg(s, a(i)), *reg(s, b(i))) {
            Some((t, n)) => typedarray::store_f64(t, n as usize, (*reg(s, c(i))).as_double()),
            None => false,
        };
        go(s, hit)
    }
}

/// `SetTypedW A B C` + miss: the element R[A][R[B]] of a typed array of numbers = the int32 R[C],
/// converted as its element type converts; a typed array of BigInts misses.
#[inline(always)]
pub(super) unsafe fn op_settypedw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = match typed(*reg(s, a(i)), *reg(s, b(i))) {
            Some((t, n)) => typedarray::store_i32(t, n as usize, (*reg(s, c(i))).as_int()),
            None => false,
        };
        go(s, hit)
    }
}

/// R[A][R[B]] = `v`, a number (`SetNumF`, `SetNumW`): see the module comment.
#[inline(always)]
unsafe fn set_num(s: &mut St, i: u32, v: Value) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let ix = *reg(s, b(i));
        if x.is_object() {
            let n = index(ix);
            let h = x.ptr::<Header>();
            let word = (&raw const (*h).kind as *const u16).read_unaligned();
            if (*h).kind == KIND_ARRAY && n < (*x.ptr::<Array>()).len {
                let p = (*x.ptr::<Array>()).elems.add(n as usize);
                if word == u16::from_ne_bytes([KIND_ARRAY, 0]) {
                    set(p, v);
                    return next(s);
                }
                if word == u16::from_ne_bytes([KIND_ARRAY, DENSE_F64]) {
                    *p = value_of_kind(Ty::F64, v).unwrap_or(v);
                    return next(s);
                }
                if word == u16::from_ne_bytes([KIND_ARRAY, DENSE_I32]) {
                    *p = value_of_kind(Ty::I32, v).unwrap_or(v);
                    return next(s);
                }
            } else if let Some((t, n)) = typed(x, ix)
                && (if v.is_int() { typedarray::store_i32(t, n as usize, v.as_int()) } else { typedarray::store_f64(t, n as usize, v.as_double()) })
            {
                // A typed array of BigInts wrote nothing: the generic write raises.
                return next(s);
            }
        }
        check!(s, super::elems::set_elem_op(s.vm, s.base, x, ix, v));
        next(s)
    }
}

/// `SetNumF A B C`: R[A][R[B]] = the double R[C].
#[inline(always)]
pub(super) unsafe fn op_setnumf(s: &mut St, i: u32) -> Ctl {
    unsafe { set_num(s, i, *reg(s, c(i))) }
}

/// `SetNumW A B C`: R[A][R[B]] = the int32 R[C].
#[inline(always)]
pub(super) unsafe fn op_setnumw(s: &mut St, i: u32) -> Ctl {
    unsafe { set_num(s, i, *reg(s, c(i))) }
}
