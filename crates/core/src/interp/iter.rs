//! Iteration and destructuring: `for..of` and array patterns step an iterator, `for..in` walks a
//! snapshot of an object's keys, an object pattern checks its source and copies what is left of
//! it into the rest.
//!
//! An iterator is `ITER_REGS` registers, in one of three states:
//!
//! ```text
//! R[it]             R[it + 1]
//! an array, string  an int32: the position       the VM's own walk
//! an object         its `next` method            the protocol: the iterator, what it steps with
//! a generator       `GENERATOR`                  a generator whose `next` is the realm's
//! an iterator       `WALK`                       a map's or a set's iterator whose `next` is the
//!                                                realm's (`collections.rs`)
//! undefined         (anything)                   finished, and it stays finished
//! ```
//!
//! `init` asks the value for `[Symbol.iterator]`. For an array or a string whose method is the
//! one the realm made (`realm::builtin_iterator`), nothing is called and no iterator object is
//! made: the walk reads the array's length again at each step, as `ArrayIterator` does, and a
//! string by code point. A program that replaces `Array.prototype[Symbol.iterator]` gets the
//! protocol; one that replaces `next` on the array iterator's prototype is not seen by `for..of`
//! (a known difference). Anything else is the protocol: the method is called, then `next()` at
//! each step, which run nested on the native stack (`Js::call`; a builtin's method, the
//! `[Symbol.iterator]` of a map or a set, and every builtin iterator's `next`, is called in place:
//! `call_method`). A generator whose `next` is the realm's is resumed directly at each step
//! (`generator::resume`): no call of `next`, no result object, and closing it is its `return`. A
//! map's or a set's iterator whose `next` is the realm's is stepped by the VM
//! (`collections::step`): no call, no result object, and closing it is the protocol's, through
//! the iterator object.
//!
//! `for (const [a, b] of x)` of two names in registers steps with one instruction
//! (`IterNextPair`): the step, then what the pattern `[a, b]` binds from its value, into both
//! registers at once. An entries walk of a map or a set gives its key and value with no array
//! made of them, and a value that is an array the VM walks (no hole, two elements or more, the
//! realm's `[Symbol.iterator]`: `realm::plain_array_walk`) gives its first two, read where they
//! are; anything else is taken apart as the pattern's own instructions would (`IterInit`,
//! `IterStep` twice, `IterClose` on a copy of the iterator registers: `destructure`), so a
//! `[Symbol.iterator]` a program put on `Array.prototype` runs, and a value that is no iterable
//! throws, in the loop, which closes the outer iterator as JS does.
//!
//! An iterator that is left before it finished is closed (`IterClose`: its `return` method is
//! called, when it has one): the compiler emits that on every way out of a `for..of` but the
//! loop's own end, and after an array pattern. It does nothing to the VM's own walk. A step that
//! throws leaves the iterator finished, so nothing closes it after that, as JS has it.
//!
//! `for..in` (`FOR_IN_REGS` registers: the keys, the position, the object) takes its keys when the
//! loop starts: the own enumerable ones (integer keys ascending, then the others in insertion
//! order), then those of each prototype not already seen (`own::for_in_keys`; what is enumerable
//! is the shape's). A key is visited only if the object still has it when its turn comes (a
//! deleted key is skipped, as JS requires). An object pattern's rest is CopyDataProperties
//! (`property::copy_props`).

use super::collections::{self, WALK};
use super::throw::throw;
use super::{Ctl, St, branch, next, reg, set};
use super::generator::{self, GenStep, ResumeMode};
use super::natives::get_atom;
use crate::error::describe;
use crate::js::Js;
use crate::object::{
    Array, Header, KIND_ARRAY, Obj, decref, decref_if_heap, incref, incref_if_heap, is_function_kind, is_holeless_array, lookup, new_array,
    slot_value,
};
use crate::realm;
use crate::rt;
use crate::opcode::{Op as O, a, b, c, len};
use crate::own;
use crate::property::copy_props;
use crate::string::{self, Str, convert};
use crate::value::Value;

/// What the second register of an iterator holds for a generator that is resumed directly: a
/// pattern of the special tag that no program value has (as `EXCEPTION`, `calls::ENTER`), so
/// no `next` a program supplies can be taken for it.
pub(super) const GENERATOR: Value = unsafe { Value::from_bits(Value::EXCEPTION.bits() + 2) };

