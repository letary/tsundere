//! The C API: `include/tsundere.h` over the VM's embedding doors (`tsundere_core::host`), the builtin
//! contract (`tsundere_core::native::Cx`) and the layer `tsundere-vm`'s Rust API is written with
//! (`tsundere_vm::shared`: the VM made, programs loaded and compiled, buffers, accessors), so that
//! the two APIs do the same things the same way. The header is the documentation of every
//! function here; the comments below say only what the header does not.
//!
//! A value crosses as its 64-bit word. An owned word is a `Handle` given up (`into_bits`); a
//! borrowed one is seen as a handle in place (`borrow`). A throw is the word `EXCEPTION`, with
//! the value pending in the VM, which is what `Cx`'s `Err(Throw)` already means.

#![allow(clippy::missing_safety_doc)]

use core::ffi::{CStr, c_char, c_int, c_void};
use std::borrow::Cow;
use tsundere_core::Vm;
use tsundere_core::host::{self, EXCEPTION, Finalizer, HostCall, HostFn, borrow, borrow_all, into_bits};
use tsundere_core::imports::LinkError;
use tsundere_core::vm::NotRun;
use tsundere_core::native::{Cx, ErrorKind, Handle, Name, Throw};
use tsundere_vm::shared;

#[allow(non_camel_case_types)]
pub type tsun_value = u64;

/// A context of the C API: one context of the VM, a handle of the shared layer's
/// (`shared::CContext`), so that a context the Rust API made has one too (`interop`). The VM owns
/// nothing of it; the handles are never freed (a few words each), so one a host function still
/// holds stays good.
pub use shared::CContext as Context;

/// Runs `f` with a `Cx` in the handle's context.
unsafe fn enter<R>(w: *mut Context, f: impl FnOnce(&mut Cx) -> R) -> R {
    unsafe { (*(*w).vm).enter_in((*w).id, f) }
}

/// The handle of a context (`shared::c_handle`): made once per context, by the C API or the Rust
/// API, whichever asks first.
fn handle(vm: *mut Vm, id: u32) -> *mut Context {
    unsafe { shared::c_handle(vm, id) }
}

#[allow(non_camel_case_types)]
pub type tsun_rejection = shared::CRejection;

/// The listener is the shared layer's: on a VM that the Rust API runs too, the engine's listener
/// is called before this one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_rejection_hook(ctx: *mut Context, hook: Option<tsun_rejection>, data: *mut c_void) {
    unsafe { shared::set_c_rejection((*ctx).vm, hook.map(|h| (h, data))) };
}

fn out(r: Result<Handle, Throw>) -> tsun_value {
    match r {
        Ok(h) => into_bits(h),
        Err(_) => EXCEPTION,
    }
}

fn status<T>(r: Result<T, Throw>) -> c_int {
    match r {
        Ok(_) => 0,
        Err(_) => -1,
    }
}

/// `len` bytes of UTF-8 as text; a broken sequence becomes U+FFFD.
unsafe fn text<'a>(p: *const c_char, len: usize) -> Cow<'a, str> {
    if p.is_null() {
        return Cow::Borrowed("");
    }
    String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p as *const u8, len) })
}

unsafe fn c_text<'a>(p: *const c_char) -> Cow<'a, str> {
    if p.is_null() { Cow::Borrowed("") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy() }
}

unsafe fn args<'a>(argc: c_int, argv: *const tsun_value) -> &'a [Handle] {
    if argc <= 0 || argv.is_null() { &[] } else { unsafe { borrow_all(core::slice::from_raw_parts(argv, argc as usize)) } }
}

fn kind(k: c_int) -> ErrorKind {
    shared::error_kind(shared::error_kind_of(k))
}

// ---------------------------------------------------------------------------------------------
// The VM

