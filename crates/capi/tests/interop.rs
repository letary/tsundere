//! One VM through both APIs at once (`tsundere_vm::interop`): the Rust API makes the engine, C
//! code (the C API, called here as a C host calls it) gets its contexts; functions, values,
//! exceptions, contexts, host objects and rejection listeners pass between the two. With the
//! core's `stats` feature (`--features stats`) each test also checks that dropping the engine left
//! no cell live: the counts the two sides moved balance.

use core::ffi::{c_int, c_void};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use tsundere_capi::*;
use tsundere_vm::{Engine, ErrorKind, Value, interop};

/// One VM at a time in the process: the tests take turns.
static ONE: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// In a `stats` build: nothing the engine made is left once it is dropped.
fn balanced() {
    let (allocated, freed) = tsundere_core::rt::cell_counts();
    assert_eq!(allocated, freed, "cells left live after the engine was dropped");
}

const UNDEFINED: tsun_value = 0xFFFC000000000000;
const EXCEPTION: tsun_value = interop::EXCEPTION;
const TYPE_ERROR: c_int = 1;

/// What the finalizers of the C side saw: one count per call.
static FINALIZED: AtomicU32 = AtomicU32::new(0);

unsafe fn args<'a>(argc: i32, argv: *const u64) -> &'a [u64] {
    if argc <= 0 { &[] } else { unsafe { core::slice::from_raw_parts(argv, argc as usize) } }
}

/// A C native function: `cadd(a, b)` = a + b + its magic, counting its calls in its data; a
/// TypeError for anything but two numbers.
unsafe extern "C" fn cadd(ctx: *mut c_void, data: *mut c_void, magic: i32, _this: u64, argc: i32, argv: *const u64) -> u64 {
    unsafe {
        let ctx = ctx as *mut Context;
        let a = args(argc, argv);
        if a.len() < 2 || a.iter().any(|v| tsun_type(*v) != 3) {
            return tsun_throw_error(ctx, TYPE_ERROR, c"cadd of two numbers".as_ptr());
        }
        let calls = &*(data as *const Cell<u32>);
        calls.set(calls.get() + 1);
        tsun_number(tsun_number_of(a[0]) + tsun_number_of(a[1]) + magic as f64)
    }
}

unsafe extern "C" fn finalize_calls(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data as *mut Cell<u32>) });
    FINALIZED.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn finalize_thing(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data as *mut u64) });
    FINALIZED.fetch_add(1, Ordering::SeqCst);
}

/// The order in which the two listeners heard a rejection.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

unsafe extern "C" fn c_listener(ctx: *mut Context, data: *mut c_void, _promise: u64, reason: u64, handled: c_int) {
    unsafe {
        let mut n = 0;
        let text = tsun_to_utf8(ctx, reason, &mut n);
        let s = String::from_utf8_lossy(core::slice::from_raw_parts(text as *const u8, n)).into_owned();
        tsun_free_utf8(text, n);
        HEARD.lock().unwrap().push(format!("c {s} {handled} {}", data as usize));
    }
}

/// `obj[name]` through the C API, as text.
unsafe fn c_text(ctx: *mut Context, obj: u64, name: &str) -> String {
    unsafe {
        let v = tsun_get(ctx, obj, name.as_ptr() as *const _, name.len());
        assert_ne!(v, EXCEPTION);
        let mut n = 0;
        let text = tsun_to_utf8(ctx, v, &mut n);
        let s = String::from_utf8_lossy(core::slice::from_raw_parts(text as *const u8, n)).into_owned();
        tsun_free_utf8(text, n);
        tsun_release(v);
        s
    }
}