/// The registers of an iterator: the iterated value and the position.
pub const ITER_REGS: usize = 2;

/// The registers of a `for..in`: the array of keys, the position, the object.
pub const FOR_IN_REGS: usize = 3;

const _: () = assert!(len(O::IterNext) == super::JUMP_WORDS && len(O::ForInNext) == super::JUMP_WORDS && len(O::IterNextPair) == super::JUMP_WORDS);

/// Makes the registers at `it` the iterator of the value in the first of them (see the module
/// comment). `UNDEFINED`, or `EXCEPTION` (the value is not iterable, its method threw or gave
/// something that is no object).
#[inline(never)]
pub(super) unsafe fn init(js: Js, it: *mut Value) -> Value {
    unsafe {
        let x = *it;
        if x == Value::UNDEFINED || x == Value::NULL {
            return js.type_error(&format!("{} is not iterable", describe(x)));
        }
        if walks(x) {
            set(it.add(1), Value::int(0));
            return Value::UNDEFINED;
        }
        let method = get_atom(js, x, rt::SYM_ITERATOR);
        if method == Value::EXCEPTION {
            return method;
        }
        init_with(js, it, method)
    }
}

/// Whether `x` is an array or a string whose `[Symbol.iterator]` is the realm's: the method is
/// looked at where the lookup finds it (an array has no own properties but its elements), without
/// taking a count or calling a getter, which is what keeps the walk as cheap as the method's
/// absence was.
#[inline(always)]
unsafe fn walks(x: Value) -> bool {
    unsafe {
        let (holder, string) = if x.is_string() {
            (realm::string_prototype(), true)
        } else if x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY {
            (x.ptr::<Obj>(), false)
        } else {
            return false;
        };
        let method = match lookup(holder, rt::SYM_ITERATOR) {
            Some((h, slot)) if (*(*h).shape).is_accessor(slot) => return false,
            Some((h, slot)) => slot_value(h, slot),
            None => Value::UNDEFINED,
        };
        realm::builtin_iterator(method, string)
    }
}

/// `walks` of an array (not of a string): whether `init` only gives it the position 0. Compiled
/// code asks before it starts a walk itself (`interp/jit`).
#[cfg(feature = "jit")]
pub(crate) unsafe fn walks_array(x: Value) -> bool {
    unsafe { x.is_object() && walks(x) }
}

/// `init` with the value's `[Symbol.iterator]` read already (`method`, owned; undefined or null
/// when it has none): what a builtin that asks for the method first does (`Array.from`, through
/// `Cx::iterate`).
pub(crate) unsafe fn init_with(js: Js, it: *mut Value, method: Value) -> Value {
    unsafe {
        let x = *it;
        let array = x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY;
        if (array || x.is_string()) && realm::builtin_iterator(method, x.is_string()) {
            decref_if_heap(method);
            set(it.add(1), Value::int(0));
            return Value::UNDEFINED;
        }
        if !method.is_object() || !is_function_kind((*method.ptr::<Header>()).kind) {
            decref_if_heap(method);
            return js.type_error(&format!("{} is not iterable", describe(x)));
        }
        let iter = call_method(js, method, x);
        decref(method);
        if iter == Value::EXCEPTION {
            return iter;
        }
        if !iter.is_object() {
            decref_if_heap(iter);
            return js.type_error("Result of the Symbol.iterator method is not an object");
        }
        let mut next = get_atom(js, iter, rt::ATOM_NEXT);
        if next == Value::EXCEPTION {
            decref(iter);
            return next;
        }
        // An int32 in the second register is the walk's position: a `next` that is one (which
        // the first step will find is no function) is kept as the same number in a double.
        if next.is_int() {
            next = Value::number(next.as_int() as f64);
        }
        set(it, iter);
        if realm::builtin_generator_next(next) && generator::is_generator(iter) {
            decref(next);
            set(it.add(1), GENERATOR);
        } else if collections::walks(next, iter) {
            decref(next);
            set(it.add(1), WALK);
        } else {
            set(it.add(1), next);
        }
        Value::UNDEFINED
    }
}

