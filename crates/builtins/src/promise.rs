//! `Promise`, and what runs an async function.
//!
//! A promise is an object with native data (`PromiseData`): its state, its value or reason, and
//! the reactions waiting for it. Settling it, or adding a reaction to one already settled, adds
//! a job per reaction (`Cx::enqueue_job`): the reaction runs after the host's current call into
//! the VM, in the order the jobs were added, as JS has it. There are three jobs: a `then`
//! reaction (`then_job`: call the handler, resolve the derived promise with what it returns),
//! an `await` (`await_job`: continue the async function), and a thenable being adopted
//! (`thenable_job`: call its `then` with a pair of resolving functions).
//!
//! An async function's call arrives here as a generator object (`async_start`, the realm's
//! hook: the VM's `interp/generator.rs`). Each `await` is a `yield` of the awaited value: the
//! driver turns it into a promise, and adds an `Await` reaction that resumes the generator with
//! the value (`next`) or the reason (`throw`). The promise the call returned is resolved with
//! what the function returns and rejected with what it throws. An async generator's awaits
//! (`async_generator.rs`) are reactions of their own (`Gen`), whose job is that driver's.
//!
//! Subclasses and other constructors (ECMA-262 27.2): what `then`, `finally` and the statics make
//! is a PromiseCapability of a constructor (`Capability`, NewPromiseCapability): `then`'s and
//! `finally`'s is the receiver's species, the statics' is `this`. A capability of the realm's
//! `Promise` that only this module settles (`then`'s result, `Promise.resolve`) is the promise
//! alone, with no functions made for it. The combinators (`all`, `allSettled`, `race`, `any`)
//! read `this.resolve` once, call it for each element and the element's `then`, and close the
//! iterator when that throws (`Cx::iterate`); what the element functions share (the values so
//! far, how many are still awaited, the capability) is an object of hidden properties they
//! carry. The functions the spec makes (the resolving functions, an executor, an element
//! function, `finally`'s) are natives that carry values (`Cx::function_with`): anonymous, of the
//! spec's `length`, no constructors.
//!
//! Not here: a report of rejections nothing handles.

use tsundere_core::native::{Args, Class, Cx, GenStep, Handle, Name, NativeFn, ResumeMode, Table, Throw, WellKnown};

pub static PROMISE: Class = Class {
    name: "Promise",
    constructor: promise,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: None,
};

const PROTOTYPE: Table =
    Table { methods: &[("then", then, 2), ("catch", catch, 1), ("finally", finally, 1)], strings: &[("@@toStringTag", "Promise")], ..Table::EMPTY };

/// %AsyncFunction.prototype%, what async functions inherit from: its tag.
pub const ASYNC_FUNCTION_PROTOTYPE: Table = Table { strings: &[("@@toStringTag", "AsyncFunction")], ..Table::EMPTY };

const STATICS: Table = Table {
    methods: &[
        ("resolve", static_resolve, 1),
        ("reject", static_reject, 1),
        ("all", all, 1),
        ("allSettled", all_settled, 1),
        ("race", race, 1),
        ("any", any, 1),
        ("try", static_try, 1),
        ("withResolvers", with_resolvers, 0),
    ],
    getters: &[("@@species", crate::species)],
    ..Table::EMPTY
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Pending,
    Fulfilled,
    Rejected,
}

struct PromiseData {
    state: State,
    /// The value or the reason, once settled.
    value: Handle,
    /// What waits for the promise to settle, in the order added, each with the context that
    /// reacted (`react`): its job's.
    reactions: Vec<(Reaction, u32)>,
    /// Something reacts to it, or has: a rejection of it is not the host's to report.
    handled: bool,
}

/// A PromiseCapability record (ECMA-262 27.2.1.1): a promise and the functions that settle it,
/// or (`Own`) a promise of the realm's `Promise` that only this module settles, for which no
/// functions are made: nothing could observe them.
enum Capability {
    Own(Handle),
    Record { promise: Handle, resolve: Handle, reject: Handle },
}

impl Capability {
    fn promise(&self) -> &Handle {
        match self {
            Capability::Own(p) => p,
            Capability::Record { promise, .. } => promise,
        }
    }

