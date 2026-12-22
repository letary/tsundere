//! Not part of the API: what this crate's embedding API and the C API (`crates/capi`, which
//! depends on this crate) are both written with, over `tsundere-core`'s embedding doors
//! (`tsundere_core::host`) and the builtins, so that the two cannot drift. Hidden from the
//! documentation, with no stability: anything here may change in any release.
//!
//! Each function works in the `Cx` of a context the caller has entered (`Vm::enter_in`) and
//! leaves a throw pending in the VM, as `Cx` does.
//!
//! The C API's own state is here too (its contexts' handles, its rejection listener), so that one
//! VM can be used through both APIs at once (the `interop` feature): the Rust API sees the C
//! API's handles and listener, and the C API the Rust engine's contexts and listener.

use core::ffi::{c_int, c_void};
use tsundere_builtins::REALM;
use tsundere_core::host::{self, Finalizer};
use tsundere_core::native::{Class, Cx, Descriptor, Elem, ErrorKind as Kind, Handle, MAX_BYTES, Throw};
use tsundere_core::{Module, Vm};

use crate::{ErrorKind, TypedArrayKind};

/// The compiler interns names in the runtime state of the process, call by call: a compile holds
/// the runtime for its whole length (`rt::hold`), so that compiles on two threads take turns, and
/// one on a thread that does not run the engine waits for the engine to be dropped. One lock, not
/// two: a lock of the compiler's own taken before the runtime's deadlocked against the engine's
/// thread compiling while holding the runtime.
#[cfg(feature = "compiler")]
pub(crate) fn one_compile() -> tsundere_core::rt::RuntimeGuard {
    tsundere_core::rt::hold()
}

/// The realm's global names: the first slots of every module.
pub fn globals() -> Vec<&'static str> {
    REALM.global_names()
}

/// The VM with the engine's builtins, or `None` when one exists already (`Vm::try_new`). With
/// the `dere` feature the JIT is installed first, unless `TSUN_DERE=0`. The C API's state starts
/// over with it: no context handle, no listener of its own.
pub fn new_vm() -> Option<Box<Vm>> {
    #[cfg(feature = "dere")]
    install_jit();
    let mut vm = Vm::try_new(&REALM)?;
    // SAFETY: the VM was made on this thread, which holds the runtime: nothing else reads these.
    unsafe {
        *(&raw mut HANDLES) = Handles { vm: &raw mut *vm, list: Vec::new() };
        *(&raw mut C_REJECTION) = None;
    }
    Some(vm)
}

// ---------------------------------------------------------------------------------------------
// The C API's contexts and listener

/// The C API's handle of a context (`tsun_context*`): its VM and its number. A host function the
/// C API makes gets the handle of its context as its first argument.
#[repr(C)]
pub struct CContext {
    pub vm: *mut Vm,
    pub id: u32,
    /// Why the last `tsun_eval`, `tsun_call` or `tsun_construct` through this handle ran nothing
    /// (`tsun_refusal`: 0 when it ran), written as each returns.
    pub refusal: core::ffi::c_int,
    /// The problems of the last `tsun_eval` through this handle that did not link
    /// (`tsun_link_problems`, while `refusal` says so).
    pub link: Option<Box<tsundere_core::imports::LinkError>>,
}

/// The handles of the live VM's contexts, by number. Each is made once, when first asked for
/// (a context the C API made, or one the Rust API made and handed to C), and never freed: a host
/// function keeps the handle of its context for as long as it lives, a few words each. A new VM
/// starts a new list (`new_vm`); the handles of the old one are left (a host must not use them).
struct Handles {
    vm: *mut Vm,
    list: Vec<*mut CContext>,
}

/// The state of the C API is the process's, as the VM is: only the thread that runs the VM (the
/// one that holds the runtime) reads or writes it, always through a raw place.
static mut HANDLES: Handles = Handles { vm: core::ptr::null_mut(), list: Vec::new() };

