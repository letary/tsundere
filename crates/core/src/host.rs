//! What an embedder that is not a builtin needs of the VM: the doors `crates/capi` (the C API)
//! is written with.
//!
//! - **Values as words.** A `Handle` is one 64-bit word; the host keeps values as those words
//!   (`into_bits` / `from_bits`), with the counts the handle had.
//! - **A `Cx` outside a native call** (`Vm::enter`). A builtin gets its `Cx` from the call it
//!   serves. The host calls in at any time: when no JS runs, its operations work at the bottom
//!   of the register stack, as `Vm::call` does; from inside one of its own functions, above
//!   that call's arguments, as any native's.
//! - **A function with data** (`function`). A builtin is a plain `fn`. The host's is a C
//!   function with a pointer and an integer of its own, which live in a `HostFn` the function
//!   object owns; every such object runs one `NativeFn`, `trampoline`, which finds its own
//!   object in the callee slot of the call window and calls through.
//! - **An object with the host's pointer** (`object` / `opaque`): a host object (`object::HOST`)
//!   whose data is the pointer, its class and the finalizer.

use crate::native::{Args, Cx, Handle, Throw};
use crate::object::{Header, KIND_NATIVE, Native, decref_if_heap, host_data};
use crate::rt;
use crate::typedarray;
use crate::value::Value;
use crate::vm::{Module, Vm};
use core::ffi::c_void;

/// The host's function: `this` and the arguments are borrowed words, the result is an owned
/// word, or `EXCEPTION`'s after a throw.
pub type HostCall = unsafe extern "C" fn(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64;
/// Called with the pointer once, when what carried it is freed. It runs no JS.
pub type Finalizer = unsafe extern "C" fn(data: *mut c_void);

/// The host's listener for rejections: called when a promise is rejected while nothing handles
/// it (`handled` false), and again with the same promise when a handler is added later
/// (`handled` true). Both values are borrowed for the call. It may call back into the VM.
pub type RejectionHook = unsafe extern "C" fn(data: *mut c_void, promise: u64, reason: u64, handled: bool);

/// What a host function object carries.
pub struct HostFn {
    /// What the function gets as its first argument: the embedder's name for the world the
    /// function was made in (the C API's context).
    pub context: *mut c_void,
    pub call: HostCall,
    pub data: *mut c_void,
    pub magic: i32,
    pub finalizer: Option<Finalizer>,
}

impl Drop for HostFn {
    fn drop(&mut self) {
        if let Some(f) = self.finalizer {
            unsafe { f(self.data) };
        }
    }
}

/// The bits of `EXCEPTION`: what a host function returns after a throw, and what the C API
/// returns for one.
pub const EXCEPTION: u64 = Value::EXCEPTION.0;

/// The word of a handle; the count it held goes with the word.
pub fn into_bits(h: Handle) -> u64 {
    h.into_raw().0
}

/// The handle of a word.
///
/// # Safety
///
/// `bits` is the word of a live value (not `EXCEPTION`), and the caller gives up one count of it.
pub unsafe fn from_bits(bits: u64) -> Handle {
    Handle::from_raw(Value(bits))
}

/// A word seen as a handle, with no count taken or given.
///
/// # Safety
///
/// `*bits` is the word of a value that stays alive for `'a`.
pub unsafe fn borrow<'a>(bits: &'a u64) -> &'a Handle {
    unsafe { Handle::borrow(bits as *const u64 as *const Value) }
}

/// Words seen as handles (`borrow`, for each).
///
/// # Safety
///
/// As `borrow`.
pub unsafe fn borrow_all<'a>(bits: &'a [u64]) -> &'a [Handle] {
    unsafe { core::slice::from_raw_parts(bits.as_ptr() as *const Handle, bits.len()) }
}

impl Vm {
    /// Runs `f` with a `Cx`, wherever the host is: at its own level (no JS runs: the operations
    /// of `f` work at the bottom of the register stack, and the native stack budget is measured
    /// from here), or inside one of its functions (the `Cx` is that call's).
    pub fn enter<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        if self.running() {
            return f(unsafe { Cx::of(self) });
        }
        self.collect_if_grown();
        unsafe {
            (*rt::rt()).stack_limit = rt::stack_position().saturating_sub(self.stack_budget());
            self.native.top = self.stack_bottom();
            self.native.new_target = Value::UNDEFINED;
            let r = f(Cx::of(self));
            (*rt::rt()).stack_limit = 0;
            r
        }
    }

    /// `enter` in a world (`world.rs`): it is the current one while `f` runs. At the host's own
    /// level it stays the current one; inside one of the host's functions the world the JS
    /// below runs in is put back.
    pub fn enter_in<R>(&mut self, world: u32, f: impl FnOnce(&mut Cx) -> R) -> R {
        let back = self.current_world();
        self.switch(world);
        let r = self.enter(f);
        if self.running() {
            self.switch(back);
        }
        r
    }

    /// Runs a compiled module's top-level code (`run_module`), the result or the exception as
    /// handles.
    pub fn eval(&mut self, module: Module) -> Result<Handle, Handle> {
        self.eval_module(module).map(Handle::from_raw).map_err(Handle::from_raw)
    }

    /// `eval` in a world, as `enter_in` runs a closure in one.
    pub fn eval_in(&mut self, world: u32, module: Module) -> Result<Handle, Handle> {
        let back = self.current_world();
        self.switch(world);
        let r = self.eval(module);
        if self.running() {
            self.switch(back);
        }
        r
    }

    /// Runs one waiting job: `None` when none waits, `Err` with what it threw. Only when no JS
    /// runs.
    pub fn run_one_job(&mut self) -> Option<Result<(), Handle>> {
        self.run_job().map(|r| r.map_err(Handle::from_raw))
    }

    /// Sets (or with `None` removes) the listener for unhandled rejections.
    pub fn set_rejection_hook(&mut self, hook: Option<RejectionHook>, data: *mut c_void) {
        self.rejection = hook.map(|h| (h, data));
    }

    /// The pending exception, if a call left one (undefined otherwise), no longer pending.
    pub fn take_pending(&mut self) -> Handle {
        Handle::from_raw(self.take_exception())
    }

    /// Makes `v` the pending exception: what a host function does before it returns
    /// `EXCEPTION`.
    pub fn set_pending(&mut self, v: Handle) {
        self.throw(v.into_raw());
    }
}