    /// Call(capability.[[Resolve]], undefined, «v»).
    fn resolve(&self, cx: &mut Cx, v: &Handle) -> Result<(), Throw> {
        match self {
            Capability::Own(p) => {
                resolve(cx, p, v);
                Ok(())
            }
            Capability::Record { resolve, .. } => cx.call(resolve, &Handle::undefined(), &[v.clone()]).map(drop),
        }
    }

    /// Call(capability.[[Reject]], undefined, «e»).
    fn reject(&self, cx: &mut Cx, e: &Handle) -> Result<(), Throw> {
        match self {
            Capability::Own(p) => {
                settle(cx, p, State::Rejected, e);
                Ok(())
            }
            Capability::Record { reject, .. } => cx.call(reject, &Handle::undefined(), &[e.clone()]).map(drop),
        }
    }

    /// The record with its functions, made now for an `Own` one (its promise's first resolving
    /// functions): what is handed to code that can see them, a combinator's elements' `then`.
    fn with_functions(self, cx: &mut Cx) -> Capability {
        match self {
            Capability::Own(p) => {
                let (resolve, reject) = resolving_functions(cx, &p);
                Capability::Record { promise: p, resolve, reject }
            }
            record => record,
        }
    }

    /// (promise, resolve, reject) as values: undefined functions for an `Own` one.
    fn into_parts(self) -> [Handle; 3] {
        match self {
            Capability::Own(p) => [p, Handle::undefined(), Handle::undefined()],
            Capability::Record { promise, resolve, reject } => [promise, resolve, reject],
        }
    }

    fn from_parts(promise: &Handle, resolve: &Handle, reject: &Handle) -> Capability {
        if resolve.is_undefined() {
            Capability::Own(promise.clone())
        } else {
            Capability::Record { promise: promise.clone(), resolve: resolve.clone(), reject: reject.clone() }
        }
    }

    fn visit(&self, visit: &mut dyn FnMut(&Handle)) {
        match self {
            Capability::Own(p) => visit(p),
            Capability::Record { promise, resolve, reject } => {
                visit(promise);
                visit(resolve);
                visit(reject);
            }
        }
    }
}

enum Reaction {
    /// `then(on_fulfilled, on_rejected)`, whose capability is `result`.
    Then { on_fulfilled: Handle, on_rejected: Handle, result: Capability },
    /// An async function stopped at an `await`: its frame, and the promise its call returned.
    Await { generator: Handle, promise: Handle },
    /// An async generator waiting for this promise: the object, and what it waits for.
    Gen { generator: Handle, wait: crate::async_generator::Wait },
}

impl tsundere_core::native::Trace for PromiseData {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.value);
        for (r, _) in &self.reactions {
            match r {
                Reaction::Then { on_fulfilled, on_rejected, result } => {
                    visit(on_fulfilled);
                    visit(on_rejected);
                    result.visit(visit);
                }
                Reaction::Await { generator, promise } => {
                    visit(generator);
                    visit(promise);
                }
                Reaction::Gen { generator, .. } => visit(generator),
            }
        }
    }
}

pub(crate) fn new_promise(cx: &mut Cx) -> Handle {
    cx.new_instance_with(&PROMISE, PromiseData { state: State::Pending, value: Handle::undefined(), reactions: Vec::new(), handled: false })
}

fn is_promise(cx: &mut Cx, v: &Handle) -> bool {
    cx.with_data(v, |_: &mut PromiseData| ()).is_some()
}

/// The state of `v`, when it is a promise, and its value or reason once settled: what an
/// inspector shows (`inspect`).
pub(crate) fn state_of(cx: &mut Cx, v: &Handle) -> Option<(State, Handle)> {
    cx.with_data(v, |d: &mut PromiseData| (d.state, d.value.clone()))
}

