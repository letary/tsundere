//! The embedding API: an engine, its contexts, values, native functions, host classes, bytes,
//! jobs, and what fails and how. Each test holds the one engine a process may have; with the
//! core's `stats` feature (`--features tsundere-core/stats`) each also checks that dropping the
//! engine left no cell live.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Mutex;
use tsundere_vm::{Engine, Error, ErrorKind, Exception, Persistent, Program, Type, TypedArrayKind, Value};

/// The example of use the builder's tests decode with (a host's packed format).
#[path = "../examples/packed/codec.rs"]
mod codec;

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

/// What `f` throws, as an exception (the test fails when it does not throw).
fn thrown<'e, T: core::fmt::Debug>(r: Result<T, Exception<'e>>) -> Exception<'e> {
    r.expect_err("it should have thrown")
}

#[test]
fn values_what_they_are_and_conversions() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // Primitives need no context.
        assert_eq!(Value::undefined().type_of(), Type::Undefined);
        assert_eq!(Value::null().type_of(), Type::Null);
        assert_eq!(Value::from(true).as_bool(), Some(true));
        assert_eq!(Value::from(2.5).as_number(), Some(2.5));
        assert_eq!(Value::from(-3).as_number(), Some(-3.0));
        assert!(Value::from(0).strict_equals(&Value::from(-0.0)) && !Value::from(f64::NAN).strict_equals(&Value::from(f64::NAN)));
        assert!(!Value::from(0.0).to_bool() && Value::from(1).to_bool() && !Value::null().to_bool());
        let s = ctx.string("héllo").unwrap();
        assert_eq!((s.type_of(), s.is_string()), (Type::String, true));
        assert!(s.strict_equals(&ctx.string("héllo").unwrap()));
        assert_eq!(s.to_string(&ctx).unwrap(), "héllo");
        let o = ctx.object();
        let a = ctx.array();
        let f = ctx.function_untyped("f", 0, |_, _, _| Ok(Value::undefined()));
        assert_eq!((o.type_of(), a.type_of(), f.type_of()), (Type::Object, Type::Object, Type::Function));
        assert!(o.is_object() && a.is_array() && f.is_function() && !o.is_array() && !o.is_function());
        let e = ctx.error(ErrorKind::Range, "far");
        assert!(e.is_error() && !o.is_error());
        assert_eq!(e.to_string(&ctx).unwrap(), "RangeError: far");
        // Identity: the same object whichever value holds it.
        assert_eq!(o.identity(), o.clone().identity());
        assert_ne!(o.identity(), a.identity());
        assert_eq!(Value::from(1).identity(), None);
        // Conversions that run JS, and fail with what JS threw.
        ctx.eval(
            "globalThis.money = { valueOf() { return 42; }, toString() { return 'forty-two'; } };\
             globalThis.bad = { toString() { throw new TypeError('no text'); } };\
             globalThis.sym = Symbol('s');",
            "conv.js",
        )
        .unwrap();
        let g = ctx.global();
        let money = g.get(&ctx, "money").unwrap();
        assert_eq!(money.to_number(&ctx).unwrap(), 42.0);
        assert_eq!(money.to_string(&ctx).unwrap(), "forty-two");
        let e = thrown(g.get(&ctx, "bad").unwrap().to_string(&ctx));
        assert_eq!((e.message(), e.to_string().as_str()), ("no text", "TypeError: no text"));
        assert_eq!(g.get(&ctx, "sym").unwrap().type_of(), Type::Symbol);
        let e = thrown(g.get(&ctx, "sym").unwrap().to_string(&ctx));
        assert!(e.value().is_error(), "{e:?}");
        // A BigInt: its kind, its text, its nearest number; a key of it is its text.
        ctx.eval("globalThis.big = -(2n ** 70n) - 1n; globalThis.byBig = { [5n]: 'five' };", "big.js").unwrap();
        let big = g.get(&ctx, "big").unwrap();
        assert_eq!((big.type_of(), big.is_bigint(), big.is_number()), (Type::BigInt, true, false));
        assert_eq!(big.to_string(&ctx).unwrap(), "-1180591620717411303425");
        assert_eq!(big.as_bigint_f64(), Some(-1180591620717411303425.0));
        assert!(big.to_bool() && big.as_number().is_none());
        assert!(big.to_number(&ctx).is_err(), "ToNumber of a BigInt is a TypeError");
        assert_eq!(g.get(&ctx, "byBig").unwrap().get(&ctx, "5").unwrap().to_string(&ctx).unwrap(), "five");
    }
    drop(engine);
    balanced();
}

#[test]
fn properties_by_name_index_and_key() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let o = ctx.object();
        o.set(&ctx, "a", 1).unwrap();
        o.set(&ctx, &String::from("b"), Value::from(true)).unwrap();
        let key = ctx.string("c").unwrap();
        o.set(&ctx, &key, &o).unwrap(); // a cycle: the collector's (at the engine's drop)
        o.set(&ctx, 7, 2.5).unwrap();
        assert_eq!(o.get(&ctx, "a").unwrap().as_number(), Some(1.0));
        assert_eq!(o.get(&ctx, "7").unwrap().as_number(), Some(2.5));
        assert!(o.get(&ctx, &key).unwrap().strict_equals(&o));
        assert!(o.get(&ctx, "nothing").unwrap().is_undefined());
        let keys: Vec<String> = o.keys(&ctx).iter().map(|k| k.to_string(&ctx).unwrap()).collect();
        assert_eq!(keys, ["7", "a", "b", "c"]);
        assert!(o.has(&ctx, "b").unwrap() && o.has(&ctx, 7).unwrap() && o.has(&ctx, &key).unwrap() && !o.has(&ctx, "z").unwrap());
        // Inherited properties are there for `has` and `get`.
        assert!(o.has(&ctx, "toString").unwrap() && o.get(&ctx, "toString").unwrap().is_function());
        assert!(o.delete(&ctx, "a").unwrap() && !o.has(&ctx, "a").unwrap());
        assert!(o.delete(&ctx, "never there").unwrap());
        // An array's elements and its length.
        let a = ctx.array();
        for i in 0..3 {
            a.set(&ctx, i, i * 10).unwrap();
        }
        a.set(&ctx, -1, 5).unwrap();
        assert_eq!(a.get(&ctx, "-1").unwrap().as_number(), Some(5.0));
        assert_eq!(a.get(&ctx, "length").unwrap().as_number(), Some(3.0));
        assert_eq!(a.get(&ctx, 2).unwrap().as_number(), Some(20.0));
        assert!(a.get(&ctx, 5).unwrap().is_undefined());
        for k in [Value::from(1), ctx.string("length").unwrap(), ctx.string("0").unwrap()] {
            let e = thrown(a.delete(&ctx, &k));
            assert!(e.message().contains("no holes"), "{e}");
        }
        assert_eq!(a.get(&ctx, "length").unwrap().as_number(), Some(3.0));
        // Getters and setters run; JS's refusals are TypeErrors; undefined has no properties.
        ctx.eval(
            "globalThis.box = { _v: 1, get v() { return this._v * 2; }, set v(x) { this._v = x; } };\
             globalThis.frozen = Object.freeze({ k: 1 });",
            "props.js",
        )
        .unwrap();
        let b = ctx.global().get(&ctx, "box").unwrap();
        b.set(&ctx, "v", 5).unwrap();
        assert_eq!(b.get(&ctx, "v").unwrap().as_number(), Some(10.0));
        let frozen = ctx.global().get(&ctx, "frozen").unwrap();
        assert!(thrown(frozen.set(&ctx, "k", 2)).value().is_error());
        assert!(!frozen.delete(&ctx, "k").unwrap());
        let e = thrown(Value::undefined().get(&ctx, "x"));
        assert!(e.to_string().starts_with("TypeError"), "{e}");
        assert!(thrown(Value::from(1).has(&ctx, "x")).to_string().starts_with("TypeError"));
    }
    drop(engine);
    balanced();
}

#[test]
fn an_uncaught_exception_has_its_message_and_stack() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let src = "function inner(n) {\n  if (n > 1) throw new RangeError('too big: ' + n);\n  return n;\n}\nfunction outer(n) {\n  return inner(n + 1);\n}\nouter(5);\n";
        let Err(Error::Thrown(e)) = ctx.eval(src, "/src/app.js") else { panic!("it should have thrown") };
        assert_eq!(e.message(), "too big: 6");
        assert_eq!(e.to_string(), "RangeError: too big: 6");
        assert_eq!(e.stack(), Some("    at inner (/src/app.js:2:14)\n    at outer (/src/app.js:6:3)\n    at /src/app.js:8:1"));
        assert_eq!(format!("{e:#}"), format!("RangeError: too big: 6\n{}", e.stack().unwrap()));
        assert_eq!(Error::Thrown(e.clone()).to_string(), "Uncaught RangeError: too big: 6");
        // Detached from its engine, as `?` makes it for a `Box<dyn Error>`: the text with the stack.
        let boxed: Box<dyn std::error::Error> = e.clone().into();
        assert_eq!(boxed.to_string(), format!("Uncaught {e:#}"));
        // The same from a bytecode file, and a thrown primitive.
        let program = tsundere_vm::compile(src, "/src/app.js").unwrap();
        let e = thrown(ctx.run(&program));
        assert_eq!(e.stack(), Some("    at inner (/src/app.js:2:14)\n    at outer (/src/app.js:6:3)\n    at /src/app.js:8:1"));
        let Err(Error::Thrown(e)) = ctx.eval("throw 'plain';", "app.js") else { panic!() };
        assert_eq!((e.message(), e.stack(), e.value().is_string()), ("plain", None, true));
        // A compile error is not an exception.
        assert!(matches!(ctx.eval("let = ;", "bad.js"), Err(Error::Compile(m)) if m.starts_with("bad.js:1:")));
    }
    drop(engine);
    balanced();
}

