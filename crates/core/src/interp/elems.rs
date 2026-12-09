//! Array literals, computed keys and elements. A key that is not an int32 index into an array
//! goes through ToPropertyKey (`convert::property_key`, `existing_key` for a read): `o[1]` and
//! `o["1"]` are the property "1" of a plain object, a string that is a canonical array index is an
//! element of an array or a string. These paths are generic and uncached; holes are not supported
//! yet. An object key converts through ToPrimitive and a property may be an accessor, so the slow
//! paths take where to run JS (`Js`); the opcodes make it from their frame.

use super::props::{get_named, get_primitive, set_other};
use super::{Ctl, St, next, reg, set};
use crate::error::{self, describe};
use crate::js::Js;
use crate::object::{Array, Header, KIND_ARRAY, decref_if_heap, incref_if_heap, new_array, new_array_moved};
use crate::opcode::{a, b, bx, c, sc};
use crate::rt::{self, ATOM_LENGTH};
use crate::string::{self, Str, convert};
use crate::typedarray;
use crate::value::Value;
use crate::vm::{MODULE_WORDS, Ty, Vm};

/// `NewArr A B C`: an array of the C values at R[B..], moved.
#[inline(always)]
pub(super) unsafe fn op_newarr(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let arr = new_array_moved(reg(s, b(i)), c(i));
        set(reg(s, a(i)), Value::object(arr as *const Header));
        next(s)
    }
}

/// `NewArrK A Bx`: R[A] = a new array of the values of the function's array template Bx (an
/// array literal of constants), copied: no heap value, nothing to count. The templates are the
/// third word in front of the constants (`Proto::frame_k`).
#[inline(always)]
pub(super) unsafe fn op_newarrk(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let templates = (*s.k.sub(MODULE_WORDS - 2)).0 as *const Box<[Value]>;
        let t: &[Value] = &*templates.add(bx(i));
        let arr = new_array(t.as_ptr(), t.len());
        set(reg(s, a(i)), Value::object(arr as *const Header));
        next(s)
    }
}

/// `GetElem A B C`: R[A] = R[B][R[C]].
#[inline(always)]
pub(super) unsafe fn op_getelem(s: &mut St, i: u32) -> Ctl {
    unsafe { get_elem(s, i, *reg(s, c(i))) }
}

/// `GetElemI A B C`: R[A] = R[B][C], C a small integer (`a[0]`).
#[inline(always)]
pub(super) unsafe fn op_getelemi(s: &mut St, i: u32) -> Ctl {
    unsafe { get_elem(s, i, Value::int(sc(i))) }
}

/// `GetElems A B C`: R[A + k] = R[B][s + k] for each k below n, where C = s | (n - 1) << 4: the
/// `GetElemI`s of consecutive elements of one array into consecutive registers, which the compiler
/// grows into one instruction (`[a[0], a[1], ..., a[15]]`: the SDK's `new Mat4(float32Array)`).
/// An array without holes or a typed array that has all n is read at once, one test for all, each
/// element as `GetElemI` gives it; anything else element after element as `GetElemI` reads each
/// (a getter, a proxy, a hole, an index past the end: what they run and raise, the registers before
/// that element's written then). The verifier keeps R[B] out of the registers written.
#[inline(always)]
pub(super) unsafe fn op_getelems(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let (start, n) = (c(i) & 15, (c(i) >> 4) + 1);
        let dst = reg(s, a(i));
        if !elems_run(x, start, n, dst) {
            for k in 0..n {
                let v = check!(s, elem_at(s.vm, s.base, x, Value::int((start + k) as i32)));
                set(dst.add(k), v);
            }
        }
        next(s)
    }
}

/// `GetElems`' fast path: the elements `start..start + n` of `x` into `dst..` when `x` is an array
/// without holes or a typed array that has them all.
#[inline(always)]
unsafe fn elems_run(x: Value, start: usize, n: usize, dst: *mut Value) -> bool {
    unsafe {
        if !x.is_object() {
            return false;
        }
        if crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            if start + n > (*arr).len as usize {
                return false;
            }
            for k in 0..n {
                let v = *(*arr).elems.add(start + k);
                incref_if_heap(v);
                set(dst.add(k), v);
            }
            return true;
        }
        let Some(t) = typedarray::as_typed(x) else { return false };
        if start + n > (*t).len as usize {
            return false;
        }
        for k in 0..n {
            set(dst.add(k), typedarray::load_value(t, start + k));
        }
        true
    }
}