/// The job of one reaction to a promise settled as `state` with `value`. It belongs to the code
/// that reacted (`context`: the one that called `then` or awaited), whatever code settles the
/// promise, as a call from JS keeps its caller's context (tests/contexts.rs). A context the host
/// frees runs none of its jobs (`Vm::run_job`): the promise of a swapped-out world, settled by a
/// host from the live one (a request's reject), continues none of that world's code.
fn enqueue(cx: &mut Cx, reaction: Reaction, context: u32, state: State, value: &Handle) {
    let rejected = Handle::bool(state == State::Rejected);
    match reaction {
        Reaction::Then { on_fulfilled, on_rejected, result } => {
            let handler = if state == State::Fulfilled { on_fulfilled } else { on_rejected };
            let [promise, resolve, reject] = result.into_parts();
            cx.enqueue_job_in(context, then_job, vec![handler, value.clone(), rejected, promise, resolve, reject]);
        }
        Reaction::Await { generator, promise } => cx.enqueue_job_in(context, await_job, vec![generator, promise, value.clone(), rejected]),
        Reaction::Gen { generator, wait } => {
            cx.enqueue_job_in(context, crate::async_generator::job, vec![generator, Handle::int(wait as i32), value.clone(), rejected])
        }
    }
}

/// Settles `p` if it is pending: its reactions become jobs.
pub(crate) fn settle(cx: &mut Cx, p: &Handle, state: State, value: &Handle) {
    let settled = cx.with_data(p, |d: &mut PromiseData| {
        if d.state != State::Pending {
            return (Vec::new(), true);
        }
        d.state = state;
        d.value = value.clone();
        (core::mem::take(&mut d.reactions), d.handled)
    });
    let (reactions, handled) = settled.unwrap_or((Vec::new(), true));
    // Rejected with nothing waiting for it: the host hears of it (and again if a handler comes).
    if state == State::Rejected && !handled {
        cx.promise_rejection(p, value, false);
    }
    for (r, context) in reactions {
        enqueue(cx, r, context, state, value);
    }
}

/// Adds a reaction to `p`: kept while it is pending, a job at once when it is settled.
fn react(cx: &mut Cx, p: &Handle, reaction: Reaction) {
    let context = cx.current_context();
    let mut reaction = Some(reaction);
    let settled = cx.with_data(p, |d: &mut PromiseData| {
        let first = !core::mem::replace(&mut d.handled, true);
        match d.state {
            State::Pending => {
                d.reactions.push((reaction.take().unwrap(), context));
                None
            }
            state => Some((state, d.value.clone(), first)),
        }
    });
    if let (Some(Some((state, value, first))), Some(r)) = (settled, reaction) {
        // The first handler of a promise that was reported as rejected with none.
        if state == State::Rejected && first {
            cx.promise_rejection(p, &value, true);
        }
        enqueue(cx, r, context, state, &value);
    }
}

/// The promise resolve function's work: `p` takes the state of `x` when `x` is a thenable (by a
/// job that calls its `then`), is fulfilled with it otherwise.
pub(crate) fn resolve(cx: &mut Cx, p: &Handle, x: &Handle) {
    if x.strict_equals(p) {
        let e = match cx.new_error(tsundere_core::native::ErrorKind::Type, "Chaining cycle detected for promise #<Promise>") {
            Ok(e) => e,
            Err(t) => cx.catch(t),
        };
        return settle(cx, p, State::Rejected, &e);
    }
    if !x.is_object() {
        return settle(cx, p, State::Fulfilled, x);
    }
    match cx.get(x, "then") {
        Err(t) => {
            let e = cx.catch(t);
            settle(cx, p, State::Rejected, &e)
        }
        Ok(then) if then.is_callable() => cx.enqueue_job(thenable_job, vec![p.clone(), x.clone(), then]),
        Ok(_) => settle(cx, p, State::Fulfilled, x),
    }
}

/// PromiseResolve(%Promise%, x), what `await` does: `x` itself when it is a promise whose
/// `constructor` is the realm's `Promise`, else a new promise resolved with it. Reading
/// `constructor` runs a getter there may be, which can throw.
pub(crate) fn promise_resolve(cx: &mut Cx, x: &Handle) -> Result<Handle, Throw> {
    if is_promise(cx, x) {
        let c = cx.get(x, Name::CONSTRUCTOR)?;
        if cx.is_native(&c, promise) {
            return Ok(x.clone());
        }
    }
    let p = new_promise(cx);
    resolve(cx, &p, x);
    Ok(p)
}

