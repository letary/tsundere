//! %AsyncIteratorPrototype% (`[Symbol.asyncIterator]() { return this; }`, what async iterators
//! inherit from) and the async-from-sync iterator: what `for await` and an async generator's
//! `yield*` step when the value has only a sync iterator (CreateAsyncFromSyncIterator, the
//! realm's `async_from_sync`; the VM's `interp/iter_async.rs`).
//!
//! The wrapper is an object with native data, the sync iterator and its `next`; its prototype
//! %AsyncFromSyncIteratorPrototype% has `next`, `return` and `throw`, each of which calls the
//! sync iterator's method and returns a promise for its result with the value awaited
//! (AsyncFromSyncIteratorContinuation): a step whose value is a promise that rejects, and that is
//! not the last, closes the sync iterator (`next` and `throw`). Whatever goes wrong rejects the
//! promise instead of throwing.

use crate::promise::{State as Settled, new_promise, promise_resolve, resolve, settle, then_into};
use tsundere_core::native::{Args, Cx, ErrorKind, Handle, Intrinsic, Name, Table, Throw, Trace};

pub const ASYNC_ITERATOR_PROTOTYPE: Table = Table { methods: &[("@@asyncIterator", crate::iterator::iterator_self, 0)], ..Table::EMPTY };

pub const ASYNC_FROM_SYNC_ITERATOR_PROTOTYPE: Table =
    Table { methods: &[("next", next, 1), ("return", return_, 1), ("throw", throw, 1)], ..Table::EMPTY };

/// The wrapper's data: the sync iterator and its `next` (the [[SyncIteratorRecord]]).
struct SyncIterator {
    iterator: Handle,
    next: Handle,
}

impl Trace for SyncIterator {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.iterator);
        visit(&self.next);
    }
}

/// The realm's `async_from_sync`: (sync iterator, its `next`) -> the async iterator over it.
pub fn from_sync(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let data = SyncIterator { iterator: args.get(0).clone(), next: args.get(1).clone() };
    Ok(cx.new_object_with(Intrinsic::AsyncFromSyncIteratorPrototype, data))
}

/// The sync iterator of the wrapper `this`, and its `next`.
fn record(cx: &mut Cx, this: &Handle) -> Option<(Handle, Handle)> {
    cx.with_data(this, |d: &mut SyncIterator| (d.iterator.clone(), d.next.clone()))
}

/// `promise` rejected with what `t` threw; the promise.
fn rejected(cx: &mut Cx, promise: Handle, t: Throw) -> Result<Handle, Throw> {
    let e = cx.catch(t);
    settle(cx, &promise, Settled::Rejected, &e);
    Ok(promise)
}

/// `promise` rejected with a new TypeError; the promise.
fn rejected_type(cx: &mut Cx, promise: Handle, msg: &str) -> Result<Handle, Throw> {
    let e = cx.new_error(ErrorKind::Type, msg)?;
    settle(cx, &promise, Settled::Rejected, &e);
    Ok(promise)
}

/// `f` called on the sync iterator with the method's argument when it was passed one.
fn call_with(cx: &mut Cx, f: &Handle, it: &Handle, args: Args) -> Result<Handle, Throw> {
    if args.is_empty() { cx.call(f, it, &[]) } else { cx.call(f, it, &[args.get(0).clone()]) }
}

/// The method `name` of the sync iterator (GetMethod): `None` when it has none, a TypeError when
/// it is not callable.
fn method(cx: &mut Cx, it: &Handle, name: Name) -> Result<Option<Handle>, Throw> {
    let m = cx.get(it, name)?;
    if m.is_nullish() {
        return Ok(None);
    }
    if !m.is_callable() {
        let what = cx.describe(&m);
        return Err(cx.type_error(&format!("{what} is not a function")));
    }
    Ok(Some(m))
}

fn result_text(r: &Handle) -> String {
    format!("Iterator result {} is not an object", r.describe())
}

/// `next(v)`: the sync iterator's next step, its value awaited.
pub fn next(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let promise = new_promise(cx);
    let Some((it, next)) = record(cx, this) else {
        return rejected_type(cx, promise, "not an async-from-sync iterator");
    };
    let r = match call_with(cx, &next, &it, args) {
        Ok(r) => r,
        Err(t) => return rejected(cx, promise, t),
    };
    if !r.is_object() {
        return rejected_type(cx, promise, &result_text(&r));
    }
    continuation(cx, &r, promise, &it, true)
}

