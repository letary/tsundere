//! The process's shared engine (`Engine::shared`): turns on many threads at once, programs
//! compiled outside any turn meanwhile, a turn inside a turn, what outlives a turn, a panic in
//! one. A process of its own: the shared engine is never dropped, so no test here makes an engine
//! of its own (`shared_new.rs` has that).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tsundere_vm::{Context, Engine, Value};

/// What `expr` gives in `ctx` (a script's top level gives undefined: the result goes through a
/// global).
fn value_of<'e>(ctx: &Context<'e>, expr: &str) -> Value<'e> {
    ctx.eval(&format!("globalThis.result = {expr};"), "expr.js").unwrap();
    ctx.global().get(ctx, "result").unwrap()
}

/// Sets its flag when dropped: a host value whose drop is seen from outside.
struct Flag(Arc<AtomicBool>);

impl Drop for Flag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn turns_on_many_threads_each_in_a_context_of_its_own() {
    // Compiled before any turn, on this thread; run by every turn.
    let sum = tsundere_vm::compile("globalThis.sum = (n: f64): f64 => { let s: f64 = 0; for (let i: f64 = 1; i <= n; i++) s += i; return s; };", "sum.ts").unwrap();
    std::thread::scope(|s| {
        for t in 0..8u32 {
            let sum = sum.clone();
            s.spawn(move || {
                for k in 0..40u32 {
                    // Compiled with no turn of this thread's, while other threads hold the engine:
                    // it waits for a turn instead of the runtime, which the engine keeps for good.
                    let mine = tsundere_vm::compile(&format!("globalThis.who = {t}; Array.prototype.mine = {k};"), "who.js").unwrap();
                    let n = t * 100 + k;
                    let (who, total, clean) = Engine::shared(|engine| {
                        let ctx = engine.context();
                        let g = ctx.global();
                        // Nothing of another turn's context: its globals, its builtins changed.
                        let clean = !g.has(&ctx, "who").unwrap() && value_of(&ctx, "[].mine === undefined").as_bool() == Some(true);
                        ctx.run(&sum).unwrap();
                        ctx.run(&mine).unwrap();
                        let total = g.get(&ctx, "sum").unwrap().call(&ctx, &Value::undefined(), &[f64::from(n).into()]).unwrap().as_number().unwrap();
                        (g.get(&ctx, "who").unwrap().as_number().unwrap(), total, clean)
                    })
                    .unwrap();
                    let m = n as f64;
                    assert_eq!((who, total, clean), (t as f64, m * (m + 1.0) / 2.0, true));
                }
            });
        }
    });
}

#[test]
fn a_turn_inside_a_turn_gets_the_engine_at_once() {
    let answer = Engine::shared(|engine| {
        let ctx = engine.context();
        // A native function that takes a turn itself (a library's code JS reaches): its thread
        // holds the engine, so it does not wait.
        let inner = ctx.function("inner", |x: f64| {
            Engine::shared(|engine| {
                let ctx = engine.context();
                // Compiling inside a turn takes nothing more either.
                let p = tsundere_vm::compile("globalThis.k = 3;", "k.js").unwrap();
                ctx.run(&p).unwrap();
                x * ctx.global().get(&ctx, "k").unwrap().as_number().unwrap()
            })
            .unwrap()
        });
        ctx.global().set(&ctx, "inner", inner).unwrap();
        value_of(&ctx, "inner(14)").as_number()
    })
    .unwrap();
    assert_eq!(answer, Some(42.0));
}

#[test]
fn a_persistent_value_outlives_its_turn_and_its_drop_waits_for_the_next() {
    let dropped = Arc::new(AtomicBool::new(false));
    let kept = Engine::shared(|engine| {
        let ctx = engine.context();
        let flag = ctx.class::<Flag>("Flag");
        ctx.persist(&flag.wrap(&ctx, Flag(dropped.clone())))
    })
    .unwrap();
    // Its context is gone; the value lives, on this thread, for a later turn.
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let kept = Engine::shared(move |engine| {
        let ctx = engine.context();
        assert!(kept.get(&ctx).is_object());
        seen.set(seen.get() + 1);
        kept
    })
    .unwrap();
    // Dropped outside a turn: this thread no longer holds the engine, which may be another
    // thread's by then, so the release is queued for the engine's next return to a host.
    drop(kept);
    assert_eq!(calls.get(), 1);
    // A turn on another thread runs the queue when its call into the engine returns.
    std::thread::spawn(|| Engine::shared(|engine| value_of(&engine.context(), "1 + 1").as_number()).unwrap())
        .join()
        .unwrap();
    assert!(dropped.load(Ordering::SeqCst), "the host value was released by a later turn");
}

#[test]
fn a_panic_in_a_turn_ends_it() {
    let r = std::panic::catch_unwind(|| {
        Engine::shared(|engine| {
            let ctx = engine.context();
            ctx.eval("globalThis.x = 1;", "x.js").unwrap();
            panic!("a test's assertion, in a turn");
        })
    });
    assert!(r.is_err());
    // The next turn, on another thread, gets the engine.
    let two = std::thread::spawn(|| Engine::shared(|engine| value_of(&engine.context(), "1 + 1").as_number()).unwrap()).join().unwrap();
    assert_eq!(two, Some(2.0));
}

#[test]
fn engine_new_fails_once_the_shared_engine_exists() {
    Engine::shared(|_| ()).unwrap();
    assert!(matches!(Engine::new(), Err(tsundere_vm::Error::EngineExists)));
    assert!(std::thread::spawn(|| matches!(Engine::new(), Err(tsundere_vm::Error::EngineExists))).join().unwrap());
}

#[test]
fn a_file_is_read_outside_a_turn() {
    let file = tsundere_vm::compile("globalThis.read = 7;", "read.js").unwrap().to_bytes();
    Engine::shared(|engine| drop(engine.context())).unwrap();
    // Outside any turn, the shared engine made: the read takes a turn of its own and ends in it.
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(tsundere_vm::Program::from_bytes(&file).is_ok()));
    assert_eq!(wait.recv_timeout(std::time::Duration::from_secs(20)), Ok(true), "the read returned");
}
