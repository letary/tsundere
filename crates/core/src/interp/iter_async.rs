//! Async iteration: `for await`, and the iterator an async generator's `yield*` delegates to.
//!
//! An async iterator is the same two registers as a sync one in its protocol state
//! (`interp::iter`): the iterator object and its `next`. There is no walk and no generator
//! shortcut: every step is a `next()` call whose result is awaited. `AsyncIterInit` gets it
//! (GetIterator with the async kind): the value's `[Symbol.asyncIterator]()`, or, when it has
//! none, its sync iterator wrapped by the realm's `async_from_sync` (the builtins'
//! CreateAsyncFromSyncIterator), whose methods await what the sync iterator gives.
//!
//! An await is the frame's own (`Yield` + `Resume`, `compile/generators.rs`), so a step is three
//! instructions around it. A `for await` loop steps as
//!
//! ```text
//!   AsyncIterNext res it           R[res] = next(), and the iterator waits in R[res + 1]
//!   Yield res (await), Resume res   R[res] = the awaited result
//!   AsyncIterStep v res it -> top   its `done` and `value`: v = the value, the iterator back
//! ```
//!
//! While the step is in progress R[it] reads as finished, so an exception before the step is
//! over (the `next` call, the await, a result that is no object, its `done` or `value`) closes
//! nothing, as the language has it. Closing (AsyncIteratorClose) is `AsyncIterClose`: the
//! iterator's `return()` called, its result awaited and checked by the code that follows
//! (`IterCheck`); on the way out with an exception (C = 1) whatever goes wrong there is ignored
//! and the exception goes on.

use super::natives::{call_native, get_atom};
use super::throw::throw;
use super::{Ctl, St, branch, next, reg, set};
use crate::error::describe;
use crate::js::Js;
use crate::native::NativeFn;
use crate::object::{Header, decref, decref_if_heap, incref_if_heap, is_function_kind};
use crate::opcode::{Op as O, a, b, c, len};
use crate::rt;
use crate::value::Value;

const _: () = assert!(len(O::AsyncIterStep) == super::JUMP_WORDS && len(O::AsyncIterClose) == super::JUMP_WORDS);

/// The TypeError of a `yield*` whose inner iterator has no `throw` to hand a thrown value to.
pub(super) const NO_THROW: &str = "The iterator does not provide a 'throw' method";

/// `f` called with `args` (borrowed) on a window above the frame (`js.top`), with `this`
/// undefined: a hook of the realm's. Owned, or `EXCEPTION`.
pub(super) unsafe fn call_hook(js: Js, f: NativeFn, args: &[Value]) -> Value {
    unsafe {
        let top = js.top;
        if top as usize + (1 + args.len()) * size_of::<Value>() > (*js.vm).stack_end as usize {
            return (*js.vm).throw_range_error(crate::error::STACK_OVERFLOW);
        }
        set(top, Value::UNDEFINED);
        for (j, v) in args.iter().enumerate() {
            incref_if_heap(*v);
            set(top.add(1 + j), *v);
        }
        let native = (*js.vm).native;
        (*js.vm).native.new_target = Value::UNDEFINED;
        let r = call_native(js.vm, f, top, args.len());
        (*js.vm).native = native;
        for j in 0..=args.len() {
            set(top.add(j), Value::UNDEFINED);
        }
        r
    }
}

/// Whether `v` can be called (GetMethod's test).
unsafe fn callable(v: Value) -> bool {
    unsafe { v.is_object() && is_function_kind((*v.ptr::<Header>()).kind) }
}

/// GetIteratorFromMethod's tail: `method` (owned, released) called on `x`; the iterator (owned)
/// or `EXCEPTION`. `what` names the method in the TypeError of a result that is no object.
unsafe fn iterator_from(js: Js, x: Value, method: Value, what: &str) -> Value {
    unsafe {
        let iter = js.call(method, x, &[]);
        decref_if_heap(method);
        if iter == Value::EXCEPTION {
            return iter;
        }
        if !iter.is_object() {
            decref_if_heap(iter);
            return js.type_error(&format!("Result of the {what} method is not an object"));
        }
        iter
    }
}

/// GetIterator(R[it], async) into the registers at `it` (see the module comment). `UNDEFINED`
/// or `EXCEPTION`.
#[inline(never)]
unsafe fn init(js: Js, it: *mut Value) -> Value {
    unsafe {
        let x = *it;
        if x == Value::UNDEFINED || x == Value::NULL {
            return js.type_error(&format!("{} is not async iterable", describe(x)));
        }
        let method = get_atom(js, x, rt::SYM_ASYNC_ITERATOR);
        if method == Value::EXCEPTION {
            return method;
        }
        let iter = if method == Value::UNDEFINED || method == Value::NULL {
            let sync = get_atom(js, x, rt::SYM_ITERATOR);
            if sync == Value::EXCEPTION {
                return sync;
            }
            if !callable(sync) {
                decref_if_heap(sync);
                return js.type_error(&format!("{} is not async iterable", describe(x)));
            }
            let si = iterator_from(js, x, sync, "Symbol.iterator");
            if si == Value::EXCEPTION {
                return si;
            }
            let next = get_atom(js, si, rt::ATOM_NEXT);
            if next == Value::EXCEPTION {
                decref(si);
                return next;
            }
            let Some(wrap) = crate::realm::realm().async_from_sync else {
                decref(si);
                decref_if_heap(next);
                return (*js.vm).throw_unsupported("`for await` over a sync iterable in a realm without promises");
            };
            let w = call_hook(js, wrap, &[si, next]);
            decref(si);
            decref_if_heap(next);
            if w == Value::EXCEPTION {
                return w;
            }
            w
        } else {
            if !callable(method) {
                decref_if_heap(method);
                return js.type_error(&format!("{} is not async iterable", describe(x)));
            }
            let iter = iterator_from(js, x, method, "Symbol.asyncIterator");
            if iter == Value::EXCEPTION {
                return iter;
            }
            iter
        };
        let mut next = get_atom(js, iter, rt::ATOM_NEXT);
        if next == Value::EXCEPTION {
            decref(iter);
            return next;
        }
        // An int32 in the second register is the sync walk's position (`iter::close` and `close`
        // below test for it): a `next` that is one is kept as the same number in a double.
        if next.is_int() {
            next = Value::number(next.as_int() as f64);
        }
        set(it, iter);
        set(it.add(1), next);
        Value::UNDEFINED
    }
}