#[test]
fn functions_values_and_exceptions_pass_between_the_two_apis() {
    let _t = turn();
    FINALIZED.store(0, Ordering::SeqCst);
    let engine = Engine::new().unwrap();
    // One VM in the process: the C API makes none while the engine lives.
    assert!(tsun_new().is_null());
    {
        let ctx = engine.context();
        let c = interop::c_context(&ctx);
        assert_eq!(c, interop::c_context(&ctx), "one handle per context");
        assert_eq!(unsafe { interop::context(&engine, c) }.id(), ctx.id());
        unsafe {
            // A C function, called by JS and by Rust.
            let calls = Box::into_raw(Box::new(Cell::new(0u32)));
            let f = tsun_function(c, c"cadd".as_ptr(), 2, cadd, calls as *mut c_void, 10, Some(finalize_calls));
            let cadd = interop::from_word(&ctx, f);
            ctx.global().set(&ctx, "cadd", &cadd).unwrap();
            ctx.eval("globalThis.r = cadd(2, 3); try { cadd('x'); } catch (e) { globalThis.caught = e.name + ': ' + e.message; }", "js.js").unwrap();
            assert_eq!(ctx.global().get(&ctx, "r").unwrap().as_number(), Some(15.0));
            assert_eq!(ctx.global().get(&ctx, "caught").unwrap().to_string(&ctx).unwrap(), "TypeError: cadd of two numbers");
            assert_eq!(cadd.call(&ctx, &Value::undefined(), &[1.into(), 2.into()]).unwrap().as_number(), Some(13.0));
            // What the C function throws comes to Rust as the exception.
            let e = cadd.call(&ctx, &Value::undefined(), &[]).unwrap_err();
            assert_eq!((e.message(), e.to_string().as_str()), ("cadd of two numbers", "TypeError: cadd of two numbers"));
            assert_eq!((*calls).get(), 2);

            // A Rust function, called by C: the context it gets is the one it was made in.
            let home = ctx.id();
            let rmul = ctx.function_untyped("rmul", 2, move |ctx, _, args| {
                assert_eq!(ctx.id(), home);
                match (args.first().and_then(Value::as_number), args.get(1).and_then(Value::as_number)) {
                    (Some(a), Some(b)) => Ok((a * b).into()),
                    _ => ctx.throw(ErrorKind::Type, "rmul of two numbers"),
                }
            });
            let w = interop::into_word(rmul);
            let r = tsun_call(c, w, UNDEFINED, 2, [tsun_number(3.0), tsun_number(4.0)].as_ptr());
            assert_eq!(tsun_number_of(r), 12.0);
            // Its `Err` is the exception pending for C.
            let r = tsun_call(c, w, UNDEFINED, 0, core::ptr::null());
            assert_eq!(r, EXCEPTION);
            let e = tsun_take_exception(c);
            assert!(tsun_is_error(e) == 1);
            assert_eq!(c_text(c, e, "message"), "rmul of two numbers");
            tsun_release(e);
            // Called from another context's handle, it still runs in its own.
            let other = engine.context();
            let r = tsun_call(interop::c_context(&other), w, UNDEFINED, 2, [tsun_number(2.0), tsun_number(2.0)].as_ptr());
            assert_eq!(tsun_number_of(r), 4.0);
            drop(other);
            tsun_release(w);

            // A C result word as a Result, the exception taken.
            let e = interop::result(&ctx, tsun_get(c, UNDEFINED, c"x".as_ptr(), 1)).unwrap_err();
            assert!(e.value().is_error() && e.to_string().starts_with("TypeError"), "{e}");
            // After a C function returned -1.
            ctx.eval("globalThis.frozen = Object.freeze({ k: 1 });", "f.js").unwrap();
            let frozen = ctx.global().get(&ctx, "frozen").unwrap();
            assert_eq!(tsun_set(c, interop::as_word(&frozen), c"k".as_ptr(), 1, tsun_number(2.0)), -1);
            assert!(interop::take_pending(&ctx).to_string().starts_with("TypeError"));
            // A Rust value thrown to C.
            assert_eq!(interop::throw(&ctx, ctx.error(ErrorKind::Range, "far")), EXCEPTION);
            let e = tsun_take_exception(c);
            assert_eq!(c_text(c, e, "message"), "far");
            tsun_release(e);

            // Values by word: borrowed, owned, a count taken.
            let o = ctx.object();
            assert_eq!(tsun_set(c, interop::as_word(&o), c"k".as_ptr(), 1, tsun_number(5.0)), 0);
            assert_eq!(o.get(&ctx, "k").unwrap().as_number(), Some(5.0));
            let same = interop::from_word(&ctx, tsun_dup(interop::as_word(&o)));
            assert!(same.strict_equals(&o));
            let w = tsun_object(c);
            let borrowed = interop::from_word_borrowed(&ctx, w);
            borrowed.set(&ctx, "n", 1).unwrap();
            assert_eq!(c_text(c, w, "n"), "1");
            tsun_release(w);
            assert_eq!(borrowed.get(&ctx, "n").unwrap().as_number(), Some(1.0));
        }
        // The engine owns the VM: `tsun_free` leaves it.
        unsafe { tsun_free(c) };
        ctx.eval("globalThis.q = 1 + 1;", "still.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "q").unwrap().as_number(), Some(2.0));
    }
    // The global object held the C function: it went with the context, its finalizer with it.
    assert_eq!(FINALIZED.load(Ordering::SeqCst), 1, "the C function was freed with its context's globals");
    drop(engine);
    balanced();
}

/// A late callback across the APIs: a function of a context one API freed is told and refused by
/// the other (the Rust API's drop, the C API's `tsun_context_free`), and a call of a live one runs
/// in its own context, whichever context the call names.
#[test]
fn late_calls_are_told_by_either_api() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let active = engine.context();
        let c = interop::c_context(&active);
        active.eval("Array.prototype.mark = 'active';", "active.js").unwrap();
        unsafe {
            // A context the Rust API drops: the C API sees its function as late.
            let old = engine.context();
            old.eval("Array.prototype.mark = 'old'; globalThis.f = () => [].mark;", "old.js").unwrap();
            let f = old.global().get(&old, "f").unwrap();
            let word = interop::as_word(&f);
            let r = tsun_call(c, word, UNDEFINED, 0, core::ptr::null());
            assert_eq!(interop::from_word(&active, r).to_string(&active).unwrap(), "old", "in its own context");
            let home = tsun_function_context(c, word);
            assert_eq!(home, interop::c_context(&old));
            assert_eq!(tsun_context_live(home), 1);
            drop(old);
            assert_eq!(tsun_context_live(home), 0);
            assert_eq!(tsun_call(c, word, UNDEFINED, 0, core::ptr::null()), EXCEPTION);
            tsun_release(tsun_take_exception(c));
            // A context the C API frees: the Rust API sees its function as late.
            let c2 = tsun_context_new(c);
            let code = "globalThis.g = () => 1;";
            assert_ne!(tsun_eval(c2, code.as_ptr() as *const _, code.len(), c"c2.js".as_ptr()), EXCEPTION);
            let g2 = tsun_global(c2);
            let g = interop::from_word(&active, tsun_get(c2, g2, c"g".as_ptr(), 1));
            tsun_release(g2);
            let id = g.context_id().unwrap();
            assert!(active.is_live(id));
            tsun_context_free(c2);
            assert!(!active.is_live(id));
            assert!(g.call(&active, &Value::undefined(), &[]).unwrap_err().context_freed());
            drop((f, g));
        }
    }
    drop(engine);
    balanced();
}

