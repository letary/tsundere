//! Generators: a function whose frame outlives its calls.
//!
//! A call of a generator function (`func::GENERATOR`) enters its frame as any call does and runs
//! its parameters' prologue; then `GenStart`, its next instruction, makes the generator object,
//! moves the frame's registers into it and returns the object to the caller. Nothing of the body
//! has run. The generator object is a host object (`object::alloc_host`) whose data is a
//! `Generator`: the registers, the instruction to continue at, the closure.
//!
//! `resume` (what `next`, `throw` and `return` of the generator call, through `Cx`) builds the
//! frame again above a pseudo-frame, as a nested run: the registers move back, the frame
//! continues, and it comes back in one of three ways. A `Yield` moves the registers out again and
//! returns its value to the pseudo-frame, as a `Ret` would: the generator is suspended. A `Ret`
//! releases the frame: the generator is done. An exception no handler of the frame takes unwinds
//! it: done as well. Moving a register moves its count with it, so a suspended generator owns
//! what its frame owned and frees it when it is dropped (no `finally` runs then, as in JS).
//!
//! A `yield` is two instructions: `Yield A` (suspend with R[A]) and `Resume B` + AUX, where the
//! generator continues. `Resume` reads how it was resumed (`Vm::gen_mode`, with the value sent in
//! `Vm::gen_value`): `next(v)` puts `v` in R[B] and jumps over the code that follows it;
//! `throw(e)` raises `e` there, inside whatever `try` covers the `yield`; `return(v)` puts `v` in
//! R[B] and falls into that code, which is a `return` of R[B] compiled at this place (the
//! finalizers the `yield` is inside of, then `Ret`). A generator that was never started has no
//! `Resume` to stop at: `throw` and `return` finish it without running it.
//!
//! An async function is the same frame with another start and another reader of its yields:
//! `AsyncStart` makes the generator object as `GenStart` does, hands it to the realm's
//! `async_start` (the builtins' promise code), and the call's result is the promise that
//! returns. `await e` is a `yield` of `e`: the driver resumes the generator with the value the
//! promise it awaited settled with (`next`), or raises its reason there (`throw`), from a job.
//! An async generator's frame is such a generator object too (`AsyncStart` with C = 1), which
//! the realm's `async_generator_start` wraps in the object the program sees: the builtins keep
//! its queue of requests and drive the frame.
//!
//! Each `Yield` says what it stops for (C, a `GenStep`): a `yield` (the value is the program's),
//! an `await` (the value is to be awaited by the driver), or a step of a sync generator's
//! `yield*` that hands the inner iterator's result object on as it is (`GenStep::Result`: the
//! generator's `next` returns that very object). `resume` reports it with the value.
//!
//! `Resume` raises a thrown value and runs the compiled `return` for a returned one. Where the
//! code itself must decide what to do with either (`yield*`, which hands them to the inner
//! iterator, and an `await` whose rejection is to be ignored), `ResumeRaw A` stores the sent
//! value in R[A] and the mode in R[A + 1] (an int32, `ResumeMode as i32`).
//!
//! The frame finds its generator through the pseudo-frame below it, whose return-address slot
//! is free: `resume` puts the `Generator`'s address there.

use super::throw::throw;
use super::{Ctl, St, branch, reg, set};
use crate::func;
use crate::js::Js;
use crate::object::{Closure, HostData, alloc_host, decref, decref_if_heap, host_data, incref, incref_if_heap};
use crate::opcode::{a, b, c};
use crate::rt::{self, RootKind};
use crate::value::Value;
use crate::vm::Vm;

/// How a suspended generator is continued. The numbers are what `ResumeRaw` stores.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ResumeMode {
    Next = 0,
    Throw = 1,
    Return = 2,
}

/// What a resumed generator stopped at, with the value `resume` returns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum GenStep {
    /// A `yield`: the value yielded.
    Yield = 0,
    /// An `await` (an async function's or an async generator's): the value to await.
    Await = 1,
    /// A step of a sync generator's `yield*`: the inner iterator's result object, which the
    /// generator's `next` returns as it is.
    Result = 2,
    /// The generator returned: the value returned.
    Done = 3,
}

/// The C of a `Yield` whose value is a `yield*` step's (`Delegate`): a result object to hand on
/// (`GenStep::Result`) when R[A + 1] is true, a value (`GenStep::Yield`) otherwise.
pub const YIELD_DELEGATED: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Made, never resumed: `pc` is the instruction after `GenStart`.
    Start,
    /// Stopped at a `yield`: `pc` is its `Resume`.
    Suspended,
    Running,
    Done,
}