/// `x[ix]` (an int32 index) as `GetElem` reads it: owned, or `EXCEPTION`.
#[inline(never)]
unsafe fn elem_at(vm: *mut Vm, base: *mut Value, x: Value, ix: Value) -> Value {
    unsafe {
        if x.is_object() && crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            let n = ix.as_int() as u32;
            if n < (*arr).len {
                let v = *(*arr).elems.add(n as usize);
                incref_if_heap(v);
                return v;
            }
            if past_end_undefined(x) {
                return Value::UNDEFINED;
            }
        } else if let Some(t) = typedarray::as_typed(x)
            && (ix.as_int() as u32) < (*t).len
        {
            return typedarray::load_value(t, ix.as_int() as usize);
        }
        get_elem_op(vm, base, x, ix)
    }
}

/// R[A] = R[B][ix], `GetElem`'s body.
#[inline(always)]
unsafe fn get_elem(s: &mut St, i: u32, ix: Value) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        // An array without holes: one with holes takes the generic path, which knows them.
        let v = if x.is_object() && ix.is_int() && crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            let n = ix.as_int() as u32;
            if n < (*arr).len {
                let v = *(*arr).elems.add(n as usize);
                incref_if_heap(v);
                v
            } else if past_end_undefined(x) {
                Value::UNDEFINED
            } else {
                check!(s, get_elem_op(s.vm, s.base, x, ix))
            }
        } else if ix.is_int()
            && let Some(t) = typedarray::as_typed(x)
            && (ix.as_int() as u32) < (*t).len
        {
            // A typed array's element (owned: a number, or a new BigInt).
            typedarray::load_value(t, ix.as_int() as usize)
        } else {
            check!(s, get_elem_op(s.vm, s.base, x, ix))
        };
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// `GetElemKey A B C`: R[A] = R[B][R[C]], and R[A + 1] = the key as the reference keeps it: R[C]
/// itself, or its ToPropertyKey when it is an object (converted after the base is checked). The
/// read of `a[k] op= v`, `a[k]++` and `a[k] ??= v`, whose write (`SetElem` with R[A + 1]) then
/// converts nothing again (EvaluatePropertyAccessWithExpressionKey, GetValue, PutValue: ECMA-262
/// 13.3.3, 6.2.5.5, 6.2.5.6). The fast path is `GetElem`'s, with the key copied; nothing is
/// written when it raises.
#[cfg_attr(not(feature = "loop-dispatch"), inline(always))]
#[cfg_attr(feature = "loop-dispatch", inline(never))]
pub(super) unsafe fn op_getelemkey(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let ix = *reg(s, c(i));
        if x.is_object() && ix.is_int() && crate::object::is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            let n = ix.as_int() as u32;
            let v = if n < (*arr).len {
                let v = *(*arr).elems.add(n as usize);
                incref_if_heap(v);
                v
            } else if past_end_undefined(x) {
                Value::UNDEFINED
            } else {
                check!(s, get_elem_op(s.vm, s.base, x, ix))
            };
            set(reg(s, a(i) + 1), ix);
            set(reg(s, a(i)), v);
        } else {
            let mut key = Value::UNDEFINED;
            let v = check!(s, get_elem_key(s.vm, s.base, x, ix, &mut key));
            set(reg(s, a(i) + 1), key);
            set(reg(s, a(i)), v);
        }
        next(s)
    }
}