/// The handle of context `id` of `vm`, made on first use.
///
/// # Safety
///
/// `vm` is the live VM and `id` one of its contexts; called on the thread that runs it.
pub unsafe fn c_handle(vm: *mut Vm, id: u32) -> *mut CContext {
    // SAFETY: the caller's thread is the VM's, the only one that touches `HANDLES`; no reference
    // to it outlives this call.
    unsafe {
        let h = &mut *(&raw mut HANDLES);
        if h.vm != vm {
            *h = Handles { vm, list: Vec::new() };
        }
        let i = id as usize;
        if h.list.len() <= i {
            h.list.resize(i + 1, core::ptr::null_mut());
        }
        if h.list[i].is_null() {
            h.list[i] = Box::into_raw(Box::new(CContext { vm, id, refusal: 0, link: None }));
        }
        h.list[i]
    }
}

/// The C API's listener for rejections (`tsun_rejection`): the handle of the context that is
/// current, its data, the promise and the reason (borrowed), whether it is handled now.
pub type CRejection = unsafe extern "C" fn(ctx: *mut CContext, data: *mut c_void, promise: u64, reason: u64, handled: c_int);

/// The C API's listener and its data (`tsun_set_rejection_hook`).
static mut C_REJECTION: Option<(CRejection, *mut c_void)> = None;

/// Sets (or with `None` removes) the C API's listener for rejections of `vm`.
///
/// # Safety
///
/// `vm` is the live VM; called on the thread that runs it.
pub unsafe fn set_c_rejection(vm: *mut Vm, hook: Option<(CRejection, *mut c_void)>) {
    // SAFETY: as `c_handle`.
    unsafe {
        *(&raw mut C_REJECTION) = hook;
        install_rejection(vm);
    }
}

/// Gives the VM its listener for rejections: `rejection`, while either API listens, else none.
///
/// # Safety
///
/// As `set_c_rejection`.
pub(crate) unsafe fn install_rejection(vm: *mut Vm) {
    // SAFETY: as `c_handle`; the VM is alive.
    unsafe {
        let listens = (*(&raw const C_REJECTION)).is_some() || crate::engine::listens(vm);
        (*vm).set_rejection_hook(listens.then_some(rejection as tsundere_core::host::RejectionHook), vm as *mut c_void);
    }
}

/// The VM's listener for rejections, with the VM as its data: the Rust engine's listener when an
/// engine runs this VM and has one, then the C API's.
unsafe extern "C" fn rejection(data: *mut c_void, promise: u64, reason: u64, handled: bool) {
    let vm = data as *mut Vm;
    // SAFETY: the VM calls its hook while it lives, on its thread; the values are borrowed for
    // the call.
    unsafe {
        crate::engine::rejection(vm, promise, reason, handled);
        if let Some((hook, data)) = *(&raw const C_REJECTION) {
            let current = (*vm).current_context();
            hook(c_handle(vm, current), data, promise, reason, handled as c_int);
        }
    }
}

/// Whether `vm` is the VM of a live `Engine` of the Rust API: the C API does not free it
/// (`tsun_free`), the engine does when it is dropped.
pub fn engine_owns(vm: *mut Vm) -> bool {
    crate::engine::owns(vm)
}

/// Whether the host has not freed context `id` of `vm`, through either API: a context the Rust
/// API dropped while JS ran counts as freed already (the engine frees it when that JS returns).
///
/// # Safety
///
/// `vm` is the live VM and `id` one of its contexts; called on the thread that runs it.
pub unsafe fn context_live(vm: *mut Vm, id: u32) -> bool {
    // SAFETY: the caller's promise.
    unsafe { (*vm).context_live(id) && !crate::engine::dropped(vm, id) }
}

/// The message of the error a call of a function of a freed context fails with, not run (a late
/// callback of a context the host swapped out): the Rust API's `Value::call` and `construct`, the
/// C API's `tsun_call` and `tsun_construct`.
pub const FREED_CONTEXT: &str = "the function's context has been freed: the call was not run";

/// The context of `f` when it is a JS function of a context the host has freed (`context_live`):
/// what the host's call of it refuses.
///
/// # Safety
///
/// As `context_live`.
pub unsafe fn freed_context_of(vm: *mut Vm, f: &Handle) -> Option<u32> {
    // SAFETY: the caller's promise.
    host::function_context(f).filter(|&id| !unsafe { context_live(vm, id) })
}