#[test]
fn native_functions_return_throw_and_call_back_into_js() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let g = ctx.global();
        // Arguments as passed, `this` as called.
        let args_of = ctx.function_untyped("argsOf", 0, |ctx, this, args| {
            let a = ctx.array();
            a.set(ctx, 0, this)?;
            a.set(ctx, 1, args.len() as i32)?;
            Ok(a)
        });
        g.set(&ctx, "argsOf", &args_of).unwrap();
        assert_eq!(args_of.get(&ctx, "name").unwrap().to_string(&ctx).unwrap(), "argsOf");
        // Throwing: a value of its own, a new error, an exception of a call let through.
        let thrower = ctx.function_untyped("thrower", 1, |ctx, _, args| match args.first().and_then(Value::as_number) {
            Some(1.0) => Err(Value::from(1)),
            Some(2.0) => ctx.throw(ErrorKind::Type, "two"),
            _ => {
                let f = ctx.global().get(ctx, "jsThrows")?;
                f.call(ctx, &Value::undefined(), &[])?;
                Ok(Value::undefined())
            }
        });
        g.set(&ctx, "thrower", thrower).unwrap();
        ctx.eval(
            "globalThis.jsThrows = function jsThrows() { throw new Error('from js'); };\
             const r = argsOf.call(7, 'a', 'b');\
             globalThis.got = [r[0], r[1]];\
             const caught = [];\
             for (const n of [1, 2, 3]) { try { thrower(n); } catch (e) { caught.push(e instanceof Error ? e.name + ':' + e.message : e); } }\
             globalThis.caught = caught.join(',');",
            "native.js",
        )
        .unwrap();
        assert_eq!(ctx.eval("globalThis.got = got.join(',')", "x.js").map(drop).ok(), Some(()));
        assert_eq!(g.get(&ctx, "got").unwrap().to_string(&ctx).unwrap(), "7,2");
        assert_eq!(g.get(&ctx, "caught").unwrap().to_string(&ctx).unwrap(), "1,TypeError:two,Error:from js");
        // From the host, a native function's throw is an exception like any; the stack of a JS
        // error thrown on through a native function keeps the JS frames.
        let e = thrown(g.get(&ctx, "thrower").unwrap().call(&ctx, &Value::undefined(), &[3.into()]));
        assert_eq!(e.message(), "from js");
        assert!(e.stack().unwrap().starts_with("    at jsThrows (native.js:1:"), "{e:#}");
        drop(e);
        // Re-entry: a native function calls JS that calls it again, its state in a `Cell`.
        let depth = Rc::new(Cell::new(0));
        let deepest = Rc::new(Cell::new(0));
        let (d, deep) = (depth.clone(), deepest.clone());
        let down = ctx.function_untyped("down", 1, move |ctx, _, args| {
            d.set(d.get() + 1);
            deep.set(deep.get().max(d.get()));
            let n = args[0].as_number().unwrap();
            let r = if n > 0.0 { ctx.global().get(ctx, "jsDown")?.call(ctx, &Value::undefined(), &[(n - 1.0).into()])? } else { Value::from(0) };
            d.set(d.get() - 1);
            Ok(Value::from(r.as_number().unwrap() + 1.0))
        });
        g.set(&ctx, "down", down).unwrap();
        ctx.eval("globalThis.jsDown = (n) => down(n);", "down.js").unwrap();
        let r = g.get(&ctx, "jsDown").unwrap().call(&ctx, &Value::undefined(), &[10.into()]).unwrap();
        assert_eq!((r.as_number(), depth.get(), deepest.get()), (Some(11.0), 0, 11));
        // Too deep: JS's RangeError, past the stack budget, through native frames too.
        let e = thrown(g.get(&ctx, "jsDown").unwrap().call(&ctx, &Value::undefined(), &[1e6.into()]));
        assert_eq!(e.to_string(), "RangeError: Maximum call stack size exceeded");
        // `construct` and a non-function.
        ctx.eval("globalThis.P = class P { constructor(x) { this.x = x; } };", "p.js").unwrap();
        let p = g.get(&ctx, "P").unwrap().construct(&ctx, &[5.into()]).unwrap();
        assert_eq!(p.get(&ctx, "x").unwrap().as_number(), Some(5.0));
        assert!(thrown(Value::from(1).call(&ctx, &Value::undefined(), &[])).to_string().starts_with("TypeError"));
        assert!(thrown(args_of.construct(&ctx, &[])).to_string().starts_with("TypeError"));
    }
    drop(engine);
    balanced();
}

#[test]
fn contexts_keep_their_globals_and_share_values() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let a = engine.context();
        let b = engine.context();
        a.eval("Array.prototype.sum = function () { return this.reduce((x, y) => x + y, 0); }; globalThis.mine = 'a';", "a.js").unwrap();
        b.eval("globalThis.sees = typeof [].sum + ' ' + typeof globalThis.mine;", "b.js").unwrap();
        assert_eq!(b.global().get(&b, "sees").unwrap().to_string(&b).unwrap(), "undefined undefined");
        // A value of A in B: an array of A keeps A's prototype, with its `sum`.
        a.eval("globalThis.list = [1, 2, 3];", "a.js").unwrap();
        let list = a.global().get(&a, "list").unwrap();
        b.global().set(&b, "list", &list).unwrap();
        b.eval("globalThis.total = list.sum();", "b.js").unwrap();
        assert_eq!(b.global().get(&b, "total").unwrap().as_number(), Some(6.0));
        // A native function is given the context it was made in, whoever calls it: what it makes
        // there has that context's builtins.
        let made_in = a.function_untyped("madeIn", 0, |ctx, _, _| {
            let arr = ctx.array();
            Ok(Value::from(arr.get(ctx, "sum")?.is_function()))
        });
        b.global().set(&b, "madeIn", made_in).unwrap();
        b.eval("globalThis.inA = madeIn();", "b.js").unwrap();
        assert_eq!(b.global().get(&b, "inA").unwrap().as_bool(), Some(true));
        // Which context a native function was made in, as the host knows its handles.
        let (id_a, id_b) = (a.id(), b.id());
        assert_ne!(id_a, id_b);
        let which = a.function_untyped("which", 0, move |ctx, _, _| Ok(Value::from(ctx.id() == id_a)));
        assert!(which.call(&b, &Value::undefined(), &[]).unwrap().to_bool());
        let _ = id_b;
        // Dropping A frees its globals; its values the host or B holds stay good.
        a.eval("globalThis.big = { name: 'kept by B' };", "a.js").unwrap();
        b.global().set(&b, "fromA", a.global().get(&a, "big").unwrap()).unwrap();
        drop(a);
        engine.collect();
        assert_eq!(list.get(&b, 1).unwrap().as_number(), Some(2.0));
        b.eval("globalThis.still = fromA.name + ' ' + list.sum() + ' ' + madeIn();", "b.js").unwrap();
        assert_eq!(b.global().get(&b, "still").unwrap().to_string(&b).unwrap(), "kept by B 6 true");
        // A new context after that is fresh again.
        let c = engine.context();
        c.eval("globalThis.fresh = typeof [].sum;", "c.js").unwrap();
        assert_eq!(c.global().get(&c, "fresh").unwrap().to_string(&c).unwrap(), "undefined");
        drop((list, b, c));
        engine.collect();
    }
    drop(engine);
    balanced();
}

/// A promise's reaction belongs to the code that reacted, not to the code that settles it: a host
/// that swaps a context out and later settles one of its promises from the live context (a
/// request's reject, handed over as the promise's own `reject`, a function of no context) must
/// run none of the old context's code — its globals are gone (the viewer's "Cannot read
/// properties of undefined (reading 'log')" from a closed launcher's `catch`).
#[test]
fn a_freed_contexts_reactions_never_run() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let a = engine.context();
        let b = engine.context();
        let note = {
            let seen = seen.clone();
            a.function_untyped("note", 1, move |ctx, _, args| {
                seen.borrow_mut().push(args[0].to_string(ctx)?);
                Ok(Value::undefined())
            })
        };
        a.global().set(&a, "note", note).unwrap();
        let script = "globalThis.mine = 'a';
            globalThis.waits = (k) => {
                const keep = {}, say = note;   // a local: code of a freed A would still reach it
                (async () => {
                    try { await new Promise((_, rej) => { keep.reject = rej; }); }
                    catch (e) { say(k + ' catch ' + typeof mine); }
                })();
                new Promise((res) => { keep.resolve = res; }).then(() => say(k + ' then ' + typeof mine));
                return keep;
            };";
        a.eval(script, "a.js").unwrap();
        let waits = a.global().get(&a, "waits").unwrap();
        let live = waits.call(&a, &Value::undefined(), &[a.string("live").unwrap()]).unwrap();
        let late = waits.call(&a, &Value::undefined(), &[a.string("late").unwrap()]).unwrap();
        a.run_jobs().unwrap();
        // Settled from B while A lives: A's reactions run, in A (its globals).
        for key in ["reject", "resolve"] {
            live.get(&b, key).unwrap().call(&b, &Value::undefined(), &[Value::from(1)]).unwrap();
        }
        b.run_jobs().unwrap();
        assert_eq!(*seen.borrow(), ["live catch string", "live then string"]);
        // A is freed; the host settles its other promises from B: nothing of A runs.
        let (reject, resolve) = (late.get(&b, "reject").unwrap(), late.get(&b, "resolve").unwrap());
        drop(a);
        reject.call(&b, &Value::undefined(), &[Value::from(1)]).unwrap();
        resolve.call(&b, &Value::undefined(), &[Value::from(1)]).unwrap();
        b.run_jobs().unwrap();
        assert_eq!(seen.borrow().len(), 2, "a freed context's code ran: {:?}", seen.borrow());
        // B's own reactions still run.
        b.eval("globalThis.done = false; Promise.resolve().then(() => { globalThis.done = true; });", "b.js").unwrap();
        b.run_jobs().unwrap();
        assert_eq!(b.global().get(&b, "done").unwrap().as_bool(), Some(true));
        drop((waits, live, late, reject, resolve, b));
        engine.collect();
    }
    drop(engine);
    balanced();
}

/// `info` describes the engine that runs: the format and opcode table it names are those of the
/// files it writes (a host's "this .tsb is of another engine" line rests on them), and its JIT and
/// compiler are what this build has.
#[test]
fn info_is_the_engine_that_runs() {
    let _t = turn();
    let info = tsundere_vm::info();
    let file = tsundere_vm::compile("globalThis.x = 1;", "info.js").unwrap().to_bytes();
    let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    assert_eq!((info.bytecode, info.opcodes), (word(4), word(8)));
    assert_eq!((info.bytecode, info.version), (tsundere_vm::file::VERSION, env!("CARGO_PKG_VERSION")));
    assert!(info.compiler);
    let expected = if !cfg!(feature = "dere") {
        tsundere_vm::Jit::NotBuilt
    } else if std::env::var("TSUN_DERE").as_deref() == Ok("0") {
        tsundere_vm::Jit::Off
    } else {
        tsundere_vm::Jit::On
    };
    assert_eq!(info.jit, expected);
    let text = info.to_string();
    assert!(text.starts_with(&format!("tsundere {} (bytecode {}, opcodes {:08x}), ", info.version, info.bytecode, info.opcodes)), "{text}");
    assert_eq!(text.contains("diagnostic build"), !info.diagnostics.is_empty(), "{text}");
}

/// A host value whose drops are counted.
struct Res {
    id: u32,
    drops: Rc<RefCell<Vec<u32>>>,
    hits: Cell<u32>,
}

impl Drop for Res {
    fn drop(&mut self) {
        self.drops.borrow_mut().push(self.id);
    }
}

#[test]
fn host_objects_are_dropped_exactly_once() {
    let _t = turn();
    let drops = Rc::new(RefCell::new(Vec::new()));
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let class = ctx.class::<Res>("Res");
        let other = ctx.class::<Res>("Other");
        class.method_untyped(&ctx, "hit", 0, |_, r, _| {
            r.hits.set(r.hits.get() + 1);
            Ok(Value::from(r.hits.get() as i32))
        });
        class.getter_untyped(&ctx, "id", |_, r| Ok(Value::from(r.id as i32)));
        class.setter_untyped(&ctx, "hits", |ctx, r, v| {
            r.hits.set(v.to_number(ctx)? as u32);
            Ok(())
        });
        class.getter_untyped(&ctx, "hits", |_, r| Ok(Value::from(r.hits.get() as i32)));
        let make = {
            let drops = drops.clone();
            ctx.function_untyped("res", 1, move |ctx, _, args| {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as u32;
                Ok(class.wrap(ctx, Res { id, drops: drops.clone(), hits: Cell::new(0) }))
            })
        };
        ctx.global().set(&ctx, "res", make).unwrap();
        // 1: dropped when its count goes (no collection).
        let one = ctx.eval("globalThis.tmp = res(1); tmp.hit(); tmp.hit(); globalThis.n = tmp.hit() + tmp.id; tmp.hits = 40;", "res.js");
        one.unwrap();
        assert_eq!(ctx.global().get(&ctx, "n").unwrap().as_number(), Some(4.0));
        let r1 = ctx.global().get(&ctx, "tmp").unwrap();
        assert_eq!(r1.downcast(class).map(|r| (r.id, r.hits.get())), Some((1, 40)));
        assert!(r1.downcast(other).is_none() && ctx.object().downcast(class).is_none());
        assert_eq!(r1.downcast::<Res>(&class).map(|r| r.id), Some(1));
        assert_eq!(r1.to_string(&ctx).unwrap(), "[object Res]");
        ctx.eval("delete globalThis.tmp;", "res.js").unwrap();
        assert!(drops.borrow().is_empty(), "the host holds it");
        drop(r1);
        assert_eq!(*drops.borrow(), [1]);
        // 2 and 3: a cycle between them, freed by a collection only.
        ctx.eval("{ const a = res(2), b = res(3); a.peer = b; b.peer = a; }", "res.js").unwrap();
        assert_eq!(*drops.borrow(), [1]);
        engine.collect();
        let mut seen = drops.borrow().clone();
        seen.sort();
        assert_eq!(seen, [1, 2, 3]);
        // 4: a method on another object is a TypeError.
        let e = thrown(ctx.eval("const r4 = res(4); const m = Object.getPrototypeOf(r4).hit; m.call({});", "res.js").map_err(|e| match e {
            Error::Thrown(e) => e,
            e => panic!("{e}"),
        }));
        assert!(e.to_string().starts_with("TypeError: hit called on an object"), "{e}");
        // 5 and 6: left to the engine's drop (one in a global, one in a cycle with itself).
        ctx.eval("globalThis.keep = res(5); { const s = res(6); s.self = s; }", "res.js").unwrap();
    }
    drop(engine);
    let mut seen = drops.borrow().clone();
    seen.sort();
    assert_eq!(seen, [1, 2, 3, 4, 5, 6], "each host value dropped once");
    balanced();
}

