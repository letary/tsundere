//! The iterator helpers, `Iterator.prototype`'s methods: the lazy ones (`map`, `filter`, `take`,
//! `drop`, `flatMap`), which return an object of %IteratorHelperPrototype%, and the eager ones
//! (`reduce`, `toArray`, `forEach`, `some`, `every`, `find`), which run the iterator there and then.
//!
//! Each works on its `this` as an iterator record (GetIteratorDirect: the object and the `next`
//! read from it once), stepped with `Cx::step_iterator` and closed with `Cx::close_iterator`
//! (a normal completion: what `return` throws comes out) or `Cx::close_iterator_on_throw` (the
//! exception on its way out stays the one raised). A method closes its `this` when an argument
//! is refused (a mapper that cannot be called, a negative limit), before it reads `next`.
//!
//! A helper is the spec's generator made of an abstract closure, written as a state machine:
//! native data (`Helper`) with its phase (GeneratorState: not started, suspended at a yield,
//! running, completed), the underlying record and what the operation keeps (the callback, the
//! count left, `flatMap`'s inner iterator). `next` runs the closure from where it stopped to its
//! next yield; `return` is the return completion arriving at that yield, which closes the
//! underlying iterator (`flatMap`'s inner one first). While a step runs the phase is `Running`,
//! so a callback that reaches the helper again gets JS's "Generator is already running". Once
//! completed, a helper lets go of everything it held.

use crate::iterator::{ITERATOR, flattenable};
use crate::callback;
use crate::collection::incompatible;
use tsundere_core::native::{Args, Cx, Handle, Intrinsic, Table, Throw, Trace};

pub const HELPER_PROTOTYPE: Table = Table {
    methods: &[("next", helper_next, 0), ("return", helper_return, 0)],
    strings: &[("@@toStringTag", "Iterator Helper")],
    ..Table::EMPTY
};

/// An iterator record: the iterator and the `next` method read from it once.
pub(crate) struct Record {
    pub iterator: Handle,
    pub next: Handle,
}

/// GeneratorState of a helper.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// suspended-start: `return` closes the underlying iterator without running anything.
    Start,
    /// suspended-yield: the closure stopped at a yield.
    Yielded,
    /// executing: `next` and `return` throw.
    Running,
    /// completed: both answer `{ value: undefined, done: true }`.
    Done,
}

/// What each lazy helper keeps besides the underlying iterator.
enum Op {
    Map(Handle),
    Filter(Handle),
    /// The values still to give (`+inf` for no limit).
    Take(f64),
    /// The values still to skip.
    Drop(f64),
    /// The mapper and the inner iterator being flattened, while there is one.
    FlatMap(Handle, Option<Record>),
}

/// A helper's native data: its phase, its counter (the index the callbacks get) and, until it
/// completes, the underlying iterator and its operation.
struct Helper {
    phase: Phase,
    counter: u64,
    state: Option<(Record, Op)>,
}

impl Trace for Helper {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        let Some((under, op)) = &self.state else { return };
        visit(&under.iterator);
        visit(&under.next);
        match op {
            Op::Map(f) | Op::Filter(f) => visit(f),
            Op::FlatMap(f, inner) => {
                visit(f);
                if let Some(inner) = inner {
                    visit(&inner.iterator);
                    visit(&inner.next);
                }
            }
            Op::Take(_) | Op::Drop(_) => {}
        }
    }
}

/// `this` of an `Iterator.prototype` method: a TypeError unless it is an object (V8's message).
fn this_object<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if this.is_object() {
        return Ok(this);
    }
    Err(cx.type_error(&format!("Iterator.prototype.{method} called on non-object")))
}

/// The callback argument of a helper, or the TypeError raised after closing `o` (the spec's
/// IteratorClose of a record whose `next` is not read yet).
fn callback_or_close<'a>(cx: &mut Cx, o: &Handle, f: &'a Handle) -> Result<&'a Handle, Throw> {
    match callback(cx, f) {
        Ok(f) => Ok(f),
        Err(t) => Err(cx.close_iterator_on_throw(o, t)),
    }
}

/// The limit of `take` and `drop`: ToNumber, then a RangeError for NaN, a finite one past
/// 2^53 - 1 or a negative one; any of these closes `o` first. An integer or `+inf`.
fn limit(cx: &mut Cx, o: &Handle, v: &Handle) -> Result<f64, Throw> {
    let n = match cx.to_number(v) {
        Ok(n) => n,
        Err(t) => return Err(cx.close_iterator_on_throw(o, t)),
    };
    let int = tsundere_core::number::to_integer_or_infinity(n);
    if n.is_nan() || (n.is_finite() && n > 9007199254740991.0) || int < 0.0 {
        // A number converts without running anything.
        let text = cx.to_rust_string(&Handle::number(n)).unwrap_or_default();
        let e = cx.range_error(&format!("{text} must be positive"));
        return Err(cx.close_iterator_on_throw(o, e));
    }
    Ok(int)
}