/// A generator object's data.
pub(crate) struct Generator {
    /// The frame's registers while it is not running (each owned); empty once done.
    regs: Vec<Value>,
    pc: *const u32,
    /// The generator function (owned).
    closure: Value,
    state: State,
    /// What the last `Yield` stopped for.
    step: GenStep,
}

// The frame's registers and its function, each a count the data holds.
impl crate::native::Trace for Generator {
    fn trace(&self, visit: &mut dyn FnMut(&crate::native::Handle)) {
        unsafe {
            for v in &self.regs {
                visit(crate::native::Handle::borrow(v));
            }
            visit(crate::native::Handle::borrow(&self.closure));
        }
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        unsafe {
            for v in self.regs.drain(..) {
                decref_if_heap(v);
            }
            decref(self.closure);
        }
    }
}

/// Moves the first `live` of the `n` registers at `base` out of the frame and releases the
/// others: the slots are left undefined, which is what a returned frame leaves. The registers
/// from `live` on are temporaries nothing reads again (the compiler says where they start): a
/// frame that returns releases them, and a generator that kept them would keep whatever they
/// last held alive for as long as it is suspended (itself, when it called its own method).
unsafe fn take_registers(base: *mut Value, live: usize, n: usize) -> Vec<Value> {
    unsafe {
        let mut regs = Vec::with_capacity(live);
        for j in 0..live {
            regs.push(core::mem::replace(&mut *base.add(j), Value::UNDEFINED));
        }
        for j in live..n {
            decref_if_heap(core::mem::replace(&mut *base.add(j), Value::UNDEFINED));
        }
        regs
    }
}

/// Leaves the frame at `s.base` to its caller with `v` (owned) as the call's result, as `Ret`
/// does after it released the registers; here they were moved out.
#[inline(always)]
unsafe fn leave(s: &mut St, v: Value) -> Ctl {
    unsafe {
        let base = s.base;
        #[cfg(feature = "profile")]
        crate::profile::on_leave(s.vm, base);
        let fp = base.sub(3);
        let callee = *fp;
        *fp = v;
        decref(callee);
        s.pc = (*base.sub(2)).0 as *const u32;
        let cb = (*base.sub(1)).0 as *mut Value;
        s.base = cb;
        s.k = (*(*cb.sub(3)).ptr::<Closure>()).k;
        #[cfg(feature = "profile")]
        crate::profile::on_resume(cb);
        Ctl::Next
    }
}

/// `GenStart B`: the generator object of this call, returned to the caller; the frame's first B
/// registers go into it, to continue at the next instruction when it is first resumed.
#[inline(always)]
pub(super) unsafe fn op_genstart(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let g = start(s.base, s.pc.add(1), b(i));
        leave(s, g)
    }
}

#[inline(never)]
unsafe fn start(base: *mut Value, pc: *const u32, live: usize) -> Value {
    unsafe {
        let f = *base.sub(3);
        // The generator inherits from the function's `prototype` (made on first use), or from
        // the realm's generator prototype when a program put something else there.
        let proto = func::prototype_of(f);
        let shape = if proto.is_object() {
            rt::root(proto.ptr(), 1, RootKind::Object, true)
        } else {
            rt::root_shape(crate::realm::generator_prototype(), 1)
        };
        let g = alloc_host(shape, frame_data(base, pc, live));
        decref_if_heap(proto);
        g
    }
}

/// The frame at `base` as a generator's data: its live registers moved out, to continue at `pc`.
unsafe fn frame_data(base: *mut Value, pc: *const u32, live: usize) -> HostData {
    unsafe {
        let f = *base.sub(3);
        incref(f);
        let regs = take_registers(base, live, (*f.ptr::<Closure>()).obj.hdr.b as usize);
        Box::new(Generator { regs, pc, closure: f, state: State::Start, step: GenStep::Yield })
    }
}

/// `AsyncStart B C`: the call of an async function (C = 0) or an async generator function
/// (C = 1). Its frame becomes a generator object no program sees, which the realm's driver
/// drives: `async_start`, whose promise is the call's result, or `async_generator_start`, given
/// the prototype of the object the program gets (the function's `prototype`, or the realm's
/// %AsyncGeneratorPrototype% when that is no object), which makes and returns it.
#[inline(always)]
pub(super) unsafe fn op_asyncstart(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let p = check!(s, async_start(s.vm, s.base, s.pc.add(1), b(i), c(i) != 0));
        leave(s, p)
    }
}