#[test]
fn external_buffers_are_released_once() {
    let _t = turn();
    let released = Rc::new(Cell::new(0));
    let mut memory = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
    let mut floats = [1.5f32, 2.5];
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let r = released.clone();
        // SAFETY: `memory` outlives the engine and is touched only through it until released.
        let buf = unsafe { ctx.array_buffer_external(memory.as_mut_ptr(), memory.len(), move || r.set(r.get() + 1)) }.unwrap();
        ctx.global().set(&ctx, "buf", &buf).unwrap();
        ctx.eval("globalThis.sum = (() => { const v = new Uint8Array(buf); v[0] = 100; return v.reduce((a, b) => a + b, 0); })();", "buf.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "sum").unwrap().as_number(), Some(135.0));
        assert_eq!(buf.with_bytes(|b| b.to_vec()), Some(vec![100, 2, 3, 4, 5, 6, 7, 8]));
        // A typed array over the same kind of memory, of floats.
        let r = released.clone();
        let f32s = unsafe { ctx.typed_array_external(TypedArrayKind::Float32, floats.as_mut_ptr() as *mut u8, 8, move || r.set(r.get() + 10)) }.unwrap();
        assert_eq!(f32s.typed_array_kind(), Some(TypedArrayKind::Float32));
        f32s.set(&ctx, 1, 4.0).unwrap();
        assert_eq!(f32s.get(&ctx, 0).unwrap().as_number(), Some(1.5));
        // Not a whole number of elements: refused, and released at once.
        let r = released.clone();
        let mut odd = [0u8; 3];
        assert!(unsafe { ctx.typed_array_external(TypedArrayKind::Int16, odd.as_mut_ptr(), 3, move || r.set(r.get() + 100)) }.is_err());
        assert_eq!(released.get(), 100);
        // Freed: the release runs once, when the last holder goes.
        ctx.eval("delete globalThis.buf;", "buf.js").unwrap();
        assert_eq!(released.get(), 100, "the host still holds it");
        drop(buf);
        engine.collect();
        assert_eq!(released.get(), 101);
    }
    drop(engine);
    assert_eq!(released.get(), 111);
    assert_eq!(memory[0], 100);
    assert_eq!(floats, [1.5, 4.0]);
    balanced();
}

#[test]
fn bytes_are_lent_while_no_js_runs() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let ab = ctx.array_buffer(&[1, 2, 3, 4]).unwrap();
        let words = ctx.typed_array(TypedArrayKind::Uint16, &[1, 0, 2, 0]).unwrap();
        assert!(ctx.typed_array(TypedArrayKind::Uint16, &[1, 2, 3]).is_err());
        assert_eq!(words.get(&ctx, 1).unwrap().as_number(), Some(2.0));
        assert_eq!(words.typed_array_kind(), Some(TypedArrayKind::Uint16));
        assert_eq!(ab.typed_array_kind(), None);
        assert!(ctx.object().with_bytes(|_| ()).is_none());
        // Shared views nest; values can be made meanwhile (no JS runs for that).
        let sum = ab.with_bytes(|a| words.with_bytes(|w| a.iter().chain(w).map(|x| *x as u32).sum::<u32>())).flatten();
        assert_eq!(sum, Some(13));
        ab.with_bytes_mut(|b| b[0] = 9).unwrap();
        assert_eq!(ab.with_bytes(|b| b[0]), Some(9));
        // Inside a view nothing that can run JS may be asked, nor a mutable view.
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ab.with_bytes(|_| ab.get(&ctx, "byteLength").map(drop)))).is_err());
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ab.with_bytes(|_| ab.with_bytes_mut(|_| ())))).is_err());
        // The views are gone after the panics: JS runs again.
        assert_eq!(ab.get(&ctx, "byteLength").unwrap().as_number(), Some(4.0));
        // Views are borrowed by buffer: one read while another is written.
        let out = ctx.typed_array(TypedArrayKind::Uint8, &[0; 4]).unwrap();
        ab.with_bytes(|src| out.with_bytes_mut(|dst| dst.copy_from_slice(src))).flatten().unwrap();
        assert_eq!(out.get(&ctx, 0).unwrap().as_number(), Some(9.0));
        out.with_bytes_mut(|dst| ab.with_bytes_mut(|a| dst[3] = a[3] * 2)).flatten().unwrap();
        assert_eq!(out.get(&ctx, 3).unwrap().as_number(), Some(8.0));
        // Two typed arrays over one ArrayBuffer are one buffer, whatever parts of it they view.
        ctx.global().set(&ctx, "ab", &ab).unwrap();
        ctx.eval("globalThis.low = new Uint8Array(ab, 0, 2); globalThis.high = new Uint8Array(ab, 2, 2);", "views.js").unwrap();
        let (low, high) = (ctx.global().get(&ctx, "low").unwrap(), ctx.global().get(&ctx, "high").unwrap());
        assert_eq!(low.with_bytes(|l| high.with_bytes(|h| (l.len(), h[0]))).flatten(), Some((2, 3)));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| low.with_bytes(|_| high.with_bytes_mut(|_| ())))).is_err());
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| high.with_bytes_mut(|_| ab.with_bytes(|_| ())))).is_err());
        // The raw bytes: the elements' place, good while the value lives.
        let (p, n) = high.raw_bytes().unwrap();
        assert_eq!((n, ab.raw_bytes().map(|(a, _)| a.wrapping_add(2))), (2, Some(p)));
        // SAFETY: `high` holds the buffer; no JS runs and no view is lent while the slice lives.
        unsafe { core::slice::from_raw_parts_mut(p, n)[1] = 77 };
        ctx.eval("globalThis.seen = ab.byteLength + ':' + new Uint8Array(ab)[3];", "seen.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "seen").unwrap().to_string(&ctx).unwrap(), "4:77");
        assert_eq!(ctx.object().raw_bytes(), None);
        let empty = ctx.array_buffer(&[]).unwrap();
        assert_eq!(empty.raw_bytes().map(|(p, n)| (p.is_null(), n)), Some((false, 0)));
    }
    drop(engine);
    balanced();
}

#[test]
fn own_bytes_stay_where_they_are() {
    // A small typed array keeps its bytes in its own cell, its buffer made when JS first asks for
    // it (core/src/typedarray.rs): the raw pointer the host took stays good through a collection,
    // the buffer made later has the same bytes, and they stay where they are while the buffer lives
    // after the array is gone.
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval("globalThis.t = new Float32Array(4); t[1] = 2.5;", "own.js").unwrap();
        let t = ctx.global().get(&ctx, "t").unwrap();
        let (p, n) = t.raw_bytes().unwrap();
        assert_eq!(n, 16);
        // Garbage in a cycle, then a collection: nothing moves.
        ctx.eval("for (let i = 0; i < 1000; i++) { const o = { a: new Float32Array(4) }; o.self = o; }", "junk.js").unwrap();
        engine.collect();
        // SAFETY: `t` holds the array; no JS runs and no view is lent while the slice lives.
        let read = |p: *mut u8| unsafe { f32::from_ne_bytes(core::slice::from_raw_parts(p.add(4), 4).try_into().unwrap()) };
        assert_eq!(read(p), 2.5);
        unsafe { core::slice::from_raw_parts_mut(p, n)[8..12].copy_from_slice(&7.0f32.to_ne_bytes()) };
        ctx.eval("globalThis.b = t.buffer; globalThis.seen = t[2] + ':' + (b === t.buffer) + ':' + new Float32Array(b)[2];", "seen.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "seen").unwrap().to_string(&ctx).unwrap(), "7:true:7");
        let b = ctx.global().get(&ctx, "b").unwrap();
        assert_eq!(b.raw_bytes(), Some((p, n)), "the buffer made later has the array's bytes");
        // The two lent at once: one buffer.
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.with_bytes(|_| b.with_bytes_mut(|_| ())))).is_err());
        // The array dropped (by JS and by the host), its cell kept for the buffer's bytes.
        ctx.eval("delete globalThis.t;", "drop.js").unwrap();
        drop(t);
        ctx.eval("for (let i = 0; i < 1000; i++) new Float32Array(4).fill(i);", "reuse.js").unwrap();
        engine.collect();
        assert_eq!(b.raw_bytes(), Some((p, n)));
        assert_eq!(read(p), 2.5);
        ctx.eval("globalThis.seen = new Float32Array(b).join();", "seen.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "seen").unwrap().to_string(&ctx).unwrap(), "0,2.5,7,0");
        // A view of it kept, the buffer dropped by the host: the view holds it.
        ctx.eval("globalThis.v = new Uint8Array(b, 4, 4); delete globalThis.b;", "view.js").unwrap();
        drop(b);
        engine.collect();
        let v = ctx.global().get(&ctx, "v").unwrap();
        assert_eq!(v.raw_bytes(), Some((unsafe { p.add(4) }, 4)));
        // Typed arrays in a cycle with their buffers, all garbage: freed by the collector, once.
        ctx.eval("for (let i = 0; i < 100; i++) { const a = new Int16Array(8); a.buffer.owner = a; a.sub = a.subarray(2); }", "cycle.js").unwrap();
        engine.collect();
    }
    drop(engine);
    balanced();
}

#[test]
fn a_second_engine_is_refused_while_one_lives() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        assert!(matches!(Engine::new(), Err(Error::EngineExists)));
        // On another thread too, at once (no wait for the first).
        let other = std::thread::spawn(|| matches!(Engine::new(), Err(Error::EngineExists))).join().unwrap();
        assert!(other);
    }
    drop(engine);
    let again = Engine::new().unwrap();
    drop(again);
    balanced();
}

#[test]
fn a_program_runs_anywhere_any_number_of_times_and_another_version_is_refused() {
    let _t = turn();
    let program = tsundere_vm::compile("globalThis.runs = (globalThis.runs || 0) + 1;", "count.js").unwrap();
    let mut other = program.to_bytes();
    other[4..8].copy_from_slice(&(tsundere_vm::file::VERSION + 1).to_le_bytes());
    assert!(matches!(Program::from_bytes(&other), Err(Error::Load(m)) if m.contains("another version")));
    // A program is plain bytes: it goes to another thread.
    let program = std::thread::spawn(move || program).join().unwrap();
    let engine = Engine::new().unwrap();
    {
        let (a, b) = (engine.context(), engine.context());
        for _ in 0..3 {
            a.run(&program).unwrap();
        }
        b.run(&program).unwrap();
        assert_eq!(a.global().get(&a, "runs").unwrap().as_number(), Some(3.0));
        assert_eq!(b.global().get(&b, "runs").unwrap().as_number(), Some(1.0));
    }
    drop(engine);
    balanced();
}

