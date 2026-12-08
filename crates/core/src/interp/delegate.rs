//! `yield*`: a generator that delegates to an inner iterator, as the language has it. What the
//! generator is resumed with goes on to the inner iterator (a value `next` sends to its `next`,
//! a `throw` to its `throw`, a `return` to its `return`), and the inner iterator's results come
//! back out; the inner iterator is closed by no exception, only by a `throw` it has no method
//! for. The compiler lays the loop out as (`compile/generators.rs`)
//!
//! ```text
//!   IterInit it                       a sync generator          AsyncIterInit it     async
//!   R[recv] = undefined, R[recv + 1] = Next (a ResumeMode)
//!   Jmp step
//! top:
//!   Yield res (YIELD_DELEGATED)                                 Yield res
//!   ResumeRaw recv                    what was sent, and how
//! step:
//!   Delegate res it recv -> top       the step                  AsyncDelegate res it recv -> missing
//!                                                               Yield res (await), Resume res
//!                                                               AsyncDelegateStep res -> top
//!                                                               Jmp done
//! done:                               R[res] is the value: the `yield*`'s, or, when R[recv + 1]
//!                                     is Return, the one the generator returns
//! ```
//!
//! The loop tests at the bottom, as `for..of` does: a step that has a value to yield jumps back.
//!
//! In a sync generator the inner iterator's result object is what the generator's `next`
//! returns, as it is (`GenStep::Result`; R[res + 1] says which it is), except where the VM steps
//! the inner iterator itself: an array or a string walked, a generator resumed, a map's or a set's
//! iterator stepped (`interp::iter`), which give values, not objects (the generator makes the
//! result, where the iterator's `next` would have made a fresh one). An async generator awaits
//! each result and yields its value.
//! What the async form leaves to the code at `missing` (an inner iterator without the method)
//! needs awaits of its own: closing it (AsyncIteratorClose), the value of a `return` to return.

use super::collections::WALK;
use super::generator::{self, GenStep, ResumeMode};
use super::iter::{GENERATOR, close, not_an_object, result_done, step};
use super::iter_async::NO_THROW;
use super::natives::get_atom;
use super::throw::throw;
use super::{Ctl, St, branch, reg, set};
use crate::js::Js;
use crate::object::{decref, decref_if_heap, incref_if_heap};
use crate::opcode::{Op as O, a, b, c, len};
use crate::rt;
use crate::value::Value;

const _: () = assert!(
    len(O::Delegate) == super::JUMP_WORDS && len(O::AsyncDelegate) == super::JUMP_WORDS && len(O::AsyncDelegateStep) == super::JUMP_WORDS
);

const NEXT: i32 = ResumeMode::Next as i32;
const THROW: i32 = ResumeMode::Throw as i32;

/// How a step of `yield*` ended.
enum Step {
    /// R[res] is to be yielded.
    Yield,
    /// R[res] is the final value.
    Done,
    Exception,
}

/// The method `return` or `throw` of the inner iterator `x` (owned), undefined when it has none
/// (GetMethod), or `EXCEPTION`.
unsafe fn method(js: Js, x: Value, mode: i32) -> Value {
    unsafe {
        let m = get_atom(js, x, if mode == THROW { rt::ATOM_THROW } else { rt::ATOM_RETURN });
        if m == Value::NULL { Value::UNDEFINED } else { m }
    }
}

/// One step of a sync generator's `yield*` (see the module comment): the iterator at `it`, what
/// was sent at `recv` (the value, the mode), the outcome into `res` (the value or the result
/// object; R[res + 1] true for an object to hand on).
#[inline(never)]
unsafe fn delegate(js: Js, it: *mut Value, recv: *mut Value, res: *mut Value) -> Step {
    unsafe {
        let sent = *recv;
        let mode = (*recv.add(1)).as_int();
        let x = *it;
        let state = *it.add(1);
        let value = |v: Value| {
            set(res, v);
            set(res.add(1), Value::FALSE);
            Step::Yield
        };
        // The VM's walk over an array or a string: no iterator object, which would have no
        // `throw` or `return` (closing the walk does nothing).
        if state.is_int() {
            return match mode {
                NEXT => match step(js, it) {
                    Ok(Some(v)) => value(v),
                    Ok(None) => {
                        set(res, Value::UNDEFINED);
                        Step::Done
                    }
                    Err(()) => Step::Exception,
                },
                THROW => {
                    js.type_error(NO_THROW);
                    Step::Exception
                }
                _ => {
                    incref_if_heap(sent);
                    set(res, sent);
                    Step::Done
                }
            };
        }
        // A map's or a set's iterator whose `next` is the realm's: stepped, no call (`next`
        // takes no argument). Its `throw` and `return`, if a program gave it any, are the
        // protocol's, below.
        if state == WALK && mode == NEXT {
            return match step(js, it) {
                Ok(Some(v)) => value(v),
                Ok(None) => {
                    set(res, Value::UNDEFINED);
                    Step::Done
                }
                Err(()) => Step::Exception,
            };
        }
        // A generator whose `next` is the realm's: resumed with what was sent, no call.
        if state == GENERATOR && mode == NEXT {
            return match generator::resume(js, x, ResumeMode::Next, sent) {
                Some(Ok((v, GenStep::Done))) => {
                    set(res, v);
                    Step::Done
                }
                Some(Ok((r, GenStep::Result))) => {
                    set(res, r);
                    set(res.add(1), Value::TRUE);
                    Step::Yield
                }
                Some(Ok((v, _))) => value(v),
                _ => Step::Exception,
            };
        }
        let r = if mode == NEXT {
            js.call(state, x, &[sent])
        } else {
            let m = method(js, x, mode);
            if m == Value::EXCEPTION {
                return Step::Exception;
            }
            if m == Value::UNDEFINED {
                if mode == THROW {
                    // The inner iterator is given a chance to clean up; then the protocol
                    // violation is a TypeError.
                    if close(js, it, false) == Value::EXCEPTION {
                        return Step::Exception;
                    }
                    js.type_error(NO_THROW);
                    return Step::Exception;
                }
                incref_if_heap(sent);
                set(res, sent);
                return Step::Done;
            }
            let r = js.call(m, x, &[sent]);
            decref_if_heap(m);
            r
        };
        if r == Value::EXCEPTION {
            return Step::Exception;
        }
        if !r.is_object() {
            not_an_object(js, r);
            decref_if_heap(r);
            return Step::Exception;
        }
        match result_done(js, r) {
            Err(()) => {
                decref(r);
                Step::Exception
            }
            Ok(true) => {
                let v = get_atom(js, r, rt::ATOM_VALUE);
                decref(r);
                if v == Value::EXCEPTION {
                    return Step::Exception;
                }
                set(res, v);
                Step::Done
            }
            Ok(false) => {
                set(res, r);
                set(res.add(1), Value::TRUE);
                Step::Yield
            }
        }
    }
}