/// PromiseResolve(C, x) (27.2.4.7.1): `x` itself when it is a promise whose `constructor` is
/// `C`, else a promise of `C` resolved with it.
fn promise_resolve_with(cx: &mut Cx, c: &Handle, x: &Handle) -> Result<Handle, Throw> {
    if is_promise(cx, x) {
        let xc = cx.get(x, Name::CONSTRUCTOR)?;
        if xc.same_value(c) {
            return Ok(x.clone());
        }
    }
    let cap = new_capability(cx, c)?;
    cap.resolve(cx, x)?;
    Ok(cap.promise().clone())
}

/// An async generator's wait for `p` (`async_generator.rs`): when it settles, that driver's job
/// runs with the value or the reason.
pub(crate) fn react_gen(cx: &mut Cx, p: &Handle, generator: &Handle, wait: crate::async_generator::Wait) {
    react(cx, p, Reaction::Gen { generator: generator.clone(), wait });
}

/// PerformPromiseThen(p, on_fulfilled, on_rejected, result): when `p` settles, the handler for
/// its state runs and `result` (a promise of the realm's) is resolved with what it returns
/// (rejected with what it throws); a handler that is no function passes the value or the
/// reason on.
pub(crate) fn then_into(cx: &mut Cx, p: &Handle, on_fulfilled: Handle, on_rejected: Handle, result: &Handle) {
    react(cx, p, Reaction::Then { on_fulfilled, on_rejected, result: Capability::Own(result.clone()) });
}

/// CreateResolvingFunctions(p) (27.2.1.3): the pair of functions that resolve or reject `p`, of
/// which only the first call counts. Each carries the promise and the object the pair shares,
/// which remembers that call.
fn resolving_functions(cx: &mut Cx, p: &Handle) -> (Handle, Handle) {
    let called = cx.object_without_prototype();
    let res = cx.function_with("", resolve_function, 1, &[p.clone(), called.clone()]);
    let rej = cx.function_with("", reject_function, 1, &[p.clone(), called]);
    (res, rej)
}

/// Whether this is the first call of the functions that share `called`; it is remembered.
fn first_call(cx: &mut Cx, called: &Handle) -> bool {
    if cx.own_data(called, "called").is_some() {
        return false;
    }
    cx.define_hidden(called, "called", &Handle::bool(true));
    true
}

/// A resolve function: carries (promise, called), called with the value.
fn resolve_function(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if first_call(cx, args.get(1)) {
        resolve(cx, args.get(0), args.get(2));
    }
    Ok(Handle::undefined())
}

/// A reject function: carries (promise, called), called with the reason.
fn reject_function(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if first_call(cx, args.get(1)) {
        settle(cx, args.get(0), State::Rejected, args.get(2));
    }
    Ok(Handle::undefined())
}

/// Calls `f(resolve, reject)` with `this`, the pair resolving `p`; what it throws rejects `p`
/// (unless the pair was called already).
fn run_resolver(cx: &mut Cx, p: &Handle, f: &Handle, this: &Handle) -> Result<(), Throw> {
    let (res, rej) = resolving_functions(cx, p);
    if let Err(t) = cx.call(f, this, &[res, rej.clone()]) {
        let e = cx.catch(t);
        cx.call(&rej, &Handle::undefined(), &[e])?;
    }
    Ok(())
}

/// NewPromiseCapability(C) (27.2.1.5): `new C(executor)`, where the executor keeps the
/// functions it is given, which must then be functions. The realm's `Promise` makes its promise
/// here (nothing of that construction can be observed).
fn new_capability(cx: &mut Cx, c: &Handle) -> Result<Capability, Throw> {
    if cx.is_native(c, promise) {
        return Ok(Capability::Own(new_promise(cx)));
    }
    if !cx.is_constructor(c) {
        let what = cx.describe(c);
        return Err(cx.type_error(&format!("{what} is not a constructor")));
    }
    let slots = cx.object_without_prototype();
    let executor = cx.function_with("", capability_executor, 2, &[slots.clone()]);
    let promise = cx.construct(c, &[executor], c)?;
    let resolve = cx.own_data(&slots, "resolve").unwrap_or_else(Handle::undefined);
    let reject = cx.own_data(&slots, "reject").unwrap_or_else(Handle::undefined);
    if !resolve.is_callable() || !reject.is_callable() {
        return Err(cx.type_error("Promise resolve or reject function is not callable"));
    }
    Ok(Capability::Record { promise, resolve, reject })
}

