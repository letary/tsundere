//! Calls across contexts: a function reads the globals of the context it was made in, whoever
//! calls it and whichever context is current (a host's late callback of a project it swapped
//! out, a function one program hands another). Each test holds the one engine a process may
//! have; with the core's `stats` feature each also checks that dropping the engine left no cell
//! live.

use std::sync::Mutex;
use tsundere_vm::{Context, Engine, Value};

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

/// The global `name` of `ctx` as text.
fn text<'e>(ctx: &Context<'e>, name: &str) -> String {
    ctx.global().get(ctx, name).unwrap().to_string(ctx).unwrap()
}

/// The runtime's test (lecodes-next runtime/rust/tests/worlds.rs), as it is there.
#[test]
fn a_late_callback_reads_the_globals_of_its_own_world() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval("globalThis.world = 'old'; globalThis.late = () => world; globalThis.lateThis = () => globalThis.world;", "old.js").unwrap();
        new.eval("globalThis.world = 'new';", "new.js").unwrap();
        for name in ["late", "lateThis"] {
            let f = old.global().get(&old, name).unwrap();
            assert_eq!(f.call(&old, &Value::undefined(), &[]).unwrap().to_string(&old).unwrap(), "old");
            assert_eq!(f.call(&new, &Value::undefined(), &[]).unwrap().to_string(&new).unwrap(), "old", "{name}, called in the other world's context");
        }
    }
    drop(engine);
    balanced();
}

/// Every kind of function of one context, called from the host in another and from the other's
/// JS: each reads its own globals (`world`, and `typeof` of a name only the caller's has).
#[test]
fn every_kind_of_function_reads_its_own_globals() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval(
            "globalThis.world = 'old';
             const read = () => world + ' ' + typeof onlyNew;
             globalThis.arrow = () => read();
             globalThis.plain = function () { return read(); };
             globalThis.obj = { method() { return read(); }, get getter() { return read(); } };
             function outer() { const inner = () => read(); return inner; }
             globalThis.inner = outer();
             globalThis.bound = function (x) { return read() + x; }.bind(null, '');
             globalThis.Made = class { constructor() { this.seen = read(); } };
             globalThis.gen = (function* () { yield read(); yield read(); })();
             globalThis.later = async () => { await null; return read(); };
             globalThis.cb = (x) => x + read();
             globalThis.handler = (v) => { globalThis.reacted = v + read(); };",
            "old.js",
        )
        .unwrap();
        new.eval("globalThis.world = 'new'; globalThis.onlyNew = 1;", "new.js").unwrap();
        let og = old.global();
        let ng = new.global();
        let own = "old undefined";
        // From the host, in the new context.
        for name in ["arrow", "plain", "inner", "bound"] {
            let f = og.get(&old, name).unwrap();
            assert_eq!(f.call(&new, &Value::undefined(), &[]).unwrap().to_string(&new).unwrap(), own, "{name}");
        }
        let obj = og.get(&old, "obj").unwrap();
        let method = obj.get(&new, "method").unwrap();
        assert_eq!(method.call(&new, &obj, &[]).unwrap().to_string(&new).unwrap(), own, "a method");
        assert_eq!(obj.get(&new, "getter").unwrap().to_string(&new).unwrap(), own, "a getter the host reads");
        let made = og.get(&old, "Made").unwrap().construct(&new, &[]).unwrap();
        assert_eq!(made.get(&new, "seen").unwrap().to_string(&new).unwrap(), own, "a class constructor");
        let generator = og.get(&old, "gen").unwrap();
        let next = generator.get(&new, "next").unwrap();
        let step = next.call(&new, &generator, &[]).unwrap();
        assert_eq!(step.get(&new, "value").unwrap().to_string(&new).unwrap(), own, "a generator resumed by the host");
        // From the new context's JS: the values handed over.
        for name in ["arrow", "plain", "inner", "bound", "obj", "Made", "gen", "later", "cb", "handler"] {
            ng.set(&new, name, og.get(&old, name).unwrap()).unwrap();
        }
        new.eval(
            "globalThis.r = [arrow(), plain(), inner(), bound(), obj.method(), obj.getter, new Made().seen, gen.next().value,
                             [''].map(cb)[0], String([1].map(function () { return cb(''); }))].join('|');
             later().then((v) => { globalThis.asyncSeen = v; });
             Promise.resolve('').then(handler);",
            "new.js",
        )
        .unwrap();
        new.run_jobs().unwrap();
        assert_eq!(text(&new, "r"), vec![own; 10].join("|"));
        assert_eq!(text(&new, "asyncSeen"), own, "an async function resumed by a job");
        assert_eq!(text(&old, "reacted"), own, "a promise reaction");
        drop((og, ng, obj, method, made, generator, next, step));
    }
    drop(engine);
    balanced();
}