/// Whether the JIT is switched on: unless `TSUN_DERE=0`, read once for the process, so that what
/// `install_jit` did and what `info` says are one decision.
#[cfg(feature = "dere")]
pub(crate) fn jit_switched_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE").as_deref() != Ok("0"))
}

/// Installs the JIT, once, unless it is switched off (`jit_switched_on`).
#[cfg(feature = "dere")]
fn install_jit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if jit_switched_on() {
            // SAFETY: written once, before the first VM made here runs; a VM only reads it, when
            // it decides to compile a function.
            unsafe {
                tsundere_core::vm::JIT_COMPILE = Some(tsundere_jit::compile);
                tsundere_core::vm::JIT_WAIT = Some(tsundere_jit::wait);
                if std::env::var("TSUN_DERE_RECOMPILE").as_deref() != Ok("0") {
                    tsundere_core::vm::JIT_LEFT = Some(tsundere_jit::left);
                    tsundere_core::vm::JIT_FORGET = Some(tsundere_jit::forget);
                }
                if std::env::var("TSUN_DERE_CALLEES").as_deref() != Ok("0") {
                    tsundere_core::vm::JIT_COMPILE_CALLEE = Some(tsundere_jit::compile_callee);
                    tsundere_core::vm::JIT_CALLEE_CALLS = tsundere_jit::callee_calls();
                }
            }
        }
    });
}

/// The module of a bytecode file, verified, or why there is none.
pub fn read(bytes: &[u8]) -> Result<Module, String> {
    tsundere_core::bytecode::read(bytes, &globals()).map_err(|e| e.to_string())
}

/// What a bytecode file imports from its host (its host section alone: `bytecode::imports`).
pub fn imports(bytes: &[u8]) -> Result<tsundere_core::imports::Imports, String> {
    tsundere_core::bytecode::imports(bytes).map_err(|e| e.to_string())
}

/// Puts the native function `f` into the bridge `bridge` of context `context` as `name`
/// (`Vm::bridge_set`): the text of why not.
///
/// # Safety
///
/// `vm` is the live VM and `context` one of its contexts; called on the thread that runs it.
pub unsafe fn bridge_set(vm: *mut Vm, context: u32, bridge: &str, name: &str, f: &Handle) -> Result<(), String> {
    // SAFETY: the caller's promise; `f` is alive (borrowed), and the bridge takes a count.
    unsafe { (*vm).bridge_set(context, bridge, name, tsundere_core::Value::from_bits(host::bits(f))) }.map_err(|e| e.to_string())
}

/// The function `name` of the bridge `bridge` of context `context`, a count of its own.
///
/// # Safety
///
/// As `bridge_set`.
pub unsafe fn bridge_get(vm: *mut Vm, context: u32, bridge: &str, name: &str) -> Option<Handle> {
    // SAFETY: the caller's promise; the bridge holds the value, which gets a count for the handle.
    unsafe {
        let v = (*vm).bridge_get(context, bridge, name)?;
        let bits = v.bits();
        Some(host::borrow(&bits).clone())
    }
}

/// Whether a module of these imports links to the bridges of `context` (`Vm::link`): every
/// problem.
///
/// # Safety
///
/// As `bridge_set`.
pub unsafe fn link_check(vm: *mut Vm, context: u32, imports: &tsundere_core::imports::Imports) -> Result<(), tsundere_core::imports::LinkError> {
    // SAFETY: the caller's promise; what the link counts is released at once.
    unsafe {
        let values = (*vm).link_values(imports, context)?;
        for v in values {
            host::release(v);
        }
    }
    Ok(())
}

/// The module of a file `read` accepted before (`Program`'s), not verified again.
///
/// # Safety
///
/// `read(bytes)` returned `Ok` in this process.
pub unsafe fn read_verified(bytes: &[u8]) -> Module {
    // SAFETY: the caller's promise; the globals are the realm's, as `read` had them.
    unsafe { tsundere_core::bytecode::read_verified(bytes, &globals()) }.unwrap_or_else(|e| panic!("a verified program read again: {e}"))
}