/// The `NativeFn` of every host function. The window of a call has the callee three slots below
/// `this` (`Vm::call_at`'s picture), and every way a host function is called builds that window:
/// the iteration protocol's direct call of a native `next` leaves host functions out.
fn trampoline(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    unsafe {
        let callee = *(this as *const Handle as *const Value).sub(3);
        let host = if callee.is_object() && (*callee.ptr::<Header>()).kind == KIND_NATIVE { (*callee.ptr::<Native>()).host } else { core::ptr::null_mut() };
        if host.is_null() {
            crate::vm::fatal("a host function called outside a call window");
        }
        // The object can be released by the call it serves (the last reference dropped by the
        // host's code): what the call needs is read first.
        let (context, call, data, magic) = ((*host).context, (*host).call, (*host).data, (*host).magic);
        let argv = args.as_slice();
        let _ = cx;
        let r = call(context, data, magic, this.raw().0, argv.len() as i32, argv.as_ptr() as *const u64);
        if r == EXCEPTION { Err(Throw::pending()) } else { Ok(Handle::from_raw(Value(r))) }
    }
}

/// A function object named `name` that calls `f`.
pub fn function(name: &str, length: u8, f: HostFn) -> Handle {
    let v = crate::vm::new_native(name, trampoline, length);
    unsafe { (*v.ptr::<Native>()).host = Box::into_raw(Box::new(f)) };
    Handle::from_raw(v)
}

/// The data of an object the host made (`object`).
struct Opaque {
    class: u32,
    data: *mut c_void,
    finalizer: Option<Finalizer>,
}

impl crate::native::Trace for Opaque {}

impl Drop for Opaque {
    fn drop(&mut self) {
        if let Some(f) = self.finalizer {
            unsafe { f(self.data) };
        }
    }
}

/// A new plain object that carries `data` as an instance of the host's class `class` (a number
/// the host gives its classes); `finalizer` gets `data` when the object is freed.
pub fn object(cx: &mut Cx, class: u32, data: *mut c_void, finalizer: Option<Finalizer>) -> Handle {
    cx.new_object_with(crate::native::Intrinsic::ObjectPrototype, Opaque { class, data, finalizer })
}

/// The pointer of an object made by `object` with this class; null for anything else.
pub fn opaque(v: &Handle, class: u32) -> *mut c_void {
    unsafe { host_data(v.raw()) }
        .and_then(|d| d.downcast_ref::<Opaque>())
        .filter(|o| o.class == class)
        .map_or(core::ptr::null_mut(), |o| o.data)
}

/// The bytes of a typed array: its element type, where they are, and how many elements. The
/// pointer is good while the array lives (its buffer is never moved or resized).
pub fn typed_array_data(v: &Handle) -> Option<(crate::native::Elem, *mut u8, usize)> {
    unsafe { typedarray::data(v.raw()) }
}

/// The bytes of an ArrayBuffer, good while it lives.
pub fn array_buffer_data(v: &Handle) -> Option<(*mut u8, usize)> {
    unsafe { typedarray::with_bytes(v.raw(), |b| (b.as_mut_ptr(), b.len())) }
}

/// The global object.
pub fn global() -> Handle {
    // It is made with the global bindings.
    for v in crate::realm::globals() {
        unsafe { decref_if_heap(v) };
    }
    let v = crate::realm::global_this();
    unsafe { crate::object::incref_if_heap(v) };
    Handle::from_raw(v)
}

/// Releases a word (`from_bits` and a drop): for a host that frees without a VM at hand.
///
/// # Safety
///
/// As `from_bits`.
pub unsafe fn release(bits: u64) {
    unsafe { decref_if_heap(Value(bits)) };
}

/// The address of an object's cell (stable while it lives); null for a primitive.
pub fn identity(v: &Handle) -> *const c_void {
    if v.is_object() { v.raw().ptr::<Header>() as *const c_void } else { core::ptr::null() }
}
