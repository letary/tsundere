//! Calls: of a JS function (a jump to its first instruction, no native recursion), of a native
//! one (`natives.rs`), of a bound function (nested, `func.rs`), of a typed function through its
//! slot (`CallT`), the return, `new` (and `NewStruct`, the `new` of a class whose constructor
//! only stores its arguments and whose field initialisers are constants) and `instanceof`.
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
use crate::object::{Closure, Header, JIT_DONE, JIT_THROW, KIND_BOUND, KIND_CLOSURE, KIND_NATIVE, Native, decref, decref_if_heap, incref_if_heap};
use crate::opcode::{a, b, c};
use crate::value::Value;
use crate::vm::{Ty, Vm};

// ---------------------------------------------------------------------------------------------
// Calls

/// `Call A B`: callee in R[A], `this` in R[A+3], B arguments from R[A+4]; the result replaces
/// the callee. `Call` passes `undefined` as `this`; `CallM` keeps what the compiler put there.
/// C is 0 in a function's code; the interpreter sets it to `CALL_POLY` (below).
#[inline(always)]
pub(super) unsafe fn op_call(s: &mut St, i: u32) -> Ctl {
    unsafe {
        set(reg(s, a(i) + 3), Value::UNDEFINED);
        site_call(s, i)
    }
}

#[inline(always)]
pub(super) unsafe fn op_callm(s: &mut St, i: u32) -> Ctl {
    unsafe { site_call(s, i) }
}

// ---------------------------------------------------------------------------------------------
// Sites that call native functions (`CallH`)

/// `CallH`'s C: the site was a `CallM` (`this` is the window's); 0 a `Call`.
pub const CALLH_M: u32 = 1;
/// `CallH`'s C above `CALLH_M` (`callh_mark`): the mark of the builtin the site called (`Native`'s
/// `hdr.c`: `Map.prototype.get`, ...) while every marked one it called had that mark and no
/// unmarked native came after; `CALLH_MIXED` from then on; 0 for a site that called none yet.
/// What the JIT reads of a site the interpreter ran before the function was compiled (its
/// "Reads of a map"): nothing here depends on it.
pub const CALLH_MIXED: u32 = 0x7f;

/// The mark in the word `i` of a `CallH` (`CALLH_MIXED`, or 0 for none), 0 for any other word.
pub fn callh_mark(i: u32) -> u32 {
    if (i & 0xff) as u8 == crate::opcode::Op::CallH as u8 { c(i) as u32 >> 1 } else { 0 }
}
/// `Call`'s and `CallM`'s C once the site, made `CallH`, met a callee that is no native function:
/// the site stays the generic form.
pub const CALL_POLY: u32 = 1;

/// `Call` / `CallM` at `s.pc` (the word `i`): the generic call, whose native branch makes the site
/// `CallH` (`quicken_native`), the form whose handler has no other kind of callee to make room
/// for. A site that has had both kinds (`CALL_POLY` in C) stays the generic form.
#[inline(always)]
unsafe fn site_call(s: &mut St, i: u32) -> Ctl {
    unsafe { call_at::<true>(s, reg(s, a(i)), b(i), i) }
}

/// The `Call` or `CallM` site at `pc`, whose callee is a native function: `CallH` (the call at
/// hand is still the generic one). Every closure of the function shares its code, so the site is
/// the function's.
#[cold]
#[inline(never)]
unsafe fn quicken_native(pc: *mut u32) {
    unsafe {
        // `no-ic` keeps every site generic: the A/B that prices the quickened forms.
        if cfg!(feature = "no-ic") {
            return;
        }
        let i = *pc;
        let m = if (i & 0xff) as u8 == crate::opcode::Op::CallM as u8 { CALLH_M } else { 0 };
        *pc = crate::opcode::enc_abc(crate::opcode::Op::CallH, a(i) as u32, b(i) as u32, m);
    }
}