#[unsafe(no_mangle)]
pub extern "C" fn tsun_new() -> *mut Context {
    match shared::new_vm() {
        Some(vm) => handle(Box::into_raw(vm), 0),
        None => core::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_context_new(ctx: *mut Context) -> *mut Context {
    unsafe { handle((*ctx).vm, (*(*ctx).vm).new_context()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_context_free(ctx: *mut Context) {
    unsafe { (*(*ctx).vm).free_context((*ctx).id) };
}

/// A VM the Rust API made (`tsundere_vm::Engine`) is not the C API's to free: its engine frees it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_free(ctx: *mut Context) {
    let vm = unsafe { (*ctx).vm };
    if !shared::engine_owns(vm) {
        drop(unsafe { Box::from_raw(vm) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_stack_budget(ctx: *mut Context, bytes: usize) {
    unsafe { (*(*ctx).vm).set_stack_budget(bytes) };
}

/// The host's out-of-memory handler, a `tsun_out_of_memory` (null: none), which the engine's
/// handler (`c_out_of_memory`) calls.
static OUT_OF_MEMORY: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

#[allow(non_camel_case_types)]
pub type tsun_out_of_memory = unsafe extern "C" fn(bytes: usize);

fn c_out_of_memory(bytes: usize) {
    let p = OUT_OF_MEMORY.load(core::sync::atomic::Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: only `tsun_set_out_of_memory_handler` stores here, a `tsun_out_of_memory`.
        unsafe { core::mem::transmute::<*mut c_void, tsun_out_of_memory>(p)(bytes) };
    }
}

// ---- the engine's build

/// `tsun_info` of the header: the same fields in the same order.
#[repr(C)]
pub struct tsun_info {
    version: *const c_char,
    bytecode: u32,
    opcodes: u32,
    optimized: c_int,
    tail_dispatch: c_int,
    jit: c_int,
    jit_unavailable: *const c_char,
    compiler: c_int,
    diagnostics: *const c_char,
}

/// The last answer of `tsun_engine_info` / `tsun_engine_info_text` on this thread, with the
/// strings its pointers point into: kept until the next call (the header's promise).
struct Answer {
    _strings: Vec<std::ffi::CString>,
    info: tsun_info,
    text: std::ffi::CString,
}

thread_local! {
    static ANSWER: core::cell::RefCell<Option<Answer>> = const { core::cell::RefCell::new(None) };
}

/// Builds this thread's answer anew (the JIT's state may have changed since the last one) and
/// hands `pick` a view of it.
fn answer<R>(pick: impl FnOnce(&Answer) -> R) -> R {
    use tsundere_vm::Jit;
    let i = tsundere_vm::info();
    let c = |s: &str| std::ffi::CString::new(s.replace('\0', "")).unwrap_or_default();
    let version = c(i.version);
    let diagnostics = c(&i.diagnostics.join(", "));
    let (jit, why) = match i.jit {
        Jit::NotBuilt => (0, None),
        Jit::Off => (1, None),
        Jit::On => (2, None),
        Jit::Unavailable(why) => (3, Some(c(why))),
        _ => (-1, None),   // a state of a newer engine than this API: the header names none
    };
    let info = tsun_info {
        version: version.as_ptr(),
        bytecode: i.bytecode,
        opcodes: i.opcodes,
        optimized: i.optimized as c_int,
        tail_dispatch: matches!(i.dispatch, tsundere_vm::Dispatch::Tail) as c_int,
        jit,
        jit_unavailable: why.as_ref().map_or(core::ptr::null(), |w| w.as_ptr()),
        compiler: i.compiler as c_int,
        diagnostics: diagnostics.as_ptr(),
    };
    // The CStrings' buffers stay where they are when the strings move into the vector.
    let strings = [Some(version), Some(diagnostics), why].into_iter().flatten().collect();
    let text = c(&i.to_string());
    ANSWER.with(|a| pick(a.borrow_mut().insert(Answer { _strings: strings, info, text })))
}

#[unsafe(no_mangle)]
pub extern "C" fn tsun_engine_info() -> *const tsun_info {
    answer(|a| &a.info as *const tsun_info)
}

#[unsafe(no_mangle)]
pub extern "C" fn tsun_engine_info_text() -> *const c_char {
    answer(|a| a.text.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn tsun_set_out_of_memory_handler(handler: Option<tsun_out_of_memory>) {
    OUT_OF_MEMORY.store(handler.map_or(core::ptr::null_mut(), |f| f as *mut c_void), core::sync::atomic::Ordering::Release);
    tsundere_core::vm::set_out_of_memory_handler(handler.map(|_| c_out_of_memory as fn(usize)));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_adopt_thread(ctx: *mut Context) {
    unsafe { (*(*ctx).vm).adopt_thread() };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_eval(ctx: *mut Context, source: *const c_char, len: usize, filename: *const c_char) -> tsun_value {
    unsafe {
        let code = if source.is_null() { &[][..] } else { core::slice::from_raw_parts(source as *const u8, len) };
        let module = match shared::load(code, &c_text(filename)) {
            Ok(m) => m,
            Err(msg) => {
                refused(ctx, REFUSED_LOAD, None);
                return enter(ctx, |cx| out(Err(cx.error(ErrorKind::Syntax, &msg))));
            }
        };
        let (id, vm) = ((*ctx).id, &mut *(*ctx).vm);
        // The refusal is written once the call is over: a call the program made through this
        // handle has written its own by then.
        match vm.eval_in(id, module) {
            Ok(v) => {
                refused(ctx, RAN, None);
                into_bits(v)
            }
            Err((e, why)) => {
                match why {
                    Some(NotRun::Link(link)) => refused(ctx, REFUSED_LINK, Some(link)),
                    Some(NotRun::Refused(_)) => refused(ctx, REFUSED_LOAD, None),
                    None => refused(ctx, RAN, None),
                }
                vm.set_pending(e);
                EXCEPTION
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What kept a call from running

/// `tsun_refusal`'s answers (the header's `TSUN_RAN`, ...).
const RAN: c_int = 0;
const REFUSED_LOAD: c_int = 1;
const REFUSED_LINK: c_int = 2;
const REFUSED_FREED: c_int = 3;

/// Records why the call through `ctx` that is returning ran nothing (`RAN`: it ran), and the
/// link's problems when it did not link.
unsafe fn refused(ctx: *mut Context, why: c_int, link: Option<LinkError>) {
    unsafe {
        (*ctx).refusal = why;
        if why == REFUSED_LINK {
            (*ctx).link = link.map(Box::new);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_refusal(ctx: *mut Context) -> c_int {
    unsafe { (*ctx).refusal }
}

#[allow(non_camel_case_types)]
pub type tsun_link_problem = unsafe extern "C" fn(user: *mut c_void, kind: c_int, bridge: *const c_char, function: *const c_char, message: *const c_char);

/// The names and the line are made NUL-terminated for the call (a NUL inside one, which no name
/// a program can import holds, ends it there). The problems are copied first: the callback may
/// call into the VM, and a `tsun_eval` there replaces them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_link_problems(ctx: *mut Context, problem: Option<tsun_link_problem>, user: *mut c_void) -> c_int {
    unsafe {
        if (*ctx).refusal != REFUSED_LINK {
            return 0;
        }
        let Some(link) = (*ctx).link.as_deref().cloned() else { return 0 };
        let c = |s: &str| std::ffi::CString::new(s.split('\0').next().unwrap_or_default()).unwrap_or_default();
        if let Some(problem) = problem {
            for p in &link.problems {
                let (bridge, message) = (c(&p.bridge), c(&p.message));
                let function = p.function.as_deref().map(c);
                problem(user, p.kind as c_int, bridge.as_ptr(), function.as_ref().map_or(core::ptr::null(), |f| f.as_ptr()), message.as_ptr());
            }
        }
        link.problems.len().min(c_int::MAX as usize) as c_int
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_compile(source: *const c_char, len: usize, filename: *const c_char, out_len: *mut usize) -> *mut u8 {
    unsafe {
        let bytes = shared::compile_file(&text(source, len), &c_text(filename));
        // The message in place of the file when there is none: the caller tells by the result.
        let (ok, bytes) = match bytes {
            Ok(b) => (true, b),
            Err(msg) => (false, msg.into_bytes()),
        };
        // The length in front of the bytes, so that `tsun_bytes_free` needs the pointer only.
        let mut block = Vec::with_capacity(bytes.len() + 16);
        block.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        block.extend_from_slice(&(ok as u64).to_le_bytes());
        block.extend_from_slice(&bytes);
        *out_len = bytes.len();
        let p = Box::into_raw(block.into_boxed_slice()) as *mut u8;
        p.add(16)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bytecode_fits(bytes: *const u8, len: usize) -> c_int {
    unsafe { (!bytes.is_null() && tsundere_core::bytecode::fits(core::slice::from_raw_parts(bytes, len))) as c_int }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bytecode_preamble(bytes: *const u8, len: usize, out_len: *mut usize) -> *const c_char {
    unsafe {
        if bytes.is_null() {
            return core::ptr::null();
        }
        match tsundere_core::bytecode::preamble(core::slice::from_raw_parts(bytes, len)) {
            Some(p) => {
                *out_len = p.len();
                p.as_ptr() as *const c_char
            }
            None => core::ptr::null(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_compiled(bytes: *const u8) -> c_int {
    unsafe { (bytes.sub(8) as *const u64).read_unaligned() as c_int }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bytes_free(bytes: *mut u8) {
    unsafe {
        if bytes.is_null() {
            return;
        }
        let start = bytes.sub(16);
        let len = (start as *const u64).read_unaligned() as usize + 16;
        drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(start, len)));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_run_job(ctx: *mut Context) -> c_int {
    unsafe {
        let vm = &mut *(*ctx).vm;
        match vm.run_one_job() {
            None => 0,
            Some(Ok(())) => 1,
            Some(Err(e)) => {
                vm.set_pending(e);
                -1
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_enqueue_job(ctx: *mut Context, f: tsun_value, argc: c_int, argv: *const tsun_value) -> c_int {
    unsafe {
        enter(ctx, |cx| {
            let job: Vec<Handle> = core::iter::once(borrow(&f)).chain(args(argc, argv)).cloned().collect();
            status(shared::enqueue_job(cx, job))
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_collect(ctx: *mut Context, cells: *mut usize) -> usize {
    unsafe {
        let c = (*(*ctx).vm).collect();
        if !cells.is_null() {
            *cells = c.cells;
        }
        c.freed
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_auto_collect(ctx: *mut Context, headroom: i64) {
    unsafe { (*(*ctx).vm).set_auto_collect(usize::try_from(headroom).ok()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_heap_bytes(ctx: *mut Context) -> usize {
    unsafe { (*(*ctx).vm).heap_bytes() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_cell_counts(allocated: *mut u64, freed: *mut u64) {
    let (a, f) = tsundere_core::rt::cell_counts();
    unsafe {
        *allocated = a as u64;
        *freed = f as u64;
    }
}

// ---------------------------------------------------------------------------------------------
// Ownership

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_dup(v: tsun_value) -> tsun_value {
    into_bits(unsafe { borrow(&v) }.clone())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_release(v: tsun_value) {
    if v != EXCEPTION {
        unsafe { host::release(v) };
    }
}

// ---------------------------------------------------------------------------------------------
// Exceptions

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_take_exception(ctx: *mut Context) -> tsun_value {
    into_bits(unsafe { (*(*ctx).vm).take_pending() })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_throw(ctx: *mut Context, v: tsun_value) -> tsun_value {
    unsafe { (*(*ctx).vm).set_pending(host::from_bits(v)) };
    EXCEPTION
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_error(ctx: *mut Context, k: c_int, message: *const c_char) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.new_error(kind(k), &c_text(message)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_throw_error(ctx: *mut Context, k: c_int, message: *const c_char) -> tsun_value {
    unsafe { enter(ctx, |cx| out(Err(cx.error(kind(k), &c_text(message))))) }
}

// ---------------------------------------------------------------------------------------------
// What a value is

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_type(v: tsun_value) -> c_int {
    let h = unsafe { borrow(&v) };
    if h.is_undefined() {
        0
    } else if h.is_null() {
        1
    } else if h.is_bool() {
        2
    } else if h.is_number() {
        3
    } else if h.is_string() {
        4
    } else if h.is_symbol() {
        5
    } else if h.is_bigint() {
        8
    } else if h.is_callable() {
        7
    } else {
        6
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_is_array(v: tsun_value) -> c_int {
    unsafe { borrow(&v) }.is_array() as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_is_error(v: tsun_value) -> c_int {
    unsafe { borrow(&v) }.is_error() as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_strict_equals(a: tsun_value, b: tsun_value) -> c_int {
    unsafe { borrow(&a).strict_equals(borrow(&b)) as c_int }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_identity(v: tsun_value) -> *const c_void {
    host::identity(unsafe { borrow(&v) })
}

// ---------------------------------------------------------------------------------------------
// Conversions

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_boolean(v: tsun_value) -> c_int {
    unsafe { borrow(&v) }.to_boolean() as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_number(ctx: *mut Context, v: tsun_value, result: *mut f64) -> c_int {
    unsafe {
        // The usual argument is a number: no VM entry for it.
        if let Some(x) = borrow(&v).as_f64() {
            *result = x;
            return 0;
        }
        status(enter(ctx, |cx| cx.to_number(borrow(&v))).map(|x| *result = x))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_number_of(v: tsun_value) -> f64 {
    unsafe { borrow(&v) }.as_f64().unwrap_or(f64::NAN)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_string(ctx: *mut Context, v: tsun_value) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.to_string(borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_utf8(ctx: *mut Context, v: tsun_value, len: *mut usize) -> *mut c_char {
    unsafe {
        let Ok(s) = enter(ctx, |cx| cx.to_rust_string(borrow(&v))) else { return core::ptr::null_mut() };
        let mut bytes = s.into_bytes();
        if !len.is_null() {
            *len = bytes.len();
        }
        bytes.push(0);
        Box::into_raw(bytes.into_boxed_slice()) as *mut c_char
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_free_utf8(text: *mut c_char, len: usize) {
    if !text.is_null() {
        drop(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(text as *mut u8, len + 1)) });
    }
}

// ---------------------------------------------------------------------------------------------
// Making values

#[unsafe(no_mangle)]
pub extern "C" fn tsun_number(x: f64) -> tsun_value {
    into_bits(Handle::number(x))
}

#[unsafe(no_mangle)]
pub extern "C" fn tsun_boolean(b: c_int) -> tsun_value {
    into_bits(Handle::bool(b != 0))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_string(ctx: *mut Context, utf8: *const c_char, len: usize) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.string(&text(utf8, len)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_object(ctx: *mut Context) -> tsun_value {
    unsafe { enter(ctx, |cx| into_bits(cx.object())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array(ctx: *mut Context) -> tsun_value {
    unsafe { enter(ctx, |cx| into_bits(cx.array(Vec::new()))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_global(ctx: *mut Context) -> tsun_value {
    unsafe { enter(ctx, |_| into_bits(host::global())) }
}

// ---------------------------------------------------------------------------------------------
// Properties

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get(ctx: *mut Context, obj: tsun_value, name: *const c_char, len: usize) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.get(borrow(&obj), &*text(name, len)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set(ctx: *mut Context, obj: tsun_value, name: *const c_char, len: usize, v: tsun_value) -> c_int {
    unsafe { enter(ctx, |cx| status(cx.set(borrow(&obj), &*text(name, len), borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_has(ctx: *mut Context, obj: tsun_value, name: *const c_char, len: usize) -> c_int {
    unsafe { enter(ctx, |cx| shared::has(cx, borrow(&obj), &text(name, len)).map_or(-1, |b| b as c_int)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_intern(ctx: *mut Context, name: *const c_char, len: usize) -> u32 {
    unsafe { enter(ctx, |cx| cx.name(&text(name, len)).atom()) }
}

/// The name of an atom, or the TypeError for a number that is none.
fn atom(cx: &mut Cx, atom: u32) -> Result<Name, Throw> {
    Name::of_atom(atom).ok_or_else(|| cx.type_error("not an atom of tsun_intern"))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get_atom(ctx: *mut Context, obj: tsun_value, a: u32) -> tsun_value {
    unsafe { enter(ctx, |cx| out(atom(cx, a).and_then(|n| cx.get(borrow(&obj), n)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_atom(ctx: *mut Context, obj: tsun_value, a: u32, v: tsun_value) -> c_int {
    unsafe { enter(ctx, |cx| status(atom(cx, a).and_then(|n| cx.set(borrow(&obj), n, borrow(&v))))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_has_atom(ctx: *mut Context, obj: tsun_value, a: u32) -> c_int {
    unsafe {
        enter(ctx, |cx| {
            let r = atom(cx, a).and_then(|n| {
                let key = cx.name_key(n);
                cx.has_property(borrow(&obj), &key)
            });
            r.map_or(-1, |b| b as c_int)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get_index(ctx: *mut Context, obj: tsun_value, index: u32) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.get_index(borrow(&obj), index as u64))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_index(ctx: *mut Context, obj: tsun_value, index: u32, v: tsun_value) -> c_int {
    unsafe { enter(ctx, |cx| status(cx.set_index(borrow(&obj), index as u64, borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get_key(ctx: *mut Context, obj: tsun_value, key: tsun_value) -> tsun_value {
    unsafe { enter(ctx, |cx| out(cx.get_key(borrow(&obj), borrow(&key)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_key(ctx: *mut Context, obj: tsun_value, key: tsun_value, v: tsun_value) -> c_int {
    unsafe { enter(ctx, |cx| status(cx.set_key(borrow(&obj), borrow(&key), borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_keys(ctx: *mut Context, obj: tsun_value) -> tsun_value {
    unsafe {
        enter(ctx, |cx| {
            let keys = cx.own_keys(borrow(&obj));
            into_bits(cx.array(keys))
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_define_getter(ctx: *mut Context, obj: tsun_value, name: *const c_char, len: usize, getter: tsun_value) -> c_int {
    unsafe {
        enter(ctx, |cx| status(cx.string(&text(name, len)).and_then(|key| shared::define_accessor(cx, borrow(&obj), &key, Some(borrow(&getter)), None, true))))
    }
}

// ---------------------------------------------------------------------------------------------
// Calls

/// `Err` (the error pending) when `f` is a JS function of a context the host has freed: a late
/// call, not run (`shared::freed_context_of`).
unsafe fn not_late(ctx: *mut Context, cx: &mut Cx, f: &Handle) -> Result<(), Throw> {
    match unsafe { shared::freed_context_of((*ctx).vm, f) } {
        Some(_) => Err(cx.error(ErrorKind::Error, shared::FREED_CONTEXT)),
        None => Ok(()),
    }
}

/// `call` of `f` unless it is late (`not_late`), the refusal written once the call is over (a
/// call made through `ctx` while it ran has written its own by then).
unsafe fn call_or_refuse(ctx: *mut Context, f: &Handle, call: impl FnOnce(&mut Cx) -> Result<Handle, Throw>) -> tsun_value {
    unsafe {
        let (r, late) = enter(ctx, |cx| match not_late(ctx, cx, f) {
            Ok(()) => (out(call(cx)), false),
            Err(e) => (out(Err(e)), true),
        });
        refused(ctx, if late { REFUSED_FREED } else { RAN }, None);
        r
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_call(ctx: *mut Context, f: tsun_value, this: tsun_value, argc: c_int, argv: *const tsun_value) -> tsun_value {
    unsafe {
        let f = borrow(&f);
        call_or_refuse(ctx, f, |cx| cx.call(f, borrow(&this), args(argc, argv)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_construct(ctx: *mut Context, ctor: tsun_value, argc: c_int, argv: *const tsun_value) -> tsun_value {
    unsafe {
        let f = borrow(&ctor);
        call_or_refuse(ctx, f, |cx| cx.construct(f, args(argc, argv), f))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_function_context(ctx: *mut Context, f: tsun_value) -> *mut Context {
    unsafe {
        match host::function_context(borrow(&f)) {
            Some(id) => handle((*ctx).vm, id),
            None => core::ptr::null_mut(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_context_live(ctx: *mut Context) -> c_int {
    unsafe { shared::context_live((*ctx).vm, (*ctx).id) as c_int }
}

// ---------------------------------------------------------------------------------------------
// Native functions and objects with a pointer

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_function(
    ctx: *mut Context,
    name: *const c_char,
    length: c_int,
    call: HostCall,
    data: *mut c_void,
    magic: i32,
    finalizer: Option<Finalizer>,
) -> tsun_value {
    unsafe {
        let name = c_text(name);
        // A function's shape is its context's (`Function.prototype`).
        enter(ctx, |_| into_bits(host::function(&name, length.clamp(0, 255) as u8, HostFn { context: ctx as *mut c_void, call, data, magic, finalizer, signature: core::ptr::null(), fast: None })))
    }
}

// ---------------------------------------------------------------------------------------------
// Typed functions and bridges

/// A `tsun_typedesc` of the header.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct tsun_typedesc {
    kind: u8,
    elem: u8,
    optional: u8,
}

/// A `tsun_signature` of the header.
#[repr(C)]
#[allow(non_camel_case_types)]
pub struct tsun_signature {
    params: *const tsun_typedesc,
    nparams: c_int,
    result: tsun_typedesc,
    required: c_int,
    flags: c_int,
    raw: *const c_void,
}

/// The header's `TSUN_SIG_NO_THIS`.
const SIG_NO_THIS: c_int = 8;

/// A typed C function's cell (`HostFn::data`): what the C function was made with, and its
/// signature, which its `HostFn` points to. Its first word is the C function's `data`, which the
/// raw entry reads there (the header's `raw`).
#[repr(C)]
struct Typed {
    data: *mut c_void,
    call: HostCall,
    context: *mut c_void,
    magic: i32,
    finalizer: Option<Finalizer>,
    _params: Box<[host::TypeDesc]>,
    signature: host::Signature,
}

/// `HostFn::call` of a typed C function: the C function, with its own data.
unsafe extern "C" fn typed_call(_: *mut c_void, data: *mut c_void, _: i32, this: u64, argc: i32, argv: *const u64) -> u64 {
    // SAFETY: the cell `tsun_function_typed` made, alive while its function is.
    unsafe {
        let t = &*(data as *const Typed);
        (t.call)(t.context, t.data, t.magic, this, argc, argv)
    }
}

/// The fast entry of a typed C function that reads no `this` (`TSUN_SIG_NO_THIS`): the VM made
/// enterable (`Vm::native_call_at`), then the C function on the arguments as they are.
unsafe extern "C" fn typed_fast(data: *mut c_void, argv: *const u64, argc: usize) -> u64 {
    // SAFETY: as `typed_call`; the context handle's VM is the one calling.
    unsafe {
        let t = &*(data as *const Typed);
        (*(*(t.context as *mut Context)).vm).native_call_at(argv, argc);
        (t.call)(t.context, t.data, t.magic, host::bits(&Handle::undefined()), argc as i32, argv)
    }
}

/// Frees a typed C function's cell, after the C finalizer.
unsafe extern "C" fn typed_drop(data: *mut c_void) {
    // SAFETY: the box `tsun_function_typed` made, freed once.
    unsafe {
        let t = Box::from_raw(data as *mut Typed);
        if let Some(f) = t.finalizer {
            f(t.data);
        }
    }
}

/// The host's type of a `tsun_typedesc` (a parameter's, or the result's), or why it is none.
fn type_of(t: tsun_typedesc) -> Result<host::TypeDesc, String> {
    let Some(&kind) = tsundere_core::imports::DECLARED.get(t.kind as usize) else { return Err(format!("the type kind {}", t.kind)) };
    let elem = if kind == host::TypeKind::View { t.elem } else { 0 };
    Ok(host::TypeDesc { kind, elem, flags: if t.optional != 0 { host::TypeDesc::OPTIONAL } else { 0 } })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_function_typed(
    ctx: *mut Context,
    name: *const c_char,
    length: c_int,
    call: HostCall,
    data: *mut c_void,
    magic: i32,
    finalizer: Option<Finalizer>,
    sig: *const tsun_signature,
) -> tsun_value {
    unsafe {
        let s = &*sig;
        let made: Result<(Vec<host::TypeDesc>, host::TypeDesc), String> = (|| {
            if !(0..=255).contains(&s.nparams) {
                return Err(format!("{} parameters", s.nparams));
            }
            let n = s.nparams as usize;
            let given = if n == 0 || s.params.is_null() { &[][..] } else { core::slice::from_raw_parts(s.params, n) };
            let params = given.iter().map(|t| type_of(*t)).collect::<Result<Vec<_>, _>>()?;
            let result = type_of(s.result)?;
            // What a program can declare is what it can be held to (`imports::ImportSig::check`).
            tsundere_core::imports::ImportSig { params: params.clone(), result }.check()?;
            Ok((params, result))
        })();
        let (params, result) = match made {
            Ok(m) => m,
            Err(why) => {
                let message = format!("tsun_function_typed: {why}: no signature a program can declare");
                return enter(ctx, |cx| out(Err(cx.error(ErrorKind::Type, &message))));
            }
        };
        let decl = tsundere_core::imports::ImportSig { params: params.clone(), result };
        let required = if s.required < 0 { decl.required() } else { (s.required as usize).min(params.len()) };
        // A raw entry only for a signature compiled code can call so (`ImportSig::typed`).
        let raw = if decl.typed().is_some() { s.raw as *const () } else { core::ptr::null() };
        let quick = params.iter().all(|p| tsundere_core::imports::arg_rep(p.kind).is_some() && p.flags == 0);
        let fast = (s.flags & SIG_NO_THIS != 0 && quick).then_some(typed_fast as host::FastCall);
        let params: Box<[host::TypeDesc]> = params.into_boxed_slice();
        // SAFETY: the parameters live in the cell, as long as the signature that points to them.
        let static_params: &'static [host::TypeDesc] = core::slice::from_raw_parts(params.as_ptr(), params.len());
        let flags = (s.flags & (host::Signature::LEAF | host::Signature::FALLIBLE) as c_int) as u8;
        let cell = Box::into_raw(Box::new(Typed {
            data,
            call,
            context: ctx as *mut c_void,
            magic,
            finalizer,
            _params: params,
            signature: host::Signature { params: static_params, result, required: required as u8, flags, raw },
        }));
        let name = c_text(name);
        let f = HostFn {
            context: ctx as *mut c_void,
            call: typed_call,
            data: cell as *mut c_void,
            magic,
            finalizer: Some(typed_drop),
            signature: &raw const (*cell).signature,
            fast,
        };
        enter(ctx, |_| into_bits(host::function(&name, length.clamp(0, 255) as u8, f)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bridge_set(ctx: *mut Context, bridge: *const c_char, name: *const c_char, f: tsun_value) -> c_int {
    unsafe {
        let (bridge, name) = (c_text(bridge), c_text(name));
        match shared::bridge_set((*ctx).vm, (*ctx).id, &bridge, &name, borrow(&f)) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bridge_level(ctx: *mut Context, bridge: *const c_char, level: u32) -> c_int {
    unsafe {
        let bridge = c_text(bridge);
        match (*(*ctx).vm).bridge_level((*ctx).id, &bridge, level) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

#[allow(non_camel_case_types)]
type tsun_bridge_cb = unsafe extern "C" fn(user: *mut c_void, name: *const c_char, level: u32);
#[allow(non_camel_case_types)]
type tsun_import_cb = unsafe extern "C" fn(user: *mut c_void, bridge: *const c_char, name: *const c_char, optional: c_int);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_bytecode_imports(bytes: *const u8, len: usize, bridge: Option<tsun_bridge_cb>, function: Option<tsun_import_cb>, user: *mut c_void) -> c_int {
    unsafe {
        let bytes = if len == 0 || bytes.is_null() { &[][..] } else { core::slice::from_raw_parts(bytes, len) };
        let Ok(t) = shared::imports(bytes) else { return -1 };
        let c = |s: &str| std::ffi::CString::new(s.replace('\0', "")).unwrap_or_default();
        if let Some(f) = bridge {
            for b in &t.bridges {
                let name = c(&b.name);
                f(user, name.as_ptr(), b.level);
            }
        }
        if let Some(f) = function {
            for i in &t.functions {
                let (b, name) = (c(&t.bridges[i.bridge as usize].name), c(&i.name));
                f(user, b.as_ptr(), name.as_ptr(), i.optional as c_int);
            }
        }
        0
    }
}

/// The finalizer of each class, by its id minus one. The VM is one thread's; so is this.
static mut CLASSES: Vec<Option<Finalizer>> = Vec::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_class(_vm: *mut Context, _name: *const c_char, finalizer: Option<Finalizer>) -> u32 {
    unsafe {
        let classes = &mut *(&raw mut CLASSES);
        classes.push(finalizer);
        classes.len() as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_host_object(ctx: *mut Context, cls: u32, opaque: *mut c_void) -> tsun_value {
    unsafe {
        let finalizer = (&*(&raw const CLASSES)).get(cls.wrapping_sub(1) as usize).copied().flatten();
        enter(ctx, |cx| into_bits(host::object(cx, cls, opaque, finalizer)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_opaque(v: tsun_value, cls: u32) -> *mut c_void {
    host::opaque(unsafe { borrow(&v) }, cls)
}

// ---------------------------------------------------------------------------------------------
// Bytes

unsafe fn bytes_of<'a>(data: *const c_void, n: usize) -> &'a [u8] {
    if data.is_null() || n == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data as *const u8, n) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array_buffer(ctx: *mut Context, data: *const c_void, bytes: usize) -> tsun_value {
    unsafe { enter(ctx, |cx| out(shared::array_buffer(cx, bytes_of(data, bytes)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_typed_array(ctx: *mut Context, elem: c_int, data: *const c_void, bytes: usize) -> tsun_value {
    unsafe {
        enter(ctx, |cx| match shared::typed_array_kind_of(elem) {
            Some(kind) => out(shared::typed_array(cx, kind, bytes_of(data, bytes))),
            None => out(Err(cx.type_error("no such typed array"))),
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array_buffer_external(ctx: *mut Context, data: *mut c_void, bytes: usize, release: Finalizer, opaque: *mut c_void) -> tsun_value {
    unsafe { enter(ctx, |cx| out(shared::external_buffer(cx, data as *mut u8, bytes, release, opaque))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_typed_array_external(ctx: *mut Context, elem: c_int, data: *mut c_void, bytes: usize, release: Finalizer, opaque: *mut c_void) -> tsun_value {
    unsafe {
        enter(ctx, |cx| match shared::typed_array_kind_of(elem) {
            Some(kind) => out(shared::external_typed_array(cx, kind, data as *mut u8, bytes, release, opaque)),
            None => {
                // Exactly once, as for any failure.
                release(opaque);
                out(Err(cx.type_error("no such typed array")))
            }
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_typed_array_data(v: tsun_value, elem: *mut c_int, count: *mut usize) -> *mut c_void {
    unsafe {
        let Some((kind, p, bytes)) = shared::typed_array_data(borrow(&v)) else { return core::ptr::null_mut() };
        if !elem.is_null() {
            *elem = kind as c_int;
        }
        if !count.is_null() {
            *count = bytes / kind.size();
        }
        // An empty array's bytes are nowhere (a dangling pointer), and null means "not a typed array".
        p as *mut c_void
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array_buffer_data(v: tsun_value, bytes: *mut usize) -> *mut c_void {
    unsafe {
        let Some((p, n)) = shared::array_buffer_data(borrow(&v)) else { return core::ptr::null_mut() };
        if !bytes.is_null() {
            *bytes = n;
        }
        p as *mut c_void
    }
}