/// The module of a script, compiled, or why there is none (a build without the compiler has none
/// for any script).
pub fn compile_module(source: &str, name: &str) -> Result<Module, String> {
    #[cfg(feature = "compiler")]
    {
        let _one = one_compile();
        tsundere_compiler::compile(source, name, &globals())
    }
    #[cfg(not(feature = "compiler"))]
    {
        let _ = source;
        Err(no_compiler(name))
    }
}

/// The bytecode file of a script, or why there is none.
pub fn compile_file(source: &str, name: &str) -> Result<Vec<u8>, String> {
    #[cfg(feature = "compiler")]
    {
        let _one = one_compile();
        tsundere_compiler::bytecode(source, name, &globals())
    }
    #[cfg(not(feature = "compiler"))]
    {
        let _ = source;
        Err(no_compiler(name))
    }
}

/// What a build without the compiler says of a script.
#[cfg(not(feature = "compiler"))]
fn no_compiler(name: &str) -> String {
    format!("{name}: not a bytecode file, and this build of the engine has no compiler: it loads bytecode files only")
}

/// The module of bytes that are a bytecode file (read and verified) or a script's text
/// (compiled): what the C API's `tsun_eval` takes.
pub fn load(code: &[u8], name: &str) -> Result<Module, String> {
    if tsundere_core::bytecode::is_bytecode(code) {
        return read(code);
    }
    compile_module(&String::from_utf8_lossy(code), name)
}

/// The core's error kind of the API's.
pub fn error_kind(kind: ErrorKind) -> Kind {
    match kind {
        ErrorKind::Error => Kind::Error,
        ErrorKind::Type => Kind::Type,
        ErrorKind::Range => Kind::Range,
        ErrorKind::Reference => Kind::Reference,
        ErrorKind::Syntax => Kind::Syntax,
        ErrorKind::Eval => Kind::Eval,
        ErrorKind::Uri => Kind::URI,
    }
}

/// The error kind of a number as the C API numbers them (`TSUN_TYPE_ERROR`, ...): an unknown
/// number is a plain `Error`.
pub fn error_kind_of(n: i32) -> ErrorKind {
    ErrorKind::ALL.get(n as usize).copied().filter(|_| n >= 0).unwrap_or(ErrorKind::Error)
}

/// The typed array kind of a number as the C API numbers them (`TSUN_I8`, ...).
pub fn typed_array_kind_of(n: i32) -> Option<TypedArrayKind> {
    if n < 0 { None } else { TypedArrayKind::ALL.get(n as usize).copied() }
}

fn elem(kind: TypedArrayKind) -> (Elem, &'static Class) {
    use tsundere_builtins::typedarray::*;
    match kind {
        TypedArrayKind::Int8 => (Elem::Int8, &INT8_ARRAY),
        TypedArrayKind::Uint8 => (Elem::Uint8, &UINT8_ARRAY),
        TypedArrayKind::Uint8Clamped => (Elem::Uint8Clamped, &UINT8_CLAMPED_ARRAY),
        TypedArrayKind::Int16 => (Elem::Int16, &INT16_ARRAY),
        TypedArrayKind::Uint16 => (Elem::Uint16, &UINT16_ARRAY),
        TypedArrayKind::Int32 => (Elem::Int32, &INT32_ARRAY),
        TypedArrayKind::Uint32 => (Elem::Uint32, &UINT32_ARRAY),
        TypedArrayKind::Float32 => (Elem::Float32, &FLOAT32_ARRAY),
        TypedArrayKind::Float64 => (Elem::Float64, &FLOAT64_ARRAY),
        TypedArrayKind::BigInt64 => (Elem::BigInt64, &BIGINT64_ARRAY),
        TypedArrayKind::BigUint64 => (Elem::BigUint64, &BIGUINT64_ARRAY),
    }
}

/// The kind of a typed array, where its elements are (dangling for none) and how many bytes they
/// take; `None` for any other value. Runs no JS.
pub fn typed_array_data(v: &Handle) -> Option<(TypedArrayKind, *mut u8, usize)> {
    let (e, p, n) = host::typed_array_data(v)?;
    let kind = TypedArrayKind::ALL.into_iter().find(|k| elem(*k).0 == e)?;
    let p = if p.is_null() { core::ptr::NonNull::<u8>::dangling().as_ptr() } else { p };
    Some((kind, p, n * e.size()))
}

