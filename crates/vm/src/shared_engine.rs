//! The process's shared engine: [`Engine::shared`].
//!
//! One engine exists in a process at a time (its runtime state is the process's), and it runs on
//! one thread at a time. Two users of one process (the tests `cargo test` runs on threads of one
//! process, two libraries that both embed the engine) cannot each make one. The shared engine is
//! made by the first call and kept for the process (leaked); each call takes a turn of it under a
//! lock, and the engine is handed to the calling thread for the turn (`adopt_thread`) and given up
//! when it ends (`rt::hand_off`), so that between turns no thread holds it.
//!
//! Turns are what make it sound. The engine is lent to the closure with a lifetime of its own, so
//! no context, value or exception outlives the turn; what does (a `Persistent`, a `Callback`) is
//! `!Send` and only dropped on the thread it stays on, which `hand_off` sends through the engine's
//! queue (`Persistent`'s drop on a thread that does not hold the runtime) instead of the heap.
//!
//! The runtime lock (`rt::lock`) waits until no thread holds the runtime, which never happens
//! again once the shared engine exists: compiling or loading a file on a thread that has no turn
//! would wait for good. The entries of this crate that take it ([`crate::compile`],
//! [`Program::from_bytes`](crate::Program::from_bytes), the `file` and `bundler` functions) go
//! through [`with_runtime`], which takes a turn for them. [`Engine::new`] takes the lock to make
//! its engine ([`making`]), so that it cannot start making one while the shared one is made (its
//! wait in `Vm::new` would be for good).

use core::cell::Cell;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{Engine, Error};

