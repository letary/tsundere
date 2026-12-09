//! The engine and its contexts: [`Engine`], [`Context`], [`Persistent`].
//!
//! Every operation enters the VM through `Inner::enter`, which is `Vm::enter_in` (the door the C
//! API takes too) with the checks this API adds: no entry from a finalizer, no JS while bytes are
//! lent, and the work left for when the outermost entry returns (a panic of a native function
//! resumed, contexts dropped while JS ran freed).

use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::marker::PhantomData;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::Mutex;
use tsundere_core::Vm;
use tsundere_core::host::{self, EXCEPTION, HostFn};
use tsundere_core::native::{Cx, Handle, Throw};

use crate::{Class, Error, ErrorKind, Exception, Key, Name, Program, TypedArrayKind, Value, shared};

/// An untyped native function as the engine keeps it.
type UntypedFn = dyn for<'a> Fn(&Context<'a>, &Value<'a>, &[Value<'a>]) -> Result<Value<'a>, Value<'a>>;

/// The listener for rejections.
type RejectionFn = dyn for<'a> Fn(&Context<'a>, &Value<'a>, &Value<'a>, bool);

thread_local! {
    /// What bars entries into the engine on this thread, one word that every entry reads
    /// (`Inner::check`): finalizers running (host values and native functions dropped by the
    /// engine, `FINALIZER`, counted): the engine must not be entered from one; a walk's visitor
    /// running (`WALK`) or a build's driver (`BUILD`): an entry at the host's level inside theirs
    /// would start the register stack and the bound on the native stack over under them; bytes
    /// lent (`LENT`, counted): JS must not run, which could write them; a leaf function running
    /// (`LEAF`, `FunctionOptions::leaf`): it promised not to enter the engine at all. All zero
    /// when the engine changes threads (`Engine::adopt_thread`).
    static BARRED: Cell<u64> = const { Cell::new(0) };
}

/// The parts of `BARRED`: a count each.
pub(crate) const FINALIZER: u64 = 1;
pub(crate) const WALK: u64 = 1 << 16;
pub(crate) const BUILD: u64 = 1 << 24;
pub(crate) const LENT: u64 = 1 << 32;
pub(crate) const LEAF: u64 = 1 << 56;

/// Adds (`bar`) or takes back (`unbar`) one of `BARRED`'s parts.
pub(crate) fn bar(by: u64) {
    let _ = BARRED.try_with(|b| b.set(b.get() + by));
}

pub(crate) fn unbar(by: u64) {
    let _ = BARRED.try_with(|b| b.set(b.get() - by));
}

pub(crate) fn barred() -> u64 {
    BARRED.try_with(Cell::get).unwrap_or(0)
}

/// The live engine (one in the process at most): what a `Persistent` dropped later releases its
/// value through, on the thread that runs the engine (the one that holds the runtime,
/// `tsundere_core::rt::owns_runtime`), which is the only thread that drops the engine.
static LIVE: AtomicPtr<Inner> = AtomicPtr::new(core::ptr::null_mut());
/// The live engine's VM: what the C API asks to tell a VM of the Rust API from one of its own.
static LIVE_VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());

/// Whether `vm` is the live engine's.
pub(crate) fn owns(vm: *mut Vm) -> bool {
    !vm.is_null() && LIVE_VM.load(Ordering::Acquire) == vm
}

/// The live engine, when it runs `vm`.
///
/// # Safety
///
/// Called on the thread that runs `vm` (where the engine cannot be dropped meanwhile).
unsafe fn live(vm: *mut Vm) -> Option<&'static Inner> {
    let p = LIVE.load(Ordering::Acquire);
    // SAFETY: the engine is alive while `LIVE` points at it, and on its thread it is not dropped
    // under the caller; `'static` stands for "during the caller's call".
    (owns(vm) && !p.is_null()).then(|| unsafe { &*p })
}

/// Whether the engine that runs `vm` has a listener for rejections.
///
/// # Safety
///
/// As `live`.
pub(crate) unsafe fn listens(vm: *mut Vm) -> bool {
    // SAFETY: the caller's promise.
    unsafe { live(vm) }.is_some_and(|inner| inner.rejection.borrow().is_some())
}

/// Whether the engine that runs `vm` has dropped context `id` while JS ran, to free it when that
/// JS returns (`Inner::deferred`).
///
/// # Safety
///
/// As `live`.
pub(crate) unsafe fn dropped(vm: *mut Vm, id: u32) -> bool {
    // SAFETY: the caller's promise.
    unsafe { live(vm) }.is_some_and(|inner| inner.deferred.borrow().contains(&id))
}

/// The `Persistent`s dropped on a thread that does not run their engine (and the raw numbers
/// released there, `Persistent::release_raw`): each one's place, generation and whether it is a
/// raw number's, released when a call into the engine next returns at the host's level
/// (`Inner::after`). `QUEUED` says the list may have some, so that an entry does not lock to see
/// it empty.
static RELEASED: Mutex<Vec<(u32, u32, bool)>> = Mutex::new(Vec::new());

/// The generations of the places `Persistent`s keep their values in: a number the process gives
/// each `persist` once (never 0), so that a place's raw number (`Persistent::into_raw`) taken
/// back after the place was freed, or reused, or of an engine that is gone, names nothing.
static GENERATION: AtomicU32 = AtomicU32::new(1);
static QUEUED: AtomicBool = AtomicBool::new(false);

/// The engines' numbers in the process, so that a class or a persistent value of an engine that
/// is gone is told from the live one's.
static SERIAL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// Runs host code the engine calls while it frees something (a host value's `Drop`, a native
/// function's captured state, an external buffer's release): it must not enter the engine, and a
/// panic cannot unwind through the engine's frames, so it ends the process.
pub(crate) fn finalize(f: impl FnOnce()) {
    bar(FINALIZER);
    let r = catch_unwind(AssertUnwindSafe(f));
    unbar(FINALIZER);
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
    pub(crate) inner: Box<Inner>,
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
    kept: RefCell<Kept>,
    /// What a build works with, kept for the next one (`Context::build`): its stacks, empty
    /// between builds, and the literals of the names objects were built with.
    pub(crate) building: RefCell<crate::build::Parts>,
    /// The classes the host named for `Struct` types (`Context::struct_class`): a context, the Rust
    /// type, its constructor, and the maker of its instances once one was made
    /// (`host::StructMaker`, good while the constructor is held here). A context's go when it is
    /// freed.
    pub(crate) structs: RefCell<Vec<(u32, core::any::TypeId, Handle, Cell<Option<host::StructMaker>>)>>,
    /// The shapes of the plain objects a struct type's results are in a context (`host::Literal`,
    /// good while the context is), found once each. A context's go when it is freed.
    pub(crate) literals: RefCell<Vec<(u32, core::any::TypeId, host::Literal)>>,
}