#[test]
fn jobs_run_in_order_when_the_host_says() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval(
            "globalThis.log = [];\
             Promise.resolve(1).then(v => { log.push('a' + v); return v + 1; }).then(v => log.push('b' + v));\
             Promise.resolve().then(() => log.push('c'));\
             (async () => { log.push('d'); await null; log.push('e'); })();\
             log.push('sync');",
            "jobs.js",
        )
        .unwrap();
        fn log(ctx: &tsundere_vm::Context) -> String {
            let log = ctx.global().get(ctx, "log").unwrap();
            log.get(ctx, "join").unwrap().call(ctx, &log, &[]).unwrap().to_string(ctx).unwrap()
        }
        assert_eq!(log(&ctx), "d,sync", "nothing ran before the host asked");
        assert!(ctx.run_job().unwrap());
        assert_eq!(log(&ctx), "d,sync,a1");
        ctx.run_jobs().unwrap();
        assert_eq!(log(&ctx), "d,sync,a1,c,e,b2");
        assert!(!ctx.run_job().unwrap());
        drop(ctx);
    }
    drop(engine);
    balanced();
}

#[test]
fn the_host_queues_jobs_in_order_with_promise_reactions() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval("globalThis.log = []; Promise.resolve().then(() => log.push('r1'));", "jobs.js").unwrap();
        ctx.eval("globalThis.push = (a, b) => log.push(a + ':' + b);", "push.js").unwrap();
        let push = ctx.global().get(&ctx, "push").unwrap();
        ctx.enqueue_job(&push, &[ctx.string("js").unwrap(), Value::from(2)]).unwrap();
        // A closure, queued from the host; its context is the one it is given.
        let ran = Rc::new(Cell::new(0));
        let r = ran.clone();
        ctx.enqueue_closure(move |ctx| {
            r.set(r.get() + 1);
            ctx.eval("log.push('closure'); Promise.resolve().then(() => log.push('r2'));", "inner.js").map(drop).map_err(|e| e.into_value(ctx))
        });
        // A job queued from inside a native function runs after the call is over.
        let later = ctx.function_untyped("later", 1, |ctx, _, args| {
            ctx.enqueue_job(&args[0], &[]).map_err(|e| e.into_value())?;
            Ok(Value::undefined())
        });
        ctx.global().set(&ctx, "later", later).unwrap();
        ctx.eval("later(() => log.push('from native')); log.push('sync');", "later.js").unwrap();
        fn log(ctx: &tsundere_vm::Context) -> String {
            let log = ctx.global().get(ctx, "log").unwrap();
            log.get(ctx, "join").unwrap().call(ctx, &log, &[]).unwrap().to_string(ctx).unwrap()
        }
        assert_eq!(log(&ctx), "sync", "nothing ran before the host asked");
        ctx.run_jobs().unwrap();
        assert_eq!(log(&ctx), "sync,r1,js:2,closure,from native,r2");
        assert_eq!(ran.get(), 1);
        assert!(!ctx.run_job().unwrap());

        // What a queued function throws comes back from the run; the jobs after it wait.
        ctx.eval("globalThis.boom = () => { throw new RangeError('queued boom'); };", "boom.js").unwrap();
        let boom = ctx.global().get(&ctx, "boom").unwrap();
        ctx.enqueue_job(&boom, &[]).unwrap();
        ctx.enqueue_closure(|ctx| ctx.throw(ErrorKind::Type, "closure boom"));
        ctx.enqueue_job(&push, &[ctx.string("after").unwrap(), Value::from(true)]).unwrap();
        let e = thrown(ctx.run_jobs());
        assert_eq!(e.message(), "queued boom");
        let e = thrown(ctx.run_jobs());
        assert_eq!(e.message(), "closure boom");
        ctx.run_jobs().unwrap();
        assert!(log(&ctx).ends_with(",after:true"));

        // Something that cannot be called is refused at once.
        let e = thrown(ctx.enqueue_job(&Value::from(5), &[]));
        assert_eq!(e.message(), "5 is not a function");

        // A context dropped with its job waiting: the job is dropped, nothing of it runs.
        let other = engine.context();
        let mark = Rc::new(Cell::new(false));
        let m = mark.clone();
        other.enqueue_closure(move |_| {
            m.set(true);
            Ok(())
        });
        drop(other);
        ctx.run_jobs().unwrap();
        assert!(!mark.get());
    }
    drop(engine);
    balanced();
}

#[test]
fn the_rejection_listener_hears_unhandled_rejections_and_late_handlers() {
    let _t = turn();
    let heard: Rc<RefCell<Vec<(usize, String, bool)>>> = Rc::default();
    let engine = Engine::new().unwrap();
    {
        let h = heard.clone();
        engine.on_rejection(move |ctx, promise, reason, handled| {
            let text = reason.to_string(ctx).unwrap_or_default();
            h.borrow_mut().push((promise.identity().unwrap(), text, handled));
        });
        let ctx = engine.context();
        ctx.eval("globalThis.p = Promise.reject(new Error('lost')); Promise.resolve(1).then(() => {});", "rej.js").unwrap();
        ctx.run_jobs().unwrap();
        {
            let heard = heard.borrow();
            assert_eq!(heard.len(), 1);
            assert_eq!((heard[0].1.as_str(), heard[0].2), ("Error: lost", false));
        }
        let p = ctx.global().get(&ctx, "p").unwrap();
        ctx.eval("p.catch(() => {});", "rej.js").unwrap();
        ctx.run_jobs().unwrap();
        let heard = heard.borrow().clone();
        assert_eq!(heard.len(), 2);
        assert!(heard[1].2);
        assert_eq!(heard[0].0, heard[1].0);
        assert_eq!(heard[0].0, p.identity().unwrap());
    }
    drop(engine);
    balanced();
}

#[test]
fn a_panic_in_a_native_function_unwinds_js_and_comes_back_to_the_host() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let boom = ctx.function_untyped("boom", 0, |_, _, _| panic!("boom went the host"));
        ctx.global().set(&ctx, "boom", boom).unwrap();
        // JS's `finally` runs as the panic's exception unwinds it; JS can catch it, and the panic
        // still comes back to the host's call.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ctx.eval("globalThis.seen = []; try { try { boom(); } finally { seen.push('finally'); } } catch (e) { seen.push(e.message); }", "panic.js");
        }));
        let payload = r.expect_err("the panic comes back");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom went the host"));
        let seen = ctx.global().get(&ctx, "seen").unwrap();
        assert_eq!(seen.get(&ctx, 0).unwrap().to_string(&ctx).unwrap(), "finally");
        assert_eq!(seen.get(&ctx, 1).unwrap().to_string(&ctx).unwrap(), "a native function panicked: boom went the host");
        // The engine goes on.
        ctx.eval("globalThis.after = 1;", "panic.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "after").unwrap().as_number(), Some(1.0));
    }
    drop(engine);
    balanced();
}

#[test]
fn persistent_values_outlive_their_scope_not_their_engine() {
    let _t = turn();
    let kept: Rc<RefCell<Vec<Persistent>>> = Rc::default();
    let engine = Engine::new().unwrap();
    {
        {
            let ctx = engine.context();
            let k = kept.clone();
            let keep = ctx.function_untyped("keep", 1, move |ctx, _, args| {
                k.borrow_mut().push(ctx.persist(&args[0]));
                Ok(Value::undefined())
            });
            ctx.global().set(&ctx, "keep", keep).unwrap();
            ctx.eval("keep({ tag: 'one' }); keep(() => 'two');", "keep.js").unwrap();
            let kept = kept.borrow();
            assert_eq!(kept[0].get(&ctx).get(&ctx, "tag").unwrap().to_string(&ctx).unwrap(), "one");
            assert_eq!(kept[1].get(&ctx).call(&ctx, &Value::undefined(), &[]).unwrap().to_string(&ctx).unwrap(), "two");
        }
        // One released while the engine lives; the other after it is gone, which does nothing.
        kept.borrow_mut().remove(0);
    }
    drop(engine);
    balanced();
    drop(kept);
}

#[test]
fn values_made_without_a_context_and_the_global_object() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let g = ctx.global();
        assert!(g.get(&ctx, "Math").unwrap().get(&ctx, "max").unwrap().is_function());
        let max = g.get(&ctx, "Math").unwrap().get(&ctx, "max").unwrap();
        let m = max.call(&ctx, &Value::undefined(), &[1.into(), 7.5.into(), Value::from(-2)]).unwrap();
        assert_eq!(m.as_number(), Some(7.5));
        // A computed property on any object, as a bridge object has them.
        let device = ctx.object();
        let platform = ctx.function_untyped("platform", 0, |ctx, _, _| Ok(ctx.string("test")?));
        device.define_accessor(&ctx, "platform", Some(&platform), None).unwrap();
        g.set(&ctx, "device", &device).unwrap();
        ctx.eval("globalThis.seen = device.platform + ' ' + Object.keys(device).join();", "g.js").unwrap();
        assert_eq!(g.get(&ctx, "seen").unwrap().to_string(&ctx).unwrap(), "test platform");
        assert!(thrown(Value::from(1).define_accessor(&ctx, "x", Some(&platform), None)).to_string().starts_with("TypeError"));
        // `globalThis` is the global object.
        ctx.eval("globalThis.self_ = globalThis;", "g.js").unwrap();
        assert!(g.get(&ctx, "self_").unwrap().strict_equals(&g));
        g.delete(&ctx, "self_").unwrap();
    }
    drop(engine);
    balanced();
}

#[test]
fn lists_are_read_and_made_at_once() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval(
            "const f: f64[] = [1.5, 2.5]; globalThis.dense = f;\
             globalThis.plain = [1, 'x', { valueOf() { return 7; } }];\
             globalThis.holey = [1, , 3];\
             globalThis.like = { length: 2, 0: 'a', get 1() { return 'b'; } };\
             globalThis.ints = new Int16Array([-2, 300]);\
             globalThis.proxied = new Proxy([1, 2], {});",
            "lists.ts",
        )
        .unwrap();
        let g = ctx.global();
        let get = |n: &str| g.get(&ctx, n).unwrap();
        let (dense, plain, holey, like, ints) = (get("dense"), get("plain"), get("holey"), get("like"), get("ints"));
        // Lengths with no JS: arrays only.
        assert_eq!((dense.array_len(), holey.array_len(), like.array_len(), ints.array_len()), (Some(2), Some(3), None, None));
        assert_eq!(get("proxied").array_len(), None);
        // A hole reads what the prototype has there, as in JS.
        ctx.eval("Array.prototype[1] = 'from the prototype';", "proto.js").unwrap();
        assert_eq!(holey.get(&ctx, 1).unwrap().to_string(&ctx).unwrap(), "from the prototype");
        assert_eq!(holey.get(&ctx, 2).unwrap().as_number(), Some(3.0));
        assert!(holey.get(&ctx, 9).unwrap().is_undefined());
        // All elements as values: an array, a typed array, an array-like (its getter runs).
        let texts = |v: &Value| v.elements(&ctx).unwrap().iter().map(|e| e.to_string(&ctx).unwrap()).collect::<Vec<_>>();
        assert_eq!(texts(&holey), ["1", "from the prototype", "3"]);
        assert_eq!(texts(&like), ["a", "b"]);
        assert_eq!(texts(&ints), ["-2", "300"]);
        assert!(Value::null().elements(&ctx).is_err());
        // Numbers straight into a slice: as many as fit, the count the value has.
        let mut out = [0.0; 4];
        assert_eq!(dense.read_numbers(&ctx, &mut out).unwrap(), 2);
        assert_eq!(out, [1.5, 2.5, 0.0, 0.0]);
        assert_eq!(ints.read_numbers(&ctx, &mut out[..1]).unwrap(), 2);
        assert_eq!(out[0], -2.0);
        let mut three = [0.0; 3];
        assert_eq!(plain.read_numbers(&ctx, &mut three).unwrap(), 3);
        assert!(three[0] == 1.0 && three[1].is_nan() && three[2] == 7.0);
        ctx.eval("globalThis.bad = [1, { valueOf() { throw new RangeError('no number'); } }];", "bad.js").unwrap();
        assert_eq!(thrown(get("bad").read_numbers(&ctx, &mut three)).message(), "no number");
        // Arrays made at once, from numbers or from values.
        let nums = ctx.array_of([0.5, 1.0, 2.0]);
        assert_eq!((nums.array_len(), nums.get(&ctx, 1).unwrap().as_number()), (Some(3), Some(1.0)));
        let parts = vec![ctx.string("a").unwrap(), Value::from(true), nums.clone()];
        let mixed = ctx.array_of(&parts);
        assert!(mixed.get(&ctx, 2).unwrap().strict_equals(&nums));
        g.set(&ctx, "mixed", &mixed).unwrap();
        ctx.eval("globalThis.joined = mixed.length + ':' + mixed[0] + Array.isArray(mixed);", "m.js").unwrap();
        assert_eq!(get("joined").to_string(&ctx).unwrap(), "3:atrue");
        assert_eq!(ctx.array_of(core::iter::empty::<f64>()).array_len(), Some(0));
    }
    drop(engine);
    balanced();
}

