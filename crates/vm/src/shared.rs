//! Not part of the API: what this crate's embedding API and the C API (`crates/capi`, which
//! depends on this crate) are both written with, over `tsundere-core`'s embedding doors
//! (`tsundere_core::host`) and the builtins, so that the two cannot drift. Hidden from the
//! documentation, with no stability: anything here may change in any release.
//!
//! Each function works in the `Cx` of a context the caller has entered (`Vm::enter_in`) and
//! leaves a throw pending in the VM, as `Cx` does.

use core::ffi::c_void;
use tsundere_builtins::REALM;
use tsundere_core::host::{self, Finalizer};
use tsundere_core::native::{Class, Cx, Descriptor, Elem, ErrorKind as Kind, Handle, MAX_BYTES, Throw};
use tsundere_core::{Module, Vm};

use crate::{ErrorKind, TypedArrayKind};

/// The compiler interns names in state of the process: one compile at a time.
#[cfg(feature = "compiler")]
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The compiler's lock, for an entry of the compiler this module does not wrap (the bundler's).
#[cfg(feature = "compiler")]
pub(crate) fn one_compile() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The realm's global names: the first slots of every module.
pub fn globals() -> Vec<&'static str> {
    REALM.global_names()
}

/// The VM with the engine's builtins, or `None` when one exists already (`Vm::try_new`). With
/// the `dere` feature the JIT is installed first, unless `TSUN_DERE=0`.
pub fn new_vm() -> Option<Box<Vm>> {
    #[cfg(feature = "dere")]
    install_jit();
    Vm::try_new(&REALM)
}

/// Installs the JIT, once, unless `TSUN_DERE=0`.
#[cfg(feature = "dere")]
fn install_jit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("TSUN_DERE").as_deref() != Ok("0") {
            // SAFETY: written once, before the first VM made here runs; a VM only reads it, when
            // it decides to compile a function.
            unsafe { tsundere_core::vm::JIT_COMPILE = Some(tsundere_jit::compile) };
        }
    });
}

/// The module of a bytecode file, verified, or why there is none.
pub fn read(bytes: &[u8]) -> Result<Module, String> {
    tsundere_core::bytecode::read(bytes, &globals()).map_err(|e| e.to_string())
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

/// A new typed array of `kind` over a copy of `bytes` (a whole number of elements).
pub fn typed_array(cx: &mut Cx, kind: TypedArrayKind, bytes: &[u8]) -> Result<Handle, Throw> {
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