/// `Delegate A B C` + AUX: a step of a sync generator's `yield*` over the iterator at R[B], with
/// what was sent at R[C] (value, mode): R[A] to yield (R[A + 1] true when it is a result object to
/// hand on) and the jump back, or the final value.
#[inline(always)]
pub(super) unsafe fn op_delegate(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (res, it, recv) = (reg(s, a(i)), reg(s, b(i)), reg(s, c(i)));
        // The common step, inline: `next` on an array or a string the VM walks.
        if (*it.add(1)).is_int() && (*recv.add(1)).as_int() == NEXT {
            return match step(Js::frame(s.vm, s.base), it) {
                Ok(Some(v)) => {
                    set(res, v);
                    set(res.add(1), Value::FALSE);
                    branch(s, true)
                }
                Ok(None) => {
                    set(res, Value::UNDEFINED);
                    branch(s, false)
                }
                Err(()) => throw(s),
            };
        }
        match delegate(Js::frame(s.vm, s.base), it, recv, res) {
            Step::Yield => branch(s, true),
            Step::Done => branch(s, false),
            Step::Exception => throw(s),
        }
    }
}

/// The call of a step of an async generator's `yield*`: the inner iterator's method for the
/// mode, called with what was sent, its result into `res` (to be awaited). `Ok(false)`: it has
/// no such method (a `throw` or a `return`), and `res` holds the value sent.
#[inline(never)]
unsafe fn async_call(js: Js, it: *mut Value, recv: *mut Value, res: *mut Value) -> Result<bool, ()> {
    unsafe {
        let sent = *recv;
        let mode = (*recv.add(1)).as_int();
        let x = *it;
        let r = if mode == NEXT {
            js.call(*it.add(1), x, &[sent])
        } else {
            let m = method(js, x, mode);
            if m == Value::EXCEPTION {
                return Err(());
            }
            if m == Value::UNDEFINED {
                incref_if_heap(sent);
                set(res, sent);
                return Ok(false);
            }
            let r = js.call(m, x, &[sent]);
            decref_if_heap(m);
            r
        };
        if r == Value::EXCEPTION {
            return Err(());
        }
        set(res, r);
        Ok(true)
    }
}

/// `AsyncDelegate A B C` + AUX: the call of a step of an async generator's `yield*` over the
/// iterator at R[B], with what was sent at R[C] (value, mode): R[A] = its result, to await; the
/// jump when the inner iterator has no method for the mode, R[A] = the value sent.
#[inline(always)]
pub(super) unsafe fn op_asyncdelegate(s: &mut St, i: u32) -> Ctl {
    unsafe {
        match async_call(Js::frame(s.vm, s.base), reg(s, b(i)), reg(s, c(i)), reg(s, a(i))) {
            Ok(true) => branch(s, false),
            Ok(false) => branch(s, true),
            Err(()) => throw(s),
        }
    }
}

/// The awaited result `r` (borrowed) of an async `yield*` step: whether it is done, and its
/// value (owned).
#[inline(never)]
unsafe fn async_result(js: Js, r: Value) -> Result<(bool, Value), ()> {
    unsafe {
        if !r.is_object() {
            not_an_object(js, r);
            return Err(());
        }
        let done = result_done(js, r)?;
        let v = get_atom(js, r, rt::ATOM_VALUE);
        if v == Value::EXCEPTION {
            return Err(());
        }
        Ok((done, v))
    }
}

/// `AsyncDelegateStep A` + AUX: the awaited result in R[A] of an async `yield*` step: R[A] = its
/// value, to yield (the jump back), or, when it is done, the final value.
#[inline(always)]
pub(super) unsafe fn op_asyncdelegatestep(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = reg(s, a(i));
        match async_result(Js::frame(s.vm, s.base), *r) {
            Ok((done, v)) => {
                set(r, v);
                branch(s, !done)
            }
            Err(()) => throw(s),
        }
    }
}
