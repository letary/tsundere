//! Async generators: what an `async function*` call makes, and %AsyncGeneratorPrototype%'s
//! `next`, `return` and `throw`.
//!
//! The call arrives here with its frame as a generator object no program sees (`start`, the
//! realm's `async_generator_start`; the VM's `interp/generator.rs`) and returns the object the
//! program gets: an object with native data (`AsyncGen`), the frame and a queue of requests.
//! Each of the three methods adds a request with a promise of its own and returns that promise;
//! the requests are served in order, the one at the front of the queue being the one served. The
//! frame runs (nested, from a method's call or from a job) until it yields, awaits or ends. A
//! `yield` settles the request served with `{ value, done: false }` and the frame goes on with
//! the next request at once when there is one; its end settles the request with `{ value, done:
//! true }`, or rejects it with what it threw, and then every request left, which find it done. An
//! `await` is the frame's own: its value is awaited here, and a job resumes the frame with what
//! it settles to (`Wait::Await`).
//!
//! The states are the language's: `Start` (not run yet), `Yielded` (stopped at a `yield`),
//! `Executing` (running, or waiting for a promise: a request made meanwhile waits in the queue),
//! `Draining` (done, serving the requests left; a `return(v)` there awaits `v` first:
//! `Wait::Return`), `Completed`.
//!
//! A `return(v)` that reaches a generator stopped at a `yield` awaits `v` first, then the frame
//! returns what it settles to, or has its reason thrown at the `yield` (AsyncGeneratorUnwrap-
//! YieldResumption). That await is the driver's here (`Wait::ResumeReturn`), not the frame's:
//! the generator is `Executing` meanwhile, as it would be awaiting inside the frame, and nothing
//! else can tell the two apart.
//!
//! %AsyncGeneratorFunction.prototype% (`FUNCTION_PROTOTYPE`), what async generator functions
//! inherit from, has only its tag here: the realm links it with this prototype.

use crate::promise::{State as Settled, new_promise, promise_resolve, react_gen, resolve, settle};
use tsundere_core::native::{Args, Cx, ErrorKind, GenStep, Handle, Intrinsic, ResumeMode, Table, Throw, Trace};
use std::collections::VecDeque;

pub const PROTOTYPE: Table = Table {
    methods: &[("next", next, 1), ("return", return_, 1), ("throw", throw, 1)],
    strings: &[("@@toStringTag", "AsyncGenerator")],
    ..Table::EMPTY
};

pub const FUNCTION_PROTOTYPE: Table = Table { strings: &[("@@toStringTag", "AsyncGeneratorFunction")], ..Table::EMPTY };

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Start,
    Yielded,
    Executing,
    Draining,
    Completed,
}

/// What an async generator waits for a promise for (`promise::react_gen`); the number is what
/// the job gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// An `await` of its frame: the frame goes on with the value, or has the reason thrown.
    Await = 0,
    /// A `return(v)` at a `yield`: the frame returns the value `v` settles to, or has the reason
    /// thrown at the `yield`.
    ResumeReturn = 1,
    /// A `return(v)` once it is done: the request is settled as `v` is.
    Return = 2,
}

/// A call of `next`, `throw` or `return`: how it resumes the generator, the value it passed,
/// the promise it returned.
struct Request {
    mode: ResumeMode,
    value: Handle,
    promise: Handle,
}

/// An async generator object's data.
struct AsyncGen {
    /// The frame (the VM's generator object); undefined once it will not run again.
    frame: Handle,
    state: State,
    /// The requests not settled yet, the one being served first.
    queue: VecDeque<Request>,
}

// The frame and each request's value and promise: a count each.
impl Trace for AsyncGen {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.frame);
        for r in &self.queue {
            visit(&r.value);
            visit(&r.promise);
        }
    }
}

/// The realm's `async_generator_start`: the call of an async generator function whose frame is
/// the generator `args[0]`; the object it returns inherits from `args[1]`.
pub fn start(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let data = AsyncGen { frame: args.get(0).clone(), state: State::Start, queue: VecDeque::new() };
    let proto = args.get(1);
    Ok(if proto.is_object() { cx.new_object_with_prototype(proto, data) } else { cx.new_object_with(Intrinsic::AsyncGeneratorPrototype, data) })
}

