//! Calls: of a JS function (a jump to its first instruction, no native recursion), of a native
//! one (`natives.rs`), of a bound function (nested, `func.rs`), the return, `new` and
//! `instanceof`.
//!
//! `new` of a JS function is a call too: `New` makes the object (unless the constructor is a
//! derived class's, whose `this` comes from `super(...)`) and enters the constructor's frame as a
//! call does; the constructor returns to the `NewEnd` after it, which keeps the object unless the
//! constructor returned one of its own. The new target travels in the window's `this`
//! slot to `New`, then in the VM to the constructor's first instruction (`Vm::new_target`).

use super::natives::call_native;
use super::spread::{REST, pack_rest};
use super::throw::throw;
use super::{Ctl, St, next, reg, set};
use crate::error::{self, STACK_OVERFLOW, describe};
use crate::func::{self, DERIVED, FORWARD, NEW_TARGET};
use crate::object::{Closure, Header, JIT_THROW, KIND_BOUND, KIND_CLOSURE, KIND_NATIVE, Native, decref, decref_if_heap, incref_if_heap};
use crate::opcode::{a, b, c};
use crate::value::Value;
use crate::vm::Vm;

// ---------------------------------------------------------------------------------------------
// Calls

/// `Call A B`: callee in R[A], `this` in R[A+3], B arguments from R[A+4]; the result replaces
/// the callee. `Call` passes `undefined` as `this`; `CallM` keeps what the compiler put there.
#[inline(always)]
pub(super) unsafe fn op_call(s: &mut St, i: u32) -> Ctl {
    unsafe {
        set(reg(s, a(i) + 3), Value::UNDEFINED);
        op_callm(s, i)
    }
}

#[inline(always)]
pub(super) unsafe fn op_callm(s: &mut St, i: u32) -> Ctl {
    unsafe { call(s, reg(s, a(i)), b(i)) }
}

/// The call of the window at `fp` with `nargs` arguments in it: `CallM`'s body, which
/// `CallSpread` enters once it has put the arguments in.
#[inline(always)]
pub(super) unsafe fn call(s: &mut St, fp: *mut Value, nargs: usize) -> Ctl {
    unsafe {
        let f = *fp;
        if !f.is_object() {
            not_callable(s.vm, f);
            return throw(s);
        }
        let h = f.ptr::<Header>();
        let nb = fp.add(3);
        if (*h).kind == KIND_CLOSURE {
            enter(s, fp, nargs, s.pc.add(1))
        } else if (*h).kind == KIND_NATIVE {
            let r = check!(s, call_native(s.vm, (*(h as *const Native)).f, nb, nargs));
            set(fp, r);
            next(s)
        } else {
            let r = check!(s, call_other(s.vm, fp, nargs));
            set(fp, r);
            next(s)
        }
    }
}

/// Enters the closure in the window at `fp` (callee, links, `this`, `nargs` arguments), which
/// returns to `ret`: the links are written, the missing parameters filled.
#[inline(always)]
pub(super) unsafe fn enter(s: &mut St, fp: *mut Value, nargs: usize, ret: *const u32) -> Ctl {
    unsafe {
        let cl = (*fp).ptr::<Closure>();
        let nb = fp.add(3);
        let nparams = (*cl).obj.hdr.a as usize;
        let nregs = (*cl).obj.hdr.b as usize;
        // Compared as addresses: `nb.add(nregs)` past the end would be an out-of-bounds
        // pointer, which is undefined to compute.
        if nb as usize + nregs * size_of::<Value>() > (*s.vm).stack_end as usize {
            stack_overflow(s.vm);
            return throw(s);
        }
        if nargs < nparams {
            fill_missing(cl, nb.add(1), nargs, nparams);
        }
        set(fp.add(1), Value::raw_ptr(ret));
        set(fp.add(2), Value::raw_ptr(s.base));
        s.k = (*cl).k;
        s.base = nb;
        // Compiled code runs on the frame just built and says where to continue, or which of its
        // instructions raised (`JitEntry`).
        s.pc = match (*cl).entry {
            Some(entry) => {
                let r = entry(nb, s.vm);
                if r & JIT_THROW != 0 {
                    s.pc = (*cl).code.add((r & !JIT_THROW) as usize);
                    return throw(s);
                }
                (*cl).code.add(r as usize)
            }
            None => (*cl).code,
        };
        Ctl::Next
    }
}

