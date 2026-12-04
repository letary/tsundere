//! The door between this API and the C API (`tsundere-capi`, `include/tsundere.h`) on one VM.
//!
//! It exists for a host in transition from the C API to this one: one that ports its handlers
//! module by module, so that the C handlers not yet ported run on the same VM as the Rust ones,
//! and values, functions, exceptions and contexts pass between the two. A new host has no use for
//! it. Behind the `interop` feature; the C side needs nothing but the C API itself (the header's
//! last section says what changes for C code on a VM shared so).
//!
//! **Who makes the VM.** The Rust side: the host makes the [`Engine`], and C code gets the
//! handles of its contexts ([`c_context`]). While the engine lives, `tsun_new` returns NULL (one
//! VM in the process), and `tsun_free` given one of its contexts does nothing: the engine frees
//! the VM when it is dropped. The reverse, a VM of `tsun_new` adopted by an `Engine`, is not
//! supported.
//!
//! **Contexts.** One set for both APIs: a context made by either is one of the VM's.
//! [`c_context`] gives the C handle (`tsun_context*`) of a [`Context`]; [`context`] gives a view
//! of a context the C API made (or of any handle): a `Context` that frees nothing when it is
//! dropped. A context is freed by the API that made it, a `Context` by its drop (deferred while JS
//! runs, as always), a C context by `tsun_context_free`; freed through both, the second does
//! nothing. A handle is made once per context and never freed, as every handle of the C API.
//! Either API sees a context the other freed as freed at once ([`Context::is_live`],
//! `tsun_context_live`), a deferred drop included, and refuses a late call of its functions.
//!
//! **Values.** A [`Value`] is a `tsun_value` word that owns one count:
//! - [`as_word`]: the word, borrowed: no count moves, good while the value lives;
//! - [`into_word`]: the word with the value's count, which the caller now owns (as a word a C
//!   function returns; `tsun_release` releases it, or [`from_word`] takes it back);
//! - [`from_word`]: a value that takes over one count of an owned word (the word is the value's
//!   now: C must not release it);
//! - [`from_word_borrowed`]: a value with a count of its own, of a word C keeps owning (an
//!   argument of a C native function, a word C still releases).
//!
//! **Functions and classes.** A function made through either API is a function value: the other
//! calls it as any other (`Value::call`, `tsun_call`); a Rust native function called from C runs
//! with the context it was made in, as a C one gets its own handle. A host class's methods and
//! accessors are functions on its prototype, which either side calls through the instance. What
//! each side reads of an instance is its own: a [`Class`](crate::Class)'s value through
//! [`Value::downcast`], a C class's pointer (`tsun_class`) through `tsun_opaque`, which a Rust
//! host calls with [`as_word`].
//!
//! **Exceptions.** Thrown on one side, caught on the other. A C native function that returns
//! `TSUN_EXCEPTION` after `tsun_throw` throws into JS, and a Rust call above it returns the
//! `Err(Exception)`; a Rust native function's `Err` is the pending exception when a C API call
//! returns `TSUN_EXCEPTION`. Between direct calls: [`result`] turns a C API result word into a
//! `Result` (taking the pending exception), [`take_pending`] takes the exception after a C
//! function returned -1, [`throw`] makes a value pending and gives `TSUN_EXCEPTION` for C code
//! (or a Rust function written as a `tsun_native`) to return.
//!
//! **Rejections.** One listener per API, both called: the engine's
//! ([`Engine::on_rejection`]) first, then the C API's (`tsun_set_rejection_hook`). Setting one
//! does not replace the other.
//!
//! **What the Rust API leaves for later.** Contexts dropped while JS ran, [`Persistent`](crate::Persistent)s
//! dropped on another thread, and the panic of a Rust native function are dealt with when a call
//! through this API returns at the host's level; a C API call does none of that (it cannot
//! unwind). A host that enters through C most of the time still makes a Rust call now and then
//! (`run_jobs` each frame does): until then a context dropped stays allocated, and a native
//! function's panic stays held (to be resumed by that call, as the panic of the native function
//! called last).
//!
//! **Threads.** `tsun_adopt_thread` and [`Engine::adopt_thread`] are the same hand-over: either
//! is enough.
//!
//! **Teardown.** Before the engine is dropped, C releases every word it owns and stops using its
//! handles; the drop runs the finalizers of both APIs' host objects and functions.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use tsundere_vm::{Engine, interop};
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! // The handle C code gets for this context, and back.
//! let c = interop::c_context(&ctx);
//! let same = unsafe { interop::context(&engine, c) };
//! assert_eq!(same.id(), ctx.id());
//! // A value as a word for C, and back.
//! let word = interop::into_word(ctx.string("hi")?);
//! let back = unsafe { interop::from_word(&ctx, word) };
//! assert_eq!(back.to_string(&ctx)?, "hi");
//! # Ok(())
//! # }
//! ```