/// The programs of these tests: in each context `Array.prototype.mark` names the context, so what
/// `[].mark` reads says whose builtins an array was made with, which is the context that was
/// current where it was made.
const OLD: &str = "Array.prototype.mark = 'old';
     globalThis.make = () => [].mark;
     globalThis.fail = () => null.x;
     globalThis.Made = class { constructor() { this.m = [].mark; } };
     globalThis.obj = { get g() { return [].mark; }, set s(v) { globalThis.setIn = [].mark + v; }, toString() { return [].mark; } };
     globalThis.bound = (() => [].mark).bind(null);
     globalThis.gen = (function* () { yield [].mark; yield [].mark; })();
     globalThis.pass = (f) => f();";

/// What the host calls runs in the context of the function it calls: a call, a `new`, a getter or
/// a setter one of its operations runs, a conversion's `toString`, a bound function; whichever
/// context the host names. The context before it is current again after it, whether it returned
/// or threw, at the host's level and inside a native function the JS below waits for.
#[test]
fn the_host_runs_a_function_in_its_own_context() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval(OLD, "old.js").unwrap();
        new.eval("Array.prototype.mark = 'new';", "new.js").unwrap();
        let og = old.global();
        let get = |name: &str| og.get(&old, name).unwrap();
        let s = |v: Value| v.to_string(&new).unwrap();
        assert_eq!(s(get("make").call(&new, &Value::undefined(), &[]).unwrap()), "old", "a call");
        assert_eq!(s(get("bound").call(&new, &Value::undefined(), &[]).unwrap()), "old", "a bound function");
        assert_eq!(s(get("Made").construct(&new, &[]).unwrap().get(&new, "m").unwrap()), "old", "a class");
        let obj = get("obj");
        assert_eq!(s(obj.get(&new, "g").unwrap()), "old", "a getter");
        obj.set(&new, "s", 1).unwrap();
        assert_eq!(text(&old, "setIn"), "old1", "a setter");
        assert_eq!(obj.to_string(&new).unwrap(), "old", "a conversion");
        // A native function of the new context, called from its JS: the host's calls in it run the
        // old functions in their context, and the JS after them has its own again.
        let made = og.get(&old, "make").unwrap();
        let failing = og.get(&old, "fail").unwrap();
        let (keep, keep_fail) = (new.persist(&made), new.persist(&failing));
        let probe = new.function_untyped("probe", 0, move |ctx, _, _| {
            let a = keep.with(ctx, |f| f.call(ctx, &Value::undefined(), &[]))?;
            let e = keep_fail.with(ctx, |f| f.call(ctx, &Value::undefined(), &[])).unwrap_err();
            Ok(ctx.string(&format!("{} {}", a.to_string(ctx)?, e.message())).unwrap())
        });
        new.global().set(&new, "probe", probe).unwrap();
        new.eval("globalThis.r = probe() + ' | ' + [].mark;", "new.js").unwrap();
        assert_eq!(text(&new, "r"), "old Cannot read properties of null (reading 'x') | new");
        // The error a function threw is its context's: an instance of the old `TypeError`.
        let e = failing.call(&new, &Value::undefined(), &[]).unwrap_err();
        let ctor = e.value().get(&new, "constructor").unwrap();
        assert!(ctor.strict_equals(&og.get(&old, "TypeError").unwrap()));
        assert!(!ctor.strict_equals(&new.global().get(&new, "TypeError").unwrap()));
        drop((og, obj, made, failing, e, ctor));
    }
    drop(engine);
    balanced();
}

/// What remains of the difference from JS: a call from JS keeps the caller's context current, so
/// a function of another context called from JS (directly or through a builtin) makes what it
/// makes with the caller's builtins. It still reads its own globals (the tests above). A generator
/// or an async function resumes in its own context, whoever resumes it.
#[test]
fn a_call_from_js_keeps_the_callers_context() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval(OLD, "old.js").unwrap();
        new.eval("Array.prototype.mark = 'new';", "new.js").unwrap();
        for name in ["make", "bound", "gen", "pass"] {
            new.global().set(&new, name, old.global().get(&old, name).unwrap()).unwrap();
        }
        new.eval("globalThis.r = [make(), bound(), [0].map(make)[0], pass(() => [].mark), gen.next().value, [].mark].join(' ');", "new.js").unwrap();
        assert_eq!(text(&new, "r"), "new new new new old new");
    }
    drop(engine);
    balanced();
}

