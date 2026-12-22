//! Calls compiled code makes through the VM: the callee run on the window the caller built, to
//! its end.

use super::*;

// ---------------------------------------------------------------------------------------------
// Calls

/// What `call` and `construct` report.
pub const CALL_DONE: u32 = 0;
pub const CALL_THREW: u32 = 1;
pub const CALL_LEAVE: u32 = 2;

/// The native stack a call from compiled code leaves above the VM's budget: past it, compiled code
/// leaves its calls to the interpreter (`CALL_LEAVE`), whose own nested runs then still have this
/// much before JS's stack-overflow RangeError.
pub(super) const NATIVE_RESERVE: usize = 64 << 10;

#[inline(always)]
pub(super) fn native_stack_low() -> bool {
    rt::stack_position() < unsafe { (*rt::rt()).stack_limit } + NATIVE_RESERVE
}

/// `Call A B` / `CallM A B` / `CallT A Bx` at `pc` (or the `CallH` the interpreter made of a `Call`
/// or a `CallM`), the window at R[A] stored by compiled code (but `CallT`'s callee, which this
/// reads from its slot): the result lands in R[A] (`CALL_DONE`), or the exception is pending
/// (`CALL_THREW`), or nothing happened (`CALL_LEAVE`).
///
/// The usual calls, a `Call` or a `CallM` of a closure (`enter`) or of a native (`quick`,
/// `native`), are told apart here, in a function that makes no call but the callee's and so saves
/// few registers; anything else is `call_rest`'s, out of line, as is every path of `enter` but its
/// usual one. `done` and `quick` are called, not jumped to (`black_box`): with a jump, the
/// function returned to compiled code from another function than the one compiled code called,
/// and compiled code ran slower after it (`emit` of bench/typed/events.ts, its own time in the
/// board phase after the other three: 7.0 to 7.3 ms with the jump, 5.6 to 5.7 before; called, 6.1
/// in a run where it was 6.1 before).
pub unsafe extern "C" fn call(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        let op = (i & 0xff) as u8;
        if op == Op::CallM as u8 || op == Op::Call as u8 {
            let fp = base.add(a(i));
            // `Call`'s `this`: a heap value there (a dead register) is `call_rest`'s to release,
            // so that the only call made here is the callee's.
            if op == Op::Call as u8 {
                if (*fp.add(3)).is_heap() {
                    return call_rest(vm, base, pc);
                }
                *fp.add(3) = Value::UNDEFINED;
            }
            let f = *fp;
            if f.is_object() {
                let h = f.ptr::<Header>();
                if (*h).kind == KIND_CLOSURE {
                    return enter(vm, base, fp, b(i));
                }
                if (*h).kind == KIND_NATIVE {
                    // A builtin the realm marked (`map.get(k)`): a read of the receiver's table.
                    if (*h).c != 0 && (*(h as *const Native)).host.is_null() {
                        return core::hint::black_box(quick(vm, fp, h as *const Native, b(i)));
                    }
                    return native(vm, fp, h as *const Native, b(i));
                }
            }
        }
        call_rest(vm, base, pc)
    }
}

/// The call of a builtin the realm marked (`Native`'s `hdr.c`: `Map.prototype.get` and `has`,
/// `Set.prototype.has`) in the window at `fp`, as the interpreter's `CallH` makes it
/// (`collections::call`): a read of the receiver's table when the receiver is what the builtin
/// reads, else the builtin's call. Reached from `call` with no other function in between.
#[inline(never)]
unsafe fn quick(vm: *mut Vm, fp: *mut Value, n: *const Native, nargs: usize) -> u32 {
    unsafe {
        let r = crate::interp::collections::call_inline(vm, n, fp.add(3), nargs);
        if r == Value::EXCEPTION {
            return CALL_THREW;
        }
        set(fp, r);
        CALL_DONE
    }
}