#[test]
fn strings_are_lent_and_names_interned_once() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval("globalThis.lone = 'a\\uD800b'; globalThis.emoji = 'x😀'; globalThis.latin = 'café';", "s.js").unwrap();
        let g = ctx.global();
        let s = |n: &str| g.get(&ctx, n).unwrap();
        // Text lent, ASCII or not, with a lone surrogate as U+FFFD; nothing for a non-string.
        assert_eq!(ctx.string("plain").unwrap().with_str(str::to_owned).as_deref(), Some("plain"));
        assert_eq!(s("latin").with_str(str::to_owned).as_deref(), Some("café"));
        assert_eq!(s("lone").with_str(str::to_owned).as_deref(), Some("a\u{FFFD}b"));
        assert_eq!(Value::from(1).with_str(|_| ()), None);
        // Nested: the inner one converts into a buffer of its own.
        let both = s("latin").with_str(|a| s("emoji").with_str(|b| format!("{a}+{b}"))).flatten();
        assert_eq!(both.as_deref(), Some("café+x😀"));
        assert_eq!((s("emoji").string_len(), s("latin").string_len(), Value::null().string_len()), (Some(3), Some(4), None));
        assert_eq!(s("emoji").to_string(&ctx).unwrap(), "x😀");
        // Names: get, set, has, delete, an accessor, a class's members.
        let (x, y) = (ctx.name("x"), ctx.name("y"));
        assert_eq!(x, ctx.name("x"));
        let o = ctx.object();
        o.set(&ctx, x, 1).unwrap();
        assert_eq!(o.get(&ctx, x).unwrap().as_number(), Some(1.0));
        assert!(o.has(&ctx, x).unwrap() && !o.has(&ctx, y).unwrap());
        let twice = ctx.function_untyped("twice", 0, |ctx, this, _| Ok((this.get(ctx, ctx.name("x"))?.to_number(ctx)? * 2.0).into()));
        o.define_accessor(&ctx, y, Some(&twice), None).unwrap();
        assert_eq!(o.get(&ctx, y).unwrap().as_number(), Some(2.0));
        assert!(o.delete(&ctx, x).unwrap() && !o.has(&ctx, x).unwrap());
        // Objects made at once: defined, so a setter of `Object.prototype` does not run.
        ctx.eval("globalThis.setterRan = false; Object.defineProperty(Object.prototype, 'pressed', { set(v) { globalThis.setterRan = true; }, configurable: true });", "p.js").unwrap();
        let event = ctx.object_of([(x, Value::from(10)), (ctx.name("pressed"), true.into()), (x, 11.into())]).unwrap();
        assert_eq!((event.get(&ctx, x).unwrap().as_number(), event.get(&ctx, "pressed").unwrap().as_bool()), (Some(11.0), Some(true)));
        assert_eq!(s("setterRan").as_bool(), Some(false));
        let keyed = ctx.object_of([("a", 1), ("b", 2)]).unwrap();
        assert_eq!(keyed.keys(&ctx).len(), 2);
        // All names, distinct: one cell with a literal's shape, the same object to JS.
        let (b, zero) = (ctx.name("b"), ctx.name("0"));
        let made = ctx.object_of([(y, Value::from(1)), (b, ctx.string("two").unwrap()), (x, Value::null())]).unwrap();
        assert_eq!(made.to_json(&ctx).unwrap().as_deref(), Some(r#"{"y":1,"b":"two","x":null}"#));
        g.set(&ctx, "made", &made).unwrap();
        ctx.eval("made.b += '!'; made.z = 3; delete made.y; globalThis.seen = JSON.stringify(made);", "made.js").unwrap();
        assert_eq!(s("seen").to_string(&ctx).unwrap(), r#"{"b":"two!","x":null,"z":3}"#);
        // An index among the names: first in JS's order of keys, an element to read.
        let indexed = ctx.object_of([(x, Value::from(1)), (zero, Value::from(0))]).unwrap();
        assert_eq!(indexed.to_json(&ctx).unwrap().as_deref(), Some(r#"{"0":0,"x":1}"#));
        assert_eq!(indexed.get(&ctx, 0).unwrap().as_number(), Some(0.0));
        // A class's members by a name and by a symbol.
        struct Bag(Vec<f64>);
        let bag = ctx.class::<Bag>("Bag");
        let size = ctx.name("size");
        bag.getter_untyped(&ctx, size, |_, b| Ok((b.0.len() as f64).into()));
        let iterator = g.get(&ctx, "Symbol").unwrap().get(&ctx, "iterator").unwrap();
        bag.method_untyped(&ctx, &iterator, 0, |ctx, b, _| {
            let items = ctx.array_of(b.0.iter().copied());
            items.get(ctx, ctx.name("values"))?.call(ctx, &items, &[]).map_err(Value::from)
        });
        g.set(&ctx, "bag", bag.wrap(&ctx, Bag(vec![1.0, 2.0, 3.0]))).unwrap();
        ctx.eval("globalThis.spread = [...bag].join() + ' ' + bag.size + ' ' + bag[Symbol.iterator].name;", "bag.js").unwrap();
        assert_eq!(s("spread").to_string(&ctx).unwrap(), "1,2,3 3 [Symbol.iterator]");
    }
    drop(engine);
    balanced();
}

#[test]
fn persistent_values_as_numbers_and_lent() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let calls = Rc::new(Cell::new(0));
        let seen = calls.clone();
        let tick = ctx.function_untyped("tick", 1, move |_, _, args| {
            seen.set(seen.get() + 1);
            Ok(args.first().cloned().unwrap_or_default())
        });
        // Lent: no count taken, the call made through it.
        let kept = ctx.persist(&tick);
        let r = kept.with(&ctx, |f| f.call(&ctx, &Value::undefined(), &[16.5.into()])).unwrap();
        assert_eq!((r.as_number(), calls.get()), (Some(16.5), 1));
        // A number for the platform, and back; once.
        let id = kept.into_raw(&ctx);
        assert_ne!(id, 0);
        let back = Persistent::from_raw(&ctx, id).unwrap();
        assert!(back.get(&ctx).strict_equals(&tick));
        assert!(Persistent::from_raw(&ctx, id).is_none(), "taken back twice");
        // Stale and forged numbers name nothing.
        let id = back.into_raw(&ctx);
        Persistent::release_raw(id);
        assert!(Persistent::from_raw(&ctx, id).is_none(), "released");
        assert!(Persistent::from_raw(&ctx, 0).is_none() && Persistent::from_raw(&ctx, u64::MAX).is_none());
        let other = ctx.persist(&ctx.object());
        let reused = other.into_raw(&ctx);
        assert_eq!(reused as u32, id as u32, "the freed place is reused");
        assert!(Persistent::from_raw(&ctx, id).is_none(), "an earlier number of a reused place");
        // Released from another thread: queued, released when a call next returns.
        let gone = Rc::new(Cell::new(false));
        struct Mark(Rc<Cell<bool>>);
        impl Drop for Mark {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let mark = ctx.class::<Mark>("Mark");
        let id = ctx.persist(&mark.wrap(&ctx, Mark(gone.clone()))).into_raw(&ctx);
        std::thread::spawn(move || Persistent::release_raw(id)).join().unwrap();
        assert!(!gone.get());
        ctx.global();
        assert!(gone.get(), "released by the engine's thread");
        Persistent::release_raw(reused);
        drop(tick);
    }
    drop(engine);
    balanced();
}

#[test]
fn json_in_and_out_and_compile_errors_as_values() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // The engine's own JSON, whatever the program did to the global one.
        ctx.eval("globalThis.JSON = { parse() { return 'fake'; }, stringify() { return 'fake'; } };", "j.js").unwrap();
        let v = ctx.parse_json(r#"{"a": [1, 2.5, "x"], "b": null, "c": {"d": true}}"#).unwrap();
        assert_eq!(v.get(&ctx, "a").unwrap().array_len(), Some(3));
        assert_eq!(v.to_json(&ctx).unwrap().as_deref(), Some(r#"{"a":[1,2.5,"x"],"b":null,"c":{"d":true}}"#));
        assert_eq!(ctx.function_untyped("f", 0, |_, _, _| Ok(Value::undefined())).to_json(&ctx).unwrap(), None);
        let e = thrown(ctx.parse_json("{bad"));
        assert!(e.to_string().starts_with("SyntaxError"), "{e}");
        ctx.eval("globalThis.loop = {}; loop.self = loop;", "loop.js").unwrap();
        assert!(thrown(ctx.global().get(&ctx, "loop").unwrap().to_json(&ctx)).to_string().starts_with("TypeError"));
        // A compile error is no exception, but makes the value `tsun_eval` would throw.
        let e = ctx.eval("let = ;", "bad.js").unwrap_err();
        let v = e.into_value(&ctx);
        assert!(v.is_error());
        assert!(v.to_string(&ctx).unwrap().starts_with("SyntaxError: bad.js:1:"));
    }
    drop(engine);
    balanced();
}

#[test]
fn the_engine_collects_by_itself_as_the_host_says() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let freed = Rc::new(Cell::new(0));
        struct Count(Rc<Cell<u32>>);
        impl Drop for Count {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let count = ctx.class::<Count>("Count");
        let f = freed.clone();
        let make = ctx.function_untyped("counted", 0, move |ctx, _, _| Ok(count.wrap(ctx, Count(f.clone()))));
        ctx.global().set(&ctx, "counted", make).unwrap();
        // Garbage in cycles, each with a host object, then megabytes more.
        let churn = "for (let i = 0; i < 50; i++) { const o = { c: counted() }; o.self = o; }\
                     for (let i = 0; i < 60000; i++) { const a = { i }; const b = { a }; a.b = b; }";
        // Off: only the host's collection frees them.
        engine.set_auto_collect(None);
        let heap = engine.heap_size();
        ctx.eval(churn, "churn.js").unwrap();
        ctx.global();
        assert!(engine.heap_size() > heap + (2 << 20), "{} -> {}", heap, engine.heap_size());
        assert_eq!(freed.get(), 0);
        assert!(engine.collect() > 100_000);
        assert_eq!(freed.get(), 50);
        // A megabyte of room: the next call of the host's after the garbage collects (the heap
        // keeps its pages, and reuses the freed cells first: three times as much garbage).
        engine.set_auto_collect(Some(1 << 20));
        ctx.eval(&churn.replace("60000", "180000"), "churn.js").unwrap();
        assert_eq!(freed.get(), 50, "never in the middle of JS");
        ctx.global();
        assert_eq!(freed.get(), 100);
        engine.set_auto_collect(Some(0));
        // The census of a `stats` build, none otherwise.
        match engine.cell_counts() {
            Some((allocated, freed)) => assert!(allocated > freed),
            None => assert!(!tsundere_core::rt::STATS),
        }
    }
    drop(engine);
    balanced();
}

#[test]
fn a_whole_value_is_walked_in_one_call() {
    use tsundere_vm::{Visit, WalkError};
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval(
            "globalThis.v = { n: 1.5, s: 'café', a: [true, null, , 2], b: new Uint8Array([1, 2]), f() {}, u: undefined, sym: Symbol('x'), o: { k: 'v' }, big: -(2n ** 64n) };\
             globalThis.bad = { get boom() { throw new Error('getter'); } };\
             globalThis.loop = {}; loop.self = loop;",
            "walk.js",
        )
        .unwrap();
        let g = ctx.global();
        let mut events = Vec::new();
        g.get(&ctx, "v")
            .unwrap()
            .walk(&ctx, |x| -> Result<(), ()> {
                events.push(match x {
                    Visit::Undefined => "u".to_string(),
                    Visit::Null => "null".to_string(),
                    Visit::Bool(b) => b.to_string(),
                    Visit::Number(n) => n.to_string(),
                    Visit::String(s) => format!("'{s}'"),
                    Visit::Symbol => "sym".to_string(),
                    Visit::BigInt(t) => format!("{t}n"),
                    Visit::Function => "fn".to_string(),
                    Visit::Bytes(k, b) => format!("{k:?}{b:?}"),
                    Visit::Array(n) => format!("[{n}"),
                    Visit::Object => "{".to_string(),
                    Visit::Key(k) => format!("{k}:"),
                    Visit::End => "}".to_string(),
                });
                Ok(())
            })
            .unwrap();
        let text = events.join(" ");
        // The hole reads as undefined (the prototype has nothing there).
        assert_eq!(text, "{ n: 1.5 s: 'café' a: [4 true null u 2 } b: Some(Uint8)[1, 2] f: fn u: u sym: sym o: { k: 'v' } big: -18446744073709551616n }");
        // What a getter throws ends the walk; so does the visitor's own refusal.
        let e = g.get(&ctx, "bad").unwrap().walk(&ctx, |_| Ok::<(), ()>(())).unwrap_err();
        assert!(matches!(&e, WalkError::Thrown { exception: x, key: Some(k) } if x.message() == "getter" && k == "boom"), "{e:?}");
        let e = g.get(&ctx, "v").unwrap().walk(&ctx, |x| if x == Visit::Symbol { Err("no symbols") } else { Ok(()) }).unwrap_err();
        assert!(matches!(e, WalkError::Stopped("no symbols")));
        // A value that contains itself: the native stack's budget throws.
        let e = g.get(&ctx, "loop").unwrap().walk(&ctx, |_| Ok::<(), ()>(())).unwrap_err();
        assert!(matches!(&e, WalkError::Thrown { exception: x, key: None } if x.to_string().starts_with("RangeError")), "{e:?}");
        // The visitor may not enter the engine.
        let o = ctx.object();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| o.walk(&ctx, |_| -> Result<(), ()> {
            ctx.global();
            Ok(())
        })));
        assert!(r.is_err());
        assert!(ctx.global().is_object(), "the engine runs on after the panic");
    }
    drop(engine);
    balanced();
}