impl Engine {
    /// The engine, with its first context to be handed out by [`context`](Engine::context).
    /// [`Error::EngineExists`] while another engine lives, on this thread or another, and for good
    /// once the process's shared engine exists ([`Engine::shared`], what tests and libraries use).
    /// With the `dere` feature, the JIT compiles typed functions from here on (unless
    /// `TSUN_DERE=0`).
    pub fn new() -> Result<Engine, Error<'static>> {
        let _making = crate::shared_engine::making()?;
        Engine::make()
    }

    /// `new`, with no regard for the shared engine (which is made by this).
    pub(crate) fn make() -> Result<Engine, Error<'static>> {
        let vm = shared::new_vm().ok_or(Error::EngineExists)?;
        let inner = Box::new(Inner {
            vm: Box::into_raw(vm),
            serial: SERIAL.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
            first: Cell::new(false),
            panic: Cell::new(None),
            deferred: RefCell::new(Vec::new()),
            classes: RefCell::new(Vec::new()),
            rejection: RefCell::new(None),
            kept: RefCell::new(Kept::default()),
            building: RefCell::new(crate::build::Parts::default()),
            structs: RefCell::new(Vec::new()),
            literals: RefCell::new(Vec::new()),
        });
        LIVE.store(&*inner as *const Inner as *mut Inner, Ordering::Release);
        LIVE_VM.store(inner.vm, Ordering::Release);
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
    /// since the last collection, when the host next enters it ([`set_auto_collect`](Engine::set_auto_collect)
    /// changes that). Runs the drops of host values that were in such cycles; never JS. The time
    /// is that of a walk over the whole heap.
    pub fn collect(&self) -> usize {
        self.inner.check(false);
        // SAFETY: the VM lives as long as the engine; a collection is sound wherever the host can
        // be (counts are consistent there: `gc.rs`), and not from a finalizer (`check`).
        unsafe { (*self.inner.vm).collect().freed }
    }

    /// When the engine collects by itself, at the start of a call of the host's (never in the
    /// middle of JS): `Some(0)`, the default, when the heap has grown by half since the last
    /// collection (by 1 MB at least; the first at 4 MB); `Some(bytes)` when it has grown by that
    /// many bytes; `None` never, for a host that collects at moments of its own (between
    /// frames, [`collect`](Engine::collect)) and does not want a pass to land in its work. It
    /// counts from the heap's size now, and again from what each collection leaves.
    pub fn set_auto_collect(&self, headroom: Option<usize>) {
        // SAFETY: the VM lives as long as the engine; a number it reads at the next entry.
        unsafe { (*self.inner.vm).set_auto_collect(headroom) };
    }

    /// The heap's size in bytes: the pages it has taken (64 KB each), which it keeps for reuse.
    /// What a host's report of a collection shows before and after it.
    pub fn heap_size(&self) -> usize {
        // SAFETY: the VM lives as long as the engine.
        unsafe { (*self.inner.vm).heap_bytes() }
    }

    /// The cells allocated and freed since the process started, their difference what lives:
    /// `None` unless the core counts them (its `stats` feature, `tsundere-core/stats`), as the C
    /// API's `tsun_cell_counts` gives zeros then. A census for a report, not a measure of bytes.
    pub fn cell_counts(&self) -> Option<(u64, u64)> {
        self.inner.check(false);
        tsundere_core::rt::STATS.then(tsundere_core::rt::cell_counts)
    }

    /// The engine for the rest of the process, as `&'static Engine`: its contexts are
    /// `Context<'static>` and its values `Value<'static>`, which a host keeps anywhere (in a
    /// static, in a native function's state) and a native function may make and drop contexts
    /// and run programs with (the launcher of a host that swaps projects, "A host that lives as
    /// long as the process" in the crate's documentation).
    ///
    /// What it gives up is the end: the engine is never dropped, so at exit nothing it holds is
    /// freed, no host value's `Drop` runs (a host that must flush something at exit does it
    /// itself), no external buffer's release is called, and the engine's hold on the runtime is
    /// never let go (no second engine in the process; compiling on another thread waits for
    /// good, while on the engine's thread it does not).
    pub fn leak(self) -> &'static Engine {
        Box::leak(Box::new(self))
    }

    /// The native stack JS may use below the host's call into the engine, in bytes (256 KB by
    /// default: about 350 levels of a recursion through `Array.prototype.map`). Deeper JS throws
    /// JS's RangeError. A host on a thread with a smaller or larger stack sets it. It is measured
    /// from each of the host's outermost calls, on the thread that makes it: an engine handed to
    /// another thread ([`adopt_thread`](Engine::adopt_thread)) keeps its budget, which the host
    /// sets again for a stack of another size.
    pub fn set_stack_budget(&self, bytes: usize) {
        // SAFETY: the VM lives as long as the engine; a number it reads at the next entry.
        unsafe { (*self.inner.vm).set_stack_budget(bytes) };
    }

    /// Sets what is called when the system refuses the engine memory it cannot go on without, with
    /// the size of the request in bytes (`None` removes it): a small allocation in the middle of
    /// an operation (a cell of the heap, an object's slots), where no exception can be raised
    /// without leaving the operation half done. A size a program chose never comes here: a
    /// buffer, an array's elements or a string the system refuses is a RangeError the program
    /// can catch ("Array buffer allocation failed", "Invalid string length"). One handler for
    /// the process, as one engine is, so it is set without an engine (before one is made, say).
    ///
    /// It runs on the engine's thread inside the engine's operation: it must not enter the
    /// engine, and should allocate little. It may report, save what the host must not lose, and
    /// end the process its own way (`std::process::exit`). When it returns, or panics, the
    /// process ends as on any Rust allocation failure (`std::alloc::handle_alloc_error`: a
    /// message and an abort, unless the host set an alloc error hook). An allocation the
    /// builtins make through Rust's collections (a `Map`'s table, a `Vec`) fails that way
    /// directly, without this handler: limits.rs, "Memory".
    pub fn on_out_of_memory(handler: Option<fn(usize)>) {
        tsundere_core::vm::set_out_of_memory_handler(handler);
    }

    /// Sets the listener for promise rejections: called with a promise rejected while nothing
    /// handles it and the reason (`handled` false), and again with the same promise when a
    /// handler is added to it later (`handled` true). The context is the one JS runs in: the
    /// context of the code that rejected or handled the promise when that code was entered by
    /// the host, a job or a resumption (a call from JS to a function of another context keeps
    /// the caller's; the crate's documentation, "Contexts"). It may call back into the engine. A
    /// later call replaces the listener.
    pub fn on_rejection<F>(&self, f: F)
    where
        F: for<'a> Fn(&Context<'a>, &Value<'a>, &Value<'a>, bool) + 'static,
    {
        *self.inner.rejection.borrow_mut() = Some(Rc::new(f));
        // SAFETY: the VM lives as long as the engine; this is its thread.
        unsafe { shared::install_rejection(self.inner.vm) };
    }
}

