//! The embedding API: an engine, its contexts, values, native functions, host classes, bytes,
//! jobs, and what fails and how. Each test holds the one engine a process may have; with the
//! core's `stats` feature (`--features tsundere-core/stats`) each also checks that dropping the
//! engine left no cell live.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Mutex;
use tsundere_vm::{Engine, Error, ErrorKind, Exception, Persistent, Program, Type, TypedArrayKind, Value};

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
        let f = ctx.function("f", 0, |_, _, _| Ok(Value::undefined()));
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
        let args_of = ctx.function("argsOf", 0, |ctx, this, args| {
            let a = ctx.array();
            a.set(ctx, 0, this)?;
            a.set(ctx, 1, args.len() as i32)?;
            Ok(a)
        });
        g.set(&ctx, "argsOf", &args_of).unwrap();
        assert_eq!(args_of.get(&ctx, "name").unwrap().to_string(&ctx).unwrap(), "argsOf");
        // Throwing: a value of its own, a new error, an exception of a call let through.
        let thrower = ctx.function("thrower", 1, |ctx, _, args| match args.first().and_then(Value::as_number) {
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
        let down = ctx.function("down", 1, move |ctx, _, args| {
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
        let made_in = a.function("madeIn", 0, |ctx, _, _| {
            let arr = ctx.array();
            Ok(Value::from(arr.get(ctx, "sum")?.is_function()))
        });
        b.global().set(&b, "madeIn", made_in).unwrap();
        b.eval("globalThis.inA = madeIn();", "b.js").unwrap();
        assert_eq!(b.global().get(&b, "inA").unwrap().as_bool(), Some(true));
        // Which context a native function was made in, as the host knows its handles.
        let (id_a, id_b) = (a.id(), b.id());
        assert_ne!(id_a, id_b);
        let which = a.function("which", 0, move |ctx, _, _| Ok(Value::from(ctx.id() == id_a)));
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
        class.method(&ctx, "hit", 0, |_, r, _| {
            r.hits.set(r.hits.get() + 1);
            Ok(Value::from(r.hits.get() as i32))
        });
        class.getter(&ctx, "id", |_, r| Ok(Value::from(r.id as i32)));
        class.setter(&ctx, "hits", |ctx, r, v| {
            r.hits.set(v.to_number(ctx)? as u32);
            Ok(())
        });
        class.getter(&ctx, "hits", |_, r| Ok(Value::from(r.hits.get() as i32)));
        let make = {
            let drops = drops.clone();
            ctx.function("res", 1, move |ctx, _, args| {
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
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ab.with_bytes(|_| words.with_bytes_mut(|_| ())))).is_err());
        // The views are gone after the panics: JS runs again.
        assert_eq!(ab.get(&ctx, "byteLength").unwrap().as_number(), Some(4.0));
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
        let boom = ctx.function("boom", 0, |_, _, _| panic!("boom went the host"));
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
            let keep = ctx.function("keep", 1, move |ctx, _, args| {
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
        let platform = ctx.function("platform", 0, |ctx, _, _| Ok(ctx.string("test")?));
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