use tsundere_core::host;

use crate::{Context, Engine, Exception, Value, shared};

/// The C API's handle of a context: what `tsun_context*` points at.
pub use crate::shared::CContext;

/// The C API's `TSUN_EXCEPTION`: the word a C function returns after a throw. It is no value.
pub const EXCEPTION: u64 = host::EXCEPTION;

/// The C handle of `ctx`'s context (`tsun_context*`), for the C API: made on first use, good
/// for as long as the engine lives.
pub fn c_context(ctx: &Context<'_>) -> *mut CContext {
    ctx.inner.check(false);
    // SAFETY: the engine's VM, alive, and one of its contexts; this is the engine's thread
    // (`Context` is `!Send`).
    unsafe { shared::c_handle(ctx.inner.vm(), ctx.id) }
}

/// A view of the context a C handle names: a [`Context`] that frees nothing when dropped.
/// Panics when the handle is of another VM than the engine's.
///
/// # Safety
///
/// `c` is a handle the C API gave (or [`c_context`]) for a context of this engine's VM.
pub unsafe fn context<'e>(engine: &'e Engine, c: *mut CContext) -> Context<'e> {
    // SAFETY: the caller's promise: `c` is a live handle.
    let (vm, id) = unsafe { ((*c).vm, (*c).id) };
    assert!(vm == engine.inner.vm(), "a context handle of another VM than the engine's");
    Context::view(&engine.inner, id)
}

/// The word of `v`, borrowed: no count moves, and the word is good while `v` lives.
pub fn as_word(v: &Value<'_>) -> u64 {
    host::bits(v.handle())
}

/// The word of `v` with its count: the caller owns the word now (`tsun_release` releases it).
pub fn into_word(v: Value<'_>) -> u64 {
    host::into_bits(v.into_handle())
}

/// The value of an owned word, which takes over the word's count. Panics for [`EXCEPTION`],
/// which is no value ([`result`] takes the exception).
///
/// # Safety
///
/// `word` is the word of a live value of this engine's VM, and the caller gives up one count of
/// it (C does not release it afterwards).
pub unsafe fn from_word<'e>(ctx: &Context<'e>, word: u64) -> Value<'e> {
    let _ = ctx;
    assert!(word != EXCEPTION, "TSUN_EXCEPTION is no value: `interop::result` takes the exception");
    // SAFETY: the caller's promise.
    Value::new(unsafe { host::from_bits(word) })
}

/// A value of a borrowed word, with a count of its own (the word's owner keeps its count).
/// Panics for [`EXCEPTION`].
///
/// # Safety
///
/// `word` is the word of a live value of this engine's VM.
pub unsafe fn from_word_borrowed<'e>(ctx: &Context<'e>, word: u64) -> Value<'e> {
    let _ = ctx;
    assert!(word != EXCEPTION, "TSUN_EXCEPTION is no value: `interop::result` takes the exception");
    // SAFETY: the caller's promise: the value lives while the clone takes its count.
    Value::new(unsafe { host::borrow(&word) }.clone())
}

/// A C API result word as a `Result`: the value (taking over the word's count), or, for
/// [`EXCEPTION`], the exception that is pending (no longer pending).
///
/// # Safety
///
/// As [`from_word`] for a word that is not `EXCEPTION`.
pub unsafe fn result<'e>(ctx: &Context<'e>, word: u64) -> Result<Value<'e>, Exception<'e>> {
    if word == EXCEPTION {
        return Err(take_pending(ctx));
    }
    // SAFETY: the caller's promise.
    Ok(unsafe { from_word(ctx, word) })
}

/// The pending exception, no longer pending: what a C function that returned -1 (or
/// `TSUN_EXCEPTION`) threw. An exception of undefined when none is pending.
pub fn take_pending<'e>(ctx: &Context<'e>) -> Exception<'e> {
    ctx.inner.check(false);
    // SAFETY: the engine's VM, on its thread.
    let v = unsafe { (*ctx.inner.vm()).take_pending() };
    ctx.exception(v)
}

/// Makes `error` the pending exception and returns [`EXCEPTION`]: what C code returns after a
/// throw (a `tsun_native` written in Rust, a value thrown on to C code that called Rust).
pub fn throw<'e>(ctx: &Context<'e>, error: impl Into<Value<'e>>) -> u64 {
    ctx.inner.check(false);
    let error = error.into();
    // SAFETY: the engine's VM, on its thread.
    unsafe { (*ctx.inner.vm()).set_pending(error.into_handle()) };
    EXCEPTION
}