impl Engine {
    /// The engine continues on the calling thread: a host that starts JS on one thread and goes
    /// on with it on another (a VR host's XR thread) calls this once on the new thread before it
    /// uses anything of the engine there. What was the old thread's goes with it: the runtime
    /// state the engine holds (compiling or loading a file on the old thread now waits for the
    /// engine, as on any other thread), the release of [`Persistent`]s (one dropped on the old
    /// thread later is released through the engine's queue, on the new thread). Nothing else of
    /// the engine is a thread's: its contexts, values, classes and native functions continue as
    /// they were; the stack budget is measured from each outermost call, wherever it is made.
    ///
    /// The engine and what holds it are `!Send`: [`Handover`] carries them across, under the
    /// same promise.
    ///
    /// # Safety
    ///
    /// The thread that used the engine until now no longer does: it is not inside a call into
    /// it (no native function of it is running there, no bytes are lent), and everything it did
    /// with the engine happens before this call (the host's hand-over synchronizes the two
    /// threads: a channel, a join, a lock). From now on that thread uses nothing of the engine
    /// (a value, a context, the engine) but dropping a [`Persistent`] it still holds; that it may
    /// do from the moment of the hand-over when the hand-over went through [`Handover::new`]
    /// (which ends that thread's hold on the engine at once), and from this call on otherwise.
    ///
    /// ```
    /// use std::sync::mpsc;
    /// use tsundere_vm::{Engine, Handover};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// ctx.eval("globalThis.n = 1;", "start.js")?;
    /// let kept = ctx.persist(&ctx.global());
    /// drop(ctx);
    /// let (send, receive) = mpsc::channel();
    /// // SAFETY: this thread does nothing more with the engine; the other adopts it first.
    /// send.send(unsafe { Handover::new((engine, kept)) })?;
    /// std::thread::spawn(move || {
    ///     let (engine, kept) = receive.recv().unwrap().into_inner();
    ///     // SAFETY: the thread that made the engine handed it over and stopped using it.
    ///     unsafe { engine.adopt_thread() };
    ///     let ctx = engine.context();
    ///     let global = kept.get(&ctx);
    ///     assert_eq!(global.get(&ctx, "n").unwrap().as_number(), Some(1.0));
    /// })
    /// .join()
    /// .unwrap();
    /// # Ok(())
    /// # }
    /// ```
    pub unsafe fn adopt_thread(&self) {
        self.inner.check(false);
        // SAFETY: the VM lives as long as the engine; the caller's promise is the VM's.
        unsafe { (*self.inner.vm).adopt_thread() };
    }
}

/// Something of the engine's on its way to another thread: the engine, a context, a value, a
/// [`Persistent`], a closure or a structure that holds them, all `!Send`, carried across with
/// the promise [`Engine::adopt_thread`] asks for. The thread that receives it calls
/// `adopt_thread` before it uses anything of the engine, dropping included.
pub struct Handover<T>(T);

// SAFETY: what makes the contents `!Send` is the engine's thread, which `new`'s promise moves with
// them (`Engine::adopt_thread`).
unsafe impl<T> Send for Handover<T> {}

impl<T> Handover<T> {
    /// `value`, to send to the thread that continues with its engine.
    ///
    /// When the calling thread runs the engine, it gives the engine up here: from now on a
    /// [`Persistent`] it drops is queued for the engine's next thread, and compiling a file on it
    /// waits for the engine, as on any other thread.
    ///
    /// # Safety
    ///
    /// From now on the calling thread uses nothing of the engine `value` belongs to (but for
    /// dropping a [`Persistent`]), and the thread that receives it calls
    /// [`Engine::adopt_thread`] before it uses or drops anything of the engine. The sending and
    /// the receiving are synchronized (a channel, a join, a lock).
    pub unsafe fn new(value: T) -> Handover<T> {
        // SAFETY: the caller's promise.
        unsafe { tsundere_core::rt::hand_off() };
        Handover(value)
    }

    /// What was sent.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> core::fmt::Debug for Handover<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Handover")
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
        // release: its value goes with the list, and so do those queued from other threads.
        LIVE.store(core::ptr::null_mut(), Ordering::Release);
        LIVE_VM.store(core::ptr::null_mut(), Ordering::Release);
        RELEASED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        // What the engine holds of the heap goes while the VM lives.
        let kept = core::mem::take(&mut *inner.kept.borrow_mut());
        drop(kept);
        let classes = core::mem::take(&mut *inner.classes.borrow_mut());
        drop(classes);
        drop(core::mem::take(&mut *inner.structs.borrow_mut()));
        drop(core::mem::take(&mut *inner.building.borrow_mut()));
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
    pub(crate) fn vm(&self) -> *mut Vm {
        self.vm
    }

    /// What every entry checks: not from a finalizer, a walk's visitor nor a build's driver, and
    /// no JS while bytes are lent.
    pub(crate) fn check(&self, js: bool) {
        let b = barred();
        if b != 0 {
            refuse(b, js);
        }
    }

    /// Runs `f` with a `Cx` in context `id` (`Vm::enter_in`).
    pub(crate) fn enter<R>(&self, id: u32, js: bool, f: impl FnOnce(&mut Cx) -> R) -> R {
        self.check(js);
        // SAFETY: the VM lives as long as `self`. When JS runs below (a native function calls
        // back), the VM is in the state of that call, which is what `enter_in` is for.
        let r = unsafe { (*self.vm()).enter_in(id, f) };
        // Measuring build (`profile`): what `after` takes, apart.
        #[cfg(feature = "profile")]
        let saved = tsundere_core::profile::set(tsundere_core::profile::T_AFTER);
        self.after();
        #[cfg(feature = "profile")]
        tsundere_core::profile::set(saved);
        r
    }

    /// What waits for the outermost entry to return: no JS runs below it any more.
    pub(crate) fn after(&self) {
        // SAFETY: as `enter`.
        if unsafe { (*self.vm()).is_running() } {
            return;
        }
        if !self.deferred.borrow().is_empty() {
            self.free_deferred();
        }
        // A load first: a swap on every return to the host would cost each call a locked
        // instruction.
        if QUEUED.load(Ordering::Relaxed) {
            self.release_queued();
        }
        if let Some(p) = self.panic.take() {
            resume_unwind(p);
        }
    }

    /// Frees the contexts dropped while JS ran.
    #[cold]
    fn free_deferred(&self) {
        let deferred = core::mem::take(&mut *self.deferred.borrow_mut());
        for id in deferred {
            self.forget_structs(id);
            // SAFETY: as `enter`; no JS runs, so no context is in use by JS.
            unsafe { (*self.vm()).free_context(id) };
        }
    }

    /// Lets go of the classes the host named for `Struct` types in context `id` (`Context::struct_class`) and
    /// of the shapes of its struct results.
    fn forget_structs(&self, id: u32) {
        self.literals.borrow_mut().retain(|(c, _, _)| *c != id);
        let gone: Vec<_> = {
            let mut structs = self.structs.borrow_mut();
            if structs.is_empty() {
                return;
            }
            let (gone, kept) = core::mem::take(&mut *structs).into_iter().partition(|(c, ..)| *c == id);
            *structs = kept;
            gone
        };
        drop(gone);
    }

    /// Releases the values of the `Persistent`s dropped on other threads (`RELEASED`); the
    /// places of an engine that is gone are forgotten.
    #[cold]
    fn release_queued(&self) {
        if !QUEUED.swap(false, Ordering::Acquire) {
            return;
        }
        let queued = core::mem::take(&mut *RELEASED.lock().unwrap_or_else(|e| e.into_inner()));
        for (slot, generation, raw) in queued {
            self.release(slot, generation, raw);
        }
    }