/// The next value of the iterator at `it` (owned), `None` once it is done, or `Err` with the
/// exception pending (the iterator is then finished).
pub(crate) unsafe fn step(js: Js, it: *mut Value) -> Result<Option<Value>, ()> {
    unsafe {
        let x = *it;
        let state = *it.add(1);
        if !state.is_int() {
            if !x.is_object() {
                return Ok(None);
            }
            if state == GENERATOR {
                // A generator, resumed where it is: the register keeps it alive.
                return match generator::resume(js, x, ResumeMode::Next, Value::UNDEFINED) {
                    Some(Ok((v, GenStep::Done))) => {
                        decref_if_heap(v);
                        set(it, Value::UNDEFINED);
                        Ok(None)
                    }
                    // Its `yield*` handed on a result object: read as `next`'s result would be.
                    Some(Ok((r, GenStep::Result))) => step_result(js, it, r),
                    Some(Ok((v, _))) => Ok(Some(v)),
                    _ => {
                        set(it, Value::UNDEFINED);
                        Err(())
                    }
                };
            }
            if state == WALK {
                return Ok(collections::step(it));
            }
            return step_protocol(js, it);
        }
        let pos = state.as_int() as u32 as usize;
        let (v, n) = if x.is_string() {
            let s = x.ptr::<Str>();
            let len = string::len(s);
            if pos >= len {
                set(it, Value::UNDEFINED);
                return Ok(None);
            }
            // A surrogate pair is one code point.
            let u = string::units(s);
            let pair = (0xD800..0xDC00).contains(&u.at(pos)) && pos + 1 < len && (0xDC00..0xE000).contains(&u.at(pos + 1));
            let n = if pair { 2 } else { 1 };
            (string::substring(s, pos, pos + n), n)
        } else if x.is_object() {
            // An array: `init` gives nothing else a position.
            let arr = x.ptr::<Array>();
            if pos >= (*arr).len as usize {
                set(it, Value::UNDEFINED);
                return Ok(None);
            }
            let v = crate::object::array_get(arr, pos as u32);
            incref_if_heap(v);
            (v, 1)
        } else {
            return Ok(None);
        };
        *it.add(1) = Value::int((pos + n) as u32 as i32);
        Ok(Some(v))
    }
}

/// `f.call(x)` (both borrowed), with no arguments: an iterator's `next`, an iterable's
/// `[Symbol.iterator]`. Owned, or `EXCEPTION`. A builtin (every builtin iterator's `next`, the
/// method of a map, a set, a typed array) is called where it is, on a window of one slot above
/// the frame, without a nested run of the interpreter; anything else through `Js::call`.
#[inline(always)]
unsafe fn call_method(js: Js, f: Value, x: Value) -> Value {
    unsafe {
        // A host's function finds itself in the callee slot of a call window, which this is not.
        if !(f.is_object() && (*f.ptr::<Header>()).kind == crate::object::KIND_NATIVE && (*f.ptr::<crate::object::Native>()).host.is_null())
            || js.top.add(1) as usize > (*js.vm).stack_end as usize
        {
            return js.call(f, x, &[]);
        }
        let this = js.top;
        incref_if_heap(x);
        set(this, x);
        // The native's record of its call is the VM's: the one of a native this runs under is
        // put back (as `Js::call` does).
        let native = (*js.vm).native;
        (*js.vm).native.new_target = Value::UNDEFINED;
        let r = super::natives::call_native(js.vm, (*f.ptr::<crate::object::Native>()).f, this, 0);
        (*js.vm).native = native;
        set(this, Value::UNDEFINED);
        r
    }
}

/// A step of the protocol: `next()` called on the iterator, its result's `done` and `value` read.
#[inline(never)]
unsafe fn step_protocol(js: Js, it: *mut Value) -> Result<Option<Value>, ()> {
    unsafe {
        // The registers are the frame's: the call below runs above them and does not move them.
        let r = call_method(js, *it.add(1), *it);
        if r == Value::EXCEPTION {
            set(it, Value::UNDEFINED);
            return Err(());
        }
        step_result(js, it, r)
    }
}