/// `next(v)`: a request to run the generator to its next `yield`, which evaluates to `v`.
pub fn next(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    request(cx, this, ResumeMode::Next, args.get(0), "next")
}

/// `return(v)`: a request that the generator return `v` (awaited) where it stopped.
pub fn return_(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    request(cx, this, ResumeMode::Return, args.get(0), "return")
}

/// `throw(e)`: a request that `e` be thrown where the generator stopped.
pub fn throw(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    request(cx, this, ResumeMode::Throw, args.get(0), "throw")
}

fn state(cx: &mut Cx, g: &Handle) -> Option<State> {
    cx.with_data(g, |d: &mut AsyncGen| d.state)
}

fn set_state(cx: &mut Cx, g: &Handle, state: State) {
    cx.with_data(g, |d: &mut AsyncGen| d.state = state);
}

/// The generator will not run again: its frame is let go (a frame that never ran is finished
/// first, which releases its registers).
fn drop_frame(cx: &mut Cx, g: &Handle) {
    let Some(frame) = cx.with_data(g, |d: &mut AsyncGen| core::mem::replace(&mut d.frame, Handle::undefined())) else { return };
    if let Some(Err(t)) = cx.resume_generator(&frame, ResumeMode::Return, &Handle::undefined()) {
        cx.catch(t);
    }
}

/// The request at the front of the queue: how it resumes, and its value.
fn front(cx: &mut Cx, g: &Handle) -> Option<(ResumeMode, Handle)> {
    cx.with_data(g, |d: &mut AsyncGen| d.queue.front().map(|r| (r.mode, r.value.clone()))).flatten()
}

/// The three methods (AsyncGenerator.prototype.next / return / throw).
fn request(cx: &mut Cx, this: &Handle, mode: ResumeMode, value: &Handle, method: &str) -> Result<Handle, Throw> {
    let promise = new_promise(cx);
    // AsyncGeneratorValidate: what is no async generator gets a rejected promise, not a throw.
    let Some(state) = state(cx, this) else {
        let e = cx.new_error(ErrorKind::Type, &format!("AsyncGenerator.prototype.{method} called on incompatible receiver {}", this.describe()))?;
        settle(cx, &promise, Settled::Rejected, &e);
        return Ok(promise);
    };
    match (mode, state) {
        (ResumeMode::Next, State::Completed) => {
            let r = cx.iter_result(Handle::undefined(), true);
            resolve(cx, &promise, &r);
            return Ok(promise);
        }
        // A generator that never ran is done by a `throw`, which runs none of it.
        (ResumeMode::Throw, State::Start | State::Completed) => {
            if state == State::Start {
                set_state(cx, this, State::Completed);
                drop_frame(cx, this);
            }
            settle(cx, &promise, Settled::Rejected, value);
            return Ok(promise);
        }
        _ => {}
    }
    cx.with_data(this, |d: &mut AsyncGen| d.queue.push_back(Request { mode, value: value.clone(), promise: promise.clone() }));
    match (mode, state) {
        (ResumeMode::Return, State::Start | State::Completed) => {
            if state == State::Start {
                drop_frame(cx, this);
            }
            set_state(cx, this, State::Draining);
            drain(cx, this);
        }
        (_, State::Start | State::Yielded) => {
            set_state(cx, this, State::Executing);
            if mode == ResumeMode::Return {
                resume_return(cx, this, value);
            } else {
                run(cx, this, mode, value.clone());
            }
        }
        // Running or waiting: the request waits its turn.
        _ => {}
    }
    Ok(promise)
}

/// A `return(v)` at a `yield`: `v` awaited first (`Wait::ResumeReturn`); when PromiseResolve
/// throws, that is thrown at the `yield`.
fn resume_return(cx: &mut Cx, g: &Handle, v: &Handle) {
    match promise_resolve(cx, v) {
        Ok(p) => react_gen(cx, &p, g, Wait::ResumeReturn),
        Err(t) => {
            let e = cx.catch(t);
            run(cx, g, ResumeMode::Throw, e);
        }
    }
}