    /// Keeps `h` in a place for a `Persistent`: the place and its generation.
    fn keep(&self, h: Handle) -> (u32, u32) {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed).max(1);
        let mut kept = self.kept.borrow_mut();
        let place = Place { value: Some(h), generation, raw: false };
        let slot = match kept.free.pop() {
            Some(i) => {
                kept.places[i as usize] = place;
                i
            }
            None => {
                kept.places.push(place);
                (kept.places.len() - 1) as u32
            }
        };
        (slot, generation)
    }

    /// Releases the value kept in place `slot`, when the place is that generation's and held as
    /// a raw number or not as `raw` says (else it names nothing: a stale or forged number).
    fn release(&self, slot: u32, generation: u32, raw: bool) {
        // Out of the list first: the release can drop another `Persistent` (a host value's).
        let value = {
            let mut kept = self.kept.borrow_mut();
            let Some(place) = kept.places.get_mut(slot as usize).filter(|p| p.generation == generation && p.raw == raw && p.value.is_some()) else { return };
            let v = place.value.take();
            place.generation = 0;
            kept.free.push(slot);
            v
        };
        drop(value);
    }

    /// Keeps the first panic of a native function for the outermost entry.
    fn stash(&self, p: Box<dyn Any + Send>) {
        let first = self.panic.take();
        self.panic.set(Some(first.unwrap_or(p)));
    }

    fn free_context(&self, id: u32) {
        // SAFETY: as `enter`. Not while JS runs (its context could be this one), nor from a
        // finalizer (the engine is freeing something), a walk's visitor or a build's driver (the
        // engine is entered in a context under them): the outermost entry frees it then.
        let inside = barred() & (LENT - 1) != 0;
        if inside || unsafe { (*self.vm()).is_running() } {
            self.deferred.borrow_mut().push(id);
        } else {
            self.forget_structs(id);
            // SAFETY: as above.
            unsafe { (*self.vm()).free_context(id) };
        }
    }
}

/// Panics for the entry `BARRED` refuses (`Inner::check`).
#[cold]
#[inline(never)]
fn refuse(barred: u64, js: bool) {
    if barred & (WALK - 1) != 0 {
        panic!("the engine was entered from a finalizer (a host value's drop while the engine freed it)");
    }
    if barred & (BUILD - WALK) != 0 {
        panic!("the engine was entered from the visitor of a walk (`Value::walk`)");
    }
    if barred & (LENT - BUILD) != 0 {
        panic!("the engine was entered from the driver of a build (`Context::build`): during a build only its builder makes values");
    }
    if barred >= LEAF {
        panic!("the engine was entered from a leaf function (`FunctionOptions::leaf`), which promised not to");
    }
    if js {
        panic!("JS cannot run while the bytes of a buffer are lent out (`Value::with_bytes`)");
    }
}