/// The rest of a step once `next` gave `r` (owned, released here): its `done` and `value` read,
/// the iterator at `it` left finished when it is done or anything raises.
unsafe fn step_result(js: Js, it: *mut Value, r: Value) -> Result<Option<Value>, ()> {
    unsafe {
        let stop = |it: *mut Value| {
            set(it, Value::UNDEFINED);
            Err(())
        };
        // What a builtin iterator's `next` returns (`Cx::iter_result`): its two slots are read
        // where they are.
        if r.is_object() && (*r.ptr::<crate::object::Obj>()).shape == realm::iter_result_shape() as *const _ {
            let slots = crate::object::inline_slots(r.ptr::<crate::object::Object>());
            let finished = crate::interp::truthy(*slots.add(1));
            let v = *slots;
            if finished {
                decref(r);
                set(it, Value::UNDEFINED);
                return Ok(None);
            }
            incref_if_heap(v);
            decref(r);
            return Ok(Some(v));
        }
        if !r.is_object() {
            not_an_object(js, r);
            decref_if_heap(r);
            return stop(it);
        }
        match result_done(js, r) {
            Ok(true) => {
                decref(r);
                set(it, Value::UNDEFINED);
                Ok(None)
            }
            Ok(false) => {
                let v = get_atom(js, r, rt::ATOM_VALUE);
                decref(r);
                if v == Value::EXCEPTION {
                    return stop(it);
                }
                Ok(Some(v))
            }
            Err(()) => {
                decref(r);
                stop(it)
            }
        }
    }
}

/// Raises the TypeError of an iterator's result `r` (borrowed) that is no object; `EXCEPTION`.
pub(super) unsafe fn not_an_object(js: Js, r: Value) -> Value {
    js.type_error(&format!("Iterator result {} is not an object", describe(r)))
}

/// IteratorComplete(r): ToBoolean of the result object's `done` (`r` borrowed); `Err` with the
/// exception pending when reading it threw.
pub(super) unsafe fn result_done(js: Js, r: Value) -> Result<bool, ()> {
    unsafe {
        let done = get_atom(js, r, rt::ATOM_DONE);
        if done == Value::EXCEPTION {
            return Err(());
        }
        let finished = crate::interp::truthy(done);
        decref_if_heap(done);
        Ok(finished)
    }
}

/// Closes the iterator at `it` if it is the protocol's and not finished: calls its `return`
/// method, when it has one, and leaves it finished. `quiet`: on the way out with an exception
/// that is already in a register, so whatever `return` throws is dropped (JS keeps the first
/// one); else what it throws is raised, and so is a result that is no object. `UNDEFINED` or
/// `EXCEPTION`.
#[inline(never)]
pub(crate) unsafe fn close(js: Js, it: *mut Value, quiet: bool) -> Value {
    unsafe {
        let x = *it;
        if (*it.add(1)).is_int() || !x.is_object() {
            return Value::UNDEFINED;
        }
        // Taken out of the register: the iterator is finished whatever happens below.
        *it = Value::UNDEFINED;
        let mut r = if *it.add(1) == GENERATOR {
            // A generator: its `return`, which runs the finalizers around its `yield`.
            match generator::resume(js, x, ResumeMode::Return, Value::UNDEFINED) {
                Some(Ok((v, _))) => {
                    decref_if_heap(v);
                    Value::UNDEFINED
                }
                _ => Value::EXCEPTION,
            }
        } else {
            get_atom(js, x, rt::ATOM_RETURN)
        };
        if r != Value::EXCEPTION && r != Value::UNDEFINED && r != Value::NULL {
            let method = r;
            r = js.call(method, x, &[]);
            decref_if_heap(method);
            if r != Value::EXCEPTION && !r.is_object() && !quiet {
                let msg = format!("Iterator result {} is not an object", describe(r));
                decref_if_heap(r);
                r = js.type_error(&msg);
            }
        }
        decref(x);
        if r == Value::EXCEPTION {
            if !quiet {
                return r;
            }
            let e = (*js.vm).take_exception();
            decref_if_heap(e);
            return Value::UNDEFINED;
        }
        decref_if_heap(r);
        Value::UNDEFINED
    }
}

/// `IterInit A`: the iterator of the value in R[A] (which stays there), at its start.
#[inline(always)]
pub(super) unsafe fn op_iterinit(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, init(Js::frame(s.vm, s.base), reg(s, a(i))));
        next(s)
    }
}