/// The mark of `f` (`Native`'s `hdr.c`) when it is one of the builtins the realm marked whose call
/// compiled code makes itself (`quick_fn`: `Map.prototype.get`, `has`, `Set.prototype.has`), as
/// `call` tells them (a native, no host function); else 0. What a call site records of the native
/// it called (the JIT's `inline::Seen`). Reads nothing but the header.
pub fn quick_mark(f: u64) -> u8 {
    let f = Value(f);
    if !f.is_object() {
        return 0;
    }
    unsafe {
        let h = f.ptr::<Header>();
        if (*h).kind != KIND_NATIVE || !(*(h as *const Native)).host.is_null() {
            return 0;
        }
        match (*h).c {
            m @ (crate::object::QUICK_MAP_GET | crate::object::QUICK_MAP_HAS | crate::object::QUICK_SET_HAS) => m,
            _ => 0,
        }
    }
}

/// The marks `quick_mark` gives.
pub mod quick {
    pub const MAP_GET: u8 = crate::object::QUICK_MAP_GET;
    pub const MAP_HAS: u8 = crate::object::QUICK_MAP_HAS;
    pub const SET_HAS: u8 = crate::object::QUICK_SET_HAS;
}

/// What compiled code calls for a `CallM` whose callee is the builtin of the mark `m`, once it
/// tested the callee (a native of that mark, no host function): `quick_get`, `quick_map_has` or
/// `quick_set_has`, which take the receiver and the key as values. `None` for any other mark.
pub fn quick_fn(m: u8) -> Option<usize> {
    match m {
        crate::object::QUICK_MAP_GET => Some(quick_get as *const () as usize),
        crate::object::QUICK_MAP_HAS => Some(quick_map_has as *const () as usize),
        crate::object::QUICK_SET_HAS => Some(quick_set_has as *const () as usize),
        _ => None,
    }
}

/// What `quick_get` and the others give for a receiver that is not what their builtin reads (the
/// call as written is to be made): the bits no value has.
pub const QUICK_NONE: u64 = Value::EXCEPTION.bits();

/// `map.get(key)` with the builtin's answer when `this` is a map (`collection::get`, the
/// interpreter's own read, `collections::call`): the value, owned (undefined for a key the map
/// does not have); `QUICK_NONE` for any other receiver. Runs no code of the program, raises
/// nothing, makes and releases nothing, reads no frame.
pub unsafe extern "C" fn quick_get(this: u64, key: u64) -> u64 {
    unsafe { crate::native::collection::get(Value(this), &Value(key)).map_or(QUICK_NONE, |v| v.bits()) }
}

/// `map.has(key)` as `quick_get` reads it: a boolean, or `QUICK_NONE`.
pub unsafe extern "C" fn quick_map_has(this: u64, key: u64) -> u64 {
    unsafe { crate::native::collection::has(Value(this), &Value(key), crate::object::HOST_MAP).map_or(QUICK_NONE, |v| v.bits()) }
}

/// `set.has(key)` as `quick_get` reads it: a boolean, or `QUICK_NONE`.
pub unsafe extern "C" fn quick_set_has(this: u64, key: u64) -> u64 {
    unsafe { crate::native::collection::has(Value(this), &Value(key), crate::object::HOST_SET).map_or(QUICK_NONE, |v| v.bits()) }
}

/// `call` of what is not a closure or a native a `Call` or a `CallM` calls: a `CallT`'s window, a
/// `CallH`'s, a callee that is not callable, a bound function, a proxy.
#[inline(never)]
unsafe fn call_rest(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        let i = *pc;
        let fp = base.add(a(i));
        let op = (i & 0xff) as u8;
        let nargs = if op == Op::CallT as u8 {
            let cl = (*base.sub(3)).ptr::<Closure>();
            crate::interp::calls::callt_window((*cl).k, fp, i)
        } else {
            // A `Call`, or the `CallH` the interpreter made of one (`opcode::generic`).
            if op == Op::Call as u8 || (op == Op::CallH as u8 && c(i) as u32 & crate::interp::CALLH_M == 0) {
                set(fp.add(3), Value::UNDEFINED);
            }
            b(i)
        };
        let f = *fp;
        if !f.is_object() {
            crate::interp::calls::not_callable(vm, f);
            return CALL_THREW;
        }
        let h = f.ptr::<Header>();
        match (*h).kind {
            KIND_CLOSURE => enter(vm, base, fp, nargs),
            KIND_NATIVE => native(vm, fp, h as *const Native, nargs),
            _ => {
                let r = crate::interp::calls::call_other(vm, fp, nargs);
                if r == Value::EXCEPTION {
                    return CALL_THREW;
                }
                set(fp, r);
                CALL_DONE
            }
        }
    }
}