/// A job (a promise's reaction) runs in the context of the code that queued it, whichever context
/// runs the jobs; a job of a context the host has freed since is dropped, nothing of it runs.
#[test]
fn a_job_runs_in_the_context_that_queued_it() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval("Array.prototype.mark = 'old'; globalThis.record = (v) => { globalThis.seen = (globalThis.seen || '') + v + [].mark + ' '; };", "old.js").unwrap();
        new.eval("Array.prototype.mark = 'new';", "new.js").unwrap();
        let record = old.global().get(&old, "record").unwrap();
        new.global().set(&new, "record", &record).unwrap();
        old.eval("Promise.resolve('a').then(record);", "old.js").unwrap();
        new.eval("Promise.resolve('b').then(record);", "new.js").unwrap();
        new.run_jobs().unwrap();
        assert_eq!(text(&old, "seen"), "aold bnew ");
        // Queued by the old context, which the host then frees: dropped.
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = hits.clone();
        let hit = old.function_untyped("hit", 0, move |_, _, _| {
            count.set(count.get() + 1);
            Ok(Value::undefined())
        });
        old.global().set(&old, "hit", hit).unwrap();
        old.eval("const h = hit; Promise.resolve().then(() => h()); (async () => { await null; h(); })();", "old.js").unwrap();
        new.eval("Promise.resolve().then(record);", "new.js").unwrap();
        drop(old);
        new.run_jobs().unwrap();
        assert_eq!(hits.get(), 0, "the freed context's jobs ran");
        assert!(record.context_id().is_some());
        drop(record);
    }
    drop(engine);
    balanced();
}

/// A late call: which context a function was made in, whether the host has freed it, and the
/// refusal of a call of a function of a freed context (no JS runs), which the host tells from what
/// JS throws.
#[test]
fn a_late_call_is_told_and_not_run() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let active = engine.context();
        let old = engine.context();
        old.eval(OLD, "old.js").unwrap();
        old.eval("globalThis.calls = 0; globalThis.counted = () => { globalThis.calls += 1; }; globalThis.max = Math.max;", "old.js").unwrap();
        let og = old.global();
        let counted = og.get(&old, "counted").unwrap();
        let made = og.get(&old, "Made").unwrap();
        let fail = og.get(&old, "fail").unwrap();
        assert_eq!(counted.context_id(), Some(old.id()));
        assert_eq!(og.get(&old, "bound").unwrap().context_id(), Some(old.id()), "a bound function: its target's");
        assert_eq!(made.context_id(), Some(old.id()), "a class");
        assert_eq!(og.get(&old, "max").unwrap().context_id(), None, "a builtin");
        assert_eq!(active.function_untyped("f", 0, |_, _, _| Ok(Value::undefined())).context_id(), None, "a native function");
        assert_eq!(Value::from(1).context_id(), None);
        assert!(active.is_live(old.id()) && active.is_live(active.id()));
        // What JS throws is no refusal.
        assert!(!fail.call(&active, &Value::undefined(), &[]).unwrap_err().context_freed());
        counted.call(&active, &Value::undefined(), &[]).unwrap();
        let id = old.id();
        drop(old);
        assert!(!active.is_live(id));
        let e = counted.call(&active, &Value::undefined(), &[]).unwrap_err();
        assert!(e.context_freed());
        assert_eq!(e.message(), "the function's context has been freed: the call was not run");
        assert!(e.value().is_error());
        assert!(made.construct(&active, &[]).unwrap_err().context_freed());
        assert_eq!(og.get(&active, "calls").unwrap().as_number(), Some(1.0), "the late call ran");
        // A refusal a native function throws on is an exception of the call that ran it.
        let pass = active.function_untyped("pass", 1, |ctx, _, args| args[0].call(ctx, &Value::undefined(), &[]).map_err(|e| e.into_value()));
        let outer = pass.call(&active, &Value::undefined(), std::slice::from_ref(&counted)).unwrap_err();
        assert!(!outer.context_freed());
        assert_eq!(outer.message(), "the function's context has been freed: the call was not run");
        drop((og, counted, made, fail, e, pass, outer));
    }
    drop(engine);
    balanced();
}