/// A new helper over `o` (GetIteratorDirect: its `next` read now) doing `op`.
fn helper(cx: &mut Cx, o: &Handle, op: Op) -> Result<Handle, Throw> {
    let next = cx.get(o, "next")?;
    let under = Record { iterator: o.clone(), next };
    Ok(cx.new_object_with(Intrinsic::IteratorHelperPrototype, Helper { phase: Phase::Start, counter: 0, state: Some((under, op)) }))
}

/// `map(mapper)`: a helper giving `mapper(value, index)` for each value.
pub fn map(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "map")?;
    let f = callback_or_close(cx, o, args.get(0))?;
    helper(cx, o, Op::Map(f.clone()))
}

/// `filter(predicate)`: a helper giving the values for which `predicate(value, index)` is truthy.
pub fn filter(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "filter")?;
    let f = callback_or_close(cx, o, args.get(0))?;
    helper(cx, o, Op::Filter(f.clone()))
}

/// `take(limit)`: a helper giving at most `limit` values, then closing the iterator.
pub fn take(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "take")?;
    let n = limit(cx, o, args.get(0))?;
    helper(cx, o, Op::Take(n))
}

/// `drop(limit)`: a helper skipping `limit` values, then giving the rest.
pub fn drop(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "drop")?;
    let n = limit(cx, o, args.get(0))?;
    helper(cx, o, Op::Drop(n))
}

/// `flatMap(mapper)`: a helper giving the values of each iterator (or iterable object: strings
/// are not flattened) `mapper(value, index)` returns.
pub fn flat_map(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "flatMap")?;
    let f = callback_or_close(cx, o, args.get(0))?;
    helper(cx, o, Op::FlatMap(f.clone(), None))
}

/// The underlying record and a copy of what the operation needs for a step, taken out of the
/// data (the borrow cannot last across a call).
enum Step {
    Call(Handle, bool),
    Take(f64),
    Drop(f64),
    FlatMap(Handle, Option<(Handle, Handle)>),
}

fn snapshot(h: &mut Helper) -> Option<(Handle, Handle, Step)> {
    let (under, op) = h.state.as_ref()?;
    let step = match op {
        Op::Map(f) => Step::Call(f.clone(), false),
        Op::Filter(f) => Step::Call(f.clone(), true),
        Op::Take(n) => Step::Take(*n),
        Op::Drop(n) => Step::Drop(*n),
        Op::FlatMap(f, inner) => Step::FlatMap(f.clone(), inner.as_ref().map(|r| (r.iterator.clone(), r.next.clone()))),
    };
    Some((under.iterator.clone(), under.next.clone(), step))
}

/// The helper's counter, moved on by one: the index the callback gets this time.
fn count(cx: &mut Cx, this: &Handle) -> Handle {
    let k = cx.with_data(this, |h: &mut Helper| {
        h.counter += 1;
        h.counter - 1
    });
    Handle::integer(k.unwrap_or(0) as i64)
}

/// IteratorStep without IteratorValue (what `drop` skips with): whether the iterator is done.
fn step_done(cx: &mut Cx, it: &Handle, next: &Handle) -> Result<bool, Throw> {
    let r = cx.call(next, it, &[])?;
    if !r.is_object() {
        return Err(cx.type_error(&format!("Iterator result {} is not an object", r.describe())));
    }
    Ok(cx.get(&r, "done")?.to_boolean())
}