/// `return(v)`: the sync iterator's `return(v)`, its value awaited; `{ value: v, done: true }`
/// when it has none.
pub fn return_(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let promise = new_promise(cx);
    let Some((it, _)) = record(cx, this) else {
        return rejected_type(cx, promise, "not an async-from-sync iterator");
    };
    let m = match method(cx, &it, Name::RETURN) {
        Ok(Some(m)) => m,
        Ok(None) => {
            let r = cx.iter_result(args.get(0).clone(), true);
            resolve(cx, &promise, &r);
            return Ok(promise);
        }
        Err(t) => return rejected(cx, promise, t),
    };
    let r = match call_with(cx, &m, &it, args) {
        Ok(r) => r,
        Err(t) => return rejected(cx, promise, t),
    };
    if !r.is_object() {
        return rejected_type(cx, promise, &result_text(&r));
    }
    continuation(cx, &r, promise, &it, false)
}

/// `throw(e)`: the sync iterator's `throw(e)`, its value awaited. One without a `throw` is
/// closed, and the promise rejected with a TypeError: the protocol was not kept.
pub fn throw(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let promise = new_promise(cx);
    let Some((it, _)) = record(cx, this) else {
        return rejected_type(cx, promise, "not an async-from-sync iterator");
    };
    let m = match method(cx, &it, Name::THROW) {
        Ok(Some(m)) => m,
        Ok(None) => {
            if let Err(e) = close(cx, &it, Ok(())) {
                settle(cx, &promise, Settled::Rejected, &e);
                return Ok(promise);
            }
            return rejected_type(cx, promise, "The iterator does not provide a 'throw' method");
        }
        Err(t) => return rejected(cx, promise, t),
    };
    let r = match call_with(cx, &m, &it, args) {
        Ok(r) => r,
        Err(t) => return rejected(cx, promise, t),
    };
    if !r.is_object() {
        return rejected_type(cx, promise, &result_text(&r));
    }
    continuation(cx, &r, promise, &it, true)
}

/// IteratorClose(it, completion): its `return()` called; the completion stays what it was when
/// it is a throw (what `return` does then is ignored), else what `return` threw, or a TypeError
/// for a result that is no object, replaces it.
fn close(cx: &mut Cx, it: &Handle, completion: Result<(), Handle>) -> Result<(), Handle> {
    let inner = match method(cx, it, Name::RETURN) {
        Ok(None) => return completion,
        Ok(Some(m)) => cx.call(&m, it, &[]),
        Err(t) => Err(t),
    };
    let inner = inner.map_err(|t| cx.catch(t));
    completion?;
    match inner {
        Err(e) => Err(e),
        Ok(r) if !r.is_object() => Err(match cx.new_error(ErrorKind::Type, &result_text(&r)) {
            Ok(e) => e,
            Err(t) => cx.catch(t),
        }),
        Ok(_) => Ok(()),
    }
}

/// AsyncFromSyncIteratorContinuation: `promise` (returned) settles as the result's value does,
/// as `{ value, done }`. `close_on_rejection`: a value that rejects, in a result that is not the
/// last, closes the sync iterator.
fn continuation(cx: &mut Cx, result: &Handle, promise: Handle, it: &Handle, close_on_rejection: bool) -> Result<Handle, Throw> {
    let done = match cx.get(result, Name::DONE) {
        Ok(d) => d.to_boolean(),
        Err(t) => return rejected(cx, promise, t),
    };
    let value = match cx.get(result, Name::VALUE) {
        Ok(v) => v,
        Err(t) => return rejected(cx, promise, t),
    };
    let wrapper = match promise_resolve(cx, &value) {
        Ok(p) => p,
        Err(t) => {
            let e = cx.catch(t);
            // The value's PromiseResolve threw: the iterator is closed, the error kept.
            if !done && close_on_rejection {
                let _ = close(cx, it, Err(e.clone()));
            }
            settle(cx, &promise, Settled::Rejected, &e);
            return Ok(promise);
        }
    };
    let undefined = Handle::undefined();
    let f = cx.function("", unwrap, 1);
    let on_fulfilled = cx.bind(&f, &undefined, &[Handle::bool(done)])?;
    let on_rejected = if done || !close_on_rejection {
        Handle::undefined()
    } else {
        let f = cx.function("", close_iterator, 1);
        cx.bind(&f, &undefined, &[it.clone()])?
    };
    then_into(cx, &wrapper, on_fulfilled, on_rejected, &promise);
    Ok(promise)
}

/// Bound to (done), called with the value the step's value settled to: `{ value, done }`.
fn unwrap(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(cx.iter_result(args.get(1).clone(), args.get(0).to_boolean()))
}

/// Bound to (sync iterator), called with the reason the step's value rejected with: the
/// iterator is closed, and the reason thrown on.
fn close_iterator(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let e = args.get(1).clone();
    let _ = close(cx, args.get(0), Err(e.clone()));
    Err(cx.throw(e))
}