/// GetCapabilitiesExecutor's function: carries the record's slots, called with the functions;
/// a second call after functions were given is a TypeError.
fn capability_executor(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let slots = args.get(0);
    let given = |cx: &mut Cx, name: &str| cx.own_data(slots, name).is_some_and(|v| !v.is_undefined());
    if given(cx, "resolve") || given(cx, "reject") {
        return Err(cx.type_error("Promise executor has already been invoked with non-undefined arguments"));
    }
    cx.define_hidden(slots, "resolve", args.get(1));
    cx.define_hidden(slots, "reject", args.get(2));
    Ok(Handle::undefined())
}

/// SpeciesConstructor(p, %Promise%).
fn species_of(cx: &mut Cx, p: &Handle) -> Result<Handle, Throw> {
    match crate::species_constructor(cx, p)? {
        Some(c) => Ok(c),
        None => Ok(cx.class_constructor(&PROMISE)),
    }
}

// ---------------------------------------------------------------------------------------------
// The jobs

/// (handler, value, rejected, promise, resolve, reject): a `then` reaction (NewPromiseReactionJob):
/// the handler's result resolves the capability, what it throws rejects it; what the
/// capability's own functions throw is the job's.
fn then_job(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (handler, value) = (args.get(0), args.get(1));
    let cap = Capability::from_parts(args.get(3), args.get(4), args.get(5));
    let outcome = if handler.is_callable() {
        match cx.call(handler, &Handle::undefined(), &[value.clone()]) {
            Ok(v) => Ok(v),
            Err(t) => Err(cx.catch(t)),
        }
    } else if args.get(2).to_boolean() {
        Err(value.clone())
    } else {
        Ok(value.clone())
    };
    match outcome {
        Ok(v) => cap.resolve(cx, &v)?,
        Err(e) => cap.reject(cx, &e)?,
    }
    Ok(Handle::undefined())
}

/// (promise, thenable, then): the thenable's `then` is called with the pair resolving the promise.
fn thenable_job(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    run_resolver(cx, args.get(0), args.get(2), args.get(1))?;
    Ok(Handle::undefined())
}

/// (generator, promise, value, rejected): an async function continues after its `await`.
fn await_job(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let mode = if args.get(3).to_boolean() { ResumeMode::Throw } else { ResumeMode::Next };
    async_step(cx, args.get(0), args.get(1), mode, args.get(2));
    Ok(Handle::undefined())
}

// ---------------------------------------------------------------------------------------------
// Async functions

/// The realm's `async_start`: the call of an async function whose frame is the generator
/// `args[0]`. Runs it to its first `await` and returns the call's promise.
pub fn async_start(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let promise = new_promise(cx);
    async_step(cx, args.get(0), &promise, ResumeMode::Next, &Handle::undefined());
    Ok(promise)
}