/// Entries nest: a native function of one context, called from another's JS, calls JS of both;
/// what it throws unwinds the JS below to a context that is its own again; a recursion through
/// host calls across contexts ends at the native stack's budget with JS's RangeError.
#[test]
fn nested_entries_put_the_context_back() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (a, b) = (engine.context(), engine.context());
        a.eval("Array.prototype.mark = 'a'; globalThis.inA = () => [].mark; globalThis.throwA = () => { throw new Error('from a'); };", "a.js").unwrap();
        b.eval("Array.prototype.mark = 'b'; globalThis.inB = () => [].mark;", "b.js").unwrap();
        let (in_a, throw_a) = (a.persist(&a.global().get(&a, "inA").unwrap()), a.persist(&a.global().get(&a, "throwA").unwrap()));
        let in_b = b.persist(&b.global().get(&b, "inB").unwrap());
        let both = a.function_untyped("both", 0, move |ctx, _, _| {
            let x = in_a.with(ctx, |f| f.call(ctx, &Value::undefined(), &[]))?.to_string(ctx)?;
            let y = in_b.with(ctx, |f| f.call(ctx, &Value::undefined(), &[]))?.to_string(ctx)?;
            ctx.string(&format!("{x}{y}")).map_err(Value::from)
        });
        let raise = a.function_untyped("raise", 0, move |ctx, _, _| throw_a.with(ctx, |f| f.call(ctx, &Value::undefined(), &[])).map_err(Value::from));
        b.global().set(&b, "both", both).unwrap();
        b.global().set(&b, "raise", raise).unwrap();
        b.eval(
            "globalThis.r = both() + [].mark;
             try { raise(); } catch (e) { globalThis.r += ' ' + e.message + ' ' + [].mark; }",
            "b.js",
        )
        .unwrap();
        assert_eq!(text(&b, "r"), "abb from a b");
        // B's function calls A's native, which calls B's function again through the host, ...
        let again: std::rc::Rc<std::cell::RefCell<Option<tsundere_vm::Persistent>>> = Default::default();
        let next = again.clone();
        let deeper = a.function_untyped("deeper", 1, move |ctx, _, args| {
            let n = args.first().and_then(Value::as_number).unwrap_or(0.0);
            let f = next.borrow().as_ref().map(|p| p.get(ctx)).unwrap();
            f.call(ctx, &Value::undefined(), &[(n + 1.0).into()]).map_err(Value::from)
        });
        b.global().set(&b, "deeper", deeper).unwrap();
        b.eval("globalThis.down = (n) => deeper(n);", "b.js").unwrap();
        *again.borrow_mut() = Some(b.persist(&b.global().get(&b, "down").unwrap()));
        b.eval("try { down(0); } catch (e) { globalThis.deep = e.name + ' ' + [].mark; }", "b.js").unwrap();
        assert_eq!(text(&b, "deep"), "RangeError b");
        again.borrow_mut().take();
    }
    drop(engine);
    balanced();
}

/// A function of a context the host has freed reads no globals: a bare name is not defined, and
/// its `typeof` is "undefined". It never reaches the globals of the context that calls it.
#[test]
fn a_function_of_a_freed_context_reads_no_globals() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let new = engine.context();
        let old = engine.context();
        old.eval("globalThis.world = 'old'; globalThis.late = () => world; globalThis.kind = () => typeof world;", "old.js").unwrap();
        new.eval("globalThis.world = 'new';", "new.js").unwrap();
        let late = old.global().get(&old, "late").unwrap();
        let kind = old.global().get(&old, "kind").unwrap();
        drop(old);
        new.global().set(&new, "late", &late).unwrap();
        new.global().set(&new, "kind", &kind).unwrap();
        new.eval("try { late(); globalThis.r = 'read'; } catch (e) { globalThis.r = e.name + ': ' + e.message; } globalThis.k = kind();", "new.js").unwrap();
        assert_eq!(text(&new, "r"), "ReferenceError: world is not defined");
        assert_eq!(text(&new, "k"), "undefined");
        drop((late, kind));
    }
    drop(engine);
    balanced();
}

