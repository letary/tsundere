//! Accessors as frames: a getter or a setter found up the prototype chain, or one of the
//! receiver's own, cached at the property instruction and entered like a call, with no nested run
//! of the interpreter.
//!
//! The cached forms (`GetPropGetter`, `SetPropSetter`, and the same answers of the shared cache:
//! `poly.rs`) are proved as `GetPropProto` is, by the receiver's shape and the prototype epoch;
//! the slot they read holds the accessor pair. A getter of the receiver's own is `GetPropGetter`
//! with its slot in C and 0 for an epoch, proved by the shape alone, the pair read from the
//! receiver's slot (`accessor_pair`); the site's own cache only. An own setter is cached the same
//! way (`SetPropSetter` with its slot in C and 0 for an epoch). A getter whose code is a read of a
//! property of `this` and its return, which that read's own cache answers for the receiver, is
//! not entered: the value is read where the getter would read it (`plain_getter`); nor is a setter
//! whose code is a store of its parameter into a property of `this` and its return, which that
//! store's own cache answers for the receiver with a data slot: the value is stored where the
//! setter would store it (`plain_setter`). A property instruction has no window, so the frame is
//! built above the running frame's registers:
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
//! half) takes the generic path, as an own accessor at a site that has seen another shape does.

use super::calls::{enter, stack_overflow};
use super::props::{EPOCH_GET, EPOCH_SET, GET_LEN, SET_LEN, cached_shape, cached_slot, get_prop_slow, set_prop_slow};
use super::spread::REST;
use super::throw::throw;
use super::{Ctl, St, reg, set};
use crate::object::{Accessor, Closure, Header, KIND_CLOSURE, Obj, Object, decref_if_heap, incref, incref_if_heap, inline_slots, slot_value};
use crate::opcode::{Op as O, a, b, c, enc_abc};
use crate::property::slot_ptr;
use crate::rt;
use crate::value::Value;
use crate::vm::Ty;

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