/// The text of a thrown value: its ToString as JS converts it (an object's own `toString`), or
/// the engine's fixed text when that throws in turn; an error's message; its stack.
pub(crate) fn caught(cx: &mut Cx, v: &Handle) -> (String, String, Option<String>) {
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
    pub(crate) id: u32,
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
pub struct ContextId(pub(crate) u32);

impl<'e> Context<'e> {
    /// Which context this is: the same for the host's handle and for the view a native function
    /// of the context is given.
    pub fn id(&self) -> ContextId {
        ContextId(self.id)
    }

    /// Whether the context `id` of this engine is still the host's: false once its [`Context`] is
    /// dropped (also while its freeing waits for the JS below to return). A host that keeps
    /// callbacks of contexts it may swap out asks it of a callback's
    /// [`context_id`](Value::context_id) to drop a late one without calling it:
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Value};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let active = engine.context();
    /// let old = engine.context();
    /// old.eval("globalThis.tick = () => 1;", "old.js")?;
    /// let tick = old.global().get(&old, "tick")?;
    /// drop(old); // a project swap
    /// let late = tick.context_id().is_some_and(|id| !active.is_live(id));
    /// assert!(late);
    /// // Called anyway, it does not run: the error says why.
    /// assert!(tick.call(&active, &Value::undefined(), &[]).unwrap_err().context_freed());
    /// # Ok(())
    /// # }
    /// ```
    pub fn is_live(&self, id: ContextId) -> bool {
        // SAFETY: the VM lives as long as the engine; this is its thread.
        unsafe { shared::context_live(self.inner.vm(), id.0) }
    }

    /// Whether `f` is a JS function of a context the host has freed: a late call, which
    /// `Value::call` and `Value::construct` refuse (`late_call`).
    #[inline]
    pub(crate) fn is_late(&self, f: &Handle) -> bool {
        let Some(id) = host::function_context(f) else { return false };
        self.is_freed(id)
    }

    /// Whether the host has freed context `id` (`is_live`, with the engine at hand).
    #[inline]
    pub(crate) fn is_freed(&self, id: u32) -> bool {
        // SAFETY: as `is_live`.
        if !unsafe { (*self.inner.vm()).context_live(id) } {
            return true;
        }
        let deferred = self.inner.deferred.borrow();
        !deferred.is_empty() && deferred.contains(&id)
    }

    /// The error a late call fails with, not run (`is_late`).
    #[cold]
    pub(crate) fn late_call<T>(&self) -> Result<T, Exception<'e>> {
        let e = self.error(ErrorKind::Error, shared::FREED_CONTEXT);
        Err(Exception::freed(e, format!("Error: {}", shared::FREED_CONTEXT), shared::FREED_CONTEXT.to_string()))
    }

    /// A native function's view of the context it was made in.
    pub(crate) fn view(inner: &'e Inner, id: u32) -> Context<'e> {
        Context { inner, id, owned: false }
    }

    /// Runs `f` in this context.
    pub(crate) fn enter<R>(&self, js: bool, f: impl FnOnce(&mut Cx) -> R) -> R {
        self.inner.enter(self.id, js, f)
    }

    /// Runs `f`, which makes values of the current context with no JS run and no `Cx`
    /// (`host::new_struct`, `host::object_in`), in this context: at once inside a native
    /// function's call when this context is the current one and nothing bars an entry (what
    /// `enter` would do there is switch to it and back, and keep the flags of a host's call),
    /// else through `enter`.
    #[inline]
    pub(crate) fn made<R>(&self, f: impl FnOnce() -> R) -> R {
        // SAFETY: the VM lives as long as `self`; only its state is read.
        let vm = unsafe { &*self.inner.vm() };
        if vm.is_running() && vm.current_context() == self.id && barred() == 0 {
            return f();
        }
        self.enter(false, |_| f())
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
    pub(crate) fn exception(&self, v: Handle) -> Exception<'e> {
        let (text, message, stack) = self.enter(false, |cx| caught(cx, &v));
        Exception::new(Value::new(v), text, message, stack)
    }

    /// Runs a program's top-level code in this context: its result (a script's top level gives
    /// undefined) or what it threw. The program sees this context's global object and builtins;
    /// its top-level declarations are its own (a later program does not see them), what it puts
    /// on the global object stays there. Each run loads the program anew, and what is loaded
    /// stays until the context is dropped and nothing of it is left (`collect`). The jobs it
    /// leaves (promise reactions) wait for [`run_jobs`](Context::run_jobs).
    ///
    /// A program whose host imports do not link to this context's bridges does not start: its
    /// error is no exception of JS, and says so ([`Exception::link_error`], with every problem;
    /// `?` into an [`Error`] makes it [`Error::Link`]).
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
    ///
    /// A script that does not compile is [`Error::Compile`], the compiler's
    /// `<file>:<line>:<column>: <what>`, not an exception: no JS ran, and nothing was thrown. A
    /// script whose host imports do not link is [`Error::Link`], for the same reason.
    /// The C API's `tsun_eval` throws a SyntaxError of that text instead; [`Error::into_value`]
    /// makes the same value, for a host that reports both alike (an error's `stack`, as a
    /// thrown one has) or a native function that throws it on:
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Value};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let run = ctx.function_untyped("run", 1, |ctx, _, args| {
    ///     let source = args.first().and_then(|s| s.with_str(str::to_owned)).unwrap_or_default();
    ///     ctx.eval(&source, "inner.js").map_err(|e| e.into_value(ctx))
    /// });
    /// ctx.global().set(&ctx, "run", run)?;
    /// ctx.eval("try { run('let = ;'); } catch (e) { globalThis.seen = e.name; }", "outer.js")?;
    /// assert_eq!(ctx.global().get(&ctx, "seen")?.to_string(&ctx)?, "SyntaxError");
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "compiler")]
    #[cfg_attr(docsrs, doc(cfg(feature = "compiler")))]
    pub fn eval(&self, source: &str, name: &str) -> Result<Value<'e>, Error<'e>> {
        self.inner.check(true);
        let module = shared::compile_module(source, name).map_err(Error::Compile)?;
        Ok(self.eval_module(module)?)
    }

    pub(crate) fn eval_module(&self, module: tsundere_core::Module) -> Result<Value<'e>, Exception<'e>> {
        // SAFETY: as `Inner::enter`.
        let r = unsafe { (*self.inner.vm()).eval_in(self.id, module) };
        let r = match r {
            Ok(v) => Ok(Value::new(v)),
            // Nothing ran: the mark of a program that does not link (`Exception::link_error`).
            Err((e, Some(tsundere_core::vm::NotRun::Link(link)))) => Err(self.exception(e).not_linked(link)),
            Err((e, _)) => Err(self.exception(e)),
        };
        self.inner.after();
        r
    }

    /// Runs the job (a promise's reaction) that waits longest, of any context: true when one
    /// ran, false when none waits. What a job lets out is an engine fault (a reaction catches
    /// what its handler throws). The host decides when jobs run: JS's way is after each of its
    /// calls into the engine. Panics when called from inside a native function (JS runs then).
    ///
    /// A job runs in the context of the code that queued it (which settled the promise, or
    /// added the reaction to one settled), whichever context runs the jobs. A job of a context
    /// the host has dropped since is dropped with it: nothing of it runs (it counts as one that
    /// ran).
    pub fn run_job(&self) -> Result<bool, Exception<'e>> {
        self.inner.check(true);
        // SAFETY: as `Inner::enter`.
        let vm = self.inner.vm();
        assert!(!unsafe { (*vm).is_running() }, "jobs run when no JS does, not from inside a native function");
        // An entry of the host's, for what it does at every one (a collection when the heap has
        // grown); the job makes its own context current. SAFETY: as `Inner::enter`; no JS runs
        // (just asserted), which is when a job may run (`Vm::run_one_job`).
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

    /// Queues a job, as `queueMicrotask` does in a browser: `f` is called with `args` (and `this`
    /// undefined) when the host runs jobs ([`run_job`](Context::run_job)), after every job
    /// queued before it, promise reactions included, in one order. `f` is any function: a JS
    /// one, or the host's ([`function`](Context::function),
    /// [`function_untyped`](Context::function_untyped); [`enqueue_closure`](Context::enqueue_closure)
    /// queues a Rust closure). The job runs in this context, and is dropped with it. What `f`
    /// throws is what `run_job` returns for it (a reaction's job never throws: it settles its
    /// promise); the jobs after it wait for the next call. A TypeError, nothing queued, when `f`
    /// cannot be called. May be called from inside a native function: the job runs after the
    /// host's call into the engine is over.
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// ctx.eval("globalThis.log = []; Promise.resolve().then(() => log.push('reaction'));", "app.js")?;
    /// let note = ctx.function_untyped("note", 1, |ctx, _, args| {
    ///     let log = ctx.global().get(ctx, "log").map_err(|e| e.into_value())?;
    ///     log.get(ctx, "push").map_err(|e| e.into_value())?.call(ctx, &log, args).map_err(|e| e.into_value())
    /// });
    /// ctx.enqueue_job(&note, &[ctx.string("host")?])?;
    /// ctx.run_jobs()?;
    /// let log = ctx.global().get(&ctx, "log")?;
    /// assert_eq!(log.get(&ctx, "join")?.call(&ctx, &log, &[])?.to_string(&ctx)?, "reaction,host");
    /// # Ok(())
    /// # }
    /// ```
    pub fn enqueue_job(&self, f: &Value<'e>, args: &[Value<'e>]) -> Result<(), Exception<'e>> {
        let job: Vec<Handle> = core::iter::once(f.handle()).chain(Value::handles(args)).cloned().collect();
        self.attempt(false, |cx| shared::enqueue_job(cx, job))
    }

    /// Queues a Rust closure as a job ([`enqueue_job`](Context::enqueue_job) of a function made
    /// of it): run once, with the context, when the host runs jobs, in order with the others;
    /// its `Err` is thrown as a JS function's throw would be.
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # use std::{cell::Cell, rc::Rc};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let ran = Rc::new(Cell::new(false));
    /// let r = ran.clone();
    /// ctx.enqueue_closure(move |_ctx| {
    ///     r.set(true);
    ///     Ok(())
    /// });
    /// assert!(!ran.get());
    /// ctx.run_jobs()?;
    /// assert!(ran.get());
    /// # Ok(())
    /// # }
    /// ```
    pub fn enqueue_closure<F>(&self, f: F)
    where
        F: for<'a> FnOnce(&Context<'a>) -> Result<(), Value<'a>> + 'static,
    {
        let once = RefCell::new(Some(f));
        let job = self.function_untyped("job", 0, move |ctx, _, _| {
            let f = once.borrow_mut().take();
            match f {
                Some(f) => f(ctx).map(|()| Value::undefined()),
                None => Ok(Value::undefined()),
            }
        });
        // A function can be called: nothing to refuse.
        let _ = self.enqueue_job(&job, &[]);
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

    /// A new array of these values, made at once as an array literal is (no JS runs): numbers
    /// (`ctx.array_of([1.0, 2.5])`, `ctx.array_of(slice.iter().copied())`), values
    /// (`ctx.array_of(&values)`), anything that converts into a value.
    pub fn array_of<I>(&self, items: I) -> Value<'e>
    where
        I: IntoIterator,
        I::Item: Into<Value<'e>>,
    {
        let items: Vec<Handle> = items.into_iter().map(|v| v.into().into_handle()).collect();
        Value::new(self.enter(false, |cx| cx.array(items)))
    }

    /// A new plain object with these properties, defined as an object literal defines them
    /// (enumerable, writable, configurable; no setter of `Object.prototype` runs), made at once:
    /// an event or a result for JS. A later key that is the same as an earlier one replaces its
    /// value. Fails only for a key too long to be a string (a RangeError).
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Value};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let x = ctx.name("x");
    /// let event = ctx.object_of([(x, Value::from(10)), (ctx.name("pressed"), true.into())])?;
    /// assert_eq!(event.get(&ctx, x)?.as_number(), Some(10.0));
    /// # Ok(())
    /// # }
    /// ```
    pub fn object_of<K, V, I>(&self, properties: I) -> Result<Value<'e>, Exception<'e>>
    where
        K: Key,
        V: Into<Value<'e>>,
        I: IntoIterator<Item = (K, V)>,
    {
        let properties: Vec<(K, Value<'e>)> = properties.into_iter().map(|(k, v)| (k, v.into())).collect();
        // Every key a name (the usual event or result): one cell with the literal's shape.
        const FEW: usize = 16;
        if properties.len() <= FEW {
            let mut names = [tsundere_core::native::Name::LENGTH; FEW];
            let all = properties.iter().zip(names.iter_mut()).all(|((k, _), slot)| match k.key() {
                crate::value::KeyRef::Atom(n) => {
                    *slot = n;
                    true
                }
                _ => false,
            });
            let values = || properties.iter().map(|(_, v)| v.handle().clone());
            if all && let Some(o) = self.enter(false, |_| host::object_of(&names[..properties.len()], values())) {
                return Ok(Value::new(o));
            }
        }
        self.attempt(false, |cx| {
            let o = cx.object();
            for (k, v) in &properties {
                let key = k.key().handle(cx)?;
                cx.create_data_property(&o, &key, v.handle())?;
            }
            Ok(o)
        })
        .map(Value::new)
    }

    /// `JSON.parse(text)`: the value of JSON text, or the SyntaxError JS throws for text that is
    /// none. The engine's own `JSON.parse`, whatever a program did to the global `JSON`.
    pub fn parse_json(&self, text: &str) -> Result<Value<'e>, Exception<'e>> {
        self.attempt(false, |cx| {
            let text = cx.string(text)?;
            shared::json_parse(cx, &text)
        })
        .map(Value::new)
    }

    /// The property name `text`, interned once ([`Name`]): a key that finds its property with
    /// no text looked up.
    pub fn name(&self, text: &str) -> Name {
        Name(self.enter(false, |cx| cx.name(text)))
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

    /// A typed function named `name`: a Rust closure or `fn` whose parameters and result are Rust
    /// types ([`TypedFn`](crate::TypedFn)), each argument converted by its type's rule and the
    /// result made into a value ("Typed functions" in the crate's documentation has the table).
    /// The function carries its [`Signature`](crate::Signature). Its `length` is the count of
    /// the arguments it requires; a call with fewer is a TypeError (see
    /// [`function_with`](Context::function_with) for the other answers).
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// ctx.global().set(&ctx, "hypot", ctx.function("hypot", |x: f64, y: f64| x.hypot(y)))?;
    /// ctx.eval("globalThis.r = hypot(3, 4);", "app.js")?;
    /// assert_eq!(ctx.global().get(&ctx, "r")?.as_number(), Some(5.0));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// `f` is `'static`: it owns what it keeps (state shared with the host goes in an `Rc`), and
    /// it can keep no [`Value`] (one to keep goes in a [`Persistent`]). It is dropped when the
    /// function object is freed. It may be called again from inside itself (it calls JS that
    /// calls it), so it is `Fn`: what it changes is in a `Cell` or a `RefCell`. A panic in it
    /// becomes a JS exception that unwinds the JS below it, and is resumed when control comes
    /// back to the host's call into the engine.
    pub fn function<M, F: crate::TypedFn<M>>(&self, name: &str, f: F) -> Value<'e> {
        self.function_with(name, crate::FunctionOptions::new(), f)
    }

    /// [`function`](Context::function) with options: what a call with too few arguments gets,
    /// whether the function is a leaf, its `length`.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, FunctionOptions, Missing};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// // A bridge's way: too few arguments answer the result's empty value (0 here), uncalled.
    /// let options = FunctionOptions::new().missing(Missing::Empty).length(2);
    /// let add = ctx.function_with("add", options, |a: u32, b: u32| a.wrapping_add(b));
    /// ctx.global().set(&ctx, "add", add)?;
    /// ctx.eval("globalThis.r = [add(1, 2), add(1), add.length].join();", "app.js")?;
    /// assert_eq!(ctx.global().get(&ctx, "r")?.to_string(&ctx)?, "3,0,2");
    /// # Ok(())
    /// # }
    /// ```
    pub fn function_with<M, F: crate::TypedFn<M>>(&self, name: &str, options: crate::FunctionOptions, f: F) -> Value<'e> {
        let (host, length) = crate::typed::host_fn::<F, M>(self, name, options, f);
        // A function's shape is its context's (`Function.prototype`).
        Value::new(self.enter(false, |_| host::function(name, length, host)))
    }

    /// A function named `name` with `length` (its declared parameters, as JS reads it) that takes
    /// its arguments as they are: it runs `f` with this context, `this` and the arguments (as
    /// many as the call passed); `Ok` is its result, `Err` a value it throws. What a function of
    /// any number of arguments of any kinds is written as (a `log`), and a closure that makes its
    /// result with the context it is given (a typed closure cannot: "Typed functions" in the
    /// crate's documentation). The rules of [`function`](Context::function) for `f` hold.
    pub fn function_untyped<F>(&self, name: &str, length: u8, f: F) -> Value<'e>
    where
        F: for<'a> Fn(&Context<'a>, &Value<'a>, &[Value<'a>]) -> Result<Value<'a>, Value<'a>> + 'static,
    {
        let f: Rc<UntypedFn> = Rc::new(f);
        let data = Box::into_raw(Box::new(f)) as *mut c_void;
        let host = HostFn {
            context: self.inner as *const Inner as *mut c_void,
            call: call_native,
            data,
            magic: self.id as i32,
            finalizer: Some(drop_native),
            signature: core::ptr::null(),
            fast: None,
        };
        // A function's shape is its context's (`Function.prototype`).
        Value::new(self.enter(false, |_| host::function(name, length, host)))
    }

    /// Names the class `T` is in this context: `ctor` is the class's constructor (a class that
    /// extends nothing, compiled from TypeScript or a bundler's tree, its fields exactly
    /// `T::FIELDS`, in that order, each declared `f64` or `i32`: `x: f64 = 0`), whose instances a
    /// typed function's `T` result is from now on (without one named, a
    /// `T` result is a plain object of the fields). A TypeError when `ctor` is no such class. A
    /// later call replaces the class; the context lets it go when it is dropped. See
    /// [`Struct`](crate::Struct).
    pub fn struct_class<T: crate::Struct>(&self, ctor: &Value<'e>) -> Result<(), Exception<'e>> {
        let names = crate::structs::names::<T>(self);
        let fits = host::struct_fields(ctor.handle()).is_some_and(|fields| {
            fields.len() == names.len() && fields.iter().zip(names.iter()).all(|((name, number), want)| *number && *name == want.0)
        });
        if !fits {
            let message = format!("{}: not the constructor of a class with the number fields {}", T::NAME, T::FIELDS.join(", "));
            return Err(self.exception(self.error(ErrorKind::Type, &message).into_handle()));
        }
        let id = core::any::TypeId::of::<T>();
        let old = {
            let mut structs = self.inner.structs.borrow_mut();
            match structs.iter_mut().find(|(c, t, ..)| *c == self.id && *t == id) {
                Some(entry) => {
                    entry.3.set(None);
                    Some(core::mem::replace(&mut entry.2, ctor.handle().clone()))
                }
                None => {
                    structs.push((self.id, id, ctor.handle().clone(), Cell::new(None)));
                    None
                }
            }
        };
        drop(old);
        Ok(())
    }

    /// The maker of the instances of the class named for `T` in this context, for `n` number
    /// fields (`host::struct_maker`): found when the first is made, kept with the constructor.
    /// `None` when no class is named, or its instances are not made so (`host::new_struct`).
    pub(crate) fn struct_maker<T: 'static>(&self, n: usize) -> Option<host::StructMaker> {
        let id = core::any::TypeId::of::<T>();
        let ctor = {
            let structs = self.inner.structs.borrow();
            if structs.is_empty() {
                return None;
            }
            let (_, _, ctor, maker) = structs.iter().find(|(c, t, ..)| *c == self.id && *t == id)?;
            if let Some(m) = maker.get() {
                return Some(m);
            }
            ctor.clone()
        };
        // Not borrowed meanwhile: an entry's end may free a context, which takes its classes out.
        let m = self.made(|| host::struct_maker(&ctor, n))?;
        let structs = self.inner.structs.borrow();
        let same = |h: &Handle| host::bits(h) == host::bits(&ctor);
        if let Some((.., maker)) = structs.iter().find(|(c, t, h, _)| *c == self.id && *t == id && same(h)) {
            maker.set(Some(m));
        }
        Some(m)
    }

    /// The shape of the plain objects of `names` in this context, for the struct type `T`'s
    /// results: found once (`host::literal`), kept until the context is freed. `None` for names
    /// that repeat or are too many.
    pub(crate) fn struct_literal<T: 'static>(&self, names: &[tsundere_core::native::Name]) -> Option<host::Literal> {
        let id = core::any::TypeId::of::<T>();
        if let Some((_, _, l)) = self.inner.literals.borrow().iter().find(|(c, t, _)| *c == self.id && *t == id) {
            return Some(*l);
        }
        let literal = self.enter(false, |_| host::literal(names))?;
        self.inner.literals.borrow_mut().push((self.id, id, literal));
        Some(literal)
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
        let (slot, generation) = self.inner.keep(value.handle().clone());
        Persistent { engine: self.inner.serial, slot, generation, _not_send: PhantomData }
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
    let f = unsafe { (*(data as *const Rc<UntypedFn>)).clone() };
    let ctx = Context::view(inner, magic as u32);
    // SAFETY: `this` and the arguments are alive for the call (the caller's frame holds them).
    let (this, args) = unsafe { (Value::borrow_bits(&this), Value::borrow_all(argv, argc)) };
    let r = catch_unwind(AssertUnwindSafe(|| f(&ctx, this, args)));
    finish(inner, magic as u32, r)
}