/// A call of something that is neither a closure nor a native: a bound function, or the TypeError.
#[cold]
#[inline(never)]
pub(crate) unsafe fn call_other(vm: *mut Vm, fp: *mut Value, nargs: usize) -> Value {
    unsafe {
        let f = *fp;
        if (*f.ptr::<Header>()).kind == KIND_BOUND {
            return func::call_bound(vm, fp, nargs);
        }
        // A proxy of a function: its `apply` trap, or the target, as a nested call above the
        // window (as a bound function's).
        if (*f.ptr::<Header>()).kind == crate::object::KIND_PROXY {
            let args = core::slice::from_raw_parts(fp.add(4), nargs);
            return crate::proxy::call(crate::js::Js { vm, top: fp.add(4 + nargs) }, f, *fp.add(3), args);
        }
        not_callable(vm, f);
        Value::EXCEPTION
    }
}

/// The missing parameters become undefined; a rest parameter's function (`REST` as its count)
/// gets its arguments gathered instead.
#[cold]
#[inline(never)]
pub(super) unsafe fn fill_missing(cl: *const Closure, nb: *mut Value, nargs: usize, nparams: usize) {
    unsafe {
        if nparams == REST as usize {
            return pack_rest(cl, nb, nargs);
        }
        for j in nargs..nparams {
            set(nb.add(j), Value::UNDEFINED);
        }
    }
}

/// Raises "is not a function". V8 names the callee's expression; the VM has only the value.
#[cold]
#[inline(never)]
pub(super) unsafe fn not_callable(vm: *mut Vm, f: Value) {
    unsafe { (*vm).throw_type_error(&format!("{} is not a function", describe_callee(f))) };
}

/// A callee in a message: a string quoted, as V8 shows a literal.
pub(super) fn describe_callee(f: Value) -> String {
    if f.is_string() { format!("\"{}\"", describe(f)) } else { describe(f) }
}

#[cold]
#[inline(never)]
pub(super) unsafe fn stack_overflow(vm: *mut Vm) {
    unsafe { (*vm).throw_range_error(STACK_OVERFLOW) };
}

/// `Ret A B`: return R[A]; B is the frame's register count.
#[inline(always)]
pub(super) unsafe fn op_ret(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *s.base.add(a(i));
        incref_if_heap(v);
        ret(s, v, b(i))
    }
}

/// `RetUndef B`: return undefined (a function that ends without a `return`, `return;`); B is
/// the frame's register count.
#[inline(always)]
pub(super) unsafe fn op_retundef(s: &mut St, i: u32) -> Ctl {
    unsafe { ret(s, Value::UNDEFINED, b(i)) }
}

/// Leaves the frame with `v` (owned) as the call's result, releasing its `nregs` registers.
#[inline(always)]
unsafe fn ret(s: &mut St, v: Value, nregs: usize) -> Ctl {
    unsafe {
        let base = s.base;
        // Release the window. What stays behind needs no release, which is what lets the next
        // call into these slots skip initialising them.
        for j in 0..nregs {
            let p = base.add(j);
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                decref(x);
            }
        }
        let fp = base.sub(3);
        let callee = *fp;
        *fp = v;
        decref(callee);
        s.pc = (*base.sub(2)).0 as *const u32;
        let cb = (*base.sub(1)).0 as *mut Value;
        s.base = cb;
        s.k = (*(*cb.sub(3)).ptr::<Closure>()).k;
        Ctl::Next
    }
}

// ---------------------------------------------------------------------------------------------
// `new` and `instanceof`

/// `New A B C`: `new R[A](...)` with B arguments from R[A+4] (the window of a call) and the new
/// target in R[A+3]. A JS constructor is entered as a call (R[C] keeps the object made for it, for
/// the `NewEnd` that follows); anything else leaves its result in R[A] at once, which `NewEnd`
/// moves to R[C] (a native or bound constructor returns an object).
#[inline(always)]
pub(super) unsafe fn op_new(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        let r = check!(s, construct(s.vm, fp, b(i), reg(s, c(i))));
        if r == ENTER {
            return op_callm(s, i);
        }
        set(fp, r);
        next(s)
    }
}

/// `NewSelf A B C`: `New` with the callee as its own new target (`new F(...)`): R[A+3] is
/// R[A] first.
#[inline(always)]
pub(super) unsafe fn op_newself(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let f = *reg(s, a(i));
        incref_if_heap(f);
        set(reg(s, a(i) + 3), f);
        op_new(s, i)
    }
}

/// `NewEnd A C`: the result of a constructor entered by `New`, in R[C]: the object `New` made,
/// which is there already, unless the constructor returned an object (R[A]), which then moves
/// there. The usual constructor returns undefined, and this is one test.
#[inline(always)]
pub(super) unsafe fn op_newend(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = reg(s, a(i));
        let v = *r;
        if v.is_object() {
            *r = Value::UNDEFINED;
            set(reg(s, c(i)), v);
        }
        next(s)
    }
}