/// The call of the native `n` in the window at `fp` (R[A], which holds it; `this` written) with
/// `nargs` arguments: a host function's fast entry on the window's arguments as they are
/// (`op_callh`), else `call_builtin`'s (a builtin the realm marked: a read of its receiver,
/// `collections::call`). The result replaces the callee in R[A].
#[inline(never)]
unsafe fn native(vm: *mut Vm, fp: *mut Value, n: *const Native, nargs: usize) -> u32 {
    unsafe {
        let host = (*n).host;
        if !host.is_null()
            && let Some(fast) = (*host).fast
        {
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::NATIVE);
            #[cfg(feature = "stats")]
            crate::gc::stress(vm);
            #[cfg(feature = "profile")]
            let saved = crate::profile::native_begin(crate::profile::T_FAST | n as u64);
            let r = Value(fast((*host).data, fp.add(4) as *const u64, nargs));
            #[cfg(feature = "profile")]
            crate::profile::native_end(vm, crate::profile::T_FAST | n as u64, saved);
            if r == Value::EXCEPTION {
                return CALL_THREW;
            }
            // R[A] still holds the function: an object, whose count goes with no test.
            *fp = r;
            crate::object::decref(Value::object(n as *const Header));
            return CALL_DONE;
        }
        let r = crate::interp::calls::call_builtin(vm, n, fp, nargs);
        if r == Value::EXCEPTION {
            return CALL_THREW;
        }
        set(fp, r);
        CALL_DONE
    }
}

/// What compiled code calls before a host function's fast entry it calls itself (`codegen`,
/// "Calls of host functions"), in the builds that count or stress (`profile`, `stats`): what
/// `call_native` and the interpreter's `CallH` do first. `None` in any other build.
pub fn native_hook() -> Option<unsafe extern "C" fn(*mut Vm)> {
    #[cfg(any(feature = "profile", feature = "stats"))]
    {
        unsafe extern "C" fn hook(vm: *mut Vm) {
            let _ = vm;
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::NATIVE);
            #[cfg(feature = "stats")]
            unsafe {
                crate::gc::stress(vm)
            };
        }
        Some(hook)
    }
    #[cfg(not(any(feature = "profile", feature = "stats")))]
    None
}

/// `New A B C` / `NewSelf A B C` at `pc`: as `call`, the result in R[A] (and the object made for a
/// JS constructor in R[C], for the `NewEnd` after it).
pub unsafe extern "C" fn construct(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        let fp = base.add(a(i));
        if (i & 0xff) as u8 == Op::NewSelf as u8 {
            let f = *fp;
            incref_if_heap(f);
            set(fp.add(3), f);
        }
        let r = crate::interp::calls::construct(vm, fp, b(i), base.add(c(i)));
        if r == Value::EXCEPTION {
            return CALL_THREW;
        }
        if r == crate::interp::calls::ENTER {
            return enter(vm, base, fp, b(i));
        }
        set(fp, r);
        CALL_DONE
    }
}

/// `New A B C` / `NewSelf` at `pc` after compiled code made the instance itself (`Proto::inst_*`):
/// R[C] and `this` (R[A+3]) hold it, `Vm::new_target` holds the new target when the constructor
/// takes it: the constructor in R[A] is entered as `construct` would, the result as `construct`'s.
/// `CALL_LEAVE` when the native stack is low (nothing was entered: the interpreter's `New` makes
/// the instance again, and what compiled code made is released by its stores).
pub unsafe extern "C" fn enter_new(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        enter(vm, base, base.add(a(i)), b(i))
    }
}

