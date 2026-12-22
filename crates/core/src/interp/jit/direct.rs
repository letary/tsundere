//! Direct calls: compiled code entering a compiled callee itself (the call sites' caches, the
//! functions compiled for their callers, a call that did not end at a return).

use super::*;

// ---------------------------------------------------------------------------------------------
// Direct calls: compiled code entering a compiled callee itself

/// A call site of compiled code that may enter its callee's compiled code itself (codegen,
/// "Calls"): its cache (the entry of the callee it last entered directly, which the next call
/// compares its callee's with), and its arguments. Lives as long as the code.
#[repr(C)]
pub struct Site {
    pub seen: usize,
    pub nargs: usize,
}

/// `Site::seen` before the site's first call: no entry's address (code is aligned), not 0, which
/// a closure without compiled code has, and not below `SITE_OFF`.
pub const SITE_EMPTY: usize = 9;
/// `Site::seen` once the site's first callee was one no direct call enters (a native function, a
/// function without compiled code, one whose parameters are not the call's arguments), or for a
/// site whose callee is known: the site goes to the VM, or to a host function's fast entry
/// (`codegen`, `host_call`), without looking at its callee for an entry again.
pub const SITE_NEVER: usize = 3;
/// `Site::seen` of a `SITE_NEVER` site whose callee then was no host function with a fast entry
/// (a builtin, a host function of no `host::FastCall`, a JS function): it goes to the VM's call
/// with no look at its callee at all.
pub const SITE_VM: usize = 7;
/// What the direct guard compares `Site::seen` with: below it are `SITE_NEVER` and `SITE_VM`,
/// and no entry's address or `SITE_EMPTY`.
pub const SITE_OFF: usize = 8;
/// `Site::seen` of a site that entered the compiled code of one function directly and then met a
/// closure of another that a direct call may enter: compiled code then tests each callee as
/// `direct_entry` does (a closure with an entry, its parameters the call's arguments, no generator
/// or async function) and enters what passes, instead of comparing it with one entry. A
/// polymorphic site (a method of several classes) so stays in compiled code; before, each change
/// of callee refilled the site and went through the VM.
pub const SITE_POLY: usize = 11;
const _: () = assert!(
    SITE_NEVER < SITE_OFF && SITE_VM < SITE_OFF && SITE_EMPTY >= SITE_OFF && SITE_EMPTY % 2 == 1 && SITE_POLY >= SITE_OFF && SITE_POLY % 2 == 1 && SITE_POLY != SITE_EMPTY
);

/// The cache of `site` (`Site`) after its guard missed on the callee `f`: `f`'s entry when a direct
/// call can enter it and the site entered none yet (`direct_entry`), `SITE_POLY` when it entered
/// another one, `SITE_NEVER` when the site's first callee is one it cannot (a site that entered one
/// directly keeps it). A closure of a function the JIT has not compiled yet (`lazy_entry`) leaves
/// the site as it is: its calls count toward its compile, and the site records its code then. The
/// call goes through the VM (`call`).
///
/// # Safety
///
/// `site` is a compiled call's; `f` a live value.
pub unsafe extern "C" fn fill_site(site: *mut Site, f: u64) {
    unsafe {
        match direct_entry(Value(f), (*site).nargs) {
            Some(e) if (*site).seen == SITE_EMPTY => (*site).seen = e,
            Some(e) if (*site).seen != e && (*site).seen >= SITE_OFF => (*site).seen = SITE_POLY,
            Some(_) => {}
            None if (*site).seen == SITE_EMPTY && !waiting(Value(f)) && !callee_pending(Value(f), (*site).nargs) => (*site).seen = SITE_NEVER,
            None => {}
        }
    }
}

/// Whether `f`, called with `nargs` arguments from compiled code, is a closure without code of a
/// function the JIT left interpreted that `JIT_COMPILE_CALLEE` may still compile: one a direct call
/// could enter (its parameters the arguments, no rest parameter, no generator or async function).
/// The VM's call counts it (`callee_compile`), and a site that met it stays as it is.
pub(super) unsafe fn callee_pending(f: Value, nargs: usize) -> bool {
    unsafe {
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_CLOSURE {
            return false;
        }
        let cl = f.ptr::<Closure>();
        let p = (*cl).proto;
        !p.is_null() && (*cl).direct.is_none() && (*p).jit_tried && !(*p).jit_callee_tried && callee_direct(&*p) && (*cl).obj.hdr.a as usize == nargs
    }
}

