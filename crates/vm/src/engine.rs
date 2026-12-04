//! The engine and its contexts: [`Engine`], [`Context`], [`Persistent`].
//!
//! Every operation enters the VM through `Inner::enter`, which is `Vm::enter_in` (the door the C
//! API takes too) with the checks this API adds: no entry from a finalizer, no JS while bytes are
//! lent, and the work left for when the outermost entry returns (a panic of a native function
//! resumed, contexts dropped while JS ran freed).

use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::marker::PhantomData;
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use tsundere_core::Vm;
use tsundere_core::host::{self, EXCEPTION, HostFn};
use tsundere_core::native::{Cx, Handle, Throw};

use crate::{Class, Error, ErrorKind, Exception, Program, TypedArrayKind, Value, shared};

/// A native function as the engine keeps it.
type NativeFn = dyn for<'a> Fn(&Context<'a>, &Value<'a>, &[Value<'a>]) -> Result<Value<'a>, Value<'a>>;

/// The listener for rejections.
type RejectionFn = dyn for<'a> Fn(&Context<'a>, &Value<'a>, &Value<'a>, bool);

thread_local! {
    /// The engine of this thread, while one lives (there is one in the process at most): what a
    /// `Persistent` dropped later releases its value through.
    static ENGINE: Cell<*const Inner> = const { Cell::new(core::ptr::null()) };
    /// Finalizers running (host values and native functions dropped by the engine): the engine
    /// must not be entered from one.
    static FINALIZING: Cell<u32> = const { Cell::new(0) };
}

/// The engines' numbers in the process, so that a class or a persistent value of an engine that
/// is gone is told from the live one's.
static SERIAL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// Runs host code the engine calls while it frees something (a host value's `Drop`, a native
/// function's captured state, an external buffer's release): it must not enter the engine, and a
/// panic cannot unwind through the engine's frames, so it ends the process.
pub(crate) fn finalize(f: impl FnOnce()) {
    let _ = FINALIZING.try_with(|c| c.set(c.get() + 1));
    let r = catch_unwind(AssertUnwindSafe(f));
    let _ = FINALIZING.try_with(|c| c.set(c.get() - 1));
    if r.is_err() {
        eprintln!("tsundere: a host value's drop panicked while the engine freed it");
        std::process::abort();
    }
}

/// The engine: the VM with the builtins, whose [`Context`]s run programs. One exists in the
/// process at a time (the engine's runtime state is the process's); it is used from the thread
/// that made it (`!Send`, `!Sync`).
///
/// Every [`Value`] is tied to its engine by a lifetime: the engine cannot be dropped while one
/// exists. Dropping it frees everything JS made, running the drops of every host value that is
/// left.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tsundere_vm::{Engine, Error};
/// let engine = Engine::new()?;
/// assert!(matches!(Engine::new(), Err(Error::EngineExists)));
/// drop(engine);
/// let again = Engine::new()?; // once the first is gone
/// # drop(again);
/// # Ok(())
/// # }
/// ```
pub struct Engine {
    inner: Box<Inner>,
}

/// The engine's state. In a box, so that a native function's pointer to it holds when the
/// `Engine` moves.
pub(crate) struct Inner {
    vm: *mut Vm,
    pub(crate) serial: u64,
    /// Context 0, the VM's first, has been handed out.
    first: Cell<bool>,
    /// The panic of a native function, carried through JS as an exception to the outermost
    /// entry, which resumes it (the first one; later ones are dropped).
    panic: Cell<Option<Box<dyn Any + Send>>>,
    /// Contexts dropped while JS ran, freed when the outermost entry returns.
    deferred: RefCell<Vec<u32>>,
    /// The classes and their prototypes.
    pub(crate) classes: RefCell<Vec<(u32, Handle)>>,
    rejection: RefCell<Option<Rc<RejectionFn>>>,
    /// The values `Persistent`s keep, and the free places among them.
    kept: RefCell<(Vec<Option<Handle>>, Vec<u32>)>,
}