/// The word a native function's call returns to the VM (`HostFn::call`): the result's, or
/// `EXCEPTION` with what it threw pending (a panic: an Error, the panic kept for the host's
/// outermost entry).
#[inline(always)]
pub(crate) fn finish(inner: &Inner, context: u32, r: std::thread::Result<Result<Value<'_>, Value<'_>>>) -> u64 {
    match r {
        Ok(Ok(v)) => host::into_bits(v.into_handle()),
        Ok(Err(e)) => {
            // SAFETY: as `Inner::enter`: this is the VM's call of a native function.
            unsafe { (*inner.vm()).set_pending(e.into_handle()) };
            EXCEPTION
        }
        Err(p) => {
            panicked(inner, context, p);
            EXCEPTION
        }
    }
}

/// A native function panicked: the panic kept for the outermost entry, an Error pending in its
/// place. A panic that broke the engine on its way (an internal error in the JS the function
/// called back into, `tsundere_core::vm::is_broken`) cannot be carried through JS, which would run
/// on in a broken VM, nor unwind past the function's frame (`extern "C"`): the process aborts.
#[cold]
#[inline(never)]
pub(crate) fn panicked(inner: &Inner, context: u32, p: Box<dyn Any + Send>) {
    let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
    abort_if_broken(&what);
    inner.stash(p);
    let msg = format!("a native function panicked: {what}");
    // SAFETY: as `Inner::enter`: this is the VM's call of a native function.
    let vm = unsafe { &mut *inner.vm() };
    vm.enter_in(context, |cx| drop(cx.error(tsundere_core::native::ErrorKind::Error, &msg)));
}