#[inline(never)]
unsafe fn async_start(vm: *mut Vm, base: *mut Value, pc: *const u32, live: usize, generator: bool) -> Value {
    unsafe {
        let realm = crate::realm::realm();
        let driver = if generator { realm.async_generator_start } else { realm.async_start };
        let Some(driver) = driver else {
            return (*vm).throw_unsupported("an async function in a realm without promises");
        };
        // Above the frame, whose registers are about to be empty: the driver's `this` and its
        // arguments.
        let top = Js::frame(vm, base).top;
        if top as usize + 3 * size_of::<Value>() > (*vm).stack_end as usize {
            return (*vm).throw_range_error(crate::error::STACK_OVERFLOW);
        }
        let proto = if generator {
            let p = func::prototype_of(*base.sub(3));
            if p.is_object() {
                p
            } else {
                decref_if_heap(p);
                let ap = crate::realm::async_generator_prototype();
                if ap.is_null() {
                    Value::UNDEFINED
                } else {
                    let ap = Value::object(ap as *const crate::object::Header);
                    incref(ap);
                    ap
                }
            }
        } else {
            Value::UNDEFINED
        };
        let g = alloc_host(rt::root_shape(core::ptr::null_mut(), 1), frame_data(base, pc, live));
        set(top, Value::UNDEFINED);
        set(top.add(1), g);
        set(top.add(2), proto);
        let native = (*vm).native;
        let r = super::natives::call_native(vm, driver, top, if generator { 2 } else { 1 });
        (*vm).native = native;
        set(top.add(1), Value::UNDEFINED);
        set(top.add(2), Value::UNDEFINED);
        r
    }
}

/// The generator whose frame is at `base`: its address is in the pseudo-frame below (`resume`).
#[inline(always)]
unsafe fn running(base: *mut Value) -> *mut Generator {
    unsafe {
        let cb = (*base.sub(1)).0 as *mut Value;
        (*cb.sub(2)).0 as *mut Generator
    }
}

/// `Yield A B C`: suspends the generator with R[A]: the first B registers move into it, and the
/// value is returned to the pseudo-frame that resumed it. C is what it stops for (`GenStep`, or
/// `YIELD_DELEGATED`).
#[inline(always)]
pub(super) unsafe fn op_yield(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = reg(s, a(i));
        let v = *r;
        incref_if_heap(v);
        let step = match c(i) as u32 {
            0 => GenStep::Yield,
            1 => GenStep::Await,
            _ if *r.add(1) == Value::TRUE => GenStep::Result,
            _ => GenStep::Yield,
        };
        suspend(s.base, s.pc.add(1), b(i), step);
        leave(s, v)
    }
}

#[inline(never)]
unsafe fn suspend(base: *mut Value, pc: *const u32, live: usize, step: GenStep) {
    unsafe {
        let g = running(base);
        let n = (*(*base.sub(3)).ptr::<Closure>()).obj.hdr.b as usize;
        (*g).regs = take_registers(base, live, n);
        (*g).pc = pc;
        (*g).state = State::Suspended;
        (*g).step = step;
    }
}

/// `Resume A` + AUX: where a generator continues after a `yield` (see the module comment). The
/// AUX jump is taken by `next`; `return` falls through.
#[inline(always)]
pub(super) unsafe fn op_resume(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = core::mem::replace(&mut (*s.vm).gen_value, Value::UNDEFINED);
        match (*s.vm).gen_mode {
            ResumeMode::Next => {
                set(reg(s, a(i)), v);
                branch(s, true)
            }
            ResumeMode::Return => {
                set(reg(s, a(i)), v);
                branch(s, false)
            }
            ResumeMode::Throw => {
                (*s.vm).throw(v);
                throw(s)
            }
        }
    }
}

const _: () = assert!(crate::opcode::len(crate::opcode::Op::Resume) == super::JUMP_WORDS);

/// `ResumeRaw A`: where a generator continues when its code decides what a `throw` or a
/// `return` means there: R[A] = the value sent, R[A + 1] = how it was sent (`ResumeMode as i32`).
#[inline(always)]
pub(super) unsafe fn op_resumeraw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = core::mem::replace(&mut (*s.vm).gen_value, Value::UNDEFINED);
        let r = reg(s, a(i));
        set(r, v);
        set(r.add(1), Value::int((*s.vm).gen_mode as i32));
        super::next(s)
    }
}