/// The closure `cl`, which has no code a compiled caller enters (`Closure::direct`), entered with
/// `nargs` arguments by a call compiled code makes through the VM (`enter`: a call, an accessor): a
/// function the JIT left interpreted (no typed code, or too little) is counted, and at
/// `JIT_CALLEE_CALLS` the JIT is asked to compile it for its compiled callers
/// (`JIT_COMPILE_CALLEE`: a small function, whatever its instructions). The closure, and any other
/// of the function met later, takes the code as its `direct`; a call site then enters it itself
/// (`direct_entry`). The interpreter's calls read `Closure::entry`, which stays empty: interpreted,
/// such a function runs as fast, without the cost of entering and leaving compiled code (`(v) =>
/// v.x ?? v[0]` from an interpreted loop: 18.2 ns interpreted, 19.8 through its compiled code).
#[cold]
pub(super) unsafe fn callee_compile(cl: *mut Closure, nargs: usize) {
    unsafe {
        let p = (*cl).proto as *mut Proto;
        if p.is_null() || !(*p).jit_tried {
            return;
        }
        if (*p).jit_callee_tried {
            (*cl).direct = (*p).jit_callee;
            return;
        }
        let compile = crate::vm::JIT_COMPILE_CALLEE;
        let (true, Some(compile)) = ((*p).jit_entry.is_none() && callee_direct(&*p) && (*cl).obj.hdr.a as usize == nargs, compile) else { return };
        (*p).jit_calls = (*p).jit_calls.saturating_add(1);
        if (*p).jit_calls < crate::vm::JIT_CALLEE_CALLS {
            return;
        }
        (*p).jit_callee_tried = true;
        (*p).jit_callee = compile(p);
        (*cl).direct = (*p).jit_callee;
    }
}

/// Whether compiled code's calls of `p`, which the JIT left interpreted, enter code compiled for
/// them, or may still get it compiled (`callee_compile`): the planner does not count such a call
/// as a nested run of the interpreter.
pub fn callee_direct(p: &Proto) -> bool {
    // SAFETY: written once, before any VM runs.
    let hook = unsafe { crate::vm::JIT_COMPILE_CALLEE };
    let plain = !p.rest && p.flags & (crate::func::GENERATOR | crate::func::ASYNC) == 0;
    hook.is_some() && plain && (!p.jit_callee_tried || p.jit_callee.is_some())
}

/// Whether `f` is a closure whose function the JIT waits to compile (`lazy_entry`).
pub(super) unsafe fn waiting(f: Value) -> bool {
    unsafe {
        f.is_object()
            && (*f.ptr::<Header>()).kind == KIND_CLOSURE
            && (*f.ptr::<Closure>()).entry.map(|e| e as usize) == Some(lazy_entry as *const () as usize)
            && !(*(*f.ptr::<Closure>()).proto).jit_tried
    }
}

/// The compiled code of a closure whose function the JIT waits to compile (`Proto::jit_wait`): it
/// counts the call, and at the count the JIT waits for compiles the function (`JIT_COMPILE`); then
/// the closure takes the function's code (none: the JIT refused it), which runs this call. Before
/// that it does nothing (`JIT_LEAVE`): the interpreter runs the frame. Any call that enters a
/// closure's code may enter this one, a direct call of compiled code too: a frame built for the
/// function's code is one for this. (`direct_entry` gives no direct call this entry: a direct call
/// that met `JIT_LEAVE` would leave its caller's compiled code.)
///
/// # Safety
///
/// As any `JitEntry`: the frame at `base` was built for a closure of a function of a loaded module.
pub unsafe extern "C" fn lazy_entry(base: *mut Value, vm: *mut Vm) -> u32 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        let p = (*cl).proto as *mut Proto;
        if !(*p).jit_tried {
            (*p).jit_calls = (*p).jit_calls.saturating_add(1);
            if (*p).jit_calls < (*p).jit_wait {
                return crate::object::JIT_LEAVE;
            }
            (*p).jit_tried = true;
            let compile = crate::vm::JIT_COMPILE;
            (*p).jit_entry = compile.and_then(|c| c(p));
        }
        (*cl).entry = (*p).jit_entry;
        (*cl).direct = (*p).jit_entry;
        match (*p).jit_entry {
            Some(e) => e(base, vm),
            None => crate::object::JIT_LEAVE,
        }
    }
}