/// `CallH A B C`: a `Call` (C 0) or a `CallM` (C `CALLH_M`) whose site called a native function:
/// the form the interpreter gives such a site (`site_call`), never in a function's code at load.
/// When R[A] is a host function with a fast entry, that entry is the call (`host::FastCall`: the B
/// arguments of the window as they are; `this` is neither read nor written, as the function reads
/// none); any other native function is called as `Call` / `CallM` calls one (`callh_native`). A
/// callee that is no native function turns the site back into its generic form for good
/// (`CALL_POLY`), which then runs in its place.
///
/// The VM is made enterable as for any native's call (`Vm::native`'s top past the arguments; the
/// fast entry does it itself, `Vm::native_call_at`): a function that is no leaf may call back
/// into JS, make values, throw; the frame stays the caller's, `pc` is the call's, as with `Call`.
/// An exception unwinds from here.
#[inline(always)]
pub(super) unsafe fn op_callh(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        let f = *fp;
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_NATIVE {
            unquicken(s.pc as *mut u32);
            return Ctl::Next;
        }
        let n = f.ptr::<Native>();
        let host = (*n).host;
        let r = if !host.is_null()
            && let Some(fast) = (*host).fast
        {
            let nargs = b(i);
            let args = fp.add(4);
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::NATIVE);
            #[cfg(feature = "stats")]
            crate::gc::stress(s.vm);
            // SAFETY: the entry of the function R[A] holds for the call (`FastCall`).
            #[cfg(feature = "profile")]
            let saved = crate::profile::native_begin(crate::profile::T_FAST | n as u64);
            let r = Value(fast((*host).data, args as *const u64, nargs));
            #[cfg(feature = "profile")]
            crate::profile::native_end(s.vm, crate::profile::T_FAST | n as u64, saved);
            r
        } else {
            callh_native(s.vm, n, fp, i, s.pc as *mut u32)
        };
        let r = check!(s, r);
        // R[A] still holds the function (nothing the call runs writes the caller's registers):
        // an object, whose count goes with no test.
        *fp = r;
        decref(f);
        next(s)
    }
}

/// `CallH`'s call of the native `n` in the window at `fp` that has no fast entry: `Call`'s (`this`
/// undefined) or `CallM`'s, by C of the instruction `i`.
#[inline(never)]
unsafe fn callh_native(vm: *mut Vm, n: *const Native, fp: *mut Value, i: u32, pc: *mut u32) -> Value {
    unsafe {
        // The site's mark (`CALLH_MIXED`'s note): written when it changes, which is twice at most.
        let (have, m) = (c(i) as u32 >> 1, (*n).obj.hdr.c as u32);
        if have != m && have != CALLH_MIXED {
            let mark = if have == 0 { m } else { CALLH_MIXED };
            *pc = crate::opcode::enc_abc(crate::opcode::Op::CallH, a(i) as u32, b(i) as u32, c(i) as u32 & CALLH_M | mark << 1);
        }
        if c(i) as u32 & CALLH_M == 0 {
            set(fp.add(3), Value::UNDEFINED);
        }
        call_builtin(vm, n, fp, b(i))
    }
}

/// The call of the native `n` with no fast entry in the window at `fp` (its `this` written), with
/// `nargs` arguments: `call_native`, or for a builtin the realm marked (`Native`'s `hdr.c`) its
/// call as a read of the receiver where that is what the builtin would read (`collections::call`:
/// `map.get(k)`), out of line, so that the call of any other native stays a jump.
#[inline(always)]
pub(crate) unsafe fn call_builtin(vm: *mut Vm, n: *const Native, fp: *mut Value, nargs: usize) -> Value {
    unsafe {
        if (*n).obj.hdr.c != 0 {
            return super::collections::call(vm, n, fp.add(3), nargs);
        }
        call_native(vm, (*n).f, fp.add(3), nargs)
    }
}

/// A `CallH` whose callee is no native function: the site's generic form, for good
/// (`CALL_POLY`); the instruction runs again as that.
#[cold]
#[inline(never)]
unsafe fn unquicken(pc: *mut u32) {
    unsafe {
        let i = *pc;
        let op = if c(i) as u32 & CALLH_M != 0 { crate::opcode::Op::CallM } else { crate::opcode::Op::Call };
        *pc = crate::opcode::enc_abc(op, a(i) as u32, b(i) as u32, CALL_POLY);
    }
}

/// `CallT A Bx`: the call of the typed function module slot Bx holds (`SlotTy::Fn`), with
/// exactly its parameters from R[A+4] (the verifier proves both): `GetMod A Bx` and `Call A n` in
/// one instruction, the slot read when the arguments are (it holds the function's closure, or
/// undefined, from before any code of the program runs to the end of its context, so the order
/// cannot be seen). The callee is written to R[A] as `GetMod` writes it; the result replaces it.
#[inline(always)]
pub(super) unsafe fn op_callt(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        let nargs = callt_window(s.k, fp, i);
        call(s, fp, nargs)
    }
}