impl Engine {
    /// The engine, with its first context to be handed out by [`context`](Engine::context).
    /// [`Error::EngineExists`] while another engine lives, on this thread or another. With the
    /// `dere` feature, the JIT compiles typed functions from here on (unless `TSUN_DERE=0`).
    pub fn new() -> Result<Engine, Error<'static>> {
        let vm = shared::new_vm().ok_or(Error::EngineExists)?;
        let inner = Box::new(Inner {
            vm: Box::into_raw(vm),
            serial: SERIAL.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
            first: Cell::new(false),
            panic: Cell::new(None),
            deferred: RefCell::new(Vec::new()),
            classes: RefCell::new(Vec::new()),
            rejection: RefCell::new(None),
            kept: RefCell::new((Vec::new(), Vec::new())),
        });
        ENGINE.with(|e| e.set(&*inner));
        Ok(Engine { inner })
    }

    /// A context: a global object and builtins of its own over the engine's one heap, so that
    /// what one program does to `Array.prototype` or to its globals the next does not see. Any
    /// number may exist; values pass freely between them. Dropping a context frees its globals
    /// and what only they held (values of it the host still has stay good).
    pub fn context(&self) -> Context<'_> {
        let inner = &*self.inner;
        inner.check(false);
        // SAFETY: the VM lives as long as the engine; making a context runs no JS and is allowed
        // wherever the host is (`Vm::new_context`).
        let id = if !inner.first.replace(true) { 0 } else { unsafe { (*inner.vm).new_context() } };
        Context { inner, id, owned: true }
    }

    /// Frees the objects that only keep each other alive (cycles), which counting alone never
    /// frees: how many went. The engine also collects by itself when its heap has grown by half
    /// since the last collection, when the host next enters it. Runs the drops of host values
    /// that were in such cycles; never JS.
    pub fn collect(&self) -> usize {
        self.inner.check(false);
        // SAFETY: the VM lives as long as the engine; a collection is sound wherever the host can
        // be (counts are consistent there: `gc.rs`), and not from a finalizer (`check`).
        unsafe { (*self.inner.vm).collect().freed }
    }

    /// The native stack JS may use below the host's call into the engine, in bytes (256 KB by
    /// default: about 350 levels of a recursion through `Array.prototype.map`). Deeper JS throws
    /// JS's RangeError. A host on a thread with a smaller or larger stack sets it.
    pub fn set_stack_budget(&self, bytes: usize) {
        // SAFETY: the VM lives as long as the engine; a number it reads at the next entry.
        unsafe { (*self.inner.vm).set_stack_budget(bytes) };
    }

    /// Sets the listener for promise rejections: called with a promise rejected while nothing
    /// handles it and the reason (`handled` false), and again with the same promise when a
    /// handler is added to it later (`handled` true). The context is the one JS runs in. It may
    /// call back into the engine. A later call replaces the listener.
    pub fn on_rejection<F>(&self, f: F)
    where
        F: for<'a> Fn(&Context<'a>, &Value<'a>, &Value<'a>, bool) + 'static,
    {
        *self.inner.rejection.borrow_mut() = Some(Rc::new(f));
        // SAFETY: the VM lives as long as the engine, and the hook's data (the engine's state,
        // in its box) until `drop` unsets it before the VM goes.
        unsafe { (*self.inner.vm).set_rejection_hook(Some(rejection), &*self.inner as *const Inner as *mut c_void) };
    }
}

impl core::fmt::Debug for Engine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Engine").field("serial", &self.inner.serial).finish_non_exhaustive()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let inner = &*self.inner;
        // From here a `Persistent` dropped (by a host value the VM frees below) has nothing to
        // release: its value goes with the list.
        let _ = ENGINE.try_with(|e| e.set(core::ptr::null()));
        // What the engine holds of the heap goes while the VM lives.
        let kept = core::mem::take(&mut *inner.kept.borrow_mut());
        drop(kept);
        let classes = core::mem::take(&mut *inner.classes.borrow_mut());
        drop(classes);
        // SAFETY: the VM is alive until the next statement.
        unsafe { (*inner.vm).set_rejection_hook(None, core::ptr::null_mut()) };
        inner.rejection.borrow_mut().take();
        // SAFETY: the box `new` made; no value of the engine exists (they borrow it), and the
        // finalizers it runs cannot enter it (`finalize`).
        drop(unsafe { Box::from_raw(inner.vm) });
        drop(inner.panic.take());
    }
}

impl Inner {
    fn vm(&self) -> *mut Vm {
        self.vm
    }