/// A member's key is visited before its value is read: when a getter throws, the visitor has seen
/// whose value it was, and the error names it.
#[test]
fn a_walk_tells_the_key_before_a_getter_throws() {
    use tsundere_vm::{Visit, WalkError};
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval("globalThis.v = { one: 1, get two() { throw new Error('boom'); }, three: 3 };", "walk-key.js").unwrap();
        let v = ctx.global().get(&ctx, "v").unwrap();
        let mut seen = Vec::new();
        let e = v
            .walk(&ctx, |x| -> Result<(), ()> {
                seen.push(match x {
                    Visit::Object => "{".to_string(),
                    Visit::Key(k) => format!("{k}:"),
                    Visit::Number(n) => n.to_string(),
                    other => format!("{other:?}"),
                });
                Ok(())
            })
            .unwrap_err();
        assert_eq!(seen, ["{", "one:", "1", "two:"]);
        assert!(matches!(&e, WalkError::Thrown { exception, key: Some(k) } if exception.message() == "boom" && k == "two"), "{e:?}");
    }
    drop(engine);
    balanced();
}

// --- builds (`Context::build`)

/// `globalThis.v = v`, then whether `expr` (of `v`) is true in `ctx`.
fn holds<'e>(ctx: &tsundere_vm::Context<'e>, v: &Value<'e>, expr: &str) -> bool {
    let g = ctx.global();
    g.set(ctx, "v", v).unwrap();
    ctx.eval(&format!("globalThis.ok = ({expr});"), "holds.js").unwrap();
    g.get(ctx, "ok").unwrap().as_bool() == Some(true)
}

/// The cells alive now, in a `stats` build.
fn live(engine: &Engine) -> Option<u64> {
    engine.cell_counts().map(|(allocated, freed)| allocated - freed)
}

