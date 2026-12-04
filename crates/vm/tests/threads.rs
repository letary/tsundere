//! An engine handed from the thread that made it to another (`Engine::adopt_thread`), with what
//! it holds: contexts, values, persistent values, host objects, compiled regular expressions.
//! With the core's `stats` feature (`--features tsundere-core/stats`) each test also checks that
//! dropping the engine, on the thread it went to, left no cell live.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use tsundere_vm::{Engine, Handover, Value};

/// One engine at a time in the process: the tests take turns.
static ONE: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn balanced() {
    let (allocated, freed) = tsundere_core::rt::cell_counts();
    assert_eq!(allocated, freed, "cells left live after the engine was dropped");
}

/// Sets its flag when dropped: a host value whose drop is seen from outside.
struct Flag(Arc<AtomicBool>);

impl Drop for Flag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn an_engine_continues_on_another_thread_with_all_it_holds() {
    let _t = turn();
    let released = Arc::new(AtomicBool::new(false));
    let (send, receive) = mpsc::channel();
    // The thread that makes the engine, runs a program, hands everything over and ends.
    let maker = {
        let released = released.clone();
        std::thread::spawn(move || {
            // A `'static` engine, so that its context goes along; the receiver frees it.
            let engine: &'static Engine = Box::leak(Box::new(Engine::new().unwrap()));
            let ctx = engine.context();
            let calls = Rc::new(Cell::new(0));
            let seen = calls.clone();
            let count = ctx.function_untyped("count", 0, move |_, _, _| {
                seen.set(seen.get() + 1);
                Ok(Value::undefined())
            });
            ctx.global().set(&ctx, "count", count).unwrap();
            ctx.eval(
                "globalThis.re = /(\\w+)-(\\d+)/g; globalThis.first = 'node-12 node-34'.replace(re, '$2:$1');\
                 globalThis.step = (n) => { count(); return n + 1; };",
                "start.js",
            )
            .unwrap();
            assert_eq!(ctx.global().get(&ctx, "first").unwrap().to_string(&ctx).unwrap(), "12:node 34:node");
            let flag = ctx.class::<Flag>("Flag");
            let kept = ctx.persist(&flag.wrap(&ctx, Flag(released)));
            let step = ctx.persist(&ctx.global().get(&ctx, "step").unwrap());
            // SAFETY: this thread does nothing more with the engine but drop `kept`, which the
            // hand-over allows; the receiver adopts the engine first.
            send.send(unsafe { Handover::new((engine, ctx, step, calls)) }).unwrap();
            // Dropped on a thread that no longer runs the engine: queued, not released here.
            drop(kept);
        })
    };
    // The maker has ended (its thread-locals gone, its regexp cache with them) before the other
    // thread runs anything.
    maker.join().unwrap();
    let released_seen = released.clone();
    std::thread::spawn(move || {
        let (engine, ctx, step, calls) = receive.recv().unwrap().into_inner();
        // SAFETY: the maker handed everything over and has ended.
        unsafe { engine.adopt_thread() };
        assert!(!released_seen.load(Ordering::SeqCst), "a persistent value dropped on the old thread is released by the engine's thread");
        // The context, a native function of the old thread's, a persistent value made there.
        let r = step.get(&ctx).call(&ctx, &Value::undefined(), &[41.into()]).unwrap();
        assert_eq!(r.as_number(), Some(42.0));
        assert_eq!(calls.get(), 1);
        // That call returned to the host: the queue was released, the host value dropped.
        assert!(released_seen.load(Ordering::SeqCst));
        // The regular expression made on the old thread, and a new one; compiling here does not
        // wait (this thread runs the engine now).
        ctx.eval("globalThis.again = 'a-1 b-2'.replace(re, '$2$1') + ' ' + /x+/.test('axxb');", "again.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "again").unwrap().to_string(&ctx).unwrap(), "1a 2b true");
        // A new context, and the engine dropped here.
        let other = engine.context();
        other.eval("globalThis.x = 1;", "other.js").unwrap();
        drop((other, ctx, step));
        // SAFETY: the box the maker leaked; nothing of the engine is left.
        drop(unsafe { Box::from_raw(engine as *const Engine as *mut Engine) });
    })
    .join()
    .unwrap();
    balanced();
    // The runtime is free again for any thread.
    let engine = Engine::new().unwrap();
    drop(engine);
}

#[test]
fn the_old_thread_waits_to_compile_until_the_engine_is_gone() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    engine.context().eval("globalThis.a = 1;", "a.js").unwrap();
    let dropping = Arc::new(AtomicBool::new(false));
    let (send, receive) = mpsc::channel::<Handover<Engine>>();
    let flag = dropping.clone();
    let runner = std::thread::spawn(move || {
        let engine: Engine = receive.recv().unwrap().into_inner();
        // SAFETY: the sender handed the engine over and does nothing more with it.
        unsafe { engine.adopt_thread() };
        let ctx = engine.context();
        ctx.eval("globalThis.b = 2;", "b.js").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(ctx);
        flag.store(true, Ordering::SeqCst);
        drop(engine);
    });
    // SAFETY: this thread does nothing more with the engine.
    send.send(unsafe { Handover::new(engine) }).unwrap();
    // The runtime is the engine's, now on the other thread: this waits for it to be dropped.
    let program = tsundere_vm::compile("1 + 1;", "late.js").unwrap();
    assert!(dropping.load(Ordering::SeqCst), "compiled while the engine lived on another thread");
    runner.join().unwrap();
    balanced();
    let engine = Engine::new().unwrap();
    engine.context().run(&program).unwrap();
}