/// Drops a native function's closure (`HostFn::finalizer`), with its function object.
unsafe extern "C" fn drop_native(data: *mut c_void) {
    // SAFETY: the box `Context::function_untyped` made, dropped once.
    finalize(|| drop(unsafe { Box::from_raw(data as *mut Rc<UntypedFn>) }));
}

/// Runs an external buffer's release, once.
unsafe extern "C" fn run_release(opaque: *mut c_void) {
    // SAFETY: the box `array_buffer_external` made, taken once.
    finalize(|| (unsafe { Box::from_raw(opaque as *mut Box<dyn FnOnce()>) })());
}

/// The engine's part of the VM's listener for rejections (`shared::install_rejection`): its
/// listener, when the engine runs `vm` and has one.
///
/// # Safety
///
/// The VM calls its hook, on its thread; `promise` and `reason` are borrowed for the call.
pub(crate) unsafe fn rejection(vm: *mut Vm, promise: u64, reason: u64, handled: bool) {
    // SAFETY: the caller's promise.
    let Some(inner) = (unsafe { live(vm) }) else { return };
    let Some(f) = inner.rejection.borrow().clone() else { return };
    // SAFETY: the VM calls this hook while it lives.
    let ctx = Context::view(inner, unsafe { (*inner.vm()).current_context() });
    // SAFETY: both are borrowed for the call.
    let (promise, reason) = unsafe { (Value::borrow_bits(&promise), Value::borrow_bits(&reason)) };
    if let Err(p) = catch_unwind(AssertUnwindSafe(|| f(&ctx, promise, reason, handled))) {
        abort_if_broken("the rejection listener panicked");
        inner.stash(p);
    }
}

/// Ends the process when a panic caught at a native call's frame broke the engine (`panicked`).
fn abort_if_broken(what: &str) {
    if tsundere_core::vm::is_broken() {
        eprintln!("tsundere: an internal error inside a call from a native function, which cannot unwind past it: {what}");
        std::process::abort();
    }
}