/// The slow path of `GetElemKey`: the value (owned) and, in `key`, the key (owned), or
/// `EXCEPTION` with nothing in `key`.
#[inline(never)]
unsafe fn get_elem_key(vm: *mut Vm, base: *mut Value, x: Value, ix: Value, key: &mut Value) -> Value {
    unsafe {
        let k = if ix.is_object() {
            if x == Value::UNDEFINED || x == Value::NULL {
                return nullish_elem(vm, x, ix, "read", "reading");
            }
            let k = super::define::to_key(vm, base, ix);
            if k == Value::EXCEPTION {
                return k;
            }
            k
        } else {
            incref_if_heap(ix);
            ix
        };
        let v = get_elem_op(vm, base, x, k);
        if v == Value::EXCEPTION {
            decref_if_heap(k);
        } else {
            *key = k;
        }
        v
    }
}

/// Whether an index past the length of the array `x` reads undefined with nothing to look up: `x`
/// has the realm's array shape (no own property, the realm's Array.prototype its prototype) and
/// no index was ever given to that prototype or to Object.prototype (`rt::HOOK_INDEXED_PROTO`).
/// Otherwise the prototypes are asked (`index_get`).
#[inline(always)]
unsafe fn past_end_undefined(x: Value) -> bool {
    unsafe { (*x.ptr::<crate::object::Obj>()).shape == (*rt::rt()).array_shape && !rt::hooked(rt::HOOK_INDEXED_PROTO) }
}

/// A key that is a double holding an int32 (`a[n / 2]`, an index read from a Float32Array, a
/// counter that once was a double: the element paths' fast tests take an int32 only) as that
/// int32; any other key as it is. The property key is the same: ToPropertyKey of 3.0 and of 3 is
/// "3", and of -0 it is "0", as of 0.
#[inline(always)]
pub(super) fn int_key(ix: Value) -> Value {
    if ix.is_double() {
        let f = ix.as_double();
        let n = crate::value::trunc_i32(f);
        if n as f64 == f {
            return Value::int(n);
        }
    }
    ix
}

/// `get_elem_slow` from the opcode of the frame at `base`, which first tries what the opcode's
/// fast path takes once a double key is its int32 (`int_key`), then a string's unit at an int32
/// index (`s[i]` in a loop over a string: a static string, nothing allocated).
#[inline(never)]
pub(super) unsafe fn get_elem_op(vm: *mut Vm, base: *mut Value, x: Value, ix: Value) -> Value {
    unsafe {
        let ix = int_key(ix);
        if ix.is_int() && x.is_object() {
            let n = ix.as_int() as u32;
            if crate::object::is_holeless_array(x.ptr::<Header>()) {
                let arr = x.ptr::<Array>();
                if n < (*arr).len {
                    let v = *(*arr).elems.add(n as usize);
                    incref_if_heap(v);
                    return v;
                }
            } else if let Some(t) = typedarray::as_typed(x)
                && n < (*t).len
            {
                return typedarray::load_value(t, n as usize);
            }
        }
        if x.is_string() && ix.is_int() && (ix.as_int() as u32 as usize) < string::len(x.ptr()) {
            return string::unit_string(x.ptr(), ix.as_int() as usize);
        }
        // A typed array's element: the path of a loop over one.
        if let Some(t) = typedarray::as_typed(x)
            && let Some(v) = typedarray::get_elem(t, ix)
        {
            return v;
        }
        get_elem_slow(Js::frame(vm, base), x, ix)
    }
}