/// A map and a set of one context, used by another's JS: `get`, `has` (the call site's method, of
/// either context, or the program's) and the walks of `for..of` and spread read them as they read
/// the context's own (`interp/collections.rs` takes the receiver's data, whichever context made
/// it). An iterator is made with the builtins of the context whose JS asks for it (a call from JS
/// keeps the caller's context, above): a `next` the new context puts on its map iterators'
/// prototype is what its walks of the old map call, and the old context's walks keep theirs.
#[test]
fn maps_of_another_context() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let (old, new) = (engine.context(), engine.context());
        old.eval("globalThis.m = new Map([[1, 'a'], ['k', 'b'], [NaN, 'n']]); globalThis.s = new Set([1, 'x']);", "old.js").unwrap();
        for name in ["m", "s"] {
            new.global().set(&new, name, old.global().get(&old, name).unwrap()).unwrap();
        }
        let walks = "const get = (x, k) => x.get(k);
             const out = [];
             for (let i = 0; i < 3; i++) {
               out.push(get(m, 1), get(m, 'k'), m.has(NaN), s.has('x'), s.has(2), Map.prototype.get.call(m, 'k'),
                        Set.prototype.has.call(s, 1), get(new Map([[1, 'own']]), 1));
             }
             for (const [k, v] of m) out.push(k + '=' + v);
             for (const v of m.values()) out.push(v);
             for (const v of s) out.push(v);
             out.push([...m.keys()].join('/'), Object.getPrototypeOf(m) === Map.prototype);
             globalThis.r = out.join(' ');";
        new.eval(walks, "new.js").unwrap();
        let once = "a b true true false b true own";
        assert_eq!(text(&new, "r"), format!("{once} {once} {once} 1=a k=b NaN=n a b n 1 x 1/k/NaN false"));
        new.eval(
            "const proto = Object.getPrototypeOf(new Map().values());
             const next = proto.next;
             proto.next = function () {
               const r = next.call(this);
               if (!r.done) r.value = '<' + r.value + '>';
               return r;
             };
             globalThis.r = [...m.values()].join() + ' ' + [...new Map([[1, 2]]).values()].join();
             proto.next = next;",
            "new.js",
        )
        .unwrap();
        assert_eq!(text(&new, "r"), "<a>,<b>,<n> <2>");
        new.eval("Object.getPrototypeOf(new Map().values()).next = function () { return { done: true }; };", "new.js").unwrap();
        old.eval("globalThis.r = [...m.values()].join();", "old.js").unwrap();
        assert_eq!(text(&old, "r"), "a,b,n");
    }
    drop(engine);
    balanced();
}

/// A function of another context called from a typed loop until the JIT compiles its body into
/// the loop's code (docs/jit.md, "Inlined callees": the body sits behind a test of the function's
/// address), its context then freed and its last closure dropped: a function loaded afterwards
/// is called as itself there, whatever address it got (the JIT keeps the module of a function
/// whose body its code holds, and forgets the callees a freed module's sites saw: `JIT_FORGET`).
#[test]
fn a_freed_contexts_function_compiled_into_a_caller_is_not_taken_for_another() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let app = engine.context();
        app.eval(
            "class P { x: f64 = 0; y: f64 = 0; constructor(x: f64, y: f64) { this.x = x; this.y = y; } }
             function run(h: any, n: i32): f64 {
               let s: f64 = 0;
               const p = new P(1, 2);
               for (let i: i32 = 0; i < n; i++) s += h(p);
               return s;
             }
             const go = (h: any, rounds: number) => { let t = 0; for (let r = 0; r < rounds; r++) t += run(h, 1000); return t; };
             globalThis.long = (h: any) => go(h, 400);
             globalThis.short = (h: any) => go(h, 3);",
            "app.ts",
        )
        .unwrap();
        let (long, short) = (app.global().get(&app, "long").unwrap(), app.global().get(&app, "short").unwrap());
        {
            let old = engine.context();
            old.eval("globalThis.h = (p) => p.x + p.y;", "old.js").unwrap();
            let h = old.global().get(&old, "h").unwrap();
            assert_eq!(long.call(&app, &Value::undefined(), &[h.clone()]).unwrap().to_string(&app).unwrap(), "1200000");
            drop(h);
        }
        engine.collect();
        // Each a function of its own, in a module of the same size: freed, their addresses come
        // back.
        for k in 2..42 {
            let fresh = engine.context();
            fresh.eval(&format!("globalThis.h = (p) => p.x * {k};"), "old.js").unwrap();
            let h = fresh.global().get(&fresh, "h").unwrap();
            assert_eq!(short.call(&app, &Value::undefined(), &[h.clone()]).unwrap().to_string(&app).unwrap(), (3000 * k).to_string(), "context {k}");
            drop(h);
            drop(fresh);
            engine.collect();
        }
        drop((long, short));
    }
    drop(engine);
    balanced();
}