/// Enters the closure in the window at `fp` (of the frame at `base`) as `calls::enter` does, with
/// `JIT_RET` as its return address, and runs it to its end.
///
/// The usual call is here: a closure with compiled code that takes the call's arguments, room for
/// its frame, and a return its code makes itself (`JIT_DONE`). Its links are not written: nothing
/// reads them while compiled code runs (a call it makes through the VM returns to that call's
/// `JIT_RET`, where unwinding stops), and they are written before the interpreter takes the frame
/// (`left`). Every other path is `enter_slow`'s, out of line: with the interpreter's nested run
/// inline, this function saved every register it may (ten of them vector registers) at each call.
#[inline(always)]
pub(super) unsafe fn enter(vm: *mut Vm, base: *mut Value, fp: *mut Value, nargs: usize) -> u32 {
    unsafe {
        let cl = (*fp).ptr::<Closure>();
        let nb = fp.add(3);
        if let Some(entry) = (*cl).direct
            && nargs == (*cl).obj.hdr.a as usize
            && nb as usize + (*cl).obj.hdr.b as usize * size_of::<Value>() <= (*vm).stack_end as usize
        {
            #[cfg(feature = "profile")]
            {
                crate::profile::count(&crate::profile::JS);
                crate::profile::count(&crate::profile::COMPILED);
                // The profiler's walk of the stack reads them.
                set(fp.add(1), Value::raw_ptr(&raw const crate::interp::base::JIT_RET[0]));
                set(fp.add(2), Value::raw_ptr(base));
            }
            #[cfg(feature = "profile")]
            let jit_was = crate::profile::jit_get();
            let r = entry(nb, vm);
            #[cfg(feature = "profile")]
            crate::profile::jit_put(jit_was);
            if r & JIT_DONE != 0 && r != crate::object::JIT_LEAVE {
                return core::hint::black_box(done(base, fp, cl, nargs));
            }
            return left(vm, base, fp, r);
        }
        enter_slow(vm, base, fp, nargs)
    }
}

/// `enter`'s usual call, whose compiled code made its return (`JIT_DONE`): the rest of the window,
/// and the slot's count on the callee `cl`, are the caller's to release (`release_window`). Out of
/// line, so that `enter`'s callers make no call but the callee's and keep few registers across
/// it; and itself a loop that calls nothing, so that it saves none: a count that would reach 0 (a
/// cell to free) is left to `done_free` from where it is, untouched.
#[inline(never)]
unsafe fn done(base: *mut Value, fp: *mut Value, cl: *mut Closure, nargs: usize) -> u32 {
    unsafe {
        let nb = fp.add(3);
        let (nparams, nregs) = ((*cl).obj.hdr.a as usize, (*cl).obj.hdr.b as usize);
        for j in 1 + nparams..crate::interp::calls::window_end(nb, nregs, nargs, base) {
            let p = nb.add(j);
            let x = *p;
            if x.is_heap() {
                let h = x.ptr::<Header>();
                if (*h).rc == 1 {
                    return done_free(base, fp, cl, nargs);
                }
                (*h).rc -= 1;
                *p = Value::UNDEFINED;
            }
        }
        let h = cl as *mut Header;
        if (*h).rc == 1 {
            return done_free(base, fp, cl, nargs);
        }
        (*h).rc -= 1;
        CALL_DONE
    }
}

/// `done` of a call that frees a cell: the window's release again (what `done` released by then
/// is undefined), then the callee's count.
#[cold]
#[inline(never)]
unsafe fn done_free(base: *mut Value, fp: *mut Value, cl: *mut Closure, nargs: usize) -> u32 {
    unsafe {
        let (nparams, nregs) = ((*cl).obj.hdr.a as usize, (*cl).obj.hdr.b as usize);
        crate::interp::calls::release_window_inline(fp.add(3), nparams, nregs, nargs, base);
        crate::object::decref(Value::object(cl as *const Header));
        CALL_DONE
    }
}

/// `enter`'s usual call whose compiled code did not make its return (it returned `r`): the links
/// written, then as `entered`.
#[inline(never)]
unsafe fn left(vm: *mut Vm, base: *mut Value, fp: *mut Value, r: u32) -> u32 {
    unsafe {
        set(fp.add(1), Value::raw_ptr(&raw const crate::interp::base::JIT_RET[0]));
        set(fp.add(2), Value::raw_ptr(base));
        entered(vm, fp, r)
    }
}