/// `IterNext A B` + AUX: R[A] = the next value of the iterator at R[B], and the jump, when there
/// is one: a loop tests at the bottom. Two of `step`'s cases inline: the walk of an array without
/// holes (the element at the position, the position moved on) and a map's or a set's iterator
/// the VM steps (`collections::step`); anything else is `step`.
#[inline(always)]
pub(super) unsafe fn op_iternext(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let it = reg(s, b(i));
        let (x, state) = (*it, *it.add(1));
        if x.is_object() {
            // An int32 position with an object: an array (`init` gives nothing else a position).
            if state.is_int() && is_holeless_array(x.ptr::<Header>()) {
                let arr = x.ptr::<Array>();
                let pos = state.as_int() as u32;
                if pos < (*arr).len {
                    let v = *(*arr).elems.add(pos as usize);
                    incref_if_heap(v);
                    *it.add(1) = Value::int((pos + 1) as i32);
                    set(reg(s, a(i)), v);
                    return branch(s, true);
                }
            } else if state == WALK {
                return match collections::step(it) {
                    Some(v) => {
                        set(reg(s, a(i)), v);
                        branch(s, true)
                    }
                    None => branch(s, false),
                };
            }
        }
        match step(Js::frame(s.vm, s.base), it) {
            Ok(Some(v)) => {
                set(reg(s, a(i)), v);
                branch(s, true)
            }
            Ok(None) => branch(s, false),
            Err(()) => throw(s),
        }
    }
}

/// `IterNextPair A B C` + AUX: R[A] and R[B] = what the pattern `[a, b]` binds from the next value
/// of the iterator at R[C] (its first two, undefined past its end), and the jump, when there is
/// one: a loop tests at the bottom. Nothing is written when the iterator is done, nor when the step
/// or taking the value apart raises (the bindings are the loop's own: nothing sees them after).
#[inline(always)]
pub(super) unsafe fn op_iternextpair(s: &mut St, i: u32) -> Ctl {
    unsafe {
        match step_pair(Js::frame(s.vm, s.base), reg(s, c(i)), reg(s, a(i)), reg(s, b(i))) {
            Ok(taken) => branch(s, taken),
            Err(()) => throw(s),
        }
    }
}

/// `IterNextPair`'s step of the iterator at `it` into `first` and `second` (see the module
/// comment): whether there was a value, or `Err` with the exception pending. A step that raises
/// leaves the iterator finished, as `step` does; a value taken apart that raises leaves it as it
/// is, for the loop's finalizer to close.
#[inline(never)]
unsafe fn step_pair(js: Js, it: *mut Value, first: *mut Value, second: *mut Value) -> Result<bool, ()> {
    unsafe {
        let v = if *it.add(1) == WALK {
            // A pair the array walk would take apart: its two values as they are.
            match collections::step_split(it, realm::plain_array_walk()) {
                collections::Split::Two(k, v) => {
                    set(first, k);
                    set(second, v);
                    return Ok(true);
                }
                collections::Split::One(v) => v,
                collections::Split::Done => return Ok(false),
            }
        } else {
            match step(js, it)? {
                Some(v) => v,
                None => return Ok(false),
            }
        };
        if v.is_object() && is_holeless_array(v.ptr::<Header>()) {
            let arr = v.ptr::<Array>();
            // What the walk reads (`step`), with nothing between: no hole, so no lookup.
            if (*arr).len >= 2 && (*arr).obj.shape == (*rt::rt()).array_shape && realm::plain_array_walk() {
                let (x, y) = (*(*arr).elems, *(*arr).elems.add(1));
                incref_if_heap(x);
                incref_if_heap(y);
                decref(v);
                set(first, x);
                set(second, y);
                return Ok(true);
            }
        }
        destructure(js, v, first, second)?;
        Ok(true)
    }
}

/// Values a slow path holds, released when it lets go of them (as `Cx::iterate`'s registers).
struct Held<const N: usize>([Value; N]);

impl<const N: usize> Drop for Held<N> {
    fn drop(&mut self) {
        for v in self.0 {
            unsafe { decref_if_heap(v) };
        }
    }
}

/// `[a, b]` of the value `v` (owned) as the pattern's instructions take it apart: `IterInit` on
/// it, `IterStep` twice, `IterClose` (`init`, `step`, `close`, on two registers of its own), its
/// two values into `first` and `second` once all of that is done. `Err` with the exception
/// pending, nothing written.
#[inline(never)]
unsafe fn destructure(js: Js, v: Value, first: *mut Value, second: *mut Value) -> Result<(), ()> {
    unsafe {
        let mut regs = Held([v, Value::UNDEFINED]);
        let p = regs.0.as_mut_ptr();
        if init(js, p) == Value::EXCEPTION {
            return Err(());
        }
        let mut got = Held([Value::UNDEFINED; 2]);
        got.0[0] = step(js, p)?.unwrap_or(Value::UNDEFINED);
        got.0[1] = step(js, p)?.unwrap_or(Value::UNDEFINED);
        if close(js, p, false) == Value::EXCEPTION {
            return Err(());
        }
        let [x, y] = core::mem::replace(&mut got.0, [Value::UNDEFINED; 2]);
        set(first, x);
        set(second, y);
        Ok(())
    }
}