/// `CallI A Bx` + its mode word (`imports::calli_mode`: the arguments, the result's
/// representation: its type's, or any value for a result the program drops): the call of the
/// host function import slot Bx holds (`SlotTy::Host(i)`, whose
/// declared signature is a typed call's: `imports::ImportSig::typed`), with exactly its
/// arguments from R[A+4], each in its representation (a double, an int32, a value: the verifier
/// proves them), its result in R[A] in its own. A typed register holds a number as a value
/// does, so the window is the call's as it is: the function's fast entry takes it (any native
/// without one is called as `Call` calls one, with the callee in R[A] and `this` undefined). The
/// slot holds the function from the link on, or undefined (an optional import the host lacks, a
/// freed context): a call of that is the TypeError of any call of undefined. The result is held
/// as the representation says, and checked: a number of the declared type, which the link
/// proved a function with a signature gives (`imports::matches`), and whatever a function of no
/// signature gives, which the link takes for any declaration. A result that is no number where
/// one is due (an untyped function's string, a C function that breaks its signature) is a
/// TypeError: no typed register ever holds it.
///
/// A function of no signature converts its arguments itself, so it gets them as the declaration
/// made them, as numbers (`untyped_args`): a `u32` as its value, not as the negative int32 its
/// register holds past 2^31.
#[inline(always)]
pub(super) unsafe fn op_calli(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        let mode = *s.pc.add(1);
        let f = *super::base::module_slots(s.k).add(crate::opcode::bx(i));
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_NATIVE {
            not_callable(s.vm, f);
            return throw(s);
        }
        // R[A] holds the function for the call, as a window's callee slot does (the trampoline of
        // a native without a fast entry finds it there).
        crate::object::incref(f);
        set(fp, f);
        let n = f.ptr::<Native>();
        let host = (*n).host;
        let nargs = (mode & 0xff) as usize;
        let r = if !host.is_null()
            && let Some(fast) = (*host).fast
        {
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::NATIVE);
            #[cfg(feature = "stats")]
            crate::gc::stress(s.vm);
            // SAFETY: the entry of the function R[A] holds for the call (`FastCall`).
            #[cfg(feature = "profile")]
            let saved = crate::profile::native_begin(crate::profile::T_FAST | n as u64);
            let r = Value(fast((*host).data, fp.add(4) as *const u64, nargs));
            #[cfg(feature = "profile")]
            crate::profile::native_end(s.vm, crate::profile::T_FAST | n as u64, saved);
            r
        } else {
            if host.is_null() || (*host).signature.is_null() {
                untyped_args(s, fp, i);
            }
            set(fp.add(3), Value::UNDEFINED);
            call_native(s.vm, (*n).f, fp.add(3), nargs)
        };
        let r = check!(s, r);
        let r = check!(s, calli_result(s.vm, r, mode >> 8));
        *fp = r;
        decref(f);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

/// The arguments of a `CallI` window at `fp` for a function of no signature (`op_calli`): each
/// declared `u32` made the number it is. Its register holds it as an int32 (the bits ToUint32
/// reads), which a function that converts its arguments itself would take for a negative
/// number. The other kinds are already the numbers the declaration makes: a double; an int32
/// cut by ToInt32, from which a narrower integer's conversion gives what it gives of the value;
/// a boolean's value as the program passed it.
#[inline(never)]
unsafe fn untyped_args(s: &St, fp: *mut Value, i: u32) {
    unsafe {
        // The running function's: the frame's callee slot holds its closure.
        let p = (*(*s.base.sub(3)).ptr::<Closure>()).proto;
        let Some(sig) = (*p).import_of(crate::opcode::bx(i)).and_then(|f| f.sig.as_ref()) else { return };
        for (j, t) in sig.params.iter().enumerate() {
            let v = *fp.add(4 + j);
            if t.kind == crate::host::TypeKind::U32 && v.is_int() && v.as_int() < 0 {
                // A number: nothing to release.
                *fp.add(4 + j) = Value::double(v.as_int() as u32 as f64);
            }
        }
    }
}