/// What `construct` returns when the window is ready to be called: a pattern of the special tag
/// that, like `EXCEPTION`, no program value has (a native constructor may return any value).
pub(super) const ENTER: Value = unsafe { Value::from_bits(Value::EXCEPTION.bits() + 1) };

/// Replaces the constructor in the window at `fp` by its parent while it is a derived class's
/// implicit constructor without fields (`FORWARD`): `new` constructs the parent with the same new
/// target and arguments, and never enters it.
pub(super) unsafe fn resolve_forward(fp: *mut Value) {
    unsafe {
        loop {
            let f = *fp;
            if !(f.is_object() && (*f.ptr::<Header>()).kind == KIND_CLOSURE && func::is_constructor(f) && func::flags(f.ptr()) & FORWARD != 0) {
                return;
            }
            let parent = (*(*f.ptr::<Closure>()).obj.shape).proto;
            let p = if parent.is_null() { Value::NULL } else { Value::object(parent as *const Header) };
            incref_if_heap(p);
            set(fp, p);
        }
    }
}

/// The work of `new` on the window at `fp` (callee, links, new target, arguments), before a JS
/// constructor is entered: `ENTER` when the window is ready to be called (R[0] of the callee holds
/// its `this`, `save` the same object), else the result of a native or bound constructor, or
/// `EXCEPTION`. A derived class's implicit constructor (`FORWARD`) is replaced by its parent,
/// with the same new target, until a constructor that runs.
///
/// `save` is written on every path that does not raise: `NewEnd` moves only an object into it,
/// so a native or bound constructor that returned anything else would leave whatever the
/// register held before (a dead temporary, a call window's return address) as the result.
#[inline(never)]
pub(super) unsafe fn construct(vm: *mut Vm, fp: *mut Value, nargs: usize, save: *mut Value) -> Value {
    unsafe {
        resolve_forward(fp);
        let f = *fp;
        let nt = *fp.add(3);
        // The new target is a constructor: `new F()` passes F itself (the compiler copies the
        // callee there), `super(...)` the frame's own, a builtin (`Reflect.construct`) one it
        // checked. The instance's prototype is read from it (`func::native_instance` takes it
        // for an object), and bytecode can put anything there: tested, one compare when it is
        // the callee.
        if nt != f && !func::is_constructor(nt) {
            return (*vm).throw_type_error(&format!("{} is not a constructor", describe_callee(nt)));
        }
        if f.is_object() {
                match (*f.ptr::<Header>()).kind {
                    KIND_CLOSURE if func::is_constructor(f) => {
                        let flags = func::flags(f.ptr());
                        let this = if flags & DERIVED != 0 { Value::UNDEFINED } else { func::new_this(nt) };
                        incref_if_heap(this);
                        set(save, this);
                        // The new target goes to the VM for the constructor's first instruction.
                        let nt = core::mem::replace(&mut *fp.add(3), this);
                        if flags & (NEW_TARGET | DERIVED) != 0 {
                            let old = core::mem::replace(&mut (*vm).new_target, nt);
                            decref_if_heap(old);
                        } else {
                            decref_if_heap(nt);
                        }
                        return ENTER;
                    }
                    KIND_NATIVE if (*f.ptr::<Native>()).prototype != Value::UNDEFINED => {
                        // A native constructor gets `this` undefined and the new target in its
                        // record (`Cx::new_instance`), undefined again after: a plain call leaves
                        // it as it finds it.
                        let nt = core::mem::replace(&mut *fp.add(3), Value::UNDEFINED);
                        (*vm).native.new_target = nt;
                        let r = call_native(vm, (*f.ptr::<Native>()).f, fp.add(3), nargs);
                        (*vm).native.new_target = Value::UNDEFINED;
                        decref_if_heap(nt);
                        // After the call, which still reads the window.
                        set(save, Value::UNDEFINED);
                        return r;
                    }
                    KIND_BOUND if func::is_constructor(f) => {
                        let r = func::construct_bound(vm, fp, nargs, nt);
                        set(save, Value::UNDEFINED);
                        return r;
                    }
                    _ => {}
                }
        }
        (*vm).throw_type_error(&format!("{} is not a constructor", describe_callee(f)))
    }
}

/// `InstanceOf A B C`: R[A] = R[B] instanceof R[C].
#[inline(always)]
pub(super) unsafe fn op_instanceof(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let (vm, base) = (s.vm, s.base);
        let r = check!(s, error::instance_of(vm, move || crate::js::Js::frame(vm, base), *reg(s, b(i)), *reg(s, c(i))));
        set(reg(s, a(i)), r);
        next(s)
    }
}