    /// What every entry checks: not from a finalizer, and no JS while bytes are lent.
    pub(crate) fn check(&self, js: bool) {
        if FINALIZING.try_with(|c| c.get()).unwrap_or(0) != 0 {
            panic!("the engine was entered from a finalizer (a host value's drop while the engine freed it)");
        }
        if js && crate::value::viewing() {
            panic!("JS cannot run while the bytes of a buffer are lent out (`Value::with_bytes`)");
        }
    }

    /// Runs `f` with a `Cx` in context `id` (`Vm::enter_in`).
    pub(crate) fn enter<R>(&self, id: u32, js: bool, f: impl FnOnce(&mut Cx) -> R) -> R {
        self.check(js);
        // SAFETY: the VM lives as long as `self`. When JS runs below (a native function calls
        // back), the VM is in the state of that call, which is what `enter_in` is for.
        let r = unsafe { (*self.vm()).enter_in(id, f) };
        self.after();
        r
    }

    /// What waits for the outermost entry to return: no JS runs below it any more.
    pub(crate) fn after(&self) {
        // SAFETY: as `enter`.
        if unsafe { (*self.vm()).is_running() } {
            return;
        }
        let deferred = core::mem::take(&mut *self.deferred.borrow_mut());
        for id in deferred {
            // SAFETY: as `enter`; no JS runs, so no context is in use by JS.
            unsafe { (*self.vm()).free_context(id) };
        }
        if let Some(p) = self.panic.take() {
            resume_unwind(p);
        }
    }

    /// Keeps the first panic of a native function for the outermost entry.
    fn stash(&self, p: Box<dyn Any + Send>) {
        let first = self.panic.take();
        self.panic.set(Some(first.unwrap_or(p)));
    }

    fn free_context(&self, id: u32) {
        // SAFETY: as `enter`. Not while JS runs (its context could be this one), nor from a
        // finalizer (the engine is freeing something): the outermost entry frees it then.
        let finalizing = FINALIZING.try_with(|c| c.get()).unwrap_or(0) != 0;
        if finalizing || unsafe { (*self.vm()).is_running() } {
            self.deferred.borrow_mut().push(id);
        } else {
            // SAFETY: as above.
            unsafe { (*self.vm()).free_context(id) };
        }
    }
}

/// The text of a thrown value: its ToString as JS converts it (an object's own `toString`), or
/// the engine's fixed text when that throws in turn; an error's message; its stack.
fn caught(cx: &mut Cx, v: &Handle) -> (String, String, Option<String>) {
    fn text_of(cx: &mut Cx, v: &Handle) -> String {
        if !v.is_object() {
            return host::display(v);
        }
        cx.to_rust_string(v).unwrap_or_else(|t| {
            drop(cx.catch(t));
            host::display(v)
        })
    }
    let text = text_of(cx, v);
    let message = if v.is_error() {
        match cx.get(v, "message") {
            Ok(m) if m.is_string() => text_of(cx, &m),
            Ok(_) => String::new(),
            Err(t) => {
                drop(cx.catch(t));
                String::new()
            }
        }
    } else {
        text.clone()
    };
    let stack = cx.own_data(v, "stack").filter(|s| s.is_string()).and_then(|s| cx.to_rust_string(&s).ok());
    (text, message, stack)
}

/// A context of the engine: a global object and builtins of its own, in which programs run and
/// values are made ([`Engine::context`]). A native function is given the context it was made in.
///
/// Its methods take `&self`: the engine is single-threaded and a native function, called from
/// JS, can call back into the context that runs it.
pub struct Context<'e> {
    pub(crate) inner: &'e Inner,
    id: u32,
    /// The host's handle, which frees the context when dropped; a native function's view of its
    /// context does not.
    owned: bool,
}

impl Drop for Context<'_> {
    fn drop(&mut self) {
        if self.owned {
            self.inner.free_context(self.id);
        }
    }
}

impl core::fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Context").field("id", &self.id).finish()
    }
}

/// Which context a [`Context`] is ([`Context::id`]): a number the host can keep and compare (a
/// native function told a late call from a context the host has swapped out). Never reused by
/// another context of the engine.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ContextId(u32);