/// What the getter `get` (a closure: `enterable`) returns for the receiver `x` (an object), read
/// here instead of in its frame, when its code begins `GetProp* rA r0 name` + `Ret rA` (`get x() {
/// return this._x; }`) and that first instruction's cache answers for `x`'s shape with an own data
/// slot (its own cache, `GetPropOwn` / `GetPropExtra`, or for a `GetPropPoly` an inline entry or
/// the shared cache's own-slot answer): its value, borrowed, which is what the frame would compute
/// (R0 is `x`, and the instruction reads that slot by the same proof), with nothing run. Anything
/// else, `None`: the getter is entered.
#[inline(always)]
pub(super) unsafe fn plain_getter(get: Value, x: Value) -> Option<Value> {
    unsafe {
        let code = (*get.ptr::<Closure>()).code;
        let first = *code;
        let op = first & 0xff;
        if !(op == O::GetPropOwn as u32 || op == O::GetPropExtra as u32 || op == O::GetPropPoly as u32) || b(first) != 0 {
            return None;
        }
        // The first instruction is one of the 7-word property reads, so the second starts
        // `GET_LEN` words on (the verifier lets no code end in the middle of one, or after one).
        let ret = *code.add(GET_LEN);
        if ret & 0xff != O::Ret as u32 || a(ret) != a(first) {
            return None;
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if op == O::GetPropOwn as u32 && cached_shape(code.add(2)) == shape {
            Some(*inline_slots(o as *mut Object).add(c(first)))
        } else if op == O::GetPropExtra as u32 && cached_shape(code.add(2)) == shape {
            Some(*(*(o as *mut Object)).extra.add(c(first)))
        } else if op == O::GetPropPoly as u32 {
            match super::poly::inline_slot(code, shape) {
                Some(slot) => Some(*inline_slots(o as *mut Object).add(slot)),
                None => super::poly::own_slot(shape, *code.add(1), false).map(|slot| slot_value(o, slot)),
            }
        } else {
            None
        }
    }
}

/// Whether the setter `setter` (a closure: `enterable` with one argument) has stored `v` into the
/// receiver `x` (an object) here instead of in its frame: when its code is `SetProp* r0 r1 name` +
/// `RetUndef` (`set x(v) { this._x = v; }`, a function of one parameter or more and no rest
/// parameter, so that R1 is `v` as the frame would hold it) and that store's cache answers for
/// `x`'s shape with an own writable data slot: its own cache (`SetPropOwn`, `SetPropExtra`: the
/// value counted, the old one released, as the store does), a typed field's (`SetPropNum`: a number
/// stored as the slot's kind, as that store converts it; anything else is converted in the frame),
/// or a `SetPropPoly`'s inline entry or the shared cache's own-slot answer (both made only for a
/// writable data slot of a shape that has no read-only one, never for a typed field's:
/// `props::set_prop_slow`, `poly::keep_inline`). The
/// store is the one the frame would make (R0 is `x`, and the instruction writes that slot by the
/// same proof), and nothing else of the frame can be seen: its result is undefined, which the
/// property instruction drops, and the counts the frame takes on `x` and `v` it gives back.
/// Anything else, `false`, with nothing done: the setter is entered.
#[inline(always)]
pub(crate) unsafe fn plain_setter(setter: Value, x: Value, v: Value) -> bool {
    unsafe {
        let cl = setter.ptr::<Closure>();
        let code = (*cl).code;
        let first = *code;
        // `r0 r1` (A 0, B 1) first: one compare turns most setters away.
        if first & 0x00ff_ff00 != 1 << 16 {
            return false;
        }
        // A store is one of the 7-word property writes, so the second instruction starts
        // `SET_LEN` words on (the verifier lets no code end in the middle of one, or after one).
        let nparams = (*cl).obj.hdr.a;
        let op = first & 0xff;
        let store = op == O::SetPropOwn as u32 || op == O::SetPropExtra as u32 || op == O::SetPropPoly as u32 || op == O::SetPropNum as u32;
        if !store || *code.add(SET_LEN) & 0xff != O::RetUndef as u32 || nparams == 0 || nparams == REST {
            return false;
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        let slot = if op == O::SetPropPoly as u32 {
            match super::poly::inline_slot(code, shape) {
                Some(slot) => inline_slots(o as *mut Object).add(slot),
                None => match super::poly::own_slot(shape, *code.add(1), true) {
                    Some(slot) => slot_ptr(o, slot),
                    None => return false,
                },
            }
        } else if cached_shape(code.add(2)) != shape {
            return false;
        } else if op == O::SetPropOwn as u32 {
            inline_slots(o as *mut Object).add(c(first))
        } else if op == O::SetPropExtra as u32 {
            (*(o as *mut Object)).extra.add(c(first))
        } else {
            // `SetPropNum`: the slot holds a number of its kind (the epoch word: 0 `F64`, 1 `I32`).
            let kind = if *code.add(EPOCH_SET) == 0 { Ty::F64 } else { Ty::I32 };
            let Some(n) = crate::structs::value_of_kind(kind, v) else { return false };
            *inline_slots(o as *mut Object).add(c(first)) = n;
            return true;
        };
        incref_if_heap(v);
        set(slot, v);
        true
    }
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

/// Where the accessor pair of the `GetPropGetter` or `SetPropSetter` at `pc` is for the receiver
/// `x` (an object of the cached shape): the cached address of a pair up the chain, proved under
/// the epoch in the instruction's last word; or, that word 0 (`props::Site::own_accessor`, which
/// no epoch is), the receiver's own slot C, which the shape proves holds a pair. `None` for an
/// epoch that moved.
#[inline(always)]
pub(crate) unsafe fn accessor_pair(pc: *const u32, x: Value) -> Option<*mut Value> {
    unsafe {
        let epoch = *pc.add(EPOCH_GET);
        if epoch == (*rt::rt()).proto_epoch {
            Some(cached_slot(pc))
        } else if epoch == 0 {
            Some(slot_ptr(x.ptr::<Obj>(), c(*pc)))
        } else {
            None
        }
    }
}

/// The property is an accessor of an object up the receiver's prototype chain, its pair at the
/// cached address, or an own accessor of the receiver's (`accessor_pair`): the getter is entered,
/// and `GetterEnd` puts what it returns in R[A].
#[inline(always)]
pub(super) unsafe fn op_getpropgetter(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && let Some(pair) = accessor_pair(s.pc, x)
        {
            let get = (*(*pair).ptr::<Accessor>()).get;
            if enterable(get, 0) {
                if let Some(v) = plain_getter(get, x) {
                    incref_if_heap(v);
                    set(reg(s, a(i)), v);
                    s.pc = s.pc.add(GET_LEN);
                    return Ctl::Next;
                }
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
/// address, or an own accessor of the receiver's (`accessor_pair`): the setter is entered with
/// R[B], and `SetterEnd` drops what it returns; or, a plain store (`plain_setter`), done here.
#[inline(always)]
pub(super) unsafe fn op_setpropsetter(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object()
            && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2))
            && let Some(pair) = accessor_pair(s.pc, x)
        {
            let setter = (*(*pair).ptr::<Accessor>()).set;
            if enterable(setter, 1) {
                if plain_setter(setter, x, v) {
                    s.pc = s.pc.add(SET_LEN);
                    return Ctl::Next;
                }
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