/// Runs the async function to its next `await` or its end. An `await` whose PromiseResolve
/// throws (a promise whose `constructor` getter does) throws where it is.
fn async_step(cx: &mut Cx, generator: &Handle, promise: &Handle, mode: ResumeMode, v: &Handle) {
    let (mut mode, mut v) = (mode, v.clone());
    loop {
        match cx.resume_generator(generator, mode, &v) {
            None => return,
            Some(Err(t)) => {
                let e = cx.catch(t);
                return settle(cx, promise, State::Rejected, &e);
            }
            Some(Ok((value, GenStep::Done))) => return resolve(cx, promise, &value),
            Some(Ok((awaited, _))) => match promise_resolve(cx, &awaited) {
                Ok(p) => return react(cx, &p, Reaction::Await { generator: generator.clone(), promise: promise.clone() }),
                Err(t) => {
                    (mode, v) = (ResumeMode::Throw, cx.catch(t));
                }
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The constructor and the methods

/// `new Promise(executor)`.
pub fn promise(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Promise constructor cannot be invoked without 'new'"));
    }
    let executor = args.get(0);
    if !executor.is_callable() {
        return Err(cx.type_error(&format!("Promise resolver {} is not a function", executor.describe())));
    }
    let p = new_promise(cx);
    run_resolver(cx, &p, executor, &Handle::undefined())?;
    Ok(p)
}

fn this_promise<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if is_promise(cx, this) {
        Ok(this)
    } else {
        Err(cx.type_error(&format!("Method Promise.prototype.{method} called on incompatible receiver {}", this.describe())))
    }
}

/// `then(onFulfilled, onRejected)`: a promise of the receiver's species for what the handler
/// that runs returns.
pub fn then(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let p = this_promise(cx, this, "then")?;
    let c = species_of(cx, p)?;
    let result = new_capability(cx, &c)?;
    let out = result.promise().clone();
    react(cx, p, Reaction::Then { on_fulfilled: args.get(0).clone(), on_rejected: args.get(1).clone(), result });
    Ok(out)
}

/// `catch(onRejected)`: `this.then(undefined, onRejected)`, through the receiver's own `then`.
pub fn catch(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let then = cx.get(this, "then")?;
    cx.call(&then, this, &[Handle::undefined(), args.get(0).clone()])
}

/// `finally(f)`: `f` runs either way; the result settles as the receiver did, unless `f` throws
/// or returns a promise that rejects. What `f` returns is made a promise of the receiver's
/// species (27.2.5.3).
pub fn finally(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(cx.type_error(&format!("Method Promise.prototype.finally called on incompatible receiver {}", this.describe())));
    }
    let c = species_of(cx, this)?;
    let f = args.get(0);
    let (on_fulfilled, on_rejected) = if f.is_callable() {
        (cx.function_with("", then_finally, 1, &[f.clone(), c.clone()]), cx.function_with("", catch_finally, 1, &[f.clone(), c]))
    } else {
        (f.clone(), f.clone())
    };
    let then = cx.get(this, "then")?;
    cx.call(&then, this, &[on_fulfilled, on_rejected])
}

/// Carries (f, C), called with the value: `f()`, then the value again.
fn then_finally(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    finally_step(cx, args.get(0), args.get(1), args.get(2), give)
}

/// Carries (f, C), called with the reason: `f()`, then the reason thrown again.
fn catch_finally(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    finally_step(cx, args.get(0), args.get(1), args.get(2), raise)
}

fn finally_step(cx: &mut Cx, f: &Handle, c: &Handle, v: &Handle, after: NativeFn) -> Result<Handle, Throw> {
    let r = cx.call(f, &Handle::undefined(), &[])?;
    let p = promise_resolve_with(cx, c, &r)?;
    let again = cx.function_with("", after, 0, &[v.clone()]);
    let then = cx.get(&p, "then")?;
    cx.call(&then, &p, &[again])
}

/// Carries (value): returns it.
fn give(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(args.get(0).clone())
}

/// Carries (reason): throws it.
fn raise(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Err(cx.throw(args.get(0).clone()))
}

/// `this` of a static that makes a promise of it: an object.
fn this_constructor<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if this.is_object() {
        return Ok(this);
    }
    Err(cx.type_error(&format!("{method} called on non-object")))
}

/// `Promise.resolve(x)`: PromiseResolve(this, x).
pub fn static_resolve(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let c = this_constructor(cx, this, "PromiseResolve")?;
    promise_resolve_with(cx, c, args.get(0))
}

/// `Promise.reject(reason)`: a promise of `this` rejected with it.
pub fn static_reject(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cap = new_capability(cx, this)?;
    cap.reject(cx, args.get(0))?;
    Ok(cap.promise().clone())
}