/// A `CallI` result (owned) in the representation `rep` says (`imports::Rep`): a number as a
/// double or an int32; any value as it is. `EXCEPTION` (the result released) for a value of no
/// number where one is due.
#[inline(always)]
pub(crate) unsafe fn calli_result(vm: *mut Vm, r: Value, rep: u32) -> Value {
    unsafe {
        match rep {
            1 if r.is_double() => r,
            1 if r.is_int() => Value::double(r.as_int() as f64),
            2 if r.is_int() => r,
            0 => r,
            _ => calli_bad_result(vm, r, rep),
        }
    }
}

#[cold]
#[inline(never)]
unsafe fn calli_bad_result(vm: *mut Vm, r: Value, rep: u32) -> Value {
    unsafe {
        // An int32 the host gave as a double: the int32 it is.
        if rep == 2
            && let Some(x) = r.to_f64()
            && x == (x as i32) as f64
            && !(x == 0.0 && x.is_sign_negative())
        {
            return Value::int(x as i32);
        }
        let what = error::describe_typed(r);
        decref_if_heap(r);
        let due = if rep == 2 { "an integer of 32 bits" } else { "a number" };
        (*vm).throw_type_error(&format!("a host function returned {what}, where the program declares {due}"))
    }
}

/// `CallT`'s window at `fp` made a call's: the callee read from its slot, `this` undefined; the
/// number of arguments, the function's parameters (none when the slot holds no closure, which the
/// call raises at).
#[inline(always)]
pub(super) unsafe fn callt_window(k: *const Value, fp: *mut Value, i: u32) -> usize {
    unsafe {
        let f = *super::base::module_slots(k).add(crate::opcode::bx(i));
        incref_if_heap(f);
        set(fp, f);
        set(fp.add(3), Value::UNDEFINED);
        if f.is_object() && (*f.ptr::<Header>()).kind == KIND_CLOSURE { (*f.ptr::<Closure>()).obj.hdr.a as usize } else { 0 }
    }
}

/// The call of the window at `fp` with `nargs` arguments in it: `CallM`'s body, which
/// `CallSpread` enters once it has put the arguments in.
#[inline(always)]
pub(super) unsafe fn call(s: &mut St, fp: *mut Value, nargs: usize) -> Ctl {
    unsafe { call_at::<false>(s, fp, nargs, 0) }
}

/// `call`, of the `Call` or `CallM` `i` when `SITE`: a native callee may quicken the site
/// (`quicken_native`).
#[inline(always)]
unsafe fn call_at<const SITE: bool>(s: &mut St, fp: *mut Value, nargs: usize, i: u32) -> Ctl {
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
            if SITE && c(i) == 0 {
                quicken_native(s.pc as *mut u32);
            }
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
        #[cfg(feature = "profile")]
        crate::profile::count(&crate::profile::JS);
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
        // One test for the usual call, which passes as many arguments as there are parameters.
        if nargs != nparams {
            args_differ(cl, nb, nargs, nparams);
        }
        set(fp.add(1), Value::raw_ptr(ret));
        set(fp.add(2), Value::raw_ptr(s.base));
        // Compiled code runs on the frame just built and says where to continue, which of its
        // instructions raised, or that it returned (`JitEntry`).
        let (caller, caller_k) = (s.base, s.k);
        s.k = (*cl).k;
        s.base = nb;
        #[cfg(feature = "profile")]
        crate::profile::on_call(s.vm, nb, (*cl).proto);
        s.pc = match (*cl).entry {
            Some(entry) => {
                #[cfg(feature = "profile")]
                let jit_was = crate::profile::jit_get();
                let r = entry(nb, s.vm);
                #[cfg(feature = "profile")]
                crate::profile::jit_put(jit_was);
                // Nothing done (`JIT_LEAVE`): the interpreter runs the frame from the start.
                if r == crate::object::JIT_LEAVE {
                    s.pc = (*cl).code;
                    return Ctl::Next;
                }
                if r & JIT_DONE != 0 {
                    // The result is in the callee slot; the count the slot had on the callee is
                    // given back here (`JIT_DONE`).
                    release_window(nb, nparams, nregs, nargs, caller);
                    decref(Value::object(cl as *const Header));
                    s.base = caller;
                    #[cfg(feature = "profile")]
                    crate::profile::on_resume(caller);
                    s.k = caller_k;
                    s.pc = ret;
                    return Ctl::Next;
                }
                if r & JIT_THROW != 0 {
                    s.pc = (*cl).code.add((r & !JIT_THROW) as usize);
                    return throw(s);
                }
                if let Some(left) = crate::vm::JIT_LEFT {
                    left((*cl).proto as *mut crate::vm::Proto, r);
                }
                (*cl).code.add(r as usize)
            }
            None => (*cl).code,
        };
        Ctl::Next
    }
}

