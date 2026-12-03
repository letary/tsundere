//! The C API: `include/tsundere.h` over the VM's embedding doors (`tsundere_core::host`) and the builtin
//! contract (`tsundere_core::native::Cx`). The header is the documentation of every function here; the
//! comments below say only what the header does not.
//!
//! A value crosses as its 64-bit word. An owned word is a `Handle` given up (`into_bits`); a
//! borrowed one is seen as a handle in place (`borrow`). A throw is the word `EXCEPTION`, with
//! the value pending in the VM, which is what `Cx`'s `Err(Throw)` already means.

#![allow(clippy::missing_safety_doc)]

use core::ffi::{CStr, c_char, c_int, c_void};
use tsundere_builtins::REALM;
use tsundere_core::Vm;
use tsundere_core::host::{self, EXCEPTION, Finalizer, HostCall, HostFn, borrow, borrow_all, into_bits};
use tsundere_core::native::{Cx, Descriptor, Elem, ErrorKind, Handle, Throw};
use std::borrow::Cow;

#[allow(non_camel_case_types)]
pub type tsun_value = u64;

/// A context of the C API: one world of the VM. The VM owns nothing of it; the handles are
/// never freed (a few words each), so one a host function still holds stays good.
#[repr(C)]
pub struct World {
    vm: *mut Vm,
    id: u32,
}

/// Runs `f` with a `Cx` in the context's world.
unsafe fn enter<R>(w: *mut World, f: impl FnOnce(&mut Cx) -> R) -> R {
    unsafe { (*(*w).vm).enter_in((*w).id, f) }
}

/// The handle of each world, by its number: what a listener of the whole VM is given for the
/// world that is current when it is called. The VM is one thread's; so is this.
static mut HANDLES: Vec<*mut World> = Vec::new();

fn handle(vm: *mut Vm, id: u32) -> *mut World {
    let w = Box::into_raw(Box::new(World { vm, id }));
    unsafe {
        let handles = &mut *(&raw mut HANDLES);
        handles.resize(handles.len().max(id as usize + 1), core::ptr::null_mut());
        handles[id as usize] = w;
    }
    w
}

#[allow(non_camel_case_types)]
pub type tsun_rejection = unsafe extern "C" fn(vm: *mut World, data: *mut c_void, promise: tsun_value, reason: tsun_value, handled: c_int);

/// The host's listener and its data (`tsun_set_rejection_hook`).
static mut REJECTION: Option<(tsun_rejection, *mut c_void)> = None;