/// The closure of the helper `this` run from where it stopped to its next yield: the value it
/// yields, `None` when it returns.
fn run(cx: &mut Cx, this: &Handle) -> Result<Option<Handle>, Throw> {
    let undefined = Handle::undefined();
    let Some(Some((it, next, step))) = cx.with_data(this, snapshot) else { return Ok(None) };
    match step {
        Step::Call(f, filter) => loop {
            let Some(v) = cx.step_iterator(&it, &next)? else { return Ok(None) };
            let k = count(cx, this);
            if !filter {
                return match cx.call(&f, &undefined, &[v, k]) {
                    Ok(mapped) => Ok(Some(mapped)),
                    Err(t) => Err(cx.close_iterator_on_throw(&it, t)),
                };
            }
            match cx.call(&f, &undefined, &[v.clone(), k]) {
                Ok(keep) if keep.to_boolean() => return Ok(Some(v)),
                Ok(_) => {}
                Err(t) => return Err(cx.close_iterator_on_throw(&it, t)),
            }
        },
        Step::Take(n) => {
            if n == 0.0 {
                cx.close_iterator(&it)?;
                return Ok(None);
            }
            set_limit(cx, this, n - 1.0);
            cx.step_iterator(&it, &next)
        }
        Step::Drop(mut n) => {
            while n > 0.0 {
                n -= 1.0;
                set_limit(cx, this, n);
                if step_done(cx, &it, &next)? {
                    return Ok(None);
                }
            }
            cx.step_iterator(&it, &next)
        }
        Step::FlatMap(f, mut inner) => loop {
            if let Some((inner_it, inner_next)) = &inner {
                match cx.step_iterator(inner_it, inner_next) {
                    Ok(Some(v)) => return Ok(Some(v)),
                    Ok(None) => {
                        let old = cx.with_data(this, |h: &mut Helper| match &mut h.state {
                            Some((_, Op::FlatMap(_, inner))) => inner.take(),
                            _ => None,
                        });
                        core::mem::drop(old);
                        count(cx, this);
                    }
                    Err(t) => return Err(cx.close_iterator_on_throw(&it, t)),
                }
            }
            let Some(v) = cx.step_iterator(&it, &next)? else { return Ok(None) };
            let k = cx.with_data(this, |h: &mut Helper| h.counter).unwrap_or(0);
            let mapped = match cx.call(&f, &undefined, &[v, Handle::integer(k as i64)]) {
                Ok(m) => m,
                Err(t) => return Err(cx.close_iterator_on_throw(&it, t)),
            };
            let record = match flattenable(cx, &mapped, false, "Iterator.prototype.flatMap") {
                Ok(r) => r,
                Err(t) => return Err(cx.close_iterator_on_throw(&it, t)),
            };
            inner = Some((record.iterator.clone(), record.next.clone()));
            cx.with_data(this, |h: &mut Helper| {
                if let Some((_, Op::FlatMap(_, slot))) = &mut h.state {
                    *slot = Some(record);
                }
            });
        },
    }
}

/// Stores what `take` or `drop` has left.
fn set_limit(cx: &mut Cx, this: &Handle, n: f64) {
    cx.with_data(this, |h: &mut Helper| match &mut h.state {
        Some((_, Op::Take(left) | Op::Drop(left))) => *left = n,
        _ => {}
    });
}

/// The helper completed: everything it held is let go of (after the borrow).
fn finish(cx: &mut Cx, this: &Handle) {
    let held = cx.with_data(this, |h: &mut Helper| {
        h.phase = Phase::Done;
        h.state.take()
    });
    core::mem::drop(held);
}

/// The phase of the helper `this`, or the TypeError of `method` called on something else.
fn phase(cx: &mut Cx, this: &Handle, method: &str) -> Result<Phase, Throw> {
    match cx.with_data(this, |h: &mut Helper| h.phase) {
        Some(Phase::Running) => Err(cx.type_error("Generator is already running")),
        Some(p) => Ok(p),
        None => Err(incompatible(cx, method, this)),
    }
}

fn set_phase(cx: &mut Cx, this: &Handle, p: Phase) {
    cx.with_data(this, |h: &mut Helper| h.phase = p);
}

/// `%IteratorHelperPrototype%.next()`: GeneratorResume of the helper.
pub fn helper_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if phase(cx, this, "Iterator Helper.prototype.next")? == Phase::Done {
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    set_phase(cx, this, Phase::Running);
    match run(cx, this) {
        Ok(Some(v)) => {
            set_phase(cx, this, Phase::Yielded);
            Ok(cx.iter_result(v, false))
        }
        Ok(None) => {
            finish(cx, this);
            Ok(cx.iter_result(Handle::undefined(), true))
        }
        Err(t) => {
            finish(cx, this);
            Err(t)
        }
    }
}

/// `%IteratorHelperPrototype%.return()`: a helper not started is completed and its iterator
/// closed; one suspended at a yield gets the return completion there, which closes `flatMap`'s
/// inner iterator, then the underlying one (an inner `return` that throws closes the underlying
/// iterator quietly and is what comes out).
pub fn helper_return(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    match phase(cx, this, "Iterator Helper.prototype.return")? {
        Phase::Done | Phase::Running => {}
        Phase::Start => {
            // Completed first: a `return` that reaches the helper again finds it done.
            let held = cx.with_data(this, |h: &mut Helper| {
                h.phase = Phase::Done;
                h.state.take()
            });
            if let Some(Some((under, _))) = held {
                cx.close_iterator(&under.iterator)?;
            }
        }
        Phase::Yielded => {
            let Some(Some((it, _, step))) = cx.with_data(this, snapshot) else { return Ok(cx.iter_result(Handle::undefined(), true)) };
            set_phase(cx, this, Phase::Running);
            let closed = match step {
                Step::FlatMap(_, Some((inner, _))) => match cx.close_iterator(&inner) {
                    Ok(()) => cx.close_iterator(&it),
                    Err(t) => Err(cx.close_iterator_on_throw(&it, t)),
                },
                _ => cx.close_iterator(&it),
            };
            finish(cx, this);
            closed?;
        }
    }
    Ok(cx.iter_result(Handle::undefined(), true))
}