/// An owned value, or `EXCEPTION`. An index a string or an array does not have (a hole, one past
/// the length) is looked up on the prototypes, as any property is (OrdinaryGet).
#[inline(never)]
pub(crate) unsafe fn get_elem_slow(js: Js, x: Value, ix: Value) -> Value {
    unsafe {
        if x.is_string() {
            let s = x.ptr::<Str>();
            if let Some(n) = convert::array_index(ix)
                && (n as usize) < string::len(s)
            {
                return string::unit_string(s, n as usize);
            }
        }
        if x.is_object()
            && (*x.ptr::<Header>()).kind == KIND_ARRAY
            && let Some(n) = convert::array_index(ix)
        {
            return index_get(js, x.ptr(), n, x);
        }
        if x == Value::UNDEFINED || x == Value::NULL {
            return nullish_elem(js.vm, x, ix, "read", "reading");
        }
        if let Some(t) = typedarray::as_typed(x)
            && let Some(v) = typedarray::get_elem(t, ix)
        {
            return v;
        }
        // A proxy is asked for any key, one never interned included.
        if crate::proxy::is_proxy(x) {
            return crate::proxy::get(js, x, ix, x);
        }
        // An index of another object: up the chain, which may hold an array.
        if x.is_object()
            && let Some(n) = convert::array_index(ix)
        {
            return index_get(js, x.ptr(), n, x);
        }
        // A read does not intern the key (`existing_key`): a name never interned is on no shape.
        match convert::existing_key(js, ix) {
            Ok(Some(atom)) if x.is_object() => get_named(js, x.ptr(), atom, x),
            Ok(Some(atom)) => get_primitive(js, x, atom),
            Ok(None) => absent(x),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// The atom of the index `n`'s text, when it was ever interned: a property named by the index
/// exists only then. Looked up, not interned: a loop over the indices of a sparse array-like
/// would otherwise intern every number it asks about.
pub(crate) fn index_atom(n: u32) -> Option<u32> {
    let mut buf = [0u8; 10];
    let mut at = buf.len();
    let mut v = n;
    loop {
        at -= 1;
        buf[at] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    rt::find_wtf8(&buf[at..])
}

/// `o[n]` for an index `n`, with `receiver` as a getter's `this` (OrdinaryGet up the chain from
/// `o`, borrowed): an array's element, or a typed array's (an index is its element or nothing),
/// or a property named by the index, the first found. An array that lacks the index (a hole, one
/// past its length) passes the lookup on to its prototype, so an object whose prototype is an
/// array reads that array's elements. A proxy on the chain ends it, as it ends a lookup.
pub(crate) unsafe fn index_get(js: Js, mut o: *mut crate::object::Obj, n: u32, receiver: Value) -> Value {
    unsafe {
        let mut atom = None;
        loop {
            match (*o).hdr.kind {
                KIND_ARRAY => {
                    if crate::object::array_has(o as *const Array, n) {
                        let v = *(*(o as *mut Array)).elems.add(n as usize);
                        incref_if_heap(v);
                        return v;
                    }
                }
                typedarray::KIND_TYPED => return typedarray::get_elem(o as *const typedarray::Typed, Value::integer(n as i64)).unwrap_or(Value::UNDEFINED),
                crate::object::KIND_PROXY => return Value::UNDEFINED,
                _ => {
                    let a = *atom.get_or_insert_with(|| index_atom(n));
                    if let Some(a) = a
                        && let Some(slot) = (*(*o).shape).find(a)
                    {
                        return crate::property::read_slot(js, o, slot, receiver);
                    }
                }
            }
            let p = (*(*o).shape).proto;
            if p.is_null() {
                return Value::UNDEFINED;
            }
            o = p;
        }
    }
}

/// HasProperty for an index `n` up the chain from `o` (borrowed), as `index_get` walks it.
pub(crate) unsafe fn index_has(mut o: *mut crate::object::Obj, n: u32) -> bool {
    unsafe {
        let mut atom = None;
        loop {
            match (*o).hdr.kind {
                KIND_ARRAY => {
                    if crate::object::array_has(o as *const Array, n) {
                        return true;
                    }
                }
                typedarray::KIND_TYPED => return typedarray::info(Value::object(o as *const Header)).is_some_and(|(_, len)| (n as usize) < len),
                crate::object::KIND_PROXY => return false,
                _ => {
                    let a = *atom.get_or_insert_with(|| index_atom(n));
                    if a.is_some_and(|a| (*(*o).shape).find(a).is_some()) {
                        return true;
                    }
                }
            }
            let p = (*(*o).shape).proto;
            if p.is_null() {
                return false;
            }
            o = p;
        }
    }
}

/// What a property whose name was never interned reads as, on a receiver that is not undefined
/// or null: nothing has it (`length`, `prototype` and `name` are always interned).
#[cold]
#[inline(never)]
pub(super) fn absent(x: Value) -> Value {
    if x.is_cell() {
        error::cell_leak();
    }
    Value::UNDEFINED
}

/// `x[ix]` or `x[ix] = v` on undefined or null: the TypeError comes before the key is converted
/// (the base is checked first), so the message shows the key's text without converting it.
#[cold]
#[inline(never)]
pub(super) unsafe fn nullish_elem(vm: *mut Vm, x: Value, ix: Value, verb: &str, doing: &str) -> Value {
    let msg = format!("Cannot {verb} properties of {} ({doing} '{}')", describe(x), describe(ix));
    unsafe { (*vm).throw_type_error(&msg) }
}

/// `SetElem A B C`: R[A][R[B]] = R[C]. A dense array's element takes a number converted to its
/// kind (`dense.rs`), past the ordinary array's test.
#[inline(always)]
pub(super) unsafe fn op_setelem(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let ix = *reg(s, b(i));
        let v = *reg(s, c(i));
        if x.is_object()
            && ix.is_int()
            && crate::object::is_packed_array(x.ptr::<Header>())
            && (ix.as_int() as u32) < (*x.ptr::<Array>()).len
        {
            incref_if_heap(v);
            set((*x.ptr::<Array>()).elems.add(ix.as_int() as usize), v);
        } else if x.is_object()
            && ix.is_int()
            && let Some(n) = dense_number(x, v)
            && (ix.as_int() as u32) < (*x.ptr::<Array>()).len
        {
            *(*x.ptr::<Array>()).elems.add(ix.as_int() as usize) = n;
        } else if ix.is_int()
            && let Some(t) = typedarray::as_typed(x)
            && (ix.as_int() as u32) < (*t).len
            && let Some(f) = v.to_f64()
            && typedarray::store_f64(t, ix.as_int() as usize, f)
        {
            // A typed array's element: a number converted as its type converts (written by the
            // test; a typed array of BigInts writes none, and the generic write raises).
        } else {
            check!(s, set_elem_op(s.vm, s.base, x, ix, v));
        }
        next(s)
    }
}

/// `v` as an element of the dense array `x` (an object) holds it, when `x` is one and `v` a
/// number: `SetElem`'s second fast path.
#[inline(always)]
unsafe fn dense_number(x: Value, v: Value) -> Option<Value> {
    unsafe {
        let h = x.ptr::<Header>();
        if (*h).kind != KIND_ARRAY {
            return None;
        }
        match crate::dense::kind(x.ptr::<Array>())? {
            Ty::I32 if v.is_int() => Some(v),
            kind => crate::structs::value_of_kind(kind, v),
        }
    }
}

/// `set_elem_slow` from the opcode of the frame at `base`, which first tries what the opcode's
/// fast paths take of an ordinary array and a typed array once a double key is its int32
/// (`int_key`).
#[inline(never)]
pub(super) unsafe fn set_elem_op(vm: *mut Vm, base: *mut Value, x: Value, ix: Value, v: Value) -> Value {
    unsafe {
        let ix = int_key(ix);
        if ix.is_int() && x.is_object() {
            let n = ix.as_int() as u32;
            if crate::object::is_packed_array(x.ptr::<Header>()) {
                if n < (*x.ptr::<Array>()).len {
                    incref_if_heap(v);
                    set((*x.ptr::<Array>()).elems.add(n as usize), v);
                    return Value::UNDEFINED;
                }
            } else if let Some(t) = typedarray::as_typed(x)
                && n < (*t).len
                && let Some(f) = v.to_f64()
                && typedarray::store_f64(t, n as usize, f)
            {
                return Value::UNDEFINED;
            }
        }
        set_elem_slow(Js::frame(vm, base), x, ix, v)
    }
}

/// `UNDEFINED`, or `EXCEPTION`.
#[inline(never)]
pub(crate) unsafe fn set_elem_slow(js: Js, x: Value, ix: Value, v: Value) -> Value {
    unsafe {
        if x.is_object()
            && (*x.ptr::<Header>()).kind == KIND_ARRAY
            && let Some(n) = convert::array_index(ix)
        {
            return set_element(js, x.ptr(), n, v);
        }
        if x == Value::UNDEFINED || x == Value::NULL {
            return nullish_elem(js.vm, x, ix, "set", "setting");
        }
        if let Some(t) = typedarray::as_typed(x)
            && let Some(r) = typedarray::set_elem(js, t, ix, v)
        {
            return r;
        }
        if crate::proxy::is_proxy(x) {
            return crate::proxy::set(js, x, ix, v);
        }
        // Another key of an array (`length`, an object whose ToPropertyKey is an index) goes the
        // way of `a.name = v` (`set_other`, then `set_array_named`).
        let Ok(atom) = convert::property_key(js, ix) else { return Value::EXCEPTION };
        set_other(js, x, atom, v)
    }
}

/// `arr[n] = v` (borrowed): an element, the next one, or one further on, with holes between. A
/// closed array refuses what it is closed to: a frozen one any write, one that is not extensible
/// an element it does not have. A dense array converts `v` and has no holes (`dense::store`).
unsafe fn set_element(js: Js, arr: *mut Array, n: u32, v: Value) -> Value {
    unsafe {
        if crate::dense::kind(arr).is_some() {
            return crate::dense::store(js, arr, n, v);
        }
        let closed = crate::object::array_closed(arr);
        if closed != 0 {
            let x = Value::object(arr as *const Header);
            if !crate::object::array_has(arr, n) {
                return super::named::not_extensible(js, convert::number_key(n as f64));
            }
            if closed & crate::object::READ_ONLY != 0 {
                return super::named::read_only(js, x, convert::number_key(n as f64));
            }
        }
        incref_if_heap(v);
        if let Err(e) = crate::object::array_set(arr, n, v) {
            return e.throw(js.vm);
        }
        Value::UNDEFINED
    }
}

/// `arr[atom] = v` (borrowed) for a named key: `length`, an index (from a key that converted to
/// one), or any other name, a property of the array's own as a plain object's would be
/// (`set_named`: in its shape, a child of the array shape, the value in `extra`).
pub(super) unsafe fn set_array_named(js: Js, arr: *mut Array, atom: u32, v: Value) -> Value {
    unsafe {
        if atom == ATOM_LENGTH {
            return set_array_length(js, arr, v);
        }
        match convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(atom))) {
            Some(n) => set_element(js, arr, n, v),
            None => super::props::set_named(js, arr as *mut crate::object::Obj, atom, v),
        }
    }
}

/// `arr.length = v` (ArraySetLength): ToUint32(v) and ToNumber(v) must agree (a RangeError
/// otherwise; each converts `v`, so an object's `valueOf` runs twice, as in JS). A shorter length
/// releases the elements past it; a longer one adds holes.
unsafe fn set_array_length(js: Js, arr: *mut Array, v: Value) -> Value {
    unsafe {
        let Ok(n) = convert::to_number(js, v) else { return Value::EXCEPTION };
        let len = crate::number::to_int32(n) as u32;
        let Ok(n) = convert::to_number(js, v) else { return Value::EXCEPTION };
        if len as f64 != n {
            return (*js.vm).throw_range_error("Invalid array length");
        }
        // The conversions ran JS, which may have changed the array: its length is read now.
        let closed = crate::object::array_closed(arr);
        if closed & crate::object::READ_ONLY != 0 {
            if len == (*arr).len {
                return Value::UNDEFINED;
            }
            return super::named::read_only(js, Value::object(arr as *const Header), ATOM_LENGTH);
        }
        // A sealed array's elements cannot be deleted: its length does not shrink past one.
        if closed & crate::object::SEALED != 0 && len < (*arr).len {
            return super::define::cannot_delete(js.vm, Value::object(arr as *const Header), convert::number_key(((*arr).len - 1) as f64));
        }
        // A dense array has no holes: it only shrinks.
        if len > (*arr).len && crate::dense::kind(arr).is_some() {
            return crate::dense::hole(js.vm, arr, &format!("set the length to {len}"));
        }
        if len > (*arr).len
            && let Err(e) = crate::object::array_extend(arr, len)
        {
            return e.throw(js.vm);
        }
        while (*arr).len > len {
            // The element leaves the array: nothing reads it again, so it can go now (its release
            // may run nothing: no finalizers).
            decref_if_heap(crate::object::array_pop(arr));
        }
        Value::UNDEFINED
    }
}