/// `enter` of all but its usual call: a frame past the register stack's end, a call with other
/// arguments than the parameters, a closure with no compiled code (yet: `callee_compile`).
#[inline(never)]
unsafe fn enter_slow(vm: *mut Vm, base: *mut Value, fp: *mut Value, nargs: usize) -> u32 {
    unsafe {
        #[cfg(feature = "profile")]
        {
            crate::profile::count(&crate::profile::JS);
            crate::profile::count(&crate::profile::COMPILED);
        }
        let cl = (*fp).ptr::<Closure>();
        let nb = fp.add(3);
        let nparams = (*cl).obj.hdr.a as usize;
        let nregs = (*cl).obj.hdr.b as usize;
        if nb as usize + nregs * size_of::<Value>() > (*vm).stack_end as usize {
            crate::interp::calls::stack_overflow(vm);
            return CALL_THREW;
        }
        if nargs != nparams {
            crate::interp::calls::args_differ(cl, nb, nargs, nparams);
        }
        set(fp.add(1), Value::raw_ptr(&raw const crate::interp::base::JIT_RET[0]));
        set(fp.add(2), Value::raw_ptr(base));
        if (*cl).direct.is_none() {
            callee_compile(cl as *mut Closure, nargs);
        }
        if let Some(entry) = (*cl).direct {
            #[cfg(feature = "profile")]
            let jit_was = crate::profile::jit_get();
            let r = entry(nb, vm);
            #[cfg(feature = "profile")]
            crate::profile::jit_put(jit_was);
            if r & JIT_DONE != 0 && r != crate::object::JIT_LEAVE {
                crate::interp::calls::release_window_inline(nb, nparams, nregs, nargs, base);
                crate::object::decref(Value::object(cl as *const Header));
                return CALL_DONE;
            }
            return entered(vm, fp, r);
        }
        run_nested(St { pc: (*cl).code, base: nb, k: (*cl).k, vm })
    }
}

/// The interpreter on the callee's frame `s` until it returns to `JIT_RET`.
#[inline(always)]
pub(super) unsafe fn run_nested(s: St) -> u32 {
    unsafe {
        let vm = s.vm;
        (*vm).nesting += 1;
        #[cfg(feature = "profile")]
        let r = crate::profile::nested(s.base, || crate::interp::run(s));
        #[cfg(not(feature = "profile"))]
        let r = crate::interp::run(s);
        (*vm).nesting -= 1;
        if r == Value::EXCEPTION.0 { CALL_THREW } else { CALL_DONE }
    }
}

/// The rest of a call whose callee (the closure in the window at `fp`) ran compiled code that
/// returned `r` (`JitEntry`): its return when the code got there, else the interpreter from the
/// instruction it left at, or the unwinding of what it raised.
#[inline(always)]
pub(super) unsafe fn entered(vm: *mut Vm, fp: *mut Value, r: u32) -> u32 {
    unsafe { entered_by(vm, fp, r, true) }
}

/// `entered`; `own` false for a frame no code of the callee's own left (an inlined body's: its
/// caller's code counts where it left, `finish_inline`), which tells the JIT nothing.
#[inline(always)]
pub(super) unsafe fn entered_by(vm: *mut Vm, fp: *mut Value, r: u32, own: bool) -> u32 {
    unsafe {
        // Nothing done: the interpreter runs the frame from its first instruction.
        let cl = (*fp).ptr::<Closure>();
        if own
            && r != crate::object::JIT_LEAVE
            && r & JIT_THROW == 0
            && let Some(left) = crate::vm::JIT_LEFT
        {
            left((*cl).proto as *mut Proto, r);
        }
        let r = if r == crate::object::JIT_LEAVE { 0 } else { r };
        let mut s = St { pc: (*cl).code.add((r & !JIT_THROW) as usize), base: fp.add(3), k: (*cl).k, vm };
        if r & JIT_THROW != 0 {
            s = crate::interp::throw::unwind(s);
        } else {
            // Compiled code that got to its return: the return is done here.
            let w = *s.pc;
            if (w & 0xff) as u8 == Op::Ret as u8 {
                let _ = crate::interp::calls::op_ret(&mut s, w);
                return CALL_DONE;
            }
            if (w & 0xff) as u8 == Op::RetUndef as u8 {
                let _ = crate::interp::calls::op_retundef(&mut s, w);
                return CALL_DONE;
            }
        }
        run_nested(s)
    }
}