/// `AsyncIterInit A`: the async iterator of the value in R[A], in R[A] and R[A + 1].
#[inline(always)]
pub(super) unsafe fn op_asynciterinit(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, init(Js::frame(s.vm, s.base), reg(s, a(i))));
        next(s)
    }
}

/// `AsyncIterNext A B`: R[A] = the iterator at R[B]'s `next()`, to be awaited; the iterator waits
/// in R[A + 1] and R[B] reads as finished until `AsyncIterStep` puts it back.
#[inline(always)]
pub(super) unsafe fn op_asynciternext(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let it = reg(s, b(i));
        let res = reg(s, a(i));
        let x = core::mem::replace(&mut *it, Value::UNDEFINED);
        set(res.add(1), x);
        let r = check!(s, Js::frame(s.vm, s.base).call(*it.add(1), x, &[]));
        set(res, r);
        next(s)
    }
}

/// What a step's awaited result `r` (borrowed) says: `Ok(None)` done, `Ok(Some(value))` (owned)
/// not, `Err` with the exception pending (no object, or its `done` or `value` threw).
unsafe fn result_step(js: Js, r: Value) -> Result<Option<Value>, ()> {
    unsafe {
        if !r.is_object() {
            super::iter::not_an_object(js, r);
            return Err(());
        }
        if super::iter::result_done(js, r)? {
            return Ok(None);
        }
        let v = get_atom(js, r, rt::ATOM_VALUE);
        if v == Value::EXCEPTION {
            return Err(());
        }
        Ok(Some(v))
    }
}

/// `AsyncIterStep A B C` + AUX: the awaited result in R[B] of the `for await` whose iterator is
/// at R[C]: when it is not done, R[A] = its value, the iterator goes back from R[B + 1] to R[C],
/// and the jump is taken; when it is done, the loop ends with the iterator finished.
#[inline(always)]
pub(super) unsafe fn op_asynciterstep(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let res = reg(s, b(i));
        match result_step(Js::frame(s.vm, s.base), *res) {
            Ok(Some(v)) => {
                set(reg(s, a(i)), v);
                let x = core::mem::replace(&mut *res.add(1), Value::UNDEFINED);
                set(reg(s, c(i)), x);
                branch(s, true)
            }
            Ok(None) => {
                set(res.add(1), Value::UNDEFINED);
                branch(s, false)
            }
            Err(()) => throw(s),
        }
    }
}

/// How `close` went.
enum Closed {
    /// Nothing to await: the iterator was finished, has no `return`, or (quiet) it threw.
    Skip,
    /// `return()` was called: its result is in the register, to be awaited.
    Await,
    Exception,
}

/// The first half of AsyncIteratorClose for the iterator at `it`: its `return()`, the result
/// into `res`. The iterator is finished whatever happens. `quiet`: on the way out with an
/// exception, which stays the one that goes on: what `return` throws is dropped.
#[inline(never)]
unsafe fn close(js: Js, it: *mut Value, res: *mut Value, quiet: bool) -> Closed {
    unsafe {
        let x = *it;
        if !x.is_object() || (*it.add(1)).is_int() {
            return Closed::Skip;
        }
        *it = Value::UNDEFINED;
        let m = get_atom(js, x, rt::ATOM_RETURN);
        let r = if m == Value::EXCEPTION {
            m
        } else if m == Value::UNDEFINED || m == Value::NULL {
            decref(x);
            return Closed::Skip;
        } else {
            let r = js.call(m, x, &[]);
            decref_if_heap(m);
            r
        };
        decref(x);
        if r == Value::EXCEPTION {
            if quiet {
                let e = (*js.vm).take_exception();
                decref_if_heap(e);
                return Closed::Skip;
            }
            return Closed::Exception;
        }
        set(res, r);
        Closed::Await
    }
}

/// `AsyncIterClose A B C` + AUX: closes the async iterator at R[B] if it was left before its end:
/// R[A] = what its `return()` gave, to be awaited by the code that follows; the jump (past that
/// code) when there is nothing to await. C = 1 on the way out with an exception.
#[inline(always)]
pub(super) unsafe fn op_asynciterclose(s: &mut St, i: u32) -> Ctl {
    unsafe {
        match close(Js::frame(s.vm, s.base), reg(s, b(i)), reg(s, a(i)), c(i) != 0) {
            Closed::Await => branch(s, false),
            Closed::Skip => branch(s, true),
            Closed::Exception => throw(s),
        }
    }
}

/// `IterCheck A C`: the iterator protocol's TypeErrors. C = 0: R[A] must be an object (what a
/// `return()` gave, awaited); C = 1: always, a `yield*` whose inner iterator has no `throw`.
#[inline(always)]
pub(super) unsafe fn op_itercheck(s: &mut St, i: u32) -> Ctl {
    unsafe {
        if c(i) == 0 {
            let r = *reg(s, a(i));
            if r.is_object() {
                return next(s);
            }
            super::iter::not_an_object(Js::frame(s.vm, s.base), r);
        } else {
            (*s.vm).throw_type_error(NO_THROW);
        }
        throw(s)
    }
}