#[test]
fn contexts_made_by_either_api_are_the_other_s() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let c = interop::c_context(&ctx);
        unsafe {
            // A context the C API makes, run by the Rust API.
            let c2 = tsun_context_new(c);
            let view = interop::context(&engine, c2);
            assert_ne!(view.id(), ctx.id());
            view.eval("globalThis.mine = 'c2';", "c2.js").unwrap();
            assert!(!ctx.global().has(&ctx, "mine").unwrap());
            let g = tsun_global(c2);
            assert_eq!(c_text(c2, g, "mine"), "c2");
            tsun_release(g);
            drop(view);
            tsun_context_free(c2);
            // A context the Rust API makes, run by the C API.
            let mine = engine.context();
            let c3 = interop::c_context(&mine);
            let code = "globalThis.z = 7;";
            let r = tsun_eval(c3, code.as_ptr() as *const _, code.len(), c"c3.js".as_ptr());
            assert_ne!(r, EXCEPTION);
            assert_eq!(mine.global().get(&mine, "z").unwrap().as_number(), Some(7.0));
            // Freed through both: the second does nothing.
            tsun_context_free(c3);
            drop(mine);
            ctx.eval("globalThis.t = typeof z;", "z.js").unwrap();
            assert_eq!(ctx.global().get(&ctx, "t").unwrap().to_string(&ctx).unwrap(), "undefined");
        }
    }
    drop(engine);
    balanced();
}