/// A value the host keeps beyond the scope of its [`Value`] ([`Context::persist`]): `'static`,
/// so that a native function can keep one (a callback for later). The value lives while the
/// `Persistent` does (or until the engine is dropped); [`get`](Persistent::get) gives it back.
///
/// The engine's collector does not see through it: a value it keeps, and all that value
/// reaches, is alive; a cycle through it is never freed. It stays on the engine's thread
/// (`!Send`). Dropped after its engine, it does nothing. Dropped on a thread that no longer runs
/// its engine (one that handed the engine to another, [`Engine::adopt_thread`]), its value is
/// queued, and released when a call into the engine next returns at the host's level, on the
/// engine's thread.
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
/// let later = ctx.function_untyped("later", 1, move |ctx, _, args| {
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
    generation: u32,
    _not_send: PhantomData<*const ()>,
}

/// The values `Persistent`s keep, in places, and the free places among them.
#[derive(Default)]
pub(crate) struct Kept {
    places: Vec<Place>,
    free: Vec<u32>,
}

/// A place: the value, its generation (`GENERATION`; 0 while the place is free), and whether a
/// raw number holds it (`Persistent::into_raw`) rather than a `Persistent`.
struct Place {
    value: Option<Handle>,
    generation: u32,
    raw: bool,
}

impl Persistent {
    /// Keeps `h` through the live engine, for code that has a value of it but no context (a
    /// `Throw` made of an exception). On the engine's thread.
    pub(crate) fn live(h: &Handle) -> Persistent {
        let p = LIVE.load(Ordering::Acquire);
        assert!(!p.is_null(), "a value kept with no engine");
        // SAFETY: the live engine; a value of it exists, so it is not being dropped, and this is
        // its thread (values are `!Send`).
        let inner = unsafe { &*p };
        let (slot, generation) = inner.keep(h.clone());
        Persistent { engine: inner.serial, slot, generation, _not_send: PhantomData }
    }

    /// The value, for this engine (panics for a context of another engine).
    pub fn get<'e>(&self, ctx: &Context<'e>) -> Value<'e> {
        Value::new(self.with_handle(ctx, Handle::clone))
    }

    /// Lends the value to `f`, borrowed: no count is taken or given back, where
    /// [`get`](Persistent::get) gives `f` a value of its own. For a callback called every frame:
    /// `timer.with(&ctx, |f| f.call(&ctx, &Value::undefined(), &[dt.into()]))`. Panics for a
    /// context of another engine.
    pub fn with<'e, R>(&self, ctx: &Context<'e>, f: impl FnOnce(&Value<'e>) -> R) -> R {
        let bits = self.with_handle(ctx, tsundere_core::host::bits);
        // SAFETY: the place keeps its count on the value until this `Persistent` is dropped or
        // the engine is, and neither can happen while `self` and `ctx` are borrowed (a raw
        // number's release takes only a place a raw number holds). The word is copied out, so
        // the list may grow meanwhile (`f` may persist more).
        f(unsafe { Value::borrow_bits(&bits) })
    }

    /// `f` of the handle in this persistent value's place.
    fn with_handle<R>(&self, ctx: &Context<'_>, f: impl FnOnce(&Handle) -> R) -> R {
        assert!(self.engine == ctx.inner.serial, "a persistent value used with another engine than its own");
        let kept = ctx.inner.kept.borrow();
        let place = &kept.places[self.slot as usize];
        debug_assert!(place.generation == self.generation && !place.raw);
        f(place.value.as_ref().expect("a persistent value's place"))
    }

    /// The persistent value as a number, for a host that keeps it where only a number goes (a
    /// Kotlin `long`, a C `int64_t`) or sends it to another thread and back. The value stays
    /// kept until [`from_raw`](Persistent::from_raw) takes the number back (or
    /// [`release_raw`](Persistent::release_raw) releases it, or the engine is dropped). The number
    /// is never 0. Panics for a context of another engine.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Persistent, Value};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let callback = ctx.function_untyped("onTap", 0, |_, _, _| Ok(Value::from(1)));
    /// let id: u64 = ctx.persist(&callback).into_raw(&ctx);
    /// // ... the number goes to the platform and comes back, on the engine's thread:
    /// let callback = Persistent::from_raw(&ctx, id).expect("a number into_raw gave");
    /// assert_eq!(callback.with(&ctx, |f| f.call(&ctx, &Value::undefined(), &[]))?.as_number(), Some(1.0));
    /// // Taken back once: the same number again names nothing.
    /// assert!(Persistent::from_raw(&ctx, id).is_none());
    /// # Ok(())
    /// # }
    /// ```
    pub fn into_raw(self, ctx: &Context<'_>) -> u64 {
        assert!(self.engine == ctx.inner.serial, "a persistent value used with another engine than its own");
        let this = core::mem::ManuallyDrop::new(self);
        ctx.inner.kept.borrow_mut().places[this.slot as usize].raw = true;
        (this.generation as u64) << 32 | this.slot as u64
    }

    /// The persistent value a number of [`into_raw`](Persistent::into_raw) is, taken back:
    /// `None` for a number that names none (taken back or released already, of an engine that is
    /// gone, never given): an error to report, never a value of something else.
    pub fn from_raw(ctx: &Context<'_>, raw: u64) -> Option<Persistent> {
        let (slot, generation) = (raw as u32, (raw >> 32) as u32);
        let mut kept = ctx.inner.kept.borrow_mut();
        let place = kept.places.get_mut(slot as usize).filter(|p| generation != 0 && p.generation == generation && p.raw)?;
        place.raw = false;
        Some(Persistent { engine: ctx.inner.serial, slot, generation, _not_send: PhantomData })
    }

    /// Releases the value a number of [`into_raw`](Persistent::into_raw) keeps, from any thread:
    /// at once on the engine's, else when a call into the engine next returns (as a `Persistent`
    /// dropped on another thread). A number that names nothing does nothing.
    pub fn release_raw(raw: u64) {
        let (slot, generation) = (raw as u32, (raw >> 32) as u32);
        let engine = LIVE.load(Ordering::Acquire);
        if engine.is_null() || generation == 0 {
            return;
        }
        if tsundere_core::rt::owns_runtime() {
            // SAFETY: as in `drop`.
            unsafe { &*engine }.release(slot, generation, true);
        } else {
            RELEASED.lock().unwrap_or_else(|e| e.into_inner()).push((slot, generation, true));
            QUEUED.store(true, Ordering::Release);
        }
    }
}

impl core::fmt::Debug for Persistent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Persistent").field("slot", &self.slot).field("generation", &self.generation).finish()
    }
}

impl Drop for Persistent {
    fn drop(&mut self) {
        let engine = LIVE.load(Ordering::Acquire);
        if engine.is_null() {
            return;
        }
        if tsundere_core::rt::owns_runtime() {
            // SAFETY: the live engine, and this is its thread, the only one that drops it (which
            // unsets `LIVE` first).
            let inner = unsafe { &*engine };
            if inner.serial == self.engine {
                inner.release(self.slot, self.generation, false);
            }
        } else {
            // Not the engine's thread: its state is not this thread's to touch. The generation
            // tells this engine's place from an earlier engine's.
            RELEASED.lock().unwrap_or_else(|e| e.into_inner()).push((self.slot, self.generation, false));
            QUEUED.store(true, Ordering::Release);
        }
    }
}