// ---------------------------------------------------------------------------------------------
// The eager methods

/// `this` as an iterator record, with `f` checked callable first (closing `this` if not).
fn eager<'a>(cx: &mut Cx, this: &'a Handle, method: &str, f: &'a Handle) -> Result<(&'a Handle, &'a Handle, Handle), Throw> {
    let o = this_object(cx, this, method)?;
    let f = callback_or_close(cx, o, f)?;
    let next = cx.get(o, "next")?;
    Ok((o, f, next))
}

/// `reduce(reducer, initialValue)`: the accumulator through `reducer(acc, value, index)`, the
/// first value as the start without `initialValue` (a TypeError when there is none).
pub fn reduce(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (o, f, next) = eager(cx, this, "reduce", args.get(0))?;
    let (mut acc, mut k) = if args.len() < 2 {
        match cx.step_iterator(o, &next)? {
            Some(v) => (v, 1),
            None => return Err(cx.type_error("Reduce of a done iterator with no initial value")),
        }
    } else {
        (args.get(1).clone(), 0)
    };
    loop {
        let Some(v) = cx.step_iterator(o, &next)? else { return Ok(acc) };
        let call_args = [acc, v, Handle::integer(k)];
        acc = match cx.call(f, &Handle::undefined(), &call_args) {
            Ok(r) => r,
            Err(t) => return Err(cx.close_iterator_on_throw(o, t)),
        };
        k += 1;
    }
}

/// `toArray()`: an array of the values.
pub fn to_array(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = this_object(cx, this, "toArray")?;
    let next = cx.get(o, "next")?;
    let mut items = Vec::new();
    while let Some(v) = cx.step_iterator(o, &next)? {
        items.push(v);
    }
    Ok(cx.array(items))
}

/// What `forEach`, `some`, `every` and `find` do with a value the callback answered for.
#[derive(Clone, Copy)]
enum Until {
    Never,
    Truthy,
    Falsy,
}

/// The loop of the four: `fn(value, index)` for each value until `until` stops it, which closes
/// the iterator: the value it stopped at, or `None` once the iterator is done.
fn walk(cx: &mut Cx, this: &Handle, method: &str, f: &Handle, until: Until) -> Result<Option<Handle>, Throw> {
    let (o, f, next) = eager(cx, this, method, f)?;
    let mut k = 0;
    loop {
        let Some(v) = cx.step_iterator(o, &next)? else { return Ok(None) };
        let r = match cx.call(f, &Handle::undefined(), &[v.clone(), Handle::integer(k)]) {
            Ok(r) => r,
            Err(t) => return Err(cx.close_iterator_on_throw(o, t)),
        };
        let stop = match until {
            Until::Never => false,
            Until::Truthy => r.to_boolean(),
            Until::Falsy => !r.to_boolean(),
        };
        if stop {
            cx.close_iterator(o)?;
            return Ok(Some(v));
        }
        k += 1;
    }
}

/// `forEach(fn)`: `fn(value, index)` for each value.
pub fn for_each(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    walk(cx, this, "forEach", args.get(0), Until::Never)?;
    Ok(Handle::undefined())
}

/// `some(predicate)`: whether `predicate(value, index)` is truthy for a value.
pub fn some(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(walk(cx, this, "some", args.get(0), Until::Truthy)?.is_some()))
}

/// `every(predicate)`: whether `predicate(value, index)` is truthy for every value.
pub fn every(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(walk(cx, this, "every", args.get(0), Until::Falsy)?.is_none()))
}

/// `find(predicate)`: the first value for which `predicate(value, index)` is truthy.
pub fn find(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(walk(cx, this, "find", args.get(0), Until::Truthy)?.unwrap_or_else(Handle::undefined))
}

/// The class's prototype is what `from` tests for (OrdinaryHasInstance(%Iterator%, it)).
pub(crate) fn inherits_iterator(cx: &mut Cx, it: &Handle) -> bool {
    let proto = cx.class_prototype(&ITERATOR);
    let mut p = cx.prototype_of(it);
    while let Some(q) = p {
        if q.strict_equals(&proto) {
            return true;
        }
        p = cx.prototype_of(&q);
    }
    false
}