#[test]
fn host_objects_of_either_api_and_one_listener_each() {
    let _t = turn();
    FINALIZED.store(0, Ordering::SeqCst);
    HEARD.lock().unwrap().clear();
    struct Sprite {
        x: Cell<f64>,
    }
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let c = interop::c_context(&ctx);
        unsafe {
            // A C class's instance in Rust: its pointer through `tsun_opaque`.
            let class = tsun_class(c, c"Thing".as_ptr(), Some(finalize_thing));
            let data = Box::into_raw(Box::new(7u64));
            let thing = interop::from_word(&ctx, tsun_host_object(c, class, data as *mut c_void));
            assert_eq!(tsun_opaque(interop::as_word(&thing), class), data as *mut c_void);
            ctx.global().set(&ctx, "thing", &thing).unwrap();
            drop(thing);
            // A Rust class's instance in C: its method called through the C API.
            let sprite = ctx.class::<Sprite>("Sprite");
            sprite.method_untyped(&ctx, "moveBy", 1, |ctx, s, args| {
                s.x.set(s.x.get() + args.first().map_or(Ok(0.0), |v| v.to_number(ctx))?);
                Ok(Value::undefined())
            });
            let s = sprite.wrap(&ctx, Sprite { x: Cell::new(1.0) });
            let w = interop::as_word(&s);
            let m = tsun_get(c, w, c"moveBy".as_ptr(), 6);
            let r = tsun_call(c, m, w, 1, [tsun_number(2.0)].as_ptr());
            assert_eq!(r, UNDEFINED);
            tsun_release(m);
            assert_eq!(s.downcast(sprite).map(|s| s.x.get()), Some(3.0));

            // Both listeners hear a rejection: the engine's first, then the C API's.
            engine.on_rejection(|ctx, _, reason, handled| HEARD.lock().unwrap().push(format!("rust {} {}", reason.to_string(ctx).unwrap(), handled as i32)));
            tsun_set_rejection_hook(c, Some(c_listener), 9 as *mut c_void);
            ctx.eval("globalThis.p = Promise.reject('no');", "reject.js").unwrap();
            ctx.eval("p.catch(() => {});", "late.js").unwrap();
            ctx.run_jobs().unwrap();
            assert_eq!(*HEARD.lock().unwrap(), ["rust no 0", "c no 0 9", "rust no 1", "c no 1 9"]);
            // Removing the C listener leaves the engine's.
            tsun_set_rejection_hook(c, None, core::ptr::null_mut());
            ctx.eval("Promise.reject('again');", "again.js").unwrap();
            assert_eq!(HEARD.lock().unwrap().last().map(String::as_str), Some("rust again 0"));
        }
    }
    drop(engine);
    assert_eq!(FINALIZED.load(Ordering::SeqCst), 1, "the C class's instance was finalized with the engine");
    balanced();
}

#[test]
fn a_rust_panic_under_a_c_call_waits_for_the_next_rust_call() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let c = interop::c_context(&ctx);
        let boom = interop::into_word(ctx.function_untyped("boom", 0, |_, _, _| panic!("boom")));
        unsafe {
            // The C call cannot unwind: it returns the exception the panic became.
            assert_eq!(tsun_call(c, boom, UNDEFINED, 0, core::ptr::null()), EXCEPTION);
            let e = tsun_take_exception(c);
            assert_eq!(c_text(c, e, "message"), "a native function panicked: boom");
            tsun_release(e);
            tsun_release(boom);
        }
        // The next call through the Rust API resumes it.
        let r = catch_unwind(AssertUnwindSafe(|| ctx.eval("1", "next.js").map(drop)));
        assert!(r.is_err(), "the panic is resumed by the next Rust call");
        assert!(ctx.eval("2", "after.js").is_ok());
    }
    drop(engine);
    balanced();
}