/// The shared engine once it is made.
struct Slot(Option<&'static Engine>);

// SAFETY: the engine is used only by the thread that holds the lock, which adopts it first
// (`Turn::take`), and is given up before the lock is let go (`Turn`'s drop).
unsafe impl Send for Slot {}

static SHARED: Mutex<Slot> = Mutex::new(Slot(None));

/// The shared engine, for a turn taken inside a turn of the same thread (which holds the lock).
static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(core::ptr::null_mut());

thread_local! {
    /// How many turns this thread is inside: a native function of a turn that asks for the
    /// engine again gets it without the lock, which its thread holds.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// A turn of the shared engine (or of the runtime, before the engine is made): the lock, held
/// until it drops.
struct Turn {
    /// The lock, for the outermost turn of the thread.
    lock: Option<MutexGuard<'static, Slot>>,
    engine: Option<&'static Engine>,
}

impl Turn {
    /// A turn on this thread: the shared engine adopted when it exists, made first when `make`
    /// says so. `EngineExists` when it is to be made and another engine lives (this thread's
    /// own, or another thread's).
    fn take(make: bool) -> Result<Turn, Error<'static>> {
        if DEPTH.get() > 0 {
            DEPTH.set(DEPTH.get() + 1);
            // SAFETY: set once, to the leaked engine, before the turn that made it went on.
            let engine = unsafe { ENGINE.load(Ordering::Acquire).as_ref() };
            return Ok(Turn { lock: None, engine });
        }
        if tsundere_core::rt::owns_runtime() {
            // No turn, yet the runtime is this thread's: an engine of its own lives here.
            return Err(Error::EngineExists);
        }
        let mut lock = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let engine = match lock.0 {
            Some(engine) => {
                // SAFETY: the thread of the turn before gave the engine up when its turn ended
                // (`rt::hand_off`, before the lock was let go, which orders all it did before
                // this), and it uses nothing of the engine since but dropping `Persistent`s,
                // which go through the engine's queue from then on.
                unsafe { engine.adopt_thread() };
                Some(engine)
            }
            None if make => {
                let engine = Engine::make()?.leak();
                lock.0 = Some(engine);
                ENGINE.store(engine as *const Engine as *mut Engine, Ordering::Release);
                Some(engine)
            }
            None => None,
        };
        DEPTH.set(1);
        Ok(Turn { lock: Some(lock), engine })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
        if self.lock.is_some() && self.engine.is_some() {
            // SAFETY: the turn is over: nothing of the engine is in use on this thread (what the
            // closure had is dropped, and no call into the engine is under way), and the next
            // turn adopts it before it uses anything of it.
            unsafe { tsundere_core::rt::hand_off() };
        }
        // The lock goes after.
    }
}

/// Runs `f`, which takes the runtime (a compile, a load), on a thread that may not hold it: with
/// a turn of the shared engine when the thread has none, so that it does not wait for the
/// runtime for good once that engine exists. A thread that holds the runtime (an engine's, a
/// turn's) runs `f` as it is.
pub(crate) fn with_runtime<R>(f: impl FnOnce() -> R) -> R {
    if DEPTH.get() > 0 || tsundere_core::rt::owns_runtime() {
        return f();
    }
    let _turn = Turn::take(false).unwrap_or_else(|_| unreachable!("a turn that makes nothing fails for nothing"));
    f()
}

/// What [`Engine::new`] holds while it makes its engine: the lock, so that the shared engine is
/// not made meanwhile; `EngineExists` once it is. `None` when this thread holds the runtime (an
/// engine lives on it: making another fails at once).
pub(crate) fn making() -> Result<Option<MutexGuard<'static, impl Sized>>, Error<'static>> {
    if DEPTH.get() > 0 || tsundere_core::rt::owns_runtime() {
        return Ok(None);
    }
    let lock = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if lock.0.is_some() {
        return Err(Error::EngineExists);
    }
    Ok(Some(lock))
}

impl Engine {
    /// Runs `f` with the process's shared engine: made by the first call, kept for the life of
    /// the process, and handed to the calling thread for the call. What a test suite uses
    /// (`cargo test` runs tests on threads of one process), and a library that embeds the engine
    /// in a process that may hold other users of it: where a second [`Engine::new`] fails with
    /// [`Error::EngineExists`], every caller here gets the one engine in turn.
    ///
    /// ```
    /// use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let answers: Vec<f64> = std::thread::scope(|s| {
    ///     let workers: Vec<_> = (0..4)
    ///         .map(|i| {
    ///             s.spawn(move || {
    ///                 Engine::shared(|engine| {
    ///                     let ctx = engine.context();
    ///                     ctx.eval(&format!("globalThis.n = {i} * 10;"), "worker.js").unwrap();
    ///                     ctx.global().get(&ctx, "n").unwrap().as_number().unwrap()
    ///                 })
    ///                 .unwrap() // an `Error` holds no value here, but its type stays on its thread
    ///             })
    ///         })
    ///         .collect();
    ///     workers.into_iter().map(|w| w.join().unwrap()).collect()
    /// });
    /// assert_eq!(answers, [0.0, 10.0, 20.0, 30.0]);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// - **One call at a time.** A call waits while another thread's runs; the engine moves to
    ///   the thread of each call ([`adopt_thread`](Engine::adopt_thread), done here). A call made
    ///   inside one on the same thread (a native function that calls this again) gets the engine
    ///   at once. A call that waits for another thread that waits for a call in turn deadlocks, as
    ///   with any lock.
    /// - **Nothing of it leaves the call.** The engine is lent to `f` for the call: a context, a
    ///   value or an exception cannot be kept past it (the compiler refuses), so each user makes
    ///   its own [`Context`](crate::Context) in each call, and what one user's programs do to
    ///   their globals and builtins the next does not see. What a call leaves for the next one is
    ///   its result (`R`, which holds nothing of the engine), a [`Program`](crate::Program), and a
    ///   [`Persistent`](crate::Persistent) or [`Callback`](crate::Callback) kept on its thread (a
    ///   function of a context dropped since is a late callback). What one call sets on the
    ///   engine itself ([`on_rejection`](Engine::on_rejection),
    ///   [`set_auto_collect`](Engine::set_auto_collect),
    ///   [`set_stack_budget`](Engine::set_stack_budget)) is set for every user.
    /// - **With [`Engine::new`].** One engine at a time either way. While an engine the host made
    ///   itself lives, on any thread, this fails with [`Error::EngineExists`] (and makes nothing:
    ///   a later call, once that engine is dropped, makes the shared one). Once the shared engine
    ///   exists, `Engine::new` fails with `EngineExists` for the rest of the process: the shared
    ///   engine is never dropped. So nothing it holds is freed at exit, as for a leaked engine
    ///   ([`Engine::leak`]): no host value's `Drop` runs then.
    /// - **Compiling.** [`compile`](crate::compile), [`Program::from_bytes`](crate::Program::from_bytes)
    ///   and the `file` and `bundler` functions work on any thread at any time: on a thread with
    ///   no call under way, they take a turn of the shared engine once it exists (its runtime
    ///   state is theirs too).
    ///
    /// A turn costs a lock, and when the thread differs from the last turn's, the hand-over (two
    /// more): nothing next to a context's making. A panic in `f` ends the turn (the next one gets
    /// the engine as `f` left it).
    ///
    /// What the compiler refuses:
    ///
    /// ```compile_fail,E0521
    /// // A value kept past its turn, where the next turn may be another thread's.
    /// let mut kept = None;
    /// tsundere_vm::Engine::shared(|engine| {
    ///     let ctx = engine.context();
    ///     kept = Some(ctx.object());
    /// })
    /// .unwrap();
    /// ```
    ///
    /// ```compile_fail
    /// // A value as the turn's result.
    /// let v = tsundere_vm::Engine::shared(|engine| engine.context().object()).unwrap();
    /// ```
    pub fn shared<R>(f: impl FnOnce(&Engine) -> R) -> Result<R, Error<'static>> {
        let turn = Turn::take(true)?;
        let engine = turn.engine.expect("a turn that makes the engine has it");
        Ok(f(engine))
    }
}