/// The bytes of an ArrayBuffer (dangling for none) and how many; `None` for any other value. Runs
/// no JS and makes no reference to the bytes.
pub fn array_buffer_data(v: &Handle) -> Option<(*mut u8, usize)> {
    host::array_buffer_data(v)
}

/// A new ArrayBuffer over a copy of `bytes`.
pub fn array_buffer(cx: &mut Cx, bytes: &[u8]) -> Result<Handle, Throw> {
    if bytes.len() > MAX_BYTES {
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    Ok(cx.array_buffer_from(&tsundere_builtins::buffer::ARRAY_BUFFER, bytes))
}

/// A new ArrayBuffer over `len` bytes of the host's at `data`. `release` gets `opaque` exactly
/// once: when the buffer is freed, or at once when it could not be made (a RangeError then).
///
/// # Safety
///
/// `data` is valid for reads and writes of `len` bytes until `release` is called (any pointer
/// when `len` is 0), and nothing else touches them while JS runs or a view of them is lent out.
pub unsafe fn external_buffer(cx: &mut Cx, data: *mut u8, len: usize, release: Finalizer, opaque: *mut c_void) -> Result<Handle, Throw> {
    if len > MAX_BYTES {
        // SAFETY: the caller's release, called once (no buffer took it).
        unsafe { release(opaque) };
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    // SAFETY: the memory is the caller's promise, and `len` is within the longest buffer.
    Ok(unsafe { host::external_buffer(cx, &tsundere_builtins::buffer::ARRAY_BUFFER, data, len, release, opaque) })
}

/// A typed array of `kind` over the whole of `buffer`, whose length is a multiple of the
/// element's size (a RangeError otherwise).
fn view(cx: &mut Cx, kind: TypedArrayKind, buffer: Handle, bytes: usize) -> Result<Handle, Throw> {
    let (e, class) = elem(kind);
    let whole = bytes.is_multiple_of(e.size());
    whole.then(|| cx.typed_array(class, e, &buffer, 0, bytes / e.size())).flatten().ok_or_else(|| cx.range_error("Invalid typed array length"))
}

/// `typed_array` of bytes that fit a typed array's cell (`host::typed_array_copy`), with no `Cx`:
/// `None` for more, or no whole number of elements. In the current context.
#[inline]
pub fn typed_array_small(kind: TypedArrayKind, bytes: &[u8]) -> Option<Handle> {
    let (e, class) = elem(kind);
    host::typed_array_copy(class, e, bytes)
}

/// A new typed array of `kind` over a copy of `bytes` (a whole number of elements): a small one
/// with its bytes in its own cell (one allocation, as `new T(n)` makes it), a larger one over a
/// buffer.
pub fn typed_array(cx: &mut Cx, kind: TypedArrayKind, bytes: &[u8]) -> Result<Handle, Throw> {
    let (e, class) = elem(kind);
    if let Some(t) = host::typed_array_copy(class, e, bytes) {
        return Ok(t);
    }
    let b = array_buffer(cx, bytes)?;
    view(cx, kind, b, bytes.len())
}

/// A new typed array of `kind` over `len` bytes of the host's at `data` (a whole number of
/// elements): `external_buffer`, then the view. `release` gets `opaque` exactly once.
///
/// # Safety
///
/// As `external_buffer`.
pub unsafe fn external_typed_array(cx: &mut Cx, kind: TypedArrayKind, data: *mut u8, len: usize, release: Finalizer, opaque: *mut c_void) -> Result<Handle, Throw> {
    // SAFETY: the caller's promise, passed on.
    let b = unsafe { external_buffer(cx, data, len, release, opaque) }?;
    // A view that cannot be made drops the buffer, which gives the bytes back.
    view(cx, kind, b, len)
}

/// `JSON.parse(text)`, the builtin itself (no lookup of the global `JSON`, which a program may
/// have replaced).
pub fn json_parse(cx: &mut Cx, text: &Handle) -> Result<Handle, Throw> {
    let f = cx.function("parse", tsundere_builtins::json::parse, 2);
    cx.call(&f, &Handle::undefined(), core::slice::from_ref(text))
}

/// `JSON.stringify(value)`, the builtin itself: a string, or undefined for a value JSON has no
/// text for (undefined, a function, a symbol).
pub fn json_stringify(cx: &mut Cx, value: &Handle) -> Result<Handle, Throw> {
    let f = cx.function("stringify", tsundere_builtins::json::stringify, 3);
    cx.call(&f, &Handle::undefined(), core::slice::from_ref(value))
}

/// The shape of a plain object as a number, `None` for any other value (`host::shape_of`): for
/// the tests that show objects built apart sharing their shape.
pub fn shape_of(v: &crate::Value<'_>) -> Option<usize> {
    host::shape_of(v.handle())
}

/// The data a typed function's raw entry takes first (`Signature::raw`), for a test that calls
/// the entry as compiled code would: `None` for any value but a host function.
pub fn function_data(v: &crate::Value<'_>) -> Option<*mut c_void> {
    host::function_data(v.handle())
}

/// The exception pending in the VM, no longer pending (undefined when none is): what a raw entry
/// that set `status` left, for a test.
pub fn take_pending<'e>(ctx: &crate::Context<'e>) -> crate::Value<'e> {
    ctx.inner.check(false);
    // SAFETY: the engine's VM, on its thread.
    crate::Value::new(unsafe { (*ctx.inner.vm()).take_pending() })
}