/// `Promise.try(f, ...args)`: `f(...args)` is called first; what it returns is
/// PromiseResolve(this, it) (a promise of `this` comes back as it is), what it throws rejects a
/// promise of `this` (27.2.4.8, as test262 has it since 2026; node 24 still wraps a promise).
pub fn static_try(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let c = this_constructor(cx, this, "Promise.try")?;
    let rest = if args.len() > 1 { &args.as_slice()[1..] } else { &[] };
    match cx.call(args.get(0), &Handle::undefined(), rest) {
        Ok(v) => promise_resolve_with(cx, c, &v),
        Err(t) => {
            let e = cx.catch(t);
            let cap = new_capability(cx, c)?;
            cap.reject(cx, &e)?;
            Ok(cap.promise().clone())
        }
    }
}

/// `Promise.withResolvers()`: `{ promise, resolve, reject }` of a capability of `this`.
pub fn with_resolvers(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let cap = new_capability(cx, this)?.with_functions(cx);
    let [promise, resolve, reject] = cap.into_parts();
    let o = cx.object();
    for (name, v) in [("promise", promise), ("resolve", resolve), ("reject", reject)] {
        let key = cx.string(name)?;
        cx.create_data_property(&o, &key, &v)?;
    }
    Ok(o)
}

// ---------------------------------------------------------------------------------------------
// The combinators

#[derive(Clone, Copy, PartialEq, Eq)]
enum Combine {
    All,
    AllSettled,
    Race,
    Any,
}

/// `Promise.all(iterable)`: fulfilled with the array of the elements' values, in order, when all
/// are; rejected with the first reason.
pub fn all(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    combine(cx, this, args.get(0), Combine::All)
}

/// `Promise.allSettled(iterable)`: fulfilled with `{status, value | reason}` for each element.
pub fn all_settled(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    combine(cx, this, args.get(0), Combine::AllSettled)
}

/// `Promise.race(iterable)`: settles as the first element that settles.
pub fn race(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    combine(cx, this, args.get(0), Combine::Race)
}

/// `Promise.any(iterable)`: fulfilled with the first value; rejected, when every element is,
/// with an AggregateError of their reasons.
pub fn any(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    combine(cx, this, args.get(0), Combine::Any)
}

/// A combinator of `C` (`this`): a capability of `C`, then GetPromiseResolve(C) and the
/// iterator; whatever throws after the capability rejects it (IfAbruptRejectPromise), the
/// iterator closed first when it was not what threw (`Cx::iterate`).
fn combine(cx: &mut Cx, c: &Handle, iterable: &Handle, kind: Combine) -> Result<Handle, Throw> {
    let cap = new_capability(cx, c)?.with_functions(cx);
    if let Err(t) = combine_into(cx, c, &cap, iterable, kind) {
        let e = cx.catch(t);
        cap.reject(cx, &e)?;
    }
    Ok(cap.promise().clone())
}

/// What the element functions of one combinator share, as hidden properties of an object
/// without a prototype: the values (or reasons) by index, how many are still awaited (the walk
/// itself counted as one until it is over), and the capability's functions.
fn combine_into(cx: &mut Cx, c: &Handle, cap: &Capability, iterable: &Handle, kind: Combine) -> Result<(), Throw> {
    let promise_resolve = cx.get(c, "resolve")?;
    if !promise_resolve.is_callable() {
        return Err(cx.type_error("Promise resolve or reject function is not callable"));
    }
    let method = cx.get_key(iterable, &Handle::well_known(WellKnown::Iterator))?;
    if !method.is_callable() {
        return Err(cx.type_error(&format!("{} is not iterable (cannot read property Symbol(Symbol.iterator))", iterable.describe())));
    }
    let Capability::Record { resolve, reject, .. } = cap else { unreachable!("with_functions") };
    let shared = cx.object_without_prototype();
    let values = cx.array(Vec::new());
    cx.define_hidden(&shared, "values", &values);
    cx.define_hidden(&shared, "remaining", &Handle::integer(1));
    cx.define_hidden(&shared, "resolve", resolve);
    cx.define_hidden(&shared, "reject", reject);
    let mut index = 0;
    cx.iterate(iterable, method, |cx, v| {
        if kind != Combine::Race {
            cx.push(&values, &[Handle::undefined()])?;
        }
        let next = cx.call(&promise_resolve, c, &[v])?;
        let (on_fulfilled, on_rejected) = if kind == Combine::Race {
            (resolve.clone(), reject.clone())
        } else {
            let called = cx.object_without_prototype();
            let element = |cx: &mut Cx, f: NativeFn| cx.function_with("", f, 1, &[shared.clone(), Handle::integer(index), called.clone()]);
            let pair = match kind {
                Combine::All => (element(cx, all_value), reject.clone()),
                Combine::AllSettled => (element(cx, settled_value), element(cx, settled_reason)),
                _ => (resolve.clone(), element(cx, any_reason)),
            };
            add_remaining(cx, &shared, 1);
            pair
        };
        let then = cx.get(&next, "then")?;
        cx.call(&then, &next, &[on_fulfilled, on_rejected])?;
        index += 1;
        Ok(true)
    })?;
    if kind != Combine::Race && add_remaining(cx, &shared, -1) == 0 {
        finish(cx, &shared, kind)?;
    }
    Ok(())
}