/// Whether `v` is a generator object.
pub(crate) unsafe fn is_generator(v: Value) -> bool {
    unsafe { host_data(v).is_some_and(|d| d.is::<Generator>()) }
}

/// Continues the generator `gen` (borrowed; kept alive by the caller) with `v` (borrowed), in a
/// nested run above `js.top`: `Ok((value, step))` (the value owned), what it stopped at, is
/// what `next` / `throw` / `return` answer with; `Err` with the exception pending. `None`: `gen`
/// is no generator.
pub(crate) unsafe fn resume(js: Js, gen_obj: Value, mode: ResumeMode, v: Value) -> Option<Result<(Value, GenStep), ()>> {
    unsafe {
        let vm: *mut Vm = js.vm;
        let g = host_data(gen_obj)?.downcast_mut::<Generator>()? as *mut Generator;
        // A generator that is not suspended at a `yield` runs nothing for `throw` / `return`, and
        // a finished one nothing at all.
        let finished = |g: *mut Generator| {
            for r in (*g).regs.drain(..) {
                decref_if_heap(r);
            }
            (*g).state = State::Done;
        };
        match ((*g).state, mode) {
            (State::Running, _) => {
                (*vm).throw_type_error("Generator is already running");
                return Some(Err(()));
            }
            (State::Done, ResumeMode::Next) => return Some(Ok((Value::UNDEFINED, GenStep::Done))),
            (State::Start | State::Done, ResumeMode::Return) => {
                finished(g);
                incref_if_heap(v);
                return Some(Ok((v, GenStep::Done)));
            }
            (State::Start | State::Done, ResumeMode::Throw) => {
                finished(g);
                incref_if_heap(v);
                (*vm).throw(v);
                return Some(Err(()));
            }
            _ => {}
        }
        let cl = (*g).closure.ptr::<Closure>();
        // The whole frame, of which the generator kept the live part.
        let n = (*cl).obj.hdr.b as usize;
        let top = js.top;
        // The pseudo-frame's three slots, the frame's three, its registers.
        let room = ((*vm).stack_end as usize - top as usize) / size_of::<Value>();
        if rt::stack_exhausted() || room < 6 + n {
            (*vm).throw_range_error(crate::error::STACK_OVERFLOW);
            return Some(Err(()));
        }
        // The pseudo-frame: its callee is written by `run_frame`; its return-address slot holds
        // the generator, for `Yield` to find.
        set(top.add(1), Value::raw_ptr(g));
        let pseudo = top.add(3);
        let fp = pseudo;
        incref((*g).closure);
        set(fp, (*g).closure);
        // The frame returns to the pseudo-frame's `Halt`, which hands back what is in its
        // register 0: this frame's callee slot.
        set(fp.add(1), Value::raw_ptr((*vm).host_code.as_ptr().add(1)));
        set(fp.add(2), Value::raw_ptr(pseudo));
        let base = fp.add(3);
        for (j, r) in (*g).regs.drain(..).enumerate() {
            set(base.add(j), r);
        }
        let old = core::mem::replace(&mut (*vm).gen_value, v);
        incref_if_heap(v);
        decref_if_heap(old);
        (*vm).gen_mode = mode;
        (*g).state = State::Running;
        // A native's record of its call is the VM's: a nested run may overwrite it (`Js::call`).
        let native = (*vm).native;
        // A generator or an async function resumes in its own context, the one before put back
        // after it, unless the host has freed it (`context.rs`, "Calls").
        let (back, to) = ((*vm).current, crate::vm::context_of_k((*cl).k));
        let other = to != back && (*vm).context_live(to);
        if other {
            (*vm).switch(to);
        }
        let r = (*vm).run_frame(top, St { pc: (*g).pc, base, k: (*cl).k, vm });
        if other {
            (*vm).switch(back);
        }
        (*vm).native = native;
        // A value sent to a generator that was at its start is not read by any `Resume`.
        let unread = core::mem::replace(&mut (*vm).gen_value, Value::UNDEFINED);
        decref_if_heap(unread);
        if r == Value::EXCEPTION {
            (*g).state = State::Done;
            return Some(Err(()));
        }
        if (*g).state == State::Suspended {
            return Some(Ok((r, (*g).step)));
        }
        (*g).state = State::Done;
        Some(Ok((r, GenStep::Done)))
    }
}