/// `NewStruct` at `pc` (`calls::new_struct`), the window at R[A] and R[C] stored by compiled code:
/// 1 when it made the instance into R[C] (what the fields took moved out of the window), 0 when it
/// missed (nothing changed). Runs no code of the program.
pub unsafe extern "C" fn new_struct(base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        let i = *pc;
        crate::interp::calls::new_struct((*cl).k, base.add(a(i)), pc, base.add(c(i))) as u32
    }
}

/// An instance of the layout `shape` (a `NewStruct`'s, of numbers alone) that compiled code did
/// not make when the instruction ran, made now (`codegen`, `materialize`) when its class's free
/// list has no cell: the cell, its slots their kinds' zeros, which compiled code then writes. The
/// count on the prototype that an instance holds is the one compiled code took for it then, so
/// the one `alloc_object` takes is given back (the prototype holds both: never its last). Runs no
/// code and releases nothing.
///
/// # Safety
///
/// `shape` is a class's layout whose prototype compiled code holds a count on.
pub unsafe extern "C" fn struct_alloc(shape: u64) -> u64 {
    unsafe {
        let shape = shape as *mut rt::Shape;
        let o = crate::func::alloc_object(shape);
        if (*shape).counted {
            (*((*shape).proto as *mut Header)).rc -= 1;
        }
        o.0
    }
}

/// The function `f` of the module of `p` (`NewStruct`'s constructor): compiled code compares a
/// closure's proto with it.
pub fn module_proto(p: &Proto, f: usize) -> *const Proto {
    unsafe { (p.frame_k[1].0 as *const Proto).add(f) }
}

/// A call compiled code made itself (the window at R[A] of the instruction at `pc`, its callee
/// entered at its compiled code, which returned `r`) that did not end at a return compiled code
/// can do: finished as `call` would have (`entered`).
pub unsafe extern "C" fn finish(vm: *mut Vm, base: *mut Value, pc: *const u32, r: u32) -> u32 {
    unsafe { entered(vm, base.add(a(*pc)), r) }
}

/// `MathF`'s work for compiled code (`math::compute`): what the function `f` of `MATH_FNS` gives
/// for the arguments `x` and `y` (values; `y` unused by a function of one argument) when the
/// module whose slots are `slots` has the realm's `Math`, untouched, and they are numbers; else
/// the bits no value has (`MATH_NONE`: the call as written is to be made). Runs no code of the
/// program and reads no frame.
pub unsafe extern "C" fn math_f(slots: *const Value, f: u32, x: u64, y: u64) -> u64 {
    unsafe {
        let args = [Value(x), Value(y)];
        match crate::interp::math::compute(slots, f as usize, args.as_ptr()) {
            Some(v) => v.bits(),
            None => MATH_NONE,
        }
    }
}
/// What compiled code proves a `MathNF` of the function `f` of `MATH_FNS` by, as the
/// interpreter's instruction does (`math::number`), each word read when the code runs: the
/// addresses of the realm's `Math` object's bits, of its shape, of the address of the function's
/// slot (null there: no proof) and of the bits the realm put in it; then the module slot of the
/// global `Math`. `None`: the realm has no such function.
pub fn math_proof(f: usize) -> Option<[usize; 5]> {
    crate::interp::math::proof(f)
}

/// `math_f`'s answer for a call it does not compute.
pub const MATH_NONE: u64 = Value::EXCEPTION.bits();

/// `StrCodeAt`'s work for compiled code (`strcode::code_at`): the unit the number `ix` names in
/// the string `x` when `String.prototype.charCodeAt` is the realm's, else -1 (the call as written
/// is to be made). Runs no code of the program and reads no frame.
pub unsafe extern "C" fn str_code_at(x: u64, ix: u64) -> i32 {
    unsafe { crate::interp::strcode::code_at(Value(x), Value(ix)).unwrap_or(-1) }
}