/// Adds `d` to the count of elements still awaited; the new count.
fn add_remaining(cx: &mut Cx, shared: &Handle, d: i64) -> i64 {
    let n = cx.own_data(shared, "remaining").and_then(|v| v.as_f64()).unwrap_or(0.0) as i64 + d;
    cx.define_hidden(shared, "remaining", &Handle::integer(n));
    n
}

/// Every element has answered: the capability is resolved with an array of the values, or
/// (`any`) rejected with an AggregateError of the reasons.
fn finish(cx: &mut Cx, shared: &Handle, kind: Combine) -> Result<(), Throw> {
    let values = cx.own_data(shared, "values").unwrap_or_else(Handle::undefined);
    let n = cx.length_of_array_like(&values)?;
    let mut list = Vec::with_capacity(n as usize);
    for i in 0..n {
        list.push(cx.get_index(&values, i)?);
    }
    let list = cx.array(list);
    let undefined = Handle::undefined();
    if kind != Combine::Any {
        let resolve = cx.own_data(shared, "resolve").unwrap_or_else(Handle::undefined);
        return cx.call(&resolve, &undefined, &[list]).map(drop);
    }
    let e = cx.new_instance(&crate::error::AGGREGATE_ERROR);
    let message = cx.string("All promises were rejected")?;
    cx.define_hidden(&e, Name::MESSAGE, &message);
    cx.define_hidden(&e, "errors", &list);
    let reject = cx.own_data(shared, "reject").unwrap_or_else(Handle::undefined);
    cx.call(&reject, &undefined, &[e]).map(drop)
}

/// An element function's work: carries (shared, index, called), called with the value or the
/// reason; `entry` is what it records at its index. Only the first call of the functions that
/// share `called` counts (one element's pair, for `allSettled`).
fn element(cx: &mut Cx, args: Args, kind: Combine, entry: Handle) -> Result<Handle, Throw> {
    if first_call(cx, args.get(2)) {
        let shared = args.get(0);
        let values = cx.own_data(shared, "values").unwrap_or_else(Handle::undefined);
        let index = args.get(1).as_f64().unwrap_or(0.0) as u64;
        cx.set_index(&values, index, &entry)?;
        if add_remaining(cx, shared, -1) == 0 {
            finish(cx, shared, kind)?;
        }
    }
    Ok(Handle::undefined())
}

fn all_value(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(3).clone();
    element(cx, args, Combine::All, v)
}

fn any_reason(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let v = args.get(3).clone();
    element(cx, args, Combine::Any, v)
}

/// `{ status, value }` or `{ status, reason }`, made as an object literal makes it.
fn settled_entry(cx: &mut Cx, status: &str, name: &str, v: &Handle) -> Result<Handle, Throw> {
    let entry = cx.object();
    let (k, s) = (cx.string("status")?, cx.string(status)?);
    cx.create_data_property(&entry, &k, &s)?;
    let k = cx.string(name)?;
    cx.create_data_property(&entry, &k, v)?;
    Ok(entry)
}

fn settled_value(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let entry = settled_entry(cx, "fulfilled", "value", args.get(3))?;
    element(cx, args, Combine::AllSettled, entry)
}

fn settled_reason(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let entry = settled_entry(cx, "rejected", "reason", args.get(3))?;
    element(cx, args, Combine::AllSettled, entry)
}