impl<'e> Context<'e> {
    /// Which context this is: the same for the host's handle and for the view a native function
    /// of the context is given.
    pub fn id(&self) -> ContextId {
        ContextId(self.id)
    }

    /// A native function's view of the context it was made in.
    fn view(inner: &'e Inner, id: u32) -> Context<'e> {
        Context { inner, id, owned: false }
    }

    /// Runs `f` in this context.
    pub(crate) fn enter<R>(&self, js: bool, f: impl FnOnce(&mut Cx) -> R) -> R {
        self.inner.enter(self.id, js, f)
    }

    /// Runs `f` in this context: what it throws, caught.
    pub(crate) fn attempt<R>(&self, js: bool, f: impl FnOnce(&mut Cx) -> Result<R, Throw>) -> Result<R, Exception<'e>> {
        let r = self.enter(js, |cx| {
            f(cx).map_err(|t| {
                let v = cx.catch(t);
                let parts = caught(cx, &v);
                (v, parts)
            })
        });
        r.map_err(|(v, (text, message, stack))| Exception::new(Value::new(v), text, message, stack))
    }

    /// An exception the VM handed over (owned), with its texts.
    fn exception(&self, v: Handle) -> Exception<'e> {
        let (text, message, stack) = self.enter(false, |cx| caught(cx, &v));
        Exception::new(Value::new(v), text, message, stack)
    }

    /// Runs a program's top-level code in this context: its result (a script's top level gives
    /// undefined) or what it threw. The program sees this context's global object and builtins;
    /// its top-level declarations are its own (a later program does not see them), what it puts
    /// on the global object stays there. Each run loads the program anew, and what is loaded
    /// stays until the context is dropped and nothing of it is left (`collect`). The jobs it
    /// leaves (promise reactions) wait for [`run_jobs`](Context::run_jobs).
    pub fn run(&self, program: &Program) -> Result<Value<'e>, Exception<'e>> {
        self.inner.check(true);
        // SAFETY: a `Program` holds bytes `read` verified, which it never changes.
        let module = unsafe { shared::read_verified(program.as_bytes()) };
        self.eval_module(module)
    }

    /// Compiles a script and runs its top-level code in this context, as [`run`](Context::run)
    /// runs a program: what [`compile`](crate::compile) and `run` do, with no bytecode file
    /// between (nothing is verified: the compiler's output is trusted). `name` names the
    /// script in its errors' positions; one that ends in `.ts` is TypeScript.
    #[cfg(feature = "compiler")]
    #[cfg_attr(docsrs, doc(cfg(feature = "compiler")))]
    pub fn eval(&self, source: &str, name: &str) -> Result<Value<'e>, Error<'e>> {
        self.inner.check(true);
        let module = shared::compile_module(source, name).map_err(Error::Compile)?;
        Ok(self.eval_module(module)?)
    }

    fn eval_module(&self, module: tsundere_core::Module) -> Result<Value<'e>, Exception<'e>> {
        // SAFETY: as `Inner::enter`.
        let r = unsafe { (*self.inner.vm()).eval_in(self.id, module) };
        let r = match r {
            Ok(v) => Ok(Value::new(v)),
            Err(e) => Err(self.exception(e)),
        };
        self.inner.after();
        r
    }

    /// Runs the job (a promise's reaction) that waits longest, of any context: true when one
    /// ran, false when none waits. What a job lets out is an engine fault (a reaction catches
    /// what its handler throws). The host decides when jobs run: JS's way is after each of its
    /// calls into the engine. Panics when called from inside a native function (JS runs then).
    pub fn run_job(&self) -> Result<bool, Exception<'e>> {
        self.inner.check(true);
        // SAFETY: as `Inner::enter`.
        let vm = self.inner.vm();
        assert!(!unsafe { (*vm).is_running() }, "jobs run when no JS does, not from inside a native function");
        // The jobs run with this context current. SAFETY: as `Inner::enter`; no JS runs (just
        // asserted), which is when a job may run (`Vm::run_one_job`).
        unsafe { (*vm).enter_in(self.id, |_| ()) };
        let r = match unsafe { (*vm).run_one_job() } {
            None => Ok(false),
            Some(Ok(())) => Ok(true),
            Some(Err(e)) => Err(self.exception(e)),
        };
        self.inner.after();
        r
    }

    /// Runs the waiting jobs, those they add included, until none waits; stops at the first
    /// that throws (the rest wait for the next call).
    pub fn run_jobs(&self) -> Result<(), Exception<'e>> {
        while self.run_job()? {}
        Ok(())
    }

    // --- making values

    /// The global object.
    pub fn global(&self) -> Value<'e> {
        Value::new(self.enter(false, |_| host::global()))
    }

    /// A new plain object.
    pub fn object(&self) -> Value<'e> {
        Value::new(self.enter(false, |cx| cx.object()))
    }

    /// A new empty array.
    pub fn array(&self) -> Value<'e> {
        Value::new(self.enter(false, |cx| cx.array(Vec::new())))
    }

    /// A string of this text. A RangeError past the engine's longest string.
    pub fn string(&self, text: &str) -> Result<Value<'e>, Exception<'e>> {
        self.attempt(false, |cx| cx.string(text)).map(Value::new)
    }

    /// A new error of `kind` with `message`, not thrown: a native function throws it by
    /// returning it as its `Err`.
    pub fn error(&self, kind: ErrorKind, message: &str) -> Value<'e> {
        let made = self.enter(false, |cx| cx.new_error(shared::error_kind(kind), message).unwrap_or_else(|t| cx.catch(t)));
        Value::new(made)
    }

    /// `Err` of a new error: what a native function returns to throw one.
    ///
    /// ```
    /// # use tsundere_vm::{Context, ErrorKind, Value};
    /// fn half<'a>(ctx: &Context<'a>, x: &Value<'a>) -> Result<Value<'a>, Value<'a>> {
    ///     match x.as_number() {
    ///         Some(x) => Ok((x / 2.0).into()),
    ///         None => ctx.throw(ErrorKind::Type, "half of a number only"),
    ///     }
    /// }
    /// ```
    pub fn throw<T>(&self, kind: ErrorKind, message: &str) -> Result<T, Value<'e>> {
        Err(self.error(kind, message))
    }

    /// A function named `name` with `length` (its declared parameters, as JS reads it) that runs
    /// `f` with this context, `this` and the arguments (as many as the call passed); `Ok` is its
    /// result, `Err` a value it throws.
    ///
    /// `f` is `'static`: it owns what it keeps (state shared with the host goes in an `Rc`), and
    /// it can keep no [`Value`] (one to keep goes in a [`Persistent`]). It is dropped when the
    /// function object is freed. It may be called again from inside itself (it calls JS that
    /// calls it), so it is `Fn`: what it changes is in a `Cell` or a `RefCell`. A panic in it
    /// becomes a JS exception that unwinds the JS below it, and is resumed when control comes
    /// back to the host's call into the engine.
    pub fn function<F>(&self, name: &str, length: u8, f: F) -> Value<'e>
    where
        F: for<'a> Fn(&Context<'a>, &Value<'a>, &[Value<'a>]) -> Result<Value<'a>, Value<'a>> + 'static,
    {
        let f: Rc<NativeFn> = Rc::new(f);
        let data = Box::into_raw(Box::new(f)) as *mut c_void;
        let host = HostFn { context: self.inner as *const Inner as *mut c_void, call: call_native, data, magic: self.id as i32, finalizer: Some(drop_native) };
        // A function's shape is its context's (`Function.prototype`).
        Value::new(self.enter(false, |_| host::function(name, length, host)))
    }

    /// A new class of host objects whose instances own a `T` ([`Class`]). `name` is what
    /// `Object.prototype.toString` shows of an instance (`[object Sprite]`).
    pub fn class<T: 'static>(&self, name: &str) -> Class<T> {
        Class::make(self, name)
    }

    /// A new ArrayBuffer over a copy of `bytes`. A RangeError past the longest buffer (2^31 -
    /// 2^16 - 1 bytes).
    pub fn array_buffer(&self, bytes: &[u8]) -> Result<Value<'e>, Exception<'e>> {
        self.attempt(false, |cx| shared::array_buffer(cx, bytes)).map(Value::new)
    }

    /// A new typed array of `kind` over a copy of `bytes` (in the machine's byte order); a
    /// RangeError when they are not a whole number of elements.
    pub fn typed_array(&self, kind: TypedArrayKind, bytes: &[u8]) -> Result<Value<'e>, Exception<'e>> {
        self.attempt(false, |cx| shared::typed_array(cx, kind, bytes)).map(Value::new)
    }

    /// A new ArrayBuffer over `len` bytes of the host's at `data`, not copied: JS reads and
    /// writes them there. `release` runs exactly once: when the buffer is freed, or at once when
    /// it cannot be made (past the longest buffer: a RangeError).
    ///
    /// # Safety
    ///
    /// `data` is valid for reads and writes of `len` bytes (any pointer when `len` is 0) until
    /// `release` runs, and no other thread touches them meanwhile. This thread touches them
    /// only through the engine ([`Value::with_bytes`]) or while no JS runs and no view is lent.
    pub unsafe fn array_buffer_external(&self, data: *mut u8, len: usize, release: impl FnOnce() + 'static) -> Result<Value<'e>, Exception<'e>> {
        let opaque = Box::into_raw(Box::new(Box::new(release) as Box<dyn FnOnce()>)) as *mut c_void;
        // SAFETY: the memory is the caller's promise; `opaque` is the box `run_release` takes,
        // which the engine calls exactly once.
        self.attempt(false, |cx| unsafe { shared::external_buffer(cx, data, len, run_release, opaque) }).map(Value::new)
    }

    /// A new typed array of `kind` over `len` bytes of the host's at `data` (a whole number of
    /// elements, else a RangeError), not copied: [`array_buffer_external`](Context::array_buffer_external)
    /// and a view of all of it. `release` runs exactly once.
    ///
    /// # Safety
    ///
    /// As `array_buffer_external`.
    pub unsafe fn typed_array_external(&self, kind: TypedArrayKind, data: *mut u8, len: usize, release: impl FnOnce() + 'static) -> Result<Value<'e>, Exception<'e>> {
        let opaque = Box::into_raw(Box::new(Box::new(release) as Box<dyn FnOnce()>)) as *mut c_void;
        // SAFETY: as `array_buffer_external`.
        self.attempt(false, |cx| unsafe { shared::external_typed_array(cx, kind, data, len, run_release, opaque) }).map(Value::new)
    }

    /// Keeps `value` for the host beyond this scope: a [`Persistent`].
    pub fn persist(&self, value: &Value<'e>) -> Persistent {
        let mut kept = self.inner.kept.borrow_mut();
        let (slots, free) = &mut *kept;
        let h = value.handle().clone();
        let slot = match free.pop() {
            Some(i) => {
                slots[i as usize] = Some(h);
                i
            }
            None => {
                slots.push(Some(h));
                (slots.len() - 1) as u32
            }
        };
        Persistent { engine: self.inner.serial, slot, _not_send: PhantomData }
    }
}