unsafe extern "C" fn rejection(vm: *mut c_void, promise: u64, reason: u64, handled: bool) {
    unsafe {
        let Some((hook, data)) = *(&raw const REJECTION) else { return };
        let current = (*(vm as *mut Vm)).current_world();
        let world = (&*(&raw const HANDLES))[current as usize];
        hook(world, data, promise, reason, handled as c_int);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_rejection_hook(vm: *mut World, hook: Option<tsun_rejection>, data: *mut c_void) {
    unsafe {
        *(&raw mut REJECTION) = hook.map(|h| (h, data));
        (*(*vm).vm).set_rejection_hook(hook.map(|_| rejection as host::RejectionHook), (*vm).vm as *mut c_void);
    }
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
    match k {
        1 => ErrorKind::Type,
        2 => ErrorKind::Range,
        3 => ErrorKind::Reference,
        4 => ErrorKind::Syntax,
        5 => ErrorKind::Eval,
        6 => ErrorKind::URI,
        _ => ErrorKind::Error,
    }
}

// ---------------------------------------------------------------------------------------------
// The VM

#[unsafe(no_mangle)]
pub extern "C" fn tsun_new() -> *mut World {
    #[cfg(feature = "dere")]
    jit();
    handle(Box::into_raw(Vm::new(&REALM)), 0)
}

/// Installs the JIT, once, unless `TSUN_DERE=0` (the `dere` feature; `tsundere-vm`'s `run` does the
/// same).
#[cfg(feature = "dere")]
fn jit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("TSUN_DERE").as_deref() != Ok("0") {
            // SAFETY: written once, before the VM `tsun_new` makes runs; a VM only reads it, when
            // it decides to compile a function.
            unsafe { tsundere_core::vm::JIT_COMPILE = Some(tsundere_jit::compile) };
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_world_new(vm: *mut World) -> *mut World {
    unsafe { handle((*vm).vm, (*(*vm).vm).new_world()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_world_free(vm: *mut World) {
    unsafe { (*(*vm).vm).free_world((*vm).id) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_free(vm: *mut World) {
    drop(unsafe { Box::from_raw((*vm).vm) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_stack_budget(vm: *mut World, bytes: usize) {
    unsafe { (*(*vm).vm).set_stack_budget(bytes) };
}

/// The module of `len` bytes of source, or why there is none.
#[cfg(feature = "compiler")]
unsafe fn compile(source: *const c_char, len: usize, filename: *const c_char) -> Result<tsundere_core::Module, String> {
    unsafe { tsundere_compiler::compile(&text(source, len), &c_text(filename), &REALM.global_names()).map_err(|e| e.to_string()) }
}

/// The bytecode file of `len` bytes of source, or why there is none.
#[cfg(feature = "compiler")]
unsafe fn file_of(source: *const c_char, len: usize, filename: *const c_char) -> Result<Vec<u8>, String> {
    unsafe { tsundere_compiler::bytecode(&text(source, len), &c_text(filename), &REALM.global_names()) }
}

#[cfg(not(feature = "compiler"))]
unsafe fn file_of(source: *const c_char, len: usize, filename: *const c_char) -> Result<Vec<u8>, String> {
    unsafe { compile(source, len, filename).map(|_| Vec::new()) }
}

/// A build without the compiler has no module for source.
#[cfg(not(feature = "compiler"))]
unsafe fn compile(_source: *const c_char, _len: usize, filename: *const c_char) -> Result<tsundere_core::Module, String> {
    Err(format!("{}: this build of the engine has no compiler: it loads bytecode files only", unsafe { c_text(filename) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_eval(vm: *mut World, source: *const c_char, len: usize, filename: *const c_char) -> tsun_value {
    unsafe {
        let bytes = core::slice::from_raw_parts(source as *const u8, len);
        let module = if tsundere_core::bytecode::is_bytecode(bytes) {
            tsundere_core::bytecode::read(bytes, &REALM.global_names()).map_err(|e| e.to_string())
        } else {
            compile(source, len, filename)
        };
        let module = match module {
            Ok(m) => m,
            Err(msg) => return enter(vm, |cx| out(Err(cx.error(ErrorKind::Syntax, &msg)))),
        };
        let (id, vm) = ((*vm).id, &mut *(*vm).vm);
        match vm.eval_in(id, module) {
            Ok(v) => into_bits(v),
            Err(e) => {
                vm.set_pending(e);
                EXCEPTION
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_compile(source: *const c_char, len: usize, filename: *const c_char, out_len: *mut usize) -> *mut u8 {
    unsafe {
        let bytes = file_of(source, len, filename);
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
pub unsafe extern "C" fn tsun_run_job(vm: *mut World) -> c_int {
    unsafe {
        let vm = &mut *(*vm).vm;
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
pub unsafe extern "C" fn tsun_collect(vm: *mut World, cells: *mut usize) -> usize {
    unsafe {
        let c = (*(*vm).vm).collect();
        if !cells.is_null() {
            *cells = c.cells;
        }
        c.freed
    }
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
pub unsafe extern "C" fn tsun_take_exception(vm: *mut World) -> tsun_value {
    into_bits(unsafe { (*(*vm).vm).take_pending() })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_throw(vm: *mut World, v: tsun_value) -> tsun_value {
    unsafe { (*(*vm).vm).set_pending(host::from_bits(v)) };
    EXCEPTION
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_error(vm: *mut World, k: c_int, message: *const c_char) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.new_error(kind(k), &c_text(message)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_throw_error(vm: *mut World, k: c_int, message: *const c_char) -> tsun_value {
    unsafe { enter(vm, |cx| out(Err(cx.error(kind(k), &c_text(message))))) }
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
pub unsafe extern "C" fn tsun_to_number(vm: *mut World, v: tsun_value, result: *mut f64) -> c_int {
    unsafe {
        // The usual argument is a number: no VM entry for it.
        if let Some(x) = borrow(&v).as_f64() {
            *result = x;
            return 0;
        }
        status(enter(vm, |cx| cx.to_number(borrow(&v))).map(|x| *result = x))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_number_of(v: tsun_value) -> f64 {
    unsafe { borrow(&v) }.as_f64().unwrap_or(f64::NAN)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_string(vm: *mut World, v: tsun_value) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.to_string(borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_to_utf8(vm: *mut World, v: tsun_value, len: *mut usize) -> *mut c_char {
    unsafe {
        let Ok(s) = enter(vm, |cx| cx.to_rust_string(borrow(&v))) else { return core::ptr::null_mut() };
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
pub unsafe extern "C" fn tsun_string(vm: *mut World, utf8: *const c_char, len: usize) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.string(&text(utf8, len)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_object(vm: *mut World) -> tsun_value {
    unsafe { enter(vm, |cx| into_bits(cx.object())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array(vm: *mut World) -> tsun_value {
    unsafe { enter(vm, |cx| into_bits(cx.array(Vec::new()))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_global(vm: *mut World) -> tsun_value {
    unsafe { enter(vm, |_| into_bits(host::global())) }
}

// ---------------------------------------------------------------------------------------------
// Properties

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get(vm: *mut World, obj: tsun_value, name: *const c_char, len: usize) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.get(borrow(&obj), &*text(name, len)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set(vm: *mut World, obj: tsun_value, name: *const c_char, len: usize, v: tsun_value) -> c_int {
    unsafe { enter(vm, |cx| status(cx.set(borrow(&obj), &*text(name, len), borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_has(vm: *mut World, obj: tsun_value, name: *const c_char, len: usize) -> c_int {
    unsafe {
        enter(vm, |cx| {
            let found = cx.string(&text(name, len)).and_then(|key| cx.has_property(borrow(&obj), &key));
            found.map_or(-1, |b| b as c_int)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get_index(vm: *mut World, obj: tsun_value, index: u32) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.get_index(borrow(&obj), index as u64))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_index(vm: *mut World, obj: tsun_value, index: u32, v: tsun_value) -> c_int {
    unsafe { enter(vm, |cx| status(cx.set_index(borrow(&obj), index as u64, borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_get_key(vm: *mut World, obj: tsun_value, key: tsun_value) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.get_key(borrow(&obj), borrow(&key)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_set_key(vm: *mut World, obj: tsun_value, key: tsun_value, v: tsun_value) -> c_int {
    unsafe { enter(vm, |cx| status(cx.set_key(borrow(&obj), borrow(&key), borrow(&v)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_keys(vm: *mut World, obj: tsun_value) -> tsun_value {
    unsafe {
        enter(vm, |cx| {
            let keys = cx.own_keys(borrow(&obj));
            into_bits(cx.array(keys))
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_define_getter(vm: *mut World, obj: tsun_value, name: *const c_char, len: usize, getter: tsun_value) -> c_int {
    unsafe {
        enter(vm, |cx| {
            let d = Descriptor { get: Some(borrow(&getter).clone()), enumerable: Some(true), configurable: Some(true), ..Descriptor::default() };
            status(cx.string(&text(name, len)).and_then(|key| cx.define_property(borrow(&obj), &key, &d, true)))
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Calls

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_call(vm: *mut World, f: tsun_value, this: tsun_value, argc: c_int, argv: *const tsun_value) -> tsun_value {
    unsafe { enter(vm, |cx| out(cx.call(borrow(&f), borrow(&this), args(argc, argv)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_construct(vm: *mut World, ctor: tsun_value, argc: c_int, argv: *const tsun_value) -> tsun_value {
    unsafe {
        enter(vm, |cx| {
            let f = borrow(&ctor);
            if !cx.is_constructor(f) {
                return out(Err(cx.type_error("not a constructor")));
            }
            out(cx.construct(f, args(argc, argv), f))
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Native functions and objects with a pointer

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_function(
    vm: *mut World,
    name: *const c_char,
    length: c_int,
    call: HostCall,
    data: *mut c_void,
    magic: i32,
    finalizer: Option<Finalizer>,
) -> tsun_value {
    unsafe {
        let name = c_text(name);
        // A function's shape is its world's (`Function.prototype`).
        enter(vm, |_| into_bits(host::function(&name, length.clamp(0, 255) as u8, HostFn { context: vm as *mut c_void, call, data, magic, finalizer })))
    }
}

/// The finalizer of each class, by its id minus one. The VM is one thread's; so is this.
static mut CLASSES: Vec<Option<Finalizer>> = Vec::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_class(_vm: *mut World, _name: *const c_char, finalizer: Option<Finalizer>) -> u32 {
    unsafe {
        let classes = &mut *(&raw mut CLASSES);
        classes.push(finalizer);
        classes.len() as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_host_object(vm: *mut World, cls: u32, opaque: *mut c_void) -> tsun_value {
    unsafe {
        let finalizer = (&*(&raw const CLASSES)).get(cls.wrapping_sub(1) as usize).copied().flatten();
        enter(vm, |cx| into_bits(host::object(cx, cls, opaque, finalizer)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_opaque(v: tsun_value, cls: u32) -> *mut c_void {
    host::opaque(unsafe { borrow(&v) }, cls)
}

// ---------------------------------------------------------------------------------------------
// Bytes

const ELEMS: [(Elem, &tsundere_core::native::Class); 9] = {
    use tsundere_builtins::typedarray::*;
    [
        (Elem::Int8, &INT8_ARRAY),
        (Elem::Uint8, &UINT8_ARRAY),
        (Elem::Uint8Clamped, &UINT8_CLAMPED_ARRAY),
        (Elem::Int16, &INT16_ARRAY),
        (Elem::Uint16, &UINT16_ARRAY),
        (Elem::Int32, &INT32_ARRAY),
        (Elem::Uint32, &UINT32_ARRAY),
        (Elem::Float32, &FLOAT32_ARRAY),
        (Elem::Float64, &FLOAT64_ARRAY),
    ]
};

unsafe fn bytes_of<'a>(data: *const c_void, n: usize) -> &'a [u8] {
    if data.is_null() || n == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data as *const u8, n) } }
}

fn buffer(cx: &mut Cx, bytes: &[u8]) -> Result<Handle, Throw> {
    if bytes.len() > tsundere_core::native::MAX_BYTES {
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    Ok(cx.array_buffer_from(&tsundere_builtins::buffer::ARRAY_BUFFER, bytes))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array_buffer(vm: *mut World, data: *const c_void, bytes: usize) -> tsun_value {
    unsafe { enter(vm, |cx| out(buffer(cx, bytes_of(data, bytes)))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_typed_array(vm: *mut World, elem: c_int, data: *const c_void, bytes: usize) -> tsun_value {
    unsafe {
        enter(vm, |cx| {
            let Some(&(elem, class)) = ELEMS.get(elem as usize) else { return out(Err(cx.type_error("no such typed array"))) };
            let made = buffer(cx, bytes_of(data, bytes)).and_then(|b| {
                let whole = bytes % elem.size() == 0;
                whole.then(|| cx.typed_array(class, elem, &b, 0, bytes / elem.size())).flatten().ok_or_else(|| cx.range_error("Invalid typed array length"))
            });
            out(made)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_typed_array_data(v: tsun_value, elem: *mut c_int, count: *mut usize) -> *mut c_void {
    unsafe {
        let Some((e, p, n)) = host::typed_array_data(borrow(&v)) else { return core::ptr::null_mut() };
        if !elem.is_null() {
            *elem = ELEMS.iter().position(|(x, _)| *x as u8 == e as u8).unwrap_or(0) as c_int;
        }
        if !count.is_null() {
            *count = n;
        }
        // An empty array's bytes are nowhere, and null means "not a typed array".
        if p.is_null() { core::ptr::NonNull::<u8>::dangling().as_ptr() as *mut c_void } else { p as *mut c_void }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsun_array_buffer_data(v: tsun_value, bytes: *mut usize) -> *mut c_void {
    unsafe {
        let Some((p, n)) = host::array_buffer_data(borrow(&v)) else { return core::ptr::null_mut() };
        if !bytes.is_null() {
            *bytes = n;
        }
        p as *mut c_void
    }
}