/// The entry a direct call of `f` with `nargs` arguments enters: `f`'s compiled code when `f` is a
/// closure of a function that takes exactly `nargs` parameters (none to fill, none to gather, no
/// argument past them to release) and makes its returns itself (not a generator or an async
/// function); `None` for anything else, which the VM's call makes.
///
/// # Safety
///
/// `f` is a live value.
pub unsafe fn direct_entry(f: Value, nargs: usize) -> Option<usize> {
    unsafe {
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_CLOSURE {
            return None;
        }
        let cl = f.ptr::<Closure>();
        let p = (*cl).proto;
        // A closure made before its function was compiled for its callers (`callee_compile`).
        if (*cl).direct.is_none() && !p.is_null() {
            (*cl).direct = (*p).jit_callee;
        }
        let mut entry = (*cl).direct?;
        // A closure made while the JIT waited: the function's code once it has some.
        if entry as usize == lazy_entry as *const () as usize {
            if !(*p).jit_tried {
                return None;
            }
            (*cl).entry = (*p).jit_entry;
            (*cl).direct = (*p).jit_entry;
            entry = (*p).jit_entry?;
        }
        let plain = !p.is_null() && !(*p).rest && (*p).flags & (crate::func::GENERATOR | crate::func::ASYNC) == 0;
        (plain && (*cl).obj.hdr.a as usize == nargs).then_some(entry as usize)
    }
}

/// The address of `lazy_entry`, which a polymorphic direct call site does not enter
/// (codegen, `direct`).
pub fn lazy_entry_at() -> usize {
    lazy_entry as *const () as usize
}

/// A direct call's callee (codegen, "Direct calls"), whose frame compiled code built above its
/// own registers at `up` (the callee slot holding the callee without a count of its own, the links
/// not written), did not make its return itself: its code returned `r`, an instruction to go on
/// at or one that raised. The frame becomes one the interpreter can run and unwind (the links: it
/// returns to `JIT_RET`; the slot's count, which its return or the unwinder gives back) and the
/// call is finished as `call` finishes one (`entered`): the result in the slot at `up`
/// (`CALL_DONE`), or the exception pending (`CALL_THREW`).
pub unsafe extern "C" fn finish_up(vm: *mut Vm, base: *mut Value, up: *mut Value, r: u32) -> u32 {
    unsafe {
        incref_if_heap(*up);
        // The links, which the direct call did not write: a dead register of an interpreted frame
        // further out may lie there (`clear_slots`), released as `set` releases what it replaces.
        set(up.add(1), Value::raw_ptr(&raw const crate::interp::base::JIT_RET[0]));
        set(up.add(2), Value::raw_ptr(base));
        entered(vm, up, r)
    }
}

/// An inlined body (the JIT's "Inlined callees": a callee's instructions compiled into its
/// caller's code, on a frame above the caller's registers at `up` built as a direct call's is)
/// that left its compiled code before its instruction `r` (or with what it raised: `JIT_THROW`):
/// the frame handed to the interpreter and the call finished, as `finish_up` does for a direct
/// call. The code that left is its caller's, which counts its own exits: the callee's function is
/// told nothing (`JIT_LEFT`).
pub unsafe extern "C" fn finish_inline(vm: *mut Vm, base: *mut Value, up: *mut Value, r: u32) -> u32 {
    unsafe {
        incref_if_heap(*up);
        set(up.add(1), Value::raw_ptr(&raw const crate::interp::base::JIT_RET[0]));
        set(up.add(2), Value::raw_ptr(base));
        entered_by(vm, up, r, false)
    }
}

/// The counters of the `profile` feature a call of JS by compiled code adds one to (`profile.rs`:
/// JS calls, and those made by compiled code); `None` in any other build.
pub fn profile_counters() -> Option<[*mut u64; 2]> {
    #[cfg(feature = "profile")]
    {
        Some([crate::profile::JS.as_ptr(), crate::profile::COMPILED.as_ptr()])
    }
    #[cfg(not(feature = "profile"))]
    None
}

/// The two words of the `profile` feature compiled code keeps up to date with what it does
/// (`profile.rs`, `JIT` and `JIT_HELP`): the first its own function's address while it is the
/// innermost compiled frame (`PROF_HOST` around a host function it calls itself), the second
/// `PROF_HELP`, the pc and the opcode around a call of the VM, 0 otherwise; `None` in any other
/// build.
pub fn profile_jit() -> Option<[*mut u64; 2]> {
    #[cfg(feature = "profile")]
    {
        Some(crate::profile::jit_words())
    }
    #[cfg(not(feature = "profile"))]
    None
}
/// `JIT_HELP`'s mark of a helper, over the pc (from bit 8) and the opcode; `profile::J_HOST`.
pub const PROF_HELP: u64 = 1 << 40;
pub const PROF_HOST: u64 = 2 << 56;

/// The function `f` of `p`'s module is a typed function, which a module slot of type `Fn(f)`
/// holds: the slot `slot` of `p`'s module, when it is one (`SlotTy::Fn`). The verifier proves that
/// such a slot holds a closure of `f` or undefined, so a call through it calls `f`.
pub fn slot_function(p: &Proto, slot: usize) -> Option<*mut Proto> {
    match p.slot_type(slot)? {
        crate::vm::SlotTy::Fn(f) => Some(module_proto(p, f as usize) as *mut Proto),
        _ => None,
    }
}