/// `IterStep A B`: R[A] = the next value of the iterator at R[B], undefined when it is done (an
/// element of an array pattern).
#[inline(always)]
pub(super) unsafe fn op_iterstep(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let Ok(v) = step(Js::frame(s.vm, s.base), reg(s, b(i))) else { return throw(s) };
        set(reg(s, a(i)), v.unwrap_or(Value::UNDEFINED));
        next(s)
    }
}

/// `IterRest A B`: R[A] = an array of what the iterator at R[B] has left (`...rest` in an array
/// pattern).
#[inline(always)]
pub(super) unsafe fn op_iterrest(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let it = reg(s, b(i));
        let js = Js::frame(s.vm, s.base);
        let mut vals = Vec::new();
        loop {
            match step(js, it) {
                Ok(Some(v)) => vals.push(v),
                Ok(None) => break,
                Err(()) => {
                    for v in vals {
                        decref_if_heap(v);
                    }
                    return throw(s);
                }
            }
        }
        let arr = new_array(vals.as_ptr(), vals.len());
        set(reg(s, a(i)), Value::object(arr as *const Header));
        next(s)
    }
}

/// `IterClose A C`: closes the iterator at R[A] if it was left before its end (`close`); C = 1 on
/// the way out with an exception.
#[inline(always)]
pub(super) unsafe fn op_iterclose(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, close(Js::frame(s.vm, s.base), reg(s, a(i)), c(i) != 0));
        next(s)
    }
}

// ---------------------------------------------------------------------------------------------
// for..in

/// `ForIn A`: replaces the value in R[A] by the state of a `for..in` over it.
#[inline(always)]
pub(super) unsafe fn op_forin(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = reg(s, a(i));
        let x = *r;
        let keys = own::for_in_keys(x);
        let arr = new_array(keys.as_ptr(), keys.len());
        incref_if_heap(x);
        set(r.add(2), x);
        set(r.add(1), Value::int(0));
        set(r, Value::object(arr as *const Header));
        next(s)
    }
}

/// `ForInNext A B` + AUX: R[A] = the next key of the `for..in` at R[B] that its object still has,
/// and the jump, when there is one.
#[inline(always)]
pub(super) unsafe fn op_forinnext(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let st = reg(s, b(i));
        let keys = (*st).ptr::<Array>();
        loop {
            let pos = (*st.add(1)).as_int() as u32;
            if pos >= (*keys).len {
                return branch(s, false);
            }
            *st.add(1) = Value::int((pos + 1) as i32);
            let k = *(*keys).elems.add(pos as usize);
            if own::still_has(*st.add(2), k) {
                incref(k);
                set(reg(s, a(i)), k);
                return branch(s, true);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Object patterns

/// `ReqObj A`: an object pattern's source may not be undefined or null (a TypeError).
#[inline(always)]
pub(super) unsafe fn op_reqobj(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        if x == Value::UNDEFINED || x == Value::NULL {
            let d = describe(x);
            (*s.vm).throw_type_error(&format!("Cannot destructure '{d}' as it is {d}."));
            return throw(s);
        }
        next(s)
    }
}

/// `ObjRest A B C`: R[A] = a new object with the own enumerable properties of R[B] except the C
/// keys in R[B+1..] (`{a, ...rest}`: CopyDataProperties, which runs getters).
#[inline(always)]
pub(super) unsafe fn op_objrest(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let src = reg(s, b(i));
        let r = check!(s, object_rest(Js::frame(s.vm, s.base), *src, src.add(1), c(i)));
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// The rest object, or `EXCEPTION` (an excluded key whose conversion failed, a getter that threw).
#[inline(never)]
unsafe fn object_rest(js: Js, x: Value, excluded: *const Value, n: usize) -> Value {
    unsafe {
        let mut skip = Vec::with_capacity(n);
        for j in 0..n {
            match convert::property_key(js, *excluded.add(j)) {
                Ok(atom) => skip.push(atom),
                Err(_) => return Value::EXCEPTION,
            }
        }
        let o = crate::vm::new_object(&[]);
        let r = copy_props(js, o.ptr(), x, &skip);
        if r == Value::EXCEPTION {
            crate::object::decref(o);
            return r;
        }
        o
    }
}