/// After compiled code returned from the frame at `nb` itself (`JIT_DONE`; the callee's
/// `nparams` and `nregs`, the call's `nargs`, the caller's frame at `caller`): the rest of what
/// `op_ret` would release. Its slots past its parameters that are the caller's registers (dead
/// after a call), and its arguments past its parameters wherever they are (an accessor's frame
/// lies above the caller's registers); every other slot holds what it held at the entry, nothing
/// of the callee's (`JIT_DONE`): at most a dead register of a frame further out, that frame's. Out of line in the interpreter's call (inlined in every call
/// opcode's body); `release_window_inline` is the same, for the VM's calls from compiled code.
#[inline(never)]
pub(crate) unsafe fn release_window(nb: *mut Value, nparams: usize, nregs: usize, nargs: usize, caller: *mut Value) {
    unsafe { release_window_inline(nb, nparams, nregs, nargs, caller) }
}

#[inline(always)]
pub(crate) unsafe fn release_window_inline(nb: *mut Value, nparams: usize, nregs: usize, nargs: usize, caller: *mut Value) {
    unsafe {
        for j in 1 + nparams..window_end(nb, nregs, nargs, caller) {
            let p = nb.add(j);
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                decref(x);
            }
        }
    }
}

/// Where `release_window` stops (its slots from `1 + nparams` up to this): the callee's slots
/// that are the caller's registers, or its arguments, whichever reach further.
#[inline(always)]
pub(crate) unsafe fn window_end(nb: *mut Value, nregs: usize, nargs: usize, caller: *mut Value) -> usize {
    unsafe {
        let caller_end = caller.add((*(*caller.sub(3)).ptr::<Closure>()).obj.hdr.b as usize);
        let own = (caller_end as usize).saturating_sub(nb as usize) / size_of::<Value>();
        own.min(nregs).max(1 + nargs.min(nregs.saturating_sub(1)))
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

/// A call of `cl` (its frame at `nb`) with fewer arguments than its parameters (`fill_missing`) or
/// more (`extra_args`). Out of line, with the arguments `fill_missing` took: the usual call's
/// handler keeps the one test and the one call it had.
#[cold]
#[inline(never)]
pub(crate) unsafe fn args_differ(cl: *const Closure, nb: *mut Value, nargs: usize, nparams: usize) {
    unsafe {
        if nargs < nparams {
            fill_missing(cl, nb.add(1), nargs, nparams);
        } else {
            extra_args(cl, nargs, (*cl).obj.hdr.b as usize);
        }
    }
}

/// A call of `cl` with more arguments than its parameters, `nargs` of them in a frame of `nregs`
/// registers: the registers they are in join those its returns release
/// (`Proto::release_end`), which they may not be in (`verify::release_ends`): a return releases
/// the arguments a call gave it, which nothing of the function reads (`arguments` is a rest
/// parameter, and a call passes a rest function no more arguments than its count). For good: the
/// bound only grows, so a return releases what it would have.
#[inline(always)]
unsafe fn extra_args(cl: *const Closure, nargs: usize, nregs: usize) {
    unsafe {
        let end = (1 + nargs).min(nregs);
        let p = (*cl).proto as *mut crate::vm::Proto;
        if end > (*p).release_end as usize {
            crate::vm::Proto::set_release_end(p, (*cl).code as *mut u32, end as u8);
        }
    }
}

/// The missing parameters become undefined; a rest parameter's function (`REST` as its count)
/// gets its arguments gathered instead. In `args_differ`, out of line.
#[inline(always)]
unsafe fn fill_missing(cl: *const Closure, nb: *mut Value, nargs: usize, nparams: usize) {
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

/// `Ret A B`: return R[A]; B is the frame's register count, or once its module is loaded the
/// registers its returns release (`Proto::release_end`).
#[inline(always)]
pub(super) unsafe fn op_ret(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *s.base.add(a(i));
        incref_if_heap(v);
        ret(s, v, b(i))
    }
}

/// `RetUndef B`: return undefined (a function that ends without a `return`, `return;`); B as
/// `Ret`'s.
#[inline(always)]
pub(super) unsafe fn op_retundef(s: &mut St, i: u32) -> Ctl {
    unsafe { ret(s, Value::UNDEFINED, b(i)) }
}

/// Leaves the frame with `v` (owned) as the call's result, releasing its first `nregs` registers
/// (all of them, or those past which none holds a heap value the frame owns: `Proto::release_end`;
/// what an earlier frame left above them is that frame's).
#[inline(always)]
unsafe fn ret(s: &mut St, v: Value, nregs: usize) -> Ctl {
    unsafe {
        let base = s.base;
        #[cfg(feature = "profile")]
        crate::profile::on_leave(s.vm, base);
        // Release the window. What stays behind needs no release, which is what lets the next
        // call into these slots skip initialising them. Four registers at a time are tested at
        // once (most of a typed function's hold numbers).
        let mut j = 0;
        while j + 4 <= nregs {
            let p = base.add(j);
            let heap = |k: usize| (*p.add(k)).is_heap() as u8;
            if heap(0) | heap(1) | heap(2) | heap(3) != 0 {
                for k in 0..4 {
                    let x = *p.add(k);
                    if x.is_heap() {
                        *p.add(k) = Value::UNDEFINED;
                        decref(x);
                    }
                }
            }
            j += 4;
        }
        while j < nregs {
            let p = base.add(j);
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                decref(x);
            }
            j += 1;
        }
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

/// The words of `NewStruct`: the instruction, the constructor, the fields' arguments (two words),
/// the dense fields, the miss.
pub(crate) const NEW_STRUCT_LEN: usize = crate::opcode::len(crate::opcode::Op::NewStruct);
/// A field `NewStruct` gives no argument: its two bits of the word of dense fields (its four bits
/// of arguments 0).
pub const NEW_STRUCT_NONE: u32 = 3;
/// The fields one `NewStruct` names: sixteen of four bits in its two words of arguments (any of
/// sixteen arguments), two bits each in its word of dense fields.
pub const NEW_STRUCT_FIELDS: usize = 16;

/// `NewStruct A B C` + the constructor F (a function of the module), the fields' arguments, the
/// dense fields, the miss: `new R[A](...)` with the B arguments of the window at R[A] (as
/// `NewSelf`), where the compiler proved that F's constructor, given the arguments' constant
/// tests, only stores its parameters into its fields and returns (and that its field initialisers
/// are the constants `Proto::layout_values` holds, a string's given as an argument instead, which
/// the compiler loads into the window after the call's own: B counts it, the miss's `NewSelf`
/// does not, and leaves it in a dead register): when R[A] is a closure
/// of F, R[C] = the instance `new` makes (`func::new_this`), each field given the argument its
/// four bits name, unless its two bits of the dense word say it takes none (`NEW_STRUCT_NONE`)
/// (a reference's count moves out of the window; a number's field takes a number,
/// converted to its kind; a field declared `f64[]` / `i32[]` makes the array dense first, as the
/// constructor's store would) or, a field given none, its constant; nothing above R[A] is read
/// again. Anything else (another callee, a number field given no number, an instance whose shape
/// is not the layout of its own fields: `Proto::inst_whole`) jumps to the miss, having done
/// nothing: the `new` as
/// written (`NewSelf`, `NewEnd`). Neither path raises or runs code of the program: an instance
/// made before its constructor runs is something no code sees.
#[inline(always)]
pub(super) unsafe fn op_newstruct(s: &mut St, i: u32) -> Ctl {
    unsafe {
        if new_struct(s.k, reg(s, a(i)), s.pc, reg(s, c(i))) {
            s.pc = s.pc.add(NEW_STRUCT_LEN);
        } else {
            s.pc = s.pc.offset(NEW_STRUCT_LEN as isize + *s.pc.add(NEW_STRUCT_LEN - 1) as i32 as isize);
        }
        Ctl::Next
    }
}

/// `NewStruct`'s work on the window at `fp` (`k`: the running function's constants, `pc` the
/// instruction): whether it made the instance into `save`; when not, nothing changed.
///
/// # Safety
///
/// The instruction is a verified `NewStruct` of the running function (its constructor a base
/// class's with a layout of at most `NEW_STRUCT_FIELDS` fields and its `layout_values`; its
/// arguments inside the window).
#[inline(never)]
pub(crate) unsafe fn new_struct(k: *const Value, fp: *mut Value, pc: *const u32, save: *mut Value) -> bool {
    unsafe {
        let f = *fp;
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_CLOSURE {
            return false;
        }
        let protos = (*k.sub(crate::vm::MODULE_WORDS - 1)).0 as *const crate::vm::Proto;
        let p = protos.add(*pc.add(1) as usize);
        if (*f.ptr::<Closure>()).proto != p {
            return false;
        }
        let (map, dense) = (*pc.add(2) as u64 | (*pc.add(3) as u64) << 32, *pc.add(4));
        let fields: &[(u32, Ty)] = &(*p).layout_fields;
        // The fields given no argument: both of their dense bits set, the low one of each kept.
        // None in the usual `new` (every field its argument), whose loops then test nothing more:
        // the test in them cost the interpreter some 3 ns a `new` of three fields (x64).
        let nones = dense & (dense >> 1) & 0x5555_5555;
        let none = |j: usize| nones & (1 << (2 * j)) != 0;
        let fit = if nones == 0 { struct_args_fit(fields, fp, map, |_| false) } else { struct_args_fit(fields, fp, map, none) };
        if !fit {
            return false;
        }
        // The layout of exactly its fields, under the proofs `new` keeps it by (its `prototype`,
        // the epoch), else the `new` as written: a name left out for a property up the chain (a
        // setter there runs), a class above it.
        let cl = f.ptr::<Closure>();
        let this = match func::cached_shape(cl) {
            Some(shape) if (*p).inst_whole != 0 => func::alloc_object(shape),
            Some(_) => return false,
            None => {
                let this = func::new_this(f);
                if func::cached_shape(cl).map(|s| s as *const _) != Some((*this.ptr::<crate::object::Obj>()).shape) || (*p).inst_whole == 0 {
                    decref(this);
                    return false;
                }
                this
            }
        };
        let slots = crate::object::inline_slots(this.ptr::<crate::object::Object>());
        if nones == 0 {
            struct_fill(slots, p, fp, map, dense, |_| false);
        } else {
            struct_fill(slots, p, fp, map, dense, none);
        }
        set(save, this);
        true
    }
}

/// Whether each number field of `fields` that `NewStruct` gives an argument (its four bits of
/// `map`; `none(j)`: the field `j` takes none) is given a number.
///
/// # Safety
///
/// `fp` is the window of a verified `NewStruct` whose fields are `fields`.
#[inline(always)]
unsafe fn struct_args_fit(fields: &[(u32, Ty)], fp: *mut Value, map: u64, none: impl Fn(usize) -> bool) -> bool {
    unsafe {
        fields.iter().enumerate().all(|(j, &(_, kind))| none(j) || kind == Ty::Dyn || crate::structs::value_of_kind(kind, *fp.add(4 + ((map >> (4 * j)) & 0xF) as usize)).is_some())
    }
}

/// `NewStruct`'s stores into the slots of the instance it made (`slots`) of the constructor `p`:
/// each field its argument (a reference's count moved out of the window, an array made dense as
/// its dense bits say, a number as its kind holds it), or (`none(j)`) its initialiser's constant.
///
/// # Safety
///
/// The instance is of `p`'s layout and the window of a verified `NewStruct` of `p`, whose
/// arguments `struct_args_fit` found numbers where they must be.
#[inline(always)]
unsafe fn struct_fill(slots: *mut Value, p: *const crate::vm::Proto, fp: *mut Value, map: u64, dense: u32, none: impl Fn(usize) -> bool) {
    unsafe {
        for (j, &(_, kind)) in (*p).layout_fields.iter().enumerate() {
            if none(j) {
                // Its initialiser's constant (no heap value: nothing to count, nothing to release).
                *slots.add(j) = (*p).layout_values[j];
                continue;
            }
            let at = fp.add(4 + ((map >> (4 * j)) & 0xF) as usize);
            let v = *at;
            // The slot holds its zero (undefined for a reference, a number else): nothing to release.
            if kind == Ty::Dyn {
                match (dense >> (2 * j)) & 3 {
                    1 => crate::dense::make(v, Ty::F64),
                    2 => crate::dense::make(v, Ty::I32),
                    _ => {}
                }
                *slots.add(j) = v;
                *at = Value::UNDEFINED;
            } else {
                *slots.add(j) = crate::structs::value_of_kind(kind, v).unwrap_unchecked();
            }
        }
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
