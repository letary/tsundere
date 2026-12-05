//! Inherited accessors as frames: a getter or a setter found up the prototype chain, cached at
//! the property instruction and entered like a call, with no nested run of the interpreter.
//!
//! The cached forms (`GetPropGetter`, `SetPropSetter`, and the same answers of the shared cache:
//! `poly.rs`) are proved as `GetPropProto` is, by the receiver's shape and the prototype epoch;
//! the slot they read holds the accessor pair. A
//! property instruction has no window, so the frame is built above the running frame's registers:
//!
//! ```text
//! top[0]      the address of the property instruction (a raw pointer)
//! top[1]      the getter or the setter: the callee slot, where its result lands
//! top[2..4]   the links: the return address is `ACCESSOR_RET`, not a place in the caller's code
//! top[4]      R[0] of the accessor: `this`, the receiver
//! top[5]      a setter's argument
//! ```
//!
//! The accessor returns to one of two instructions that belong to no function (`GetterEnd`,
//! `SetterEnd`), which run in the caller's frame: they find the property instruction below the
//! frame that just left, finish it (the result into its R[A], or dropped) and continue after it.
//! The unwinder reads the same slot to know which instruction of the caller an exception passes
//! (`throw.rs`). An accessor that is not a JS function (a native, a bound function, a missing
//! half) takes the generic path, as an own accessor does.

use super::calls::{enter, stack_overflow};
use super::props::{EPOCH_GET, EPOCH_SET, GET_LEN, SET_LEN, cached_shape, cached_slot, get_prop_slow, set_prop_slow};
use super::throw::throw;
use super::{Ctl, St, reg, set};
use crate::object::{Accessor, Closure, Header, KIND_CLOSURE, Obj, decref_if_heap, incref, incref_if_heap};
use crate::opcode::{Op as O, a, b, enc_abc};
use crate::rt;
use crate::value::Value;

/// Where an accessor's frame returns: `GetterEnd`, then `SetterEnd`.
static ACCESSOR_RET: [u32; 2] = [enc_abc(O::GetterEnd, 0, 0, 0), enc_abc(O::SetterEnd, 0, 0, 0)];

/// Where a getter's frame returns.
#[inline(always)]
pub(super) fn getter_ret() -> *const u32 {
    &raw const ACCESSOR_RET[0]
}

/// Where a setter's frame returns.
#[inline(always)]
pub(super) fn setter_ret() -> *const u32 {
    &raw const ACCESSOR_RET[1]
}

/// Whether a frame's return address says it is an accessor's (see the module comment).
#[inline(always)]
pub(super) fn is_accessor_ret(ret: *const u32) -> bool {
    core::ptr::eq(ret, &raw const ACCESSOR_RET[0]) || core::ptr::eq(ret, &raw const ACCESSOR_RET[1])
}

/// The first slot above the registers of the frame at `base`.
#[inline(always)]
unsafe fn frame_top(base: *mut Value) -> *mut Value {
    unsafe { base.add((*(*base.sub(3)).ptr::<Closure>()).obj.hdr.b as usize) }
}

/// Whether `f` can be entered as an accessor's frame with `nargs` arguments: a closure whose
/// registers cover them, so that its return releases everything the frame was given (nothing
/// else would: the slots are above the caller's registers).
#[inline(always)]
pub(super) unsafe fn enterable(f: Value, nargs: usize) -> bool {
    unsafe { f.is_object() && (*f.ptr::<Header>()).kind == KIND_CLOSURE && (*f.ptr::<Header>()).b as usize > nargs }
}

/// Enters `f` (see `enterable`) with `this` and at most one argument, from the property
/// instruction at `s.pc`, to return to `ret`.
#[inline(always)]
pub(super) unsafe fn enter_accessor(s: &mut St, f: Value, this: Value, arg: Option<Value>, ret: *const u32) -> Ctl {
    unsafe {
        let top = frame_top(s.base);
        // The slot below the frame and the whole frame (the callee, the links, its registers),
        // tested before anything is written: `enter` tests the same, but by then the receiver and
        // the argument written above this frame's registers would be left with their counts, which
        // no frame releases (`enterable`: the callee's registers cover the six slots written here).
        let nregs = (*f.ptr::<Closure>()).obj.hdr.b as usize;
        if top as usize + (4 + nregs) * size_of::<Value>() > (*s.vm).stack_end as usize {
            stack_overflow(s.vm);
            return throw(s);
        }
        set(top, Value::raw_ptr(s.pc));
        let fp = top.add(1);
        incref(f);
        set(fp, f);
        incref_if_heap(this);
        set(fp.add(3), this);
        let nargs = match arg {
            Some(v) => {
                incref_if_heap(v);
                set(fp.add(4), v);
                1
            }
            None => 0,
        };
        enter(s, fp, nargs, ret)
    }
}

/// The property is an accessor of an object up the receiver's prototype chain, its pair at the
/// cached address: the getter is entered, and `GetterEnd` puts what it returns in R[A].
#[inline(always)]
pub(super) unsafe fn op_getpropgetter(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && *s.pc.add(EPOCH_GET) == (*rt::rt()).proto_epoch
        {
            let get = (*(*cached_slot(s.pc)).ptr::<Accessor>()).get;
            if enterable(get, 0) {
                return enter_accessor(s, get, x, None, getter_ret());
            }
        }
        let v = check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x));
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// A write that meets an accessor up the receiver's prototype chain, its pair at the cached
/// address: the setter is entered with R[B], and `SetterEnd` drops what it returns.
#[inline(always)]
pub(super) unsafe fn op_setpropsetter(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && *s.pc.add(EPOCH_SET) == (*rt::rt()).proto_epoch
        {
            let setter = (*(*cached_slot(s.pc)).ptr::<Accessor>()).set;
            if enterable(setter, 1) {
                return enter_accessor(s, setter, x, Some(v), setter_ret());
            }
        }
        check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// Where a getter's frame returns: its result, left in its callee slot above this frame's
/// registers, goes to R[A] of the property instruction kept below it.
#[inline(always)]
pub(super) unsafe fn op_getterend(s: &mut St, _: u32) -> Ctl {
    unsafe {
        let top = frame_top(s.base);
        let site = (*top).0 as *const u32;
        let r = top.add(1);
        let v = *r;
        *r = Value::UNDEFINED;
        set(reg(s, a(*site)), v);
        s.pc = site.add(GET_LEN);
        Ctl::Next
    }
}

/// Where a setter's frame returns: its result is dropped.
#[inline(always)]
pub(super) unsafe fn op_setterend(s: &mut St, _: u32) -> Ctl {
    unsafe {
        let top = frame_top(s.base);
        let site = (*top).0 as *const u32;
        let r = top.add(1);
        let v = *r;
        *r = Value::UNDEFINED;
        decref_if_heap(v);
        s.pc = site.add(SET_LEN);
        Ctl::Next
    }
}