#[test]
fn a_whole_value_is_built_in_one_entry() {
    use tsundere_vm::BuildFailed;
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let f = ctx.function_untyped("f", 0, |_, _, _| Ok(Value::from(5)));
        let raw = ctx.persist(&f).into_raw(&ctx);
        let (n, s, list) = (ctx.name("n"), ctx.name("s"), ctx.name("list"));
        let v = ctx
            .build(|b| -> Result<(), BuildFailed> {
                b.object()?;
                b.key(n)?;
                b.number(1.5)?;
                b.key_str("int")?;
                b.int(-7)?;
                b.key_str("negZero")?;
                b.number(-0.0)?;
                b.key_str("nan")?;
                b.number(f64::NAN)?;
                b.key(s)?;
                b.string("café ⟶ 😀")?;
                b.key_str("empty")?;
                b.string("")?;
                b.key_str("t")?;
                b.bool(true)?;
                b.key_str("f")?;
                b.bool(false)?;
                b.key_str("nul")?;
                b.null()?;
                b.key_str("undef")?;
                b.undefined()?;
                b.key(list)?;
                b.array(3)?;
                b.int(1)?;
                b.array(0)?;
                b.end()?;
                b.object()?;
                b.end()?;
                b.end()?;
                b.key_str("fn")?;
                b.value(&f)?;
                // A persistent value taken back during the build: no entry.
                b.key_str("kept")?;
                let kept = Persistent::from_raw(&ctx, raw).unwrap();
                kept.with(&ctx, |k| b.value(k))?;
                b.key_str("err")?;
                b.error(ErrorKind::Range, "too far")?;
                b.key_str("json")?;
                b.json(r#"{"a": [1, "two", null], "b": {"c": true}}"#)?;
                b.key_str("buf")?;
                b.bytes(None, &[1, 2, 3])?;
                b.key_str("u16")?;
                b.bytes(Some(TypedArrayKind::Uint16), &[1, 0, 2, 1])?;
                assert!(!b.is_done());
                b.end()?;
                assert!(b.is_done());
                Ok(())
            })
            .unwrap();
        assert!(holds(&ctx, &v, "Object.keys(v).join() === 'n,int,negZero,nan,s,empty,t,f,nul,undef,list,fn,kept,err,json,buf,u16'"));
        assert!(holds(&ctx, &v, "v.n === 1.5 && v.int === -7 && Object.is(v.negZero, -0) && Number.isNaN(v.nan)"));
        assert!(holds(&ctx, &v, "v.s === 'café ⟶ 😀' && v.empty === '' && v.t === true && v.f === false && v.nul === null && v.undef === undefined && 'undef' in v"));
        assert!(holds(&ctx, &v, "Array.isArray(v.list) && v.list.length === 3 && v.list[0] === 1 && Array.isArray(v.list[1]) && v.list[1].length === 0"));
        assert!(holds(&ctx, &v, "Object.keys(v.list[2]).length === 0 && Object.getPrototypeOf(v.list[2]) === Object.prototype"));
        assert!(holds(&ctx, &v, "v.fn() === 5 && v.kept === v.fn"));
        assert!(holds(&ctx, &v, "v.err instanceof RangeError && v.err.message === 'too far'"));
        assert!(holds(&ctx, &v, r#"JSON.stringify(v.json) === '{"a":[1,"two",null],"b":{"c":true}}'"#));
        assert!(holds(&ctx, &v, "v.buf instanceof ArrayBuffer && v.buf.byteLength === 3 && new Uint8Array(v.buf)[2] === 3"));
        assert!(holds(&ctx, &v, "v.u16 instanceof Uint16Array && v.u16.length === 2 && v.u16[0] === 1 && v.u16[1] === 258"));
        // Members are ordinary data properties, which JS changes as any.
        assert!(holds(&ctx, &v, "(d => d.writable && d.enumerable && d.configurable && d.value === 1.5)(Object.getOwnPropertyDescriptor(v, 'n'))"));
        assert!(holds(&ctx, &v, "(v.extra = 1, delete v.n, v.int = 8, Object.keys(v)[0] === 'int' && v.int === 8 && v.extra === 1)"));
        // A value that is no container is one event.
        let alone = ctx.build(|b| b.string("alone")).unwrap();
        assert_eq!(alone.with_str(str::to_owned).as_deref(), Some("alone"));
        let e = ctx.build(|b| b.error(ErrorKind::Type, "no")).unwrap();
        assert!(e.is_error() && e.to_string(&ctx).unwrap() == "TypeError: no");
    }
    drop(engine);
    balanced();
}

/// An object `{ x: i, y: -i }` of these names.
fn point(b: &mut tsundere_vm::Builder<'_, '_>, x: tsundere_vm::Name, y: tsundere_vm::Name, i: i32) -> Result<(), tsundere_vm::BuildFailed> {
    b.object()?;
    b.key(x)?;
    b.int(i)?;
    b.key(y)?;
    b.int(-i)?;
    b.end()
}

#[test]
fn objects_of_the_same_names_share_their_shape() {
    use tsundere_vm::shared::shape_of;
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let (x, y) = (ctx.name("x"), ctx.name("y"));
        let list = ctx
            .build(|b| {
                b.array(100)?;
                for i in 0..100 {
                    point(b, x, y, i)?;
                }
                b.end()
            })
            .unwrap();
        let shapes: Vec<_> = list.elements(&ctx).unwrap().iter().map(shape_of).collect();
        let first = shapes[0];
        assert!(first.is_some() && shapes.iter().all(|s| *s == first), "{shapes:?}");
        // In a later build, through names given as text, and as `object_of` makes them.
        assert_eq!(shape_of(&ctx.build(|b| point(b, x, y, 9)).unwrap()), first);
        let by_text = ctx.build(|b| {
            b.object()?;
            b.key_str("x")?;
            b.int(1)?;
            b.key_str("y")?;
            b.int(2)?;
            b.end()
        });
        assert_eq!(shape_of(&by_text.unwrap()), first);
        assert_eq!(shape_of(&ctx.object_of([(x, Value::from(1)), (y, Value::from(2))]).unwrap()), first);
        // Another order, or a prefix: another shape.
        assert_ne!(shape_of(&ctx.build(|b| point(b, y, x, 1)).unwrap()), first);
        let only_x = ctx.build(|b| {
            b.object()?;
            b.key(x)?;
            b.int(1)?;
            b.end()
        });
        assert_ne!(shape_of(&only_x.unwrap()), first);
        // More lists of names than the engine keeps: it starts over, and finds the shape again.
        let many: Vec<_> = (0..1500).map(|i| ctx.name(&format!("k{i}"))).collect();
        for k in &many {
            ctx.build(|b| {
                b.object()?;
                b.key(*k)?;
                b.null()?;
                b.end()
            })
            .unwrap();
        }
        assert_eq!(shape_of(&ctx.build(|b| point(b, x, y, 3)).unwrap()), first);
        // JS reads them as any objects of one shape (one inline cache for the whole list).
        assert!(holds(&ctx, &list, "v.reduce((s, p) => s + p.x - p.y, 0) === 9900"));
        // Another context: its own prototypes, its own shapes.
        let other = engine.context();
        let there = other.build(|b| point(b, x, y, 1)).unwrap();
        assert_ne!(shape_of(&there), first);
        assert!(holds(&other, &there, "Object.getPrototypeOf(v) === Object.prototype && v.x === 1"));
        assert!(holds(&ctx, &there, "Object.getPrototypeOf(v) !== Object.prototype"));
        assert_eq!(shape_of(&other.build(|b| point(b, x, y, 2)).unwrap()), shape_of(&there));
    }
    drop(engine);
    balanced();
}

#[test]
fn a_build_makes_what_a_literal_makes() {
    use tsundere_vm::BuildFailed;
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval(
            "globalThis.ran = [];\
             Object.defineProperty(Object.prototype, 'x', { set(v) { ran.push(v); }, get() { return 'proto'; }, configurable: true });\
             Object.defineProperty(Object.prototype, 'ro', { value: 'proto', writable: false, configurable: true });",
            "proto.js",
        )
        .unwrap();
        let (x, proto) = (ctx.name("x"), ctx.name("__proto__"));
        let v = ctx
            .build(|b| -> Result<(), BuildFailed> {
                b.object()?;
                b.key(x)?;
                b.int(1)?;
                b.key_str("ro")?;
                b.int(2)?;
                b.key(proto)?;
                b.int(3)?;
                b.key(x)?;
                b.int(4)?;
                b.key_str("y")?;
                b.int(5)?;
                b.end()
            })
            .unwrap();
        // Defined, not set: no setter ran, a read-only property up the chain does not stop it,
        // `__proto__` is a member; a name given twice keeps its first place and its last value.
        assert!(holds(&ctx, &v, "ran.length === 0 && v.x === 4 && v.ro === 2 && Object.getPrototypeOf(v) === Object.prototype"));
        assert!(holds(&ctx, &v, "Object.getOwnPropertyDescriptor(v, '__proto__').value === 3 && v.__proto__ === 3"));
        assert!(holds(&ctx, &v, r#"JSON.stringify(v) === '{"x":4,"ro":2,"__proto__":3,"y":5}'"#));
        // `__proto__` by its text, alone, and twice.
        let p = ctx.build(|b| {
            b.object()?;
            b.key_str("__proto__")?;
            b.null()?;
            b.key_str("__proto__")?;
            b.array(0)?;
            b.end()?;
            b.end()
        });
        assert!(holds(&ctx, &p.unwrap(), "Object.getPrototypeOf(v) === Object.prototype && Array.isArray(v.__proto__) && Object.keys(v).length === 1"));
        // An object of more members than a literal has: defined one by one, the same rules.
        let names: Vec<_> = (0..70).map(|i| ctx.name(&format!("k{i}"))).collect();
        let big = ctx.build(|b| {
            b.object()?;
            for (i, k) in names.iter().enumerate() {
                b.key(*k)?;
                b.int(i as i32)?;
            }
            b.key(names[3])?;
            b.string("again")?;
            b.key(x)?;
            b.int(-1)?;
            b.end()
        });
        assert!(holds(&ctx, &big.unwrap(), "Object.keys(v).length === 71 && Object.keys(v)[3] === 'k3' && v.k3 === 'again' && v.k69 === 69 && v.x === -1 && ran.length === 0"));
        // An array has its elements and no holes; an array of arrays of numbers stays ordinary.
        let a = ctx.build(|b| {
            b.array(1)?;
            for i in 0..5 {
                b.number(i as f64 / 2.0)?;
            }
            b.end()
        });
        assert!(holds(&ctx, &a.unwrap(), "v.length === 5 && v.every((x, i) => x === i / 2 && i in v) && (v.push(9), v[5] === 9)"));
    }
    drop(engine);
    balanced();
}

/// The events of one value, for the builds that stop at each of them.
#[derive(Clone, Copy, Debug)]
enum Event {
    Object,
    Array,
    End,
    Key(&'static str),
    Number(f64),
    Text(&'static str),
    Json(&'static str),
    Bytes,
    Error,
    Function,
}

fn give<'e>(b: &mut tsundere_vm::Builder<'_, 'e>, e: Event, f: &Value<'e>) -> Result<(), tsundere_vm::BuildFailed> {
    match e {
        Event::Object => b.object(),
        Event::Array => b.array(4),
        Event::End => b.end(),
        Event::Key(k) => b.key_str(k),
        Event::Number(x) => b.number(x),
        Event::Text(s) => b.string(s),
        Event::Json(t) => b.json(t),
        Event::Bytes => b.bytes(Some(TypedArrayKind::Float32), &[0; 16]),
        Event::Error => b.error(ErrorKind::Error, "made"),
        Event::Function => b.value(f),
    }
}

#[test]
fn a_build_abandoned_anywhere_releases_what_it_made() {
    use tsundere_vm::{BuildError, BuildFailed};
    use Event::*;
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let f = ctx.function_untyped("f", 0, |_, _, _| Ok(Value::undefined()));
        let events = [
            Object,
            Key("a"),
            Array,
            Text("a string long enough to be on the heap"),
            Object,
            Key("b"),
            Json(r#"[1, {"deep": ["x"]}]"#),
            Key("c"),
            Function,
            End,
            Bytes,
            Error,
            Number(2.5),
            End,
            Key("d"),
            Object,
            Key("e"),
            Text("é"),
            End,
            End,
        ];
        let whole = |k: usize, bad: Option<Event>| {
            ctx.build(|b| -> Result<(), &'static str> {
                for (i, e) in events.iter().enumerate() {
                    if i == k {
                        match bad {
                            None => return Err("stopped"),
                            Some(e) => give(b, e, &f).map_err(|_: BuildFailed| "refused")?,
                        }
                    }
                    give(b, *e, &f).map_err(|_| "refused")?;
                }
                Ok(())
            })
        };
        // Once whole, so that what a build makes for good (names) is made.
        let v = whole(usize::MAX, None).unwrap();
        assert!(holds(&ctx, &v, r#"JSON.stringify(v) === '{"a":["a string long enough to be on the heap",{"b":[1,{"deep":["x"]}]},{"0":0,"1":0,"2":0,"3":0},{},2.5],"d":{"e":"é"}}' && typeof v.a[1].c === 'function'"#));
        drop(v);
        ctx.global().set(&ctx, "v", Value::undefined()).unwrap();
        let before = live(&engine);
        for k in 0..=events.len() {
            // The driver's own error at each place.
            let r = whole(k, None);
            match k == events.len() {
                false => assert!(matches!(r, Err(BuildError::Stopped("stopped"))), "{k}: {r:?}"),
                true => assert!(r.is_ok()),
            }
            drop(r);
            assert_eq!(live(&engine), before, "cells left by a build stopped at event {k}");
            // An event of the builder's that fails there: JSON that is none, a misplaced end.
            for bad in [Json("{nope"), End, Key("z")] {
                let r = whole(k, Some(bad));
                assert!(r.is_err() || (k == events.len()), "{k} {bad:?}: {r:?}");
                drop(r);
                assert_eq!(live(&engine), before, "cells left by a build failed at event {k} ({bad:?})");
            }
        }
        // A failed event fails every later one; the build reports the first, not the driver's.
        let r = ctx.build(|b| -> Result<(), &'static str> {
            b.object().unwrap();
            assert_eq!(b.end(), Ok(()));
            assert!(b.end().is_err());
            assert!(b.null().is_err() && b.object().is_err() && b.key_str("a").is_err() && b.end().is_err());
            Err("the driver's own")
        });
        assert!(matches!(r, Err(BuildError::Misplaced(_))), "{r:?}");
        assert_eq!(live(&engine), before);
    }
    drop(engine);
    balanced();
}

#[test]
fn events_out_of_place_and_depth_end_a_build() {
    use tsundere_vm::{BuildError, BuildFailed, Builder};
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        type Driver = fn(&mut Builder<'_, '_>) -> Result<(), BuildFailed>;
        let cases: [(Driver, &str); 9] = [
            (|b| b.key_str("a"), "a name outside an object"),
            (|b| b.array(1).and_then(|_| b.key_str("a")), "a name outside an object"),
            (|b| b.object().and_then(|_| b.int(1)), "a value where an object's next name or its end is due"),
            (|b| b.object().and_then(|_| b.key_str("a")).and_then(|_| b.key_str("b")), "a name where the value of the name before is due"),
            (|b| b.object().and_then(|_| b.key_str("a")).and_then(|_| b.end()), "an object's end where the value of its last name is due"),
            (|b| b.end(), "an end with no array or object begun"),
            (|b| b.int(1).and_then(|_| b.int(2)), "a value after the whole one"),
            (|b| b.array(2).and_then(|_| b.int(1)), "the events ended inside an array or an object"),
            (|_| Ok(()), "no value was built"),
        ];
        for (driver, what) in cases {
            let r = ctx.build(driver);
            assert!(matches!(r, Err(BuildError::Misplaced(w)) if w == what), "{what}: {r:?}");
        }
        // The driver's own error, when no event failed.
        let r = ctx.build(|b| -> Result<(), String> {
            b.array(0).map_err(|e| e.to_string())?;
            Err("mine".into())
        });
        assert!(matches!(r, Err(BuildError::Stopped(ref e)) if e == "mine"), "{r:?}");
        // Depth: the default limit, a driver's own, and far past the native stack with none.
        let deep = |levels: usize, limit: Option<usize>| {
            ctx.build(|b| -> Result<(), BuildFailed> {
                if let Some(l) = limit {
                    b.limit_depth(l);
                }
                for _ in 0..levels {
                    b.array(1)?;
                }
                b.int(0)?;
                for _ in 0..levels {
                    b.end()?;
                }
                Ok(())
            })
        };
        let v = deep(Builder::DEPTH, None).unwrap();
        assert!(matches!(deep(Builder::DEPTH + 1, None), Err(BuildError::TooDeep)));
        // What the default limit lets through, a walk and `JSON.stringify` read back within the
        // default stack budget.
        let mut leaves = 0;
        v.walk(&ctx, |x| -> Result<(), ()> {
            leaves += matches!(x, tsundere_vm::Visit::Number(_)) as u32;
            Ok(())
        })
        .unwrap();
        assert_eq!(leaves, 1);
        assert_eq!(v.to_json(&ctx).unwrap().map(|t| t.len()), Some(2 * Builder::DEPTH + 1));
        drop(v);
        assert!(deep(3, Some(3)).is_ok() && matches!(deep(4, Some(3)), Err(BuildError::TooDeep)));
        let v = deep(200_000, Some(usize::MAX)).unwrap();
        let e = v.walk(&ctx, |_| Ok::<(), ()>(())).unwrap_err();
        assert!(matches!(&e, tsundere_vm::WalkError::Thrown { exception: x, .. } if x.to_string().starts_with("RangeError")), "{e:?}");
        drop(v);
    }
    drop(engine);
    balanced();
}

#[test]
fn values_json_and_bytes_in_a_build() {
    use tsundere_vm::{BuildError, BuildFailed};
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // One value in several places: one more owner each, the same object.
        let one = ctx.object();
        let f = ctx.function_untyped("f", 0, |_, _, _| Ok(Value::from(1)));
        let v = ctx
            .build(|b| -> Result<(), BuildFailed> {
                b.array(4)?;
                b.value(&one)?;
                b.object()?;
                b.key_str("again")?;
                b.value(&one)?;
                b.key_str("f")?;
                b.value(&f)?;
                b.end()?;
                b.value(&one)?;
                b.value(&f)?;
                b.end()
            })
            .unwrap();
        assert!(holds(&ctx, &v, "v[0] === v[1].again && v[0] === v[2] && v[3] === v[1].f && v[3]() === 1"));
        assert!(v.get(&ctx, 0).unwrap().strict_equals(&one));
        // JSON text: the engine's own parser, whatever the global `JSON` is now.
        ctx.eval("globalThis.JSON = { parse() { return 'fake'; } };", "j.js").unwrap();
        let v = ctx.build(|b| {
            b.object()?;
            b.key_str("cfg")?;
            b.json(r#" {"a": [1, 2.5, "x", null, true], "b": {"c": {}}} "#)?;
            b.key_str("n")?;
            b.json("7")?;
            b.end()
        });
        assert!(holds(&ctx, &v.unwrap(), "v.cfg.a[1] === 2.5 && v.cfg.b.c.constructor === Object && v.n === 7 && Object.keys(v).join() === 'cfg,n'"));
        let r = ctx.build(|b| {
            b.array(2)?;
            b.json("[1, 2")?;
            b.end()
        });
        assert!(matches!(&r, Err(BuildError::Thrown(e)) if e.to_string().starts_with("SyntaxError")), "{r:?}");
        // Bytes: every kind of typed array, and an ArrayBuffer.
        for kind in [
            TypedArrayKind::Int8,
            TypedArrayKind::Uint8,
            TypedArrayKind::Uint8Clamped,
            TypedArrayKind::Int16,
            TypedArrayKind::Uint16,
            TypedArrayKind::Int32,
            TypedArrayKind::Uint32,
            TypedArrayKind::Float32,
            TypedArrayKind::Float64,
        ] {
            let bytes: Vec<u8> = (0..kind.size() * 3).map(|i| (i * 37 + 1) as u8).collect();
            let v = ctx.build(|b| b.bytes(Some(kind), &bytes)).unwrap();
            assert_eq!(v.typed_array_kind(), Some(kind));
            assert_eq!(v.with_bytes(<[u8]>::to_vec), Some(bytes.clone()));
            assert_eq!(v.get(&ctx, "length").unwrap().as_number(), Some(3.0));
            // Its own copy.
            v.with_bytes_mut(|b| b[0] = 0);
            assert_eq!(bytes[0], 1);
            if kind.size() > 1 {
                let r = ctx.build(|b| b.bytes(Some(kind), &bytes[..kind.size() + 1]));
                assert!(matches!(&r, Err(BuildError::Thrown(e)) if e.to_string().starts_with("RangeError")), "{kind:?}: {r:?}");
            }
        }
        let buf = ctx.build(|b| b.bytes(None, &[5; 64])).unwrap();
        assert!(holds(&ctx, &buf, "v instanceof ArrayBuffer && v.byteLength === 64 && new Uint8Array(v)[63] === 5"));
        let empty = ctx.build(|b| b.bytes(Some(TypedArrayKind::Float64), &[])).unwrap();
        assert!(holds(&ctx, &empty, "v instanceof Float64Array && v.length === 0"));
    }
    drop(engine);
    balanced();
}

#[test]
fn a_build_runs_where_the_host_may_enter_and_its_driver_may_not() {
    use tsundere_vm::{BuildFailed, Context};
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // In a native function, called from JS: the result goes back to JS.
        let item = ctx.name("item");
        let make = ctx.function_untyped("make", 1, move |ctx, _, args| {
            let n = args.first().and_then(Value::as_number).unwrap_or(0.0) as i32;
            ctx.build(|b| -> Result<(), BuildFailed> {
                b.array(n as u32)?;
                for i in 0..n {
                    b.object()?;
                    b.key(item)?;
                    b.int(i)?;
                    b.end()?;
                }
                b.end()
            })
            .map_err(|e| ctx.error(ErrorKind::Error, &format!("{e:?}")))
        });
        ctx.global().set(&ctx, "make", make).unwrap();
        ctx.eval("globalThis.got = make(3).map(o => o.item).join() + ' ' + make(0).length;", "make.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "got").unwrap().to_string(&ctx).unwrap(), "0,1,2 0");
        // The driver may not enter the engine: that panics, and the engine runs on.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.build(|b| {
                ctx.global();
                b.null()
            })
        }));
        assert!(r.is_err());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.build(|_| ctx.build(|b| b.null()).map(drop).map_err(drop))));
        assert!(r.is_err());
        assert!(ctx.build(|b| b.int(1)).unwrap().as_number() == Some(1.0) && ctx.global().is_object());
        // What needs no entry it may: bytes lent, a build while they are, a string's text.
        let src = ctx.typed_array(TypedArrayKind::Uint8, &[9, 8, 7]).unwrap();
        let label = ctx.string("label").unwrap();
        let v = src
            .with_bytes(|bytes| {
                ctx.build(|b| {
                    b.array(2)?;
                    b.bytes(Some(TypedArrayKind::Uint8), bytes)?;
                    label.with_str(|s| b.string(&format!("{s}!"))).unwrap()?;
                    b.end()
                })
            })
            .unwrap()
            .unwrap();
        assert!(holds(&ctx, &v, "v[0].join() === '9,8,7' && v[1] === 'label!'"));
        // A context the driver drops is freed when the build returns.
        let other: Context<'_> = engine.context();
        other.eval("globalThis.big = new Array(1000).fill(0).map((_, i) => ({ i }));", "other.js").unwrap();
        let v = ctx.build(move |b| {
            drop(other);
            b.int(2)
        });
        assert_eq!(v.unwrap().as_number(), Some(2.0));
    }
    drop(engine);
    balanced();
}