/// `name in obj`.
pub fn has(cx: &mut Cx, obj: &Handle, name: &str) -> Result<bool, Throw> {
    let key = cx.string(name)?;
    cx.has_property(obj, &key)
}

/// Defines `obj[key]` as an accessor with these functions (borrowed; `None` keeps what the
/// property has of that half, or nothing for a new one), configurable: whether it was defined.
pub fn define_accessor(cx: &mut Cx, obj: &Handle, key: &Handle, get: Option<&Handle>, set: Option<&Handle>, enumerable: bool) -> Result<bool, Throw> {
    let d = Descriptor { get: get.cloned(), set: set.cloned(), enumerable: Some(enumerable), configurable: Some(true), ..Descriptor::default() };
    cx.define_property(obj, key, &d, true)
}

/// Defines `obj[key]` as a data property: writable, configurable, enumerable or not.
pub fn define_value(cx: &mut Cx, obj: &Handle, key: &Handle, value: &Handle, enumerable: bool) -> Result<bool, Throw> {
    let d = Descriptor { value: Some(value.clone()), writable: Some(true), enumerable: Some(enumerable), configurable: Some(true), ..Descriptor::default() };
    cx.define_property(obj, key, &d, true)
}

/// Queues a job of the host's (`Context::enqueue_job`, `tsun_enqueue_job`): `job[0]` called with
/// the rest, `this` undefined, after the jobs waiting now. A TypeError (the VM's message for a
/// call of it), nothing queued, when `job[0]` cannot be called.
pub fn enqueue_job(cx: &mut Cx, job: Vec<Handle>) -> Result<(), Throw> {
    if !job[0].is_callable() {
        return Err(cx.type_error(&format!("{} is not a function", job[0].describe())));
    }
    cx.enqueue_job(host_job, job);
    Ok(())
}

/// The native a host's job runs (`enqueue_job`).
fn host_job(cx: &mut Cx, _this: &Handle, args: tsundere_core::native::Args) -> Result<Handle, Throw> {
    let all = args.as_slice();
    cx.call(&all[0], &Handle::undefined(), &all[1..])
}

/// Runs a module made elsewhere in `ctx` (the verifier's fuzzer runs a changed one with the host's
/// bridges of tsun-dev), then the jobs it left: the text of what it threw.
pub fn run_module(ctx: &crate::Context<'_>, module: Module) -> Result<(), String> {
    ctx.eval_module(module).map_err(|e| e.to_string())?;
    ctx.run_jobs().map_err(|e| e.to_string())
}
