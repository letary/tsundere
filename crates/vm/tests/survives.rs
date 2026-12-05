//! What a program the engine cannot fully follow does to its host: nothing worse than an
//! exception. Each program here once ended the process from inside the host's call (an
//! accessor as an array's element, a sparse array of millions of holes, `__proto__`, `%j`, a
//! WeakMap keyed by an array, ...); now it either runs or throws an error the host gets as
//! `Err`, and the engine goes on running the next program. With the core's `stats` feature
//! (`--features tsundere-core/stats`) dropping the engine leaves no cell live.

use std::sync::Mutex;
use tsundere_vm::{Context, Engine, Error};

/// One engine at a time in the process: the tests take turns.
static ONE: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// In a `stats` build: nothing the engine made is left once it is dropped.
fn balanced() {
    let (allocated, freed) = tsundere_core::rt::cell_counts();
    assert_eq!(allocated, freed, "cells left live after the engine was dropped");
}

/// The text of what `source` let out (`Uncaught <name>: <message>`), or of what it left in the
/// global `r` (a script's top level gives undefined).
fn outcome(ctx: &Context<'_>, source: &str, name: &str) -> Result<String, String> {
    match ctx.eval(source, name) {
        Ok(_) => Ok(ctx.global().get(ctx, "r").unwrap().to_string(ctx).unwrap()),
        Err(e) => Err(e.to_string()),
    }
}

/// The engine still runs programs.
fn runs_on(ctx: &Context<'_>) {
    assert_eq!(outcome(ctx, "globalThis.r = [1, 2, 3].map((x) => x * 2).join();", "after.js"), Ok("2,4,6".to_string()));
}

#[test]
fn what_the_engine_cannot_represent_is_an_exception() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let unsupported = |what: &str| format!("{what} is not supported by this engine");
        let cases: [(&str, &str, String); 8] = [
            ("Object.defineProperty([1], 0, { get() { return 2; } })", "Uncaught TypeError", unsupported("an accessor as an array's element")),
            ("Object.defineProperty([1], 0, { writable: false })", "Uncaught TypeError", unsupported("an array's element that is not writable, enumerable and configurable")),
            ("Object.defineProperty([1], 'length', { writable: false })", "Uncaught TypeError", unsupported("an array's `length` made read-only while its elements are not (freeze the array)")),
            ("const a = []; a[20000000] = 1", "Uncaught RangeError", unsupported("a sparse array (more than 16 million holes added at once)")),
            ("new Array(4294967295)", "Uncaught RangeError", unsupported("a sparse array (more than 16 million holes added at once)")),
            ("[].length = 2 ** 32 - 1", "Uncaught RangeError", unsupported("a sparse array (more than 16 million holes added at once)")),
            ("Object.prototype.__proto__ = {}", "Uncaught TypeError", "Immutable prototype object 'Object.prototype' cannot have their prototype set".to_string()),
            ("const c = {}; Object.setPrototypeOf(c, Object.create(c))", "Uncaught TypeError", "Cyclic __proto__ value".to_string()),
        ];
        for (source, kind, message) in cases {
            assert_eq!(outcome(&ctx, source, "app.js"), Err(format!("{kind}: {message}")), "{source}");
            runs_on(&ctx);
        }
        // A declared `i32` counter that steps out of the int32 range (a bound's `length` past it).
        let counter = "const o = { length: 2 ** 31 + 4 }; let n = 0; for (let i: i32 = 2147483640; i < o.length; i++) n++;";
        assert_eq!(outcome(&ctx, counter, "counter.ts"), Err(format!("Uncaught RangeError: {}", unsupported("an i32 loop counter stepped out of the int32 range"))));
        runs_on(&ctx);
        // Caught, it is any error: the program goes on.
        assert_eq!(
            outcome(&ctx, "try { Object.defineProperty([], 0, { get() {} }); } catch (e) { globalThis.r = e instanceof TypeError; }", "app.js"),
            Ok("true".to_string())
        );
    }
    drop(engine);
    balanced();
}

#[test]
fn what_the_engine_now_does() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let runs = [
            ("class A {} const a = new A(); globalThis.r = [a.__proto__ === A.prototype, '__proto__' in a, Object.create(null).__proto__].join();", "true,true,"),
            ("const b = {}; b.__proto__ = Array.prototype; globalThis.r = Array.isArray(b) + ' ' + (b.push === [].push);", "false true"),
            ("const o = { length: 2, 0: 'a', 1: 'b' }; globalThis.r = Array.prototype.pop.call(o) + o.length;", "b1"),
            ("const m = new WeakMap(); const k = [1]; m.set(k, 'v'); globalThis.r = m.get(k) + JSON.stringify(k) + Object.keys(k);", "v[1]0"),
            ("const s = new WeakSet(); const t = new Uint8Array(1); s.add(t); globalThis.r = s.has(t);", "true"),
            ("class T extends Uint8Array {} const x = T.of(1, 2); globalThis.r = (x instanceof T) + ' ' + x.join() + ' ' + T.from({ length: 1, 0: 9 }).join();", "true 1,2 9"),
            ("console.log('%j %o %O', { j: [1] }, 2, null); globalThis.r = 'logged';", "logged"),
        ];
        for (source, result) in runs {
            assert_eq!(outcome(&ctx, source, "app.js"), Ok(result.to_string()), "{source}");
        }
        runs_on(&ctx);
        // A closure past 255 captured variables is a compile error, nothing run: 128 from `a`'s
        // frame and 128 from `b`'s (the compiler's own test, crates/compiler/tests/limits.rs).
        let lets = |p: &str| (0..128).map(|i| format!("let {p}{i} = {i};")).collect::<String>();
        let uses = |p: &str| (0..128).map(|i| format!("s += {p}{i};")).collect::<String>();
        let source = format!("function a() {{ {} function b() {{ {} return () => {{ let s = 0; {} {} return s; }}; }} return b; }}", lets("a"), lets("b"), uses("a"), uses("b"));
        let e = ctx.eval(&source, "big.js").unwrap_err();
        assert!(matches!(&e, Error::Compile(m) if m.contains("more than 255 captured variables")), "{e:?}");
        runs_on(&ctx);
    }
    drop(engine);
    balanced();
}