#[test]
fn the_packed_example_decodes_what_a_walk_encodes() {
    use tsundere_vm::BuildError;
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval(
            r#"
            globalThis.rng = (seed) => () => {
                seed = seed + 0x6D2B79F5 | 0;
                let t = Math.imul(seed ^ seed >>> 15, 1 | seed);
                t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t;
                return ((t ^ t >>> 14) >>> 0) / 4294967296;
            };
            const KEYS = ['id', 'x', 'y', 'name', 'on', '__proto__', '0', '12', 'é', 'k😀', 'constructor', ''];
            const TEXTS = ['', 'a', 'café', '😀 x', 'a\u0000b', 'node-label-0123456789', 'é'.repeat(40)];
            const NUMBERS = [0, -0, 1, -1, 2147483647, -2147483648, 2147483648, 0.5, NaN, Infinity, -Infinity, 1e300, 5e-324];
            const pick = (r, list) => list[Math.floor(r() * list.length)];
            function leaf(r) {
                const p = r();
                if (p < 0.1) return null;
                if (p < 0.2) return r() < 0.5;
                if (p < 0.35) return Math.floor(r() * 4e9) - 2e9 | 0;
                if (p < 0.5) return pick(r, NUMBERS);
                if (p < 0.6) return (r() - 0.5) * 1e6;
                if (p < 0.9) return pick(r, TEXTS);
                return Uint8Array.from({ length: Math.floor(r() * 20) }, () => Math.floor(r() * 256));
            }
            globalThis.gen = (r, depth) => {
                const p = r();
                if (depth > 5 || p < 0.4) return leaf(r);
                if (p < 0.6) return Array.from({ length: Math.floor(r() * 6) }, () => gen(r, depth + 1));
                if (p < 0.7) {
                    // A list of one shape.
                    return Array.from({ length: Math.floor(r() * 30) }, (_, i) => ({ id: i, name: pick(r, TEXTS), on: r() < 0.5 }));
                }
                const o = {};
                for (let i = Math.floor(r() * 7); i > 0; i--) {
                    const k = r() < 0.8 ? pick(r, KEYS) : 'r' + Math.floor(r() * 1000);
                    Object.defineProperty(o, k, { value: gen(r, depth + 1), enumerable: true, writable: true, configurable: true });
                }
                return o;
            };
            globalThis.same = (a, b) => {
                if (typeof a === 'number') return typeof b === 'number' && Object.is(a, b);
                if (a === null || typeof a !== 'object') return a === b;
                if (a instanceof Uint8Array) return b instanceof Uint8Array && a.length === b.length && a.every((x, i) => x === b[i]);
                if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((x, i) => same(x, b[i]));
                if (Array.isArray(b) || Object.getPrototypeOf(b) !== Object.prototype) return false;
                const ka = Object.keys(a), kb = Object.keys(b);
                return ka.length === kb.length && ka.every((k, i) => k === kb[i] && same(a[k], b[k]));
            };
            "#,
            "gen.js",
        )
        .unwrap();
        let g = ctx.global();
        let (generate, rng, same) = (g.get(&ctx, "gen").unwrap(), g.get(&ctx, "rng").unwrap(), g.get(&ctx, "same").unwrap());
        let mut names = Vec::new();
        let mut longest = Vec::new();
        for seed in 0..400 {
            let r = rng.call(&ctx, &Value::undefined(), &[seed.into()]).unwrap();
            let original = generate.call(&ctx, &Value::undefined(), &[r, 0.into()]).unwrap();
            let mut bytes = Vec::new();
            codec::encode(&ctx, &original, &mut bytes).unwrap();
            let built = codec::decode(&ctx, &bytes, &mut names).unwrap_or_else(|e| panic!("seed {seed}: {e:?}"));
            assert_eq!(same.call(&ctx, &Value::undefined(), &[original.clone(), built.clone()]).unwrap().as_bool(), Some(true), "seed {seed}");
            let mut again = Vec::new();
            codec::encode(&ctx, &built, &mut again).unwrap();
            assert_eq!(again, bytes, "seed {seed}");
            let made = codec::decode_by_containers(&ctx, &bytes, &mut names).unwrap();
            assert_eq!(same.call(&ctx, &Value::undefined(), &[original, made]).unwrap().as_bool(), Some(true), "seed {seed}");
            if bytes.len() > longest.len() {
                longest = bytes;
            }
        }
        assert!(longest.len() > 200, "{}", longest.len());
        // Bytes that are no value: every cut of one, a tag that does not exist, a key never
        // defined, nesting past the format's limit. An error each, never a panic, nothing left.
        let before = live(&engine);
        for cut in 0..longest.len() {
            let r = codec::decode(&ctx, &longest[..cut], &mut names);
            assert!(matches!(r, Err(BuildError::Stopped(_))), "cut at {cut}: {r:?}");
        }
        let mut trailing = longest.clone();
        trailing.push(codec::NULL);
        assert!(matches!(codec::decode(&ctx, &trailing, &mut names), Err(BuildError::Stopped(codec::Bad::Trailing))));
        assert!(matches!(codec::decode(&ctx, &[9], &mut names), Err(BuildError::Stopped(codec::Bad::Tag(9)))));
        let undefined_key = [codec::OBJECT, 1, 0, 0, 0, 3, 0, 0, 0, codec::NULL];
        assert!(matches!(codec::decode(&ctx, &undefined_key, &mut names), Err(BuildError::Stopped(codec::Bad::Key(3)))));
        let mut deep = Vec::new();
        for _ in 0..=codec::DEPTH {
            deep.extend_from_slice(&[codec::ARRAY, 1, 0, 0, 0]);
        }
        deep.push(codec::NULL);
        assert!(matches!(codec::decode(&ctx, &deep, &mut names), Err(BuildError::TooDeep)));
        assert!(codec::decode(&ctx, &deep[5..], &mut names).is_ok());
        assert_eq!(live(&engine), before);
    }
    drop(engine);
    balanced();
}