/// A host function compiled code calls itself, read from its `HostFn` when the caller is compiled:
/// its fast entry (`host::FastCall`), its data, and its signature (null when it declares none),
/// which has the raw entry (`Signature::raw`).
#[derive(Clone, Copy, Debug)]
pub struct HostTarget {
    pub fast: Option<crate::host::FastCall>,
    pub data: usize,
    pub signature: *const crate::host::Signature,
}

/// The host function an import's slot holds (`SlotTy::Host`, `imports.rs`), as compiled code calls
/// it: `None` when the slot holds no host function now (an optional import the host lacks). What
/// the slot holds from its link on is that function or, once its context is freed, undefined:
/// compiled code tests the slot for an object once, and the rest is constant.
pub fn import_target(p: &Proto, slot: usize) -> Option<HostTarget> {
    if !matches!(p.slot_type(slot)?, crate::vm::SlotTy::Host(_)) {
        return None;
    }
    let v = module_slot_value(p, slot);
    // SAFETY: the slot's value is alive while the module is; a native's `HostFn` while it is.
    unsafe {
        if !v.is_object() || (*v.ptr::<Header>()).kind != KIND_NATIVE {
            return None;
        }
        let host = (*v.ptr::<Native>()).host;
        (!host.is_null()).then(|| HostTarget { fast: (*host).fast, data: (*host).data as usize, signature: (*host).signature })
    }
}

/// Whether an import's slot holds its host function now: `None` for a slot that is no import's.
/// What a test of the slot's value answers from the link on (the function, or undefined for an
/// optional import the host lacks), until its context is freed.
pub fn import_present(p: &Proto, slot: usize) -> Option<bool> {
    matches!(p.slot_type(slot)?, crate::vm::SlotTy::Host(_)).then(|| import_target(p, slot).is_some())
}

/// The result compiled code got from a `CallI`'s fast entry (owned), as its representation `rep`
/// says (`calls::calli_result`): the value's bits, or `EXCEPTION` (a TypeError pending) for one of
/// no number where one is due.
pub unsafe extern "C" fn calli_result(vm: *mut Vm, r: u64, rep: u32) -> u64 {
    unsafe { crate::interp::calls::calli_result(vm, Value(r), rep).0 }
}

/// Whether `JIT_COMPILE` was asked for `p` yet, and the entry it gave.
pub fn compiled(p: &Proto) -> (bool, Option<crate::object::JitEntry>) {
    (p.jit_tried, p.jit_entry)
}

/// The code new closures of `p` get from now on: what the JIT compiled it to again (`JIT_LEFT`).
/// The closures and the call sites that hold the code it had enter that code still, which goes on
/// to the new one itself (its first instructions: codegen, `run`).
///
/// # Safety
///
/// `p` is a live proto the JIT compiled before.
pub unsafe fn replace_compiled(p: *mut Proto, entry: crate::object::JitEntry) {
    unsafe { (*p).jit_entry = Some(entry) }
}

/// Records that `p` is compiled (or cannot be): what the JIT records of `p` when it compiled `p`
/// before its first call (a typed function its compiled callers call directly). Closures of `p`
/// made while the JIT waited take the code at their next call (`lazy_entry`).
///
/// # Safety
///
/// `p` is a live proto the JIT was not asked for yet (`jit_tried` false).
pub unsafe fn set_compiled(p: *mut Proto, entry: Option<crate::object::JitEntry>) {
    unsafe {
        (*p).jit_tried = true;
        (*p).jit_entry = entry;
    }
}

/// Frees the cell of `v`, whose last count compiled code has just given back (`decref`'s other
/// half).
///
/// # Safety
///
/// `v` is a heap value with a count of 0.
pub unsafe extern "C" fn free(v: u64) {
    unsafe { crate::object::free_object(Value(v).ptr::<Header>() as *mut Header) }
}

/// Where the lowest native stack address a nested run may reach is (`Runtime::stack_limit`), and the
/// margin compiled code keeps above it for its own calls (`native_stack_low`).
pub fn stack_limit_at() -> *const usize {
    unsafe { &raw const (*rt::rt()).stack_limit }
}
pub const STACK_RESERVE: usize = NATIVE_RESERVE;

/// Where `JIT_RET` is: the return address of a call compiled code makes (a raw pointer).
pub fn jit_ret() -> usize {
    (&raw const crate::interp::base::JIT_RET[0]) as usize
}