/// AsyncGeneratorCompleteStep: the request at the front is settled with `result` (a value, as
/// an iterator result with `done`, or a reason) and leaves the queue.
fn complete_step(cx: &mut Cx, g: &Handle, result: Result<Handle, Handle>, done: bool) {
    let Some(r) = cx.with_data(g, |d: &mut AsyncGen| d.queue.pop_front()).flatten() else { return };
    match result {
        Ok(v) => {
            let o = cx.iter_result(v, done);
            resolve(cx, &r.promise, &o);
        }
        Err(e) => settle(cx, &r.promise, Settled::Rejected, &e),
    }
}

/// Runs the frame, resumed as `mode` with `value`, until it waits for a promise or there is no
/// request left to serve; the generator is `Executing`. A loop, not a recursion: a request that
/// continues the generator, and an await whose PromiseResolve throws, go round again.
fn run(cx: &mut Cx, g: &Handle, mode: ResumeMode, value: Handle) {
    let (mut mode, mut value) = (mode, value);
    loop {
        let Some(frame) = cx.with_data(g, |d: &mut AsyncGen| d.frame.clone()) else { return };
        let (v, step) = match cx.resume_generator(&frame, mode, &value) {
            None => return,
            Some(Err(t)) => {
                let e = cx.catch(t);
                return finish(cx, g, Err(e));
            }
            Some(Ok(r)) => r,
        };
        match step {
            GenStep::Done => return finish(cx, g, Ok(v)),
            GenStep::Await => match promise_resolve(cx, &v) {
                Ok(p) => return react_gen(cx, &p, g, Wait::Await),
                // The await throws where it is.
                Err(t) => (mode, value) = (ResumeMode::Throw, cx.catch(t)),
            },
            GenStep::Yield | GenStep::Result => {
                complete_step(cx, g, Ok(v), false);
                // The next request continues the generator without suspending it.
                match front(cx, g) {
                    None => return set_state(cx, g, State::Yielded),
                    Some((ResumeMode::Return, v)) => match promise_resolve(cx, &v) {
                        Ok(p) => return react_gen(cx, &p, g, Wait::ResumeReturn),
                        Err(t) => (mode, value) = (ResumeMode::Throw, cx.catch(t)),
                    },
                    Some(next) => (mode, value) = next,
                }
            }
        }
    }
}

/// The frame returned `Ok` or threw `Err`: the request served is settled with that, and the
/// queue drained.
fn finish(cx: &mut Cx, g: &Handle, result: Result<Handle, Handle>) {
    set_state(cx, g, State::Draining);
    cx.with_data(g, |d: &mut AsyncGen| d.frame = Handle::undefined());
    complete_step(cx, g, result, true);
    drain(cx, g);
}

/// AsyncGeneratorDrainQueue: the generator is done; each request left is answered as a done
/// generator answers it, a `return(v)` once `v` settles (AsyncGeneratorAwaitReturn).
fn drain(cx: &mut Cx, g: &Handle) {
    loop {
        match front(cx, g) {
            None => return set_state(cx, g, State::Completed),
            Some((ResumeMode::Return, v)) => match promise_resolve(cx, &v) {
                Ok(p) => return react_gen(cx, &p, g, Wait::Return),
                Err(t) => {
                    let e = cx.catch(t);
                    complete_step(cx, g, Err(e), true);
                }
            },
            Some((ResumeMode::Throw, e)) => complete_step(cx, g, Err(e), true),
            Some((ResumeMode::Next, _)) => complete_step(cx, g, Ok(Handle::undefined()), true),
        }
    }
}

/// (generator, wait, value, rejected): a promise an async generator waited for has settled.
pub(crate) fn job(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (g, value, rejected) = (args.get(0), args.get(2).clone(), args.get(3).to_boolean());
    let wait = args.get(1).as_i32().unwrap_or(0);
    if wait == Wait::Return as i32 {
        complete_step(cx, g, if rejected { Err(value) } else { Ok(value) }, true);
        drain(cx, g);
    } else {
        let resumed = if wait == Wait::Await as i32 { ResumeMode::Next } else { ResumeMode::Return };
        run(cx, g, if rejected { ResumeMode::Throw } else { resumed }, value);
    }
    Ok(Handle::undefined())
}