/// The function every native function of this API runs (`HostFn::call`): `context` is the
/// engine's state, `data` the function's `Rc`, `magic` its context.
unsafe extern "C" fn call_native(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64 {
    // SAFETY: the engine lives while any of its functions can be called (the VM is dropped
    // before its state), and `data` is the box `Context::function` made, alive while the
    // function object is.
    let inner = unsafe { &*(context as *const Inner) };
    // One more owner for the call: the function object can be freed by what it runs (its last
    // reference dropped), and the closure must outlive the call.
    let f = unsafe { (*(data as *const Rc<NativeFn>)).clone() };
    let ctx = Context::view(inner, magic as u32);
    // SAFETY: `this` and the arguments are alive for the call (the caller's frame holds them).
    let (this, args) = unsafe { (Value::borrow_bits(&this), Value::borrow_all(argv, argc)) };
    let r = catch_unwind(AssertUnwindSafe(|| f(&ctx, this, args)));
    // SAFETY: as `Inner::enter`: this is the VM's call of a native function.
    let vm = unsafe { &mut *inner.vm() };
    match r {
        Ok(Ok(v)) => host::into_bits(v.into_handle()),
        Ok(Err(e)) => {
            vm.set_pending(e.into_handle());
            EXCEPTION
        }
        Err(p) => {
            let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
            inner.stash(p);
            let msg = format!("a native function panicked: {what}");
            vm.enter_in(magic as u32, |cx| drop(cx.error(tsundere_core::native::ErrorKind::Error, &msg)));
            EXCEPTION
        }
    }
}

/// Drops a native function's closure (`HostFn::finalizer`), with its function object.
unsafe extern "C" fn drop_native(data: *mut c_void) {
    // SAFETY: the box `Context::function` made, dropped once.
    finalize(|| drop(unsafe { Box::from_raw(data as *mut Rc<NativeFn>) }));
}

/// Runs an external buffer's release, once.
unsafe extern "C" fn run_release(opaque: *mut c_void) {
    // SAFETY: the box `array_buffer_external` made, taken once.
    finalize(|| (unsafe { Box::from_raw(opaque as *mut Box<dyn FnOnce()>) })());
}

/// The VM's listener for rejections (`Vm::set_rejection_hook`), with the engine's state as data.
unsafe extern "C" fn rejection(data: *mut c_void, promise: u64, reason: u64, handled: bool) {
    // SAFETY: set by `on_rejection` with the engine's state, unset before it goes.
    let inner = unsafe { &*(data as *const Inner) };
    let Some(f) = inner.rejection.borrow().clone() else { return };
    // SAFETY: the VM calls this hook while it lives.
    let ctx = Context::view(inner, unsafe { (*inner.vm()).current_context() });
    // SAFETY: both are borrowed for the call.
    let (promise, reason) = unsafe { (Value::borrow_bits(&promise), Value::borrow_bits(&reason)) };
    if let Err(p) = catch_unwind(AssertUnwindSafe(|| f(&ctx, promise, reason, handled))) {
        inner.stash(p);
    }
}

/// A value the host keeps beyond the scope of its [`Value`] ([`Context::persist`]): `'static`,
/// so that a native function can keep one (a callback for later). The value lives while the
/// `Persistent` does (or until the engine is dropped); [`get`](Persistent::get) gives it back.
///
/// The engine's collector does not see through it: a value it keeps, and all that value
/// reaches, is alive; a cycle through it is never freed. It stays on the engine's thread
/// (`!Send`). Dropped after its engine, it does nothing.
///
/// ```
/// # use std::{cell::RefCell, rc::Rc};
/// # use tsundere_vm::{Engine, Persistent, Value};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// // `later(f)` keeps `f`; the host calls it when it chooses.
/// let waiting: Rc<RefCell<Vec<Persistent>>> = Rc::default();
/// let keep = waiting.clone();
/// let later = ctx.function("later", 1, move |ctx, _, args| {
///     keep.borrow_mut().extend(args.first().map(|f| ctx.persist(f)));
///     Ok(Value::undefined())
/// });
/// ctx.global().set(&ctx, "later", later)?;
/// ctx.eval("globalThis.n = 0; later(() => { globalThis.n += 1; });", "app.js")?;
/// for f in waiting.take() {
///     f.get(&ctx).call(&ctx, &Value::undefined(), &[])?;
/// }
/// assert_eq!(ctx.global().get(&ctx, "n")?.as_number(), Some(1.0));
/// # Ok(())
/// # }
/// ```
pub struct Persistent {
    engine: u64,
    slot: u32,
    _not_send: PhantomData<*const ()>,
}

impl Persistent {
    /// The value, for this engine (panics for a context of another engine).
    pub fn get<'e>(&self, ctx: &Context<'e>) -> Value<'e> {
        assert!(self.engine == ctx.inner.serial, "a persistent value used with another engine than its own");
        let kept = ctx.inner.kept.borrow();
        Value::new(kept.0[self.slot as usize].clone().expect("a persistent value's place"))
    }
}

impl core::fmt::Debug for Persistent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Persistent").field("slot", &self.slot).finish()
    }
}

impl Drop for Persistent {
    fn drop(&mut self) {
        let Ok(engine) = ENGINE.try_with(|e| e.get()) else { return };
        if engine.is_null() {
            return;
        }
        // SAFETY: the engine of this thread, alive while `ENGINE` points at it.
        let inner = unsafe { &*engine };
        if inner.serial != self.engine {
            return;
        }
        // Out of the list first: the release can drop another `Persistent` (a host value's).
        let value = {
            let mut kept = inner.kept.borrow_mut();
            let (slots, free) = &mut *kept;
            let v = slots.get_mut(self.slot as usize).and_then(Option::take);
            if v.is_some() {
                free.push(self.slot);
            }
            v
        };
        drop(value);
    }
}
