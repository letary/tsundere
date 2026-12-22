//! Typed functions: the conversion of every parameter type with right, wrong and edge values (the
//! crate's table, "Typed functions", as a test), every result type, too few arguments, views of
//! typed arrays and their borrows, callbacks, structs, a class's typed methods, the signature and
//! the raw entry. With the core's `stats` feature each test also checks that dropping the engine
//! left no cell live.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Mutex;
use tsundere_vm::{
    BuildFailed, CallError, Callback, Context, Engine, ErrorKind, Exception, FunctionOptions, List, Missing, Persistent, Rest, Signature, Struct, This,
    Throw, TypeDesc, TypeKind, TypedArrayKind, TypedFn, Value, make,
};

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

/// The value of a JS expression.
fn eval<'e>(ctx: &Context<'e>, expr: &str) -> Value<'e> {
    ctx.eval(&format!("globalThis.__r = ({expr});"), "test.js").unwrap_or_else(|e| panic!("{expr}: {e:#}"));
    ctx.global().get(ctx, "__r").unwrap()
}

/// The text of a JS expression's value (`String(x)`, `-0` as `0`).
fn text(ctx: &Context<'_>, expr: &str) -> String {
    eval(ctx, &format!("String({expr})")).to_string(ctx).unwrap()
}

/// What a JS statement throws, as text (`TypeError: ...`).
fn thrown(ctx: &Context<'_>, code: &str) -> String {
    match ctx.eval(&format!("{code};"), "test.js") {
        Ok(_) => panic!("{code}: it should have thrown"),
        Err(e) => e.to_string().trim_start_matches("Uncaught ").to_string(),
    }
}

/// A typed function on the global object.
fn def<M, F: TypedFn<M>>(ctx: &Context<'_>, name: &str, f: F) {
    ctx.global().set(ctx, name, ctx.function(name, f)).unwrap();
}

/// The text of the panic a JS statement ends in (a native function's, carried through JS and
/// resumed at the host's call), or "" when it ran to its end.
fn panicked(ctx: &Context<'_>, code: &str) -> String {
    match catch_unwind(AssertUnwindSafe(|| ctx.eval(&format!("{code};"), "test.js"))) {
        Ok(_) => String::new(),
        Err(p) => p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default(),
    }
}

/// What a lent view's bar says when it refuses an entry that could run JS.
const BARRED: &str = "JS cannot run while the bytes of a buffer are lent out";

#[test]
fn numbers_by_the_table() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "as_f64", |x: f64| x);
        def(&ctx, "as_f32", |x: f32| x);
        def(&ctx, "as_i32", |x: i32| x);
        def(&ctx, "as_u32", |x: u32| x);
        def(&ctx, "as_i16", |x: i16| x);
        def(&ctx, "as_u16", |x: u16| x);
        def(&ctx, "as_i8", |x: i8| x);
        def(&ctx, "as_u8", |x: u8| x);
        def(&ctx, "as_i64", |x: i64| x);
        def(&ctx, "as_u64", |x: u64| x);
        def(&ctx, "as_bool", |x: bool| x);
        // ToNumber.
        for (arg, want) in [
            ("1.5", "1.5"),
            ("'2.5'", "2.5"),
            ("' 12 '", "12"),
            ("'x'", "NaN"),
            ("undefined", "NaN"),
            ("null", "0"),
            ("true", "1"),
            ("[]", "0"),
            ("[7]", "7"),
            ("{ valueOf() { return 7 } }", "7"),
            ("-0", "0"),
            ("Infinity", "Infinity"),
        ] {
            assert_eq!(text(&ctx, &format!("as_f64({arg})")), want, "f64({arg})");
        }
        assert!(eval(&ctx, "Object.is(as_f64(-0), -0)").to_bool(), "-0 kept");
        assert_eq!(thrown(&ctx, "as_f64(Symbol('s'))"), "TypeError: as_f64: argument 1 is a symbol, not a number");
        assert_eq!(thrown(&ctx, "as_f64(1n)"), "TypeError: as_f64: argument 1 is a BigInt, not a number");
        // What a conversion's JS throws is thrown as it is.
        assert_eq!(thrown(&ctx, "as_f64({ valueOf() { throw new RangeError('mine') } })"), "RangeError: mine");
        // The nearest single.
        assert_eq!(eval(&ctx, "as_f32(0.1)").as_number(), Some(0.1f32 as f64));
        assert_eq!(text(&ctx, "as_f32(1e40)"), "Infinity");
        assert_eq!(text(&ctx, "as_f32(-1e40)"), "-Infinity");
        assert_eq!(text(&ctx, "as_f32(NaN)"), "NaN");
        // ToInt32 and the others: modulo 2^N, NaN and the infinities 0.
        for (f, arg, want) in [
            ("i32", "2 ** 31", "-2147483648"),
            ("i32", "-1.9", "-1"),
            ("i32", "NaN", "0"),
            ("i32", "Infinity", "0"),
            ("i32", "'42'", "42"),
            ("i32", "4294967297", "1"),
            ("i32", "1e20", "1661992960"),
            ("u32", "-1", "4294967295"),
            ("u32", "2 ** 32", "0"),
            ("u32", "3.7", "3"),
            ("u32", "2 ** 53", "0"),
            ("u32", "undefined", "0"),
            ("i16", "32768", "-32768"),
            ("u16", "-1", "65535"),
            ("u16", "65537", "1"),
            ("i8", "200", "-56"),
            ("u8", "300", "44"),
            ("u8", "-1", "255"),
            ("u8", "255.9", "255"),
            ("u8", "-0.5", "0"),
            ("u8", "true", "1"),
            ("i64", "2 ** 60", "1152921504606847000"),
            ("i64", "-1.5", "-1"),
            ("i64", "NaN", "0"),
            ("i64", "1e300", "9223372036854776000"),
            ("u64", "-5", "0"),
            ("u64", "1e20", "18446744073709552000"),
        ] {
            assert_eq!(text(&ctx, &format!("as_{f}({arg})")), want, "{f}({arg})");
        }
        // ToBoolean.
        for (arg, want) in [("0", "false"), ("''", "false"), ("NaN", "false"), ("undefined", "false"), ("null", "false"), ("'x'", "true"), ("{}", "true"), ("[]", "true"), ("Symbol()", "true"), ("1n", "true")] {
            assert_eq!(text(&ctx, &format!("as_bool({arg})")), want, "bool({arg})");
        }
        // Too few arguments, extra ones, `length`.
        assert_eq!(thrown(&ctx, "as_u32()"), "TypeError: as_u32: 1 argument required, 0 passed");
        assert_eq!(text(&ctx, "as_u32(1, 2, 3)"), "1");
        assert_eq!(text(&ctx, "as_u32.length + ',' + as_u32.name"), "1,as_u32");
    }
    drop(engine);
    balanced();
}

#[test]
fn text_values_and_options() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "bytes", |s: &str| s.len() as u32);
        def(&ctx, "echo", |s: &str| s.to_owned());
        def(&ctx, "own", |s: String| s + "!");
        // ToString: a string lent, anything else converted.
        for (arg, want) in [("'abc'", "3"), ("'é'", "2"), ("42", "2"), ("null", "4"), ("undefined", "9"), ("{ toString() { return 'xyz' } }", "3"), ("[1, 2]", "3"), ("'\\uD800'", "3")] {
            assert_eq!(text(&ctx, &format!("bytes({arg})")), want, "bytes({arg})");
        }
        assert_eq!(text(&ctx, "echo('métro → ville ⟶ 0123')"), "métro → ville ⟶ 0123");
        assert_eq!(text(&ctx, "echo('ascii text')"), "ascii text");
        assert_eq!(text(&ctx, "own(1.5)"), "1.5!");
        assert_eq!(thrown(&ctx, "echo(Symbol('s'))"), "TypeError: echo: argument 1 is a symbol, not a string");
        // A C string: the text and a NUL, a NUL inside ending it for C.
        def(&ctx, "c", |s: &std::ffi::CStr, opt: Option<&std::ffi::CStr>| format!("{}:{}:{}", s.to_bytes().len(), s.to_string_lossy(), opt.map_or(-1, |o| o.to_bytes().len() as i32)));
        assert_eq!(text(&ctx, "c('abc')"), "3:abc:-1");
        assert_eq!(text(&ctx, "c('é', null)"), "2:é:-1");
        assert_eq!(text(&ctx, "c('a\\0b', 'xy')"), "1:a:2");
        assert_eq!(text(&ctx, "c(12.5, '')"), "4:12.5:0");
        assert_eq!(text(&ctx, "c('x'.repeat(127)).length + ',' + c('y'.repeat(300)).slice(0, 4)"), "134,300:");
        let sig = eval(&ctx, "c").signature().map(|s| (s.params[0], s.params[1].flags)).unwrap();
        assert_eq!(sig, (TypeDesc { kind: TypeKind::Str, elem: 1, flags: 0 }, TypeDesc::OPTIONAL));
        assert_eq!(thrown(&ctx, "echo({ toString() { throw new Error('no text') } })"), "Error: no text");
        // Values as they are.
        def(&ctx, "kind", |v: &Value| format!("{:?}", v.type_of()));
        def(&ctx, "same", |a: Value, b: &Value| a.strict_equals(b));
        assert_eq!(text(&ctx, "kind({})"), "Object");
        assert_eq!(text(&ctx, "kind(() => 1)"), "Function");
        assert_eq!(text(&ctx, "(() => { const o = {}; return same(o, o) && !same(o, {}) })()"), "true");
        assert_eq!(thrown(&ctx, "kind()"), "TypeError: kind: 1 argument required, 0 passed");
        // `Option`: missing, undefined and null are `None`.
        def(&ctx, "opt", |x: Option<f64>| x.map_or(-1.0, |x| x * 2.0));
        for (arg, want) in [("", "-1"), ("undefined", "-1"), ("null", "-1"), ("3", "6"), ("'4'", "8"), ("false", "0")] {
            assert_eq!(text(&ctx, &format!("opt({arg})")), want, "opt({arg})");
        }
        def(&ctx, "label", |id: u32, name: Option<&str>| format!("{id}:{}", name.unwrap_or("-")));
        assert_eq!(text(&ctx, "[label(1), label(2, 'b'), label(3, null), label.length].join()"), "1:-,2:b,3:-,1");
        // An `Option` before a required parameter is required by it.
        def(&ctx, "pair", |a: Option<u32>, b: u32| a.unwrap_or(100) + b);
        assert_eq!(text(&ctx, "[pair(undefined, 1), pair(2, 3), pair.length].join()"), "101,5,2");
        assert_eq!(thrown(&ctx, "pair(1)"), "TypeError: pair: 2 arguments required, 1 passed");
    }
    drop(engine);
    balanced();
}

#[test]
fn results_by_the_table() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let tag = |ctx: &Context<'_>, f: &str| text(ctx, &format!("Object.prototype.toString.call({f}()) + ' ' + {f}()"));
        def(&ctx, "unit", || {});
        def(&ctx, "yes", || true);
        def(&ctx, "neg", || -5i32);
        def(&ctx, "big", || u32::MAX);
        def(&ctx, "half", || 0.5f32);
        def(&ctx, "wide", || 1u64 << 60);
        def(&ctx, "huge", || u64::MAX);
        def(&ctx, "own", || String::from("héllo"));
        def(&ctx, "lit", || "static");
        def(&ctx, "boxed", || Box::<str>::from("boxed"));
        def(&ctx, "cow", || std::borrow::Cow::Borrowed("cow"));
        def(&ctx, "cstr", || c"c\xffstr");
        def(&ctx, "none", || None::<f64>);
        def(&ctx, "some", || Some(2.0));
        def(&ctx, "floats", || [1.0f32, 2.0, 3.0]);
        def(&ctx, "bytes", || [7u8, 8]);
        def(&ctx, "doubles", || vec![0.5f64; 2]);
        def(&ctx, "ints", || Box::<[i32]>::from([-1, 2]));
        def(&ctx, "tuple", || (1, "a", true));
        def(&ctx, "nested", || ((1.5, 2.5), Some("x"), None::<u8>));
        assert_eq!(tag(&ctx, "unit"), "[object Undefined] undefined");
        assert_eq!(tag(&ctx, "yes"), "[object Boolean] true");
        assert_eq!(tag(&ctx, "neg"), "[object Number] -5");
        assert_eq!(tag(&ctx, "big"), "[object Number] 4294967295");
        assert_eq!(tag(&ctx, "half"), "[object Number] 0.5");
        assert_eq!(tag(&ctx, "wide"), "[object Number] 1152921504606847000");
        assert_eq!(tag(&ctx, "huge"), "[object Number] 18446744073709552000");
        assert_eq!(tag(&ctx, "own"), "[object String] héllo");
        assert_eq!(tag(&ctx, "lit"), "[object String] static");
        assert_eq!(tag(&ctx, "boxed"), "[object String] boxed");
        assert_eq!(tag(&ctx, "cow"), "[object String] cow");
        assert_eq!(tag(&ctx, "cstr"), "[object String] c\u{fffd}str");
        assert_eq!(tag(&ctx, "none"), "[object Null] null");
        assert_eq!(tag(&ctx, "some"), "[object Number] 2");
        assert_eq!(tag(&ctx, "floats"), "[object Float32Array] 1,2,3");
        assert_eq!(tag(&ctx, "bytes"), "[object Uint8Array] 7,8");
        assert_eq!(tag(&ctx, "doubles"), "[object Float64Array] 0.5,0.5");
        assert_eq!(tag(&ctx, "ints"), "[object Int32Array] -1,2");
        assert_eq!(tag(&ctx, "tuple"), "[object Array] 1,a,true");
        assert_eq!(text(&ctx, "JSON.stringify(nested())"), "[[1.5,2.5],\"x\",null]");
        // A fresh array each call.
        assert_eq!(text(&ctx, "floats() !== floats()"), "true");
        // A `fn` returns a value made with its context; a closure a `make`.
        fn point<'e>(ctx: &Context<'e>, x: f64) -> Result<Value<'e>, Exception<'e>> {
            ctx.object_of([("x", Value::from(x))])
        }
        def(&ctx, "point", point);
        def(&ctx, "made", |n: u32| make(move |ctx| ctx.array_of((0..n).map(|i| i as f64))));
        assert_eq!(text(&ctx, "JSON.stringify([point(2), made(3)])"), r#"[{"x":2},[0,1,2]]"#);
        // Errors: a `Throw`, text, a fn's `Exception` or `Value`, all thrown.
        def(&ctx, "range", |x: f64| if x < 0.0 { Err(Throw::range_error("negative")) } else { Ok(x) });
        def(&ctx, "text", |_: u32| Err::<(), _>(String::from("plain")));
        def(&ctx, "kind", |_: u32| Err::<(), _>(Throw::new(ErrorKind::Syntax, "syntax")));
        fn rethrow<'e>(ctx: &Context<'e>, f: Value<'e>) -> Result<Value<'e>, Exception<'e>> {
            f.call(ctx, &Value::undefined(), &[])
        }
        def(&ctx, "rethrow", rethrow);
        fn value<'e>(_: &Context<'e>, v: Value<'e>) -> Result<(), Value<'e>> {
            Err(v)
        }
        def(&ctx, "raise", value);
        assert_eq!(text(&ctx, "range(4)"), "4");
        assert_eq!(thrown(&ctx, "range(-1)"), "RangeError: negative");
        assert_eq!(thrown(&ctx, "text(1)"), "Error: plain");
        assert_eq!(thrown(&ctx, "kind(1)"), "SyntaxError: syntax");
        assert_eq!(text(&ctx, "(() => { try { rethrow(() => { throw 9 }) } catch (e) { return e } })()"), "9");
        assert_eq!(text(&ctx, "(() => { try { raise('v') } catch (e) { return e } })()"), "v");
        // `?` in a closure keeps what JS threw, its stack included.
        def(&ctx, "twice", |ctx: &Context, f: Value| -> Result<f64, Throw> { Ok(f.call(ctx, &Value::undefined(), &[])?.to_number(ctx)? * 2.0) });
        assert_eq!(text(&ctx, "twice(() => 4)"), "8");
        let e = ctx.eval("function inner() { throw new TypeError('deep') }\ntwice(inner);", "stack.js").unwrap_err();
        let tsundere_vm::Error::Thrown(e) = e else { panic!("a throw") };
        assert_eq!(e.to_string(), "TypeError: deep");
        assert!(e.stack().is_some_and(|s| s.contains("inner (stack.js:1:")), "{:?}", e.stack());
        // A kept value, and a `Persistent` given back.
        let kept: Rc<RefCell<Option<Persistent>>> = Rc::default();
        let (put, take) = (kept.clone(), kept.clone());
        def(&ctx, "keep", move |p: Persistent| *put.borrow_mut() = Some(p));
        def(&ctx, "give", move || take.borrow_mut().take());
        assert_eq!(text(&ctx, "(() => { const o = { n: 1 }; keep(o); return give() === o && give() === null })()"), "true");
    }
    drop(engine);
    balanced();
}

#[test]
fn too_few_arguments_answer_or_throw() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let calls = Rc::new(Cell::new(0));
        let empty = FunctionOptions::new().missing(Missing::Empty);
        let g = ctx.global();
        macro_rules! counted {
            ($name:literal, $f:expr) => {{
                let calls = calls.clone();
                let f = $f;
                g.set(&ctx, $name, ctx.function_with($name, empty, move |a: u32, b: u32| {
                    calls.set(calls.get() + 1);
                    f(a, b)
                }))
                .unwrap();
            }};
        }
        counted!("unit", |_, _| ());
        counted!("flag", |a, b| a == b);
        counted!("num", |a: u32, b: u32| a as f64 + b as f64);
        counted!("str", |a: u32, _| a.to_string());
        counted!("opt", |a: u32, _| Some(a));
        counted!("vec", |a: u32, b: u32| [a as f32, b as f32]);
        counted!("res", |a: u32, _| Ok::<u32, Throw>(a));
        assert_eq!(text(&ctx, "JSON.stringify([unit(1), flag(1), num(1), str(1), opt(1), vec(1), res(1)])"), r#"[null,false,0,"",null,null,0]"#);
        assert_eq!(text(&ctx, "typeof vec() + typeof unit()"), "undefinedundefined");
        assert_eq!(calls.get(), 0, "not called with too few arguments");
        assert_eq!(text(&ctx, "[num(1, 2), str(3, 4), vec(5, 6).length].join()"), "3,3,2");
        assert_eq!(calls.get(), 3);
        // The bridges' `length`: the declared count.
        let f = ctx.function_with("f", FunctionOptions::new().length(5), |a: u32| a);
        assert_eq!(f.get(&ctx, "length").unwrap().as_number(), Some(5.0));
        assert_eq!(f.signature().unwrap().flags & Signature::MISSING_EMPTY, 0);
        assert_ne!(g.get(&ctx, "num").unwrap().signature().unwrap().flags & Signature::MISSING_EMPTY, 0);
    }
    drop(engine);
    balanced();
}

#[test]
fn views_of_typed_arrays() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let calls = Rc::new(Cell::new(0));
        def(&ctx, "sum", |xs: &[f32]| xs.iter().sum::<f32>());
        def(&ctx, "len", |xs: &[u8]| xs.len() as u32);
        def(&ctx, "scale", |k: f32, xs: &mut [f32]| xs.iter_mut().for_each(|x| *x *= k));
        def(&ctx, "dot", |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>());
        let c = calls.clone();
        def(&ctx, "copy", move |dst: &mut [f32], src: &[f32]| {
            c.set(c.get() + 1);
            dst.copy_from_slice(&src[..dst.len()])
        });
        def(&ctx, "fill", |a: &mut [i16], b: &mut [u16]| {
            a.fill(-1);
            b.fill(2)
        });
        def(&ctx, "maybe", |xs: Option<&[f32]>| xs.map_or(-1.0, |x| x.len() as f32));
        assert_eq!(text(&ctx, "sum(new Float32Array([1, 2, 3]))"), "6");
        // The 64-bit kinds: lent as `i64` / `u64`, and made from them.
        def(&ctx, "sum64", |xs: &[i64]| xs.iter().sum::<i64>() as f64);
        def(&ctx, "top", |xs: &mut [u64]| xs.fill(u64::MAX));
        def(&ctx, "pair", || -> [i64; 2] { [-1, i64::MAX] });
        assert_eq!(text(&ctx, "sum64(new BigInt64Array([1n, -5n, 10n]))"), "6");
        assert_eq!(text(&ctx, "(t => (top(t), String(t[0])))(new BigUint64Array(1))"), "18446744073709551615");
        assert_eq!(text(&ctx, "(p => p instanceof BigInt64Array && String(p[0]) + ' ' + String(p[1]))(pair())"), "-1 9223372036854775807");
        assert!(text(&ctx, "(() => { try { sum64(new BigUint64Array(1)) } catch (e) { return e.message } })()").contains("BigInt64Array"));
        // A view of part of a buffer: its own elements.
        assert_eq!(text(&ctx, "sum(new Float32Array([1, 2, 3, 4]).subarray(1, 3))"), "5");
        assert_eq!(text(&ctx, "sum(new Float32Array(0))"), "0");
        // `u8` takes the bytes of three kinds.
        assert_eq!(text(&ctx, "[len(new Uint8Array(3)), len(new Uint8ClampedArray(4)), len(new ArrayBuffer(5))].join()"), "3,4,5");
        assert_eq!(thrown(&ctx, "len(new Int8Array(2))"), "TypeError: len: argument 1 is an Int8Array, not a Uint8Array (or a Uint8ClampedArray, an ArrayBuffer)");
        assert_eq!(thrown(&ctx, "sum(new Float64Array(2))"), "TypeError: sum: argument 1 is a Float64Array, not a Float32Array");
        assert_eq!(thrown(&ctx, "sum([1, 2])"), "TypeError: sum: argument 1 is an array, not a Float32Array");
        assert_eq!(thrown(&ctx, "sum(new ArrayBuffer(8))"), "TypeError: sum: argument 1 is an ArrayBuffer, not a Float32Array");
        assert_eq!(thrown(&ctx, "sum(undefined)"), "TypeError: sum: argument 1 is undefined, not a Float32Array");
        assert_eq!(text(&ctx, "[maybe(), maybe(null), maybe(new Float32Array(2))].join()"), "-1,-1,2");
        // Written in place, seen by JS.
        assert_eq!(text(&ctx, "(() => { const v = new Float32Array([1, 2]); scale(3, v); return v.join() })()"), "3,6");
        assert_eq!(text(&ctx, "(() => { const a = new Int16Array(2), b = new Uint16Array(2); fill(a, b); return a.join() + ' ' + b.join() })()"), "-1,-1 2,2");
        // Two buffers, one read while the other is written; one buffer read twice.
        assert_eq!(text(&ctx, "(() => { const a = new Float32Array(2); copy(a, new Float32Array([5, 6])); return a.join() })()"), "5,6");
        assert_eq!(text(&ctx, "(() => { const a = new Float64Array([1, 2]); return dot(a, a) })()"), "5");
        assert_eq!(calls.get(), 1);
        // The same buffer written and read, through one array or two: refused, not called.
        let shared = "TypeError: copy: argument 2 views a buffer another argument views, and one of the two is written";
        assert_eq!(thrown(&ctx, "(() => { const a = new Float32Array(2); copy(a, a) })()"), shared);
        assert_eq!(thrown(&ctx, "(() => { const b = new ArrayBuffer(16); copy(new Float32Array(b, 0, 2), new Float32Array(b, 8, 2)) })()"), shared);
        assert_eq!(thrown(&ctx, "(() => { const b = new ArrayBuffer(8); fill(new Int16Array(b), new Uint16Array(b)) })()"), "TypeError: fill: argument 2 views a buffer another argument views, and one of the two is written");
        assert_eq!(calls.get(), 1, "a refused call is not made");
        // The views were given back: the next call lends them again.
        assert_eq!(text(&ctx, "(() => { const a = new Float32Array(1); copy(a, new Float32Array([9])); return a[0] })()"), "9");
        // Converting a later argument may run JS: before anything is lent.
        assert_eq!(text(&ctx, "(() => { const v = new Float32Array([1]); scale({ valueOf() { v[0] = 10; return 2 } }, v); return v[0] })()"), "20");
        // JS run while a view is lent: a panic, carried through JS and resumed at the host's call.
        def(&ctx, "peek", |ctx: &Context, _xs: &[f32], f: Value| {
            let _ = f.call(ctx, &Value::undefined(), &[]);
        });
        let r = catch_unwind(AssertUnwindSafe(|| ctx.eval("try { peek(new Float32Array(1), () => 1) } catch (e) { globalThis.seen = e.message }", "test.js")));
        let p = r.expect_err("the panic resumed");
        let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        assert!(what.contains("JS cannot run while the bytes of a buffer are lent out"), "{what}");
        assert!(text(&ctx, "seen").starts_with("a native function panicked: JS cannot run"), "{}", text(&ctx, "seen"));
        // A buffer lent mutably is not read behind the view's back either (`read_numbers`).
        let t = ctx.typed_array(TypedArrayKind::Float32, &[0; 8]).unwrap();
        let read = t.with_bytes_mut(|_| catch_unwind(AssertUnwindSafe(|| t.read_numbers(&ctx, &mut [0.0; 2]).map(drop))).is_err());
        assert_eq!(read, Some(true));
        assert_eq!(t.read_numbers(&ctx, &mut [0.0; 2]).ok(), Some(2), "and read once it is given back");
        // Elements not aligned for the host's type (an external buffer at an odd address).
        let bytes: &'static mut [u8] = Box::leak(vec![0u8; 9].into_boxed_slice());
        // SAFETY: the bytes are leaked: valid for good, touched only through the engine.
        let odd = unsafe { ctx.typed_array_external(TypedArrayKind::Float32, bytes.as_mut_ptr().add(1), 8, || {}) }.unwrap();
        ctx.global().set(&ctx, "odd", odd).unwrap();
        assert_eq!(thrown(&ctx, "sum(odd)"), "TypeError: sum: the elements of argument 1 are not aligned in memory for the host's type");
    }
    drop(engine);
    balanced();
}

#[test]
fn callbacks_called_later() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let shell = engine.context();
        let project = engine.context();
        type Tick = Callback<(f64, &'static str), f64>;
        let kept: Rc<RefCell<Vec<Tick>>> = Rc::default();
        let keep = kept.clone();
        project.global().set(&project, "on", project.function("on", move |f: Tick| keep.borrow_mut().push(f))).unwrap();
        project.eval("on((dt, why) => dt * 2 + why.length); on((dt) => { throw new RangeError('tick ' + dt) }); on(() => 'nine'); on(() => Symbol());", "project.js").unwrap();
        assert_eq!(thrown(&project, "on(1)"), "TypeError: on: argument 1 is a number, not a function");
        let ticks = kept.borrow();
        assert_eq!(ticks.len(), 4);
        // Typed arguments and result, from any context.
        assert_eq!(ticks[0].call(&shell, (8.0, "abc")).ok(), Some(19.0));
        match ticks[1].call(&shell, (3.0, "")) {
            Err(CallError::Threw(e)) => assert_eq!(e.to_string(), "RangeError: tick 3"),
            other => panic!("{other:?}"),
        }
        // A result converts by the result type's rule.
        assert!(ticks[2].call(&shell, (0.0, "")).is_ok_and(|x| x.is_nan()));
        match ticks[3].call(&shell, (0.0, "")) {
            Err(CallError::Threw(e)) => assert_eq!(e.to_string(), "TypeError: a callback's result is a symbol, not a number"),
            other => panic!("{other:?}"),
        }
        assert!(ticks[0].is_live(&shell) && ticks[0].context_id() == Some(project.id()));
        // A number for the host's platform, and back.
        let raw = Callback::<(f64, &'static str), f64>::new(&shell, &ticks[0].value(&shell)).unwrap().into_raw(&shell);
        let back = Callback::<(f64, &'static str), f64>::from_raw(&shell, raw).unwrap();
        assert_eq!(back.call(&shell, (1.0, "")).ok(), Some(2.0));
        assert!(Callback::<()>::from_raw(&shell, raw).is_none(), "taken back once");
        // A value that is no function is no callback.
        assert!(Callback::<()>::new(&shell, &Value::from(1)).is_none());
        let not_fn = shell.persist(&Value::from(1)).into_raw(&shell);
        assert!(Callback::<()>::from_raw(&shell, not_fn).is_none());
        drop(ticks);
        // The project is swapped out: its callbacks are not called.
        drop(project);
        let ticks = kept.borrow();
        assert!(!ticks[0].is_live(&shell));
        assert!(matches!(ticks[0].call(&shell, (8.0, "abc")), Err(CallError::ContextGone)));
        assert!(matches!(back.call(&shell, (8.0, "abc")), Err(CallError::ContextGone)));
        drop(ticks);
        kept.borrow_mut().clear();
        // A native function has no context of its own: it is called wherever.
        let native = shell.function("double", |x: f64| x * 2.0);
        let cb: Callback<(f64,), f64> = Callback::new(&shell, &native).unwrap();
        assert_eq!((cb.context_id(), cb.call(&shell, (4.0,)).ok()), (None, Some(8.0)));
        // A callback as a result is its function.
        let held = Rc::new(RefCell::new(Some(cb)));
        let give = held.clone();
        def(&shell, "give", move || give.borrow_mut().take());
        assert_eq!(text(&shell, "give()(21)"), "42");
        // Re-entrancy: a typed function that calls JS that calls it.
        def(&shell, "down", |ctx: &Context, f: Callback<(u32,), u32>, n: u32| -> Result<u32, Throw> {
            if n == 0 {
                return Ok(0);
            }
            match f.call(ctx, (n - 1,)) {
                Ok(r) => Ok(r + n),
                Err(CallError::Threw(e)) => Err(e.into()),
                Err(CallError::ContextGone) => Err(Throw::error("gone")),
            }
        });
        assert_eq!(text(&shell, "(() => { const f = (n) => down(f, n); return f(5) })()"), "15");
        // What JS throws at the bottom unwinds through every level.
        assert_eq!(thrown(&shell, "(() => { const f = (n) => { if (n == 2) throw new Error('at 2'); return down(f, n) }; return f(5) })()"), "Error: at 2");
    }
    drop(engine);
    balanced();
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Struct for Vec3 {
    const NAME: &'static str = "Vec3";
    const FIELDS: &'static [&'static str] = &["x", "y", "z"];
    fn from_fields(f: &[f64]) -> Vec3 {
        Vec3 { x: f[0] as f32, y: f[1] as f32, z: f[2] as f32 }
    }
    fn to_fields(&self, f: &mut [f64]) {
        f.copy_from_slice(&[self.x as f64, self.y as f64, self.z as f64]);
    }
}

#[test]
fn structs_in_and_out() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "len", |v: Vec3| (v.x * v.x + v.y * v.y + v.z * v.z).sqrt());
        def(&ctx, "up", |v: Vec3| Vec3 { y: v.y + 1.0, ..v });
        def(&ctx, "mid", |a: Vec3, b: Option<Vec3>| b.map(|b| Vec3 { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0, z: (a.z + b.z) / 2.0 }));
        ctx.eval(
            "class Vec3 {\n  x: f64 = 0; y: f64 = 0; z: f64 = 0;\n  constructor(x: number, y: number, z: number) { this.x = x; this.y = y; this.z = z }\n  sum(): f64 { return this.x + this.y + this.z }\n}\n\
             class Plain { a = 1 }\n\
             globalThis.Vec3 = Vec3; globalThis.Plain = Plain;",
            "math.ts",
        )
        .unwrap();
        // In: an instance of the class, an object of the fields, a tuple, a typed array, any object by
        // `v.x ?? v[0]`.
        for (arg, want) in [
            ("new Vec3(2, 3, 6)", "7"),
            ("{ x: 2, y: 3, z: 6 }", "7"),
            ("{ z: 6, y: 3, x: 2 }", "7"),
            ("[2, 3, 6]", "7"),
            ("new Float32Array([2, 3, 6])", "7"),
            ("{ x: 2, 1: 3, z: 6 }", "7"),
            ("{ x: '2', y: [3], z: { valueOf() { return 6 } } }", "7"),
            ("{ get x() { return 2 }, y: 3, z: 6 }", "7"),
            ("[2, 3]", "NaN"),
            ("{}", "NaN"),
        ] {
            assert_eq!(text(&ctx, &format!("len({arg})")), want, "len({arg})");
        }
        assert_eq!(thrown(&ctx, "len(5)"), "TypeError: len: argument 1 is a number, not a Vec3");
        assert_eq!(thrown(&ctx, "len(() => 1)"), "TypeError: len: argument 1 is a function, not a Vec3");
        assert_eq!(thrown(&ctx, "len({ get x() { throw new Error('getter') } })"), "Error: getter");
        // Out: a plain object of the fields until the class is named.
        assert_eq!(text(&ctx, "JSON.stringify(up(new Vec3(1, 2, 3)))"), r#"{"x":1,"y":3,"z":3}"#);
        assert_eq!(text(&ctx, "up([0, 0, 0]) instanceof Vec3"), "false");
        assert_eq!(text(&ctx, "[mid([0, 0, 0]), JSON.stringify(mid([0, 0, 0], [2, 4, 6]))].join()"), r#",{"x":1,"y":2,"z":3}"#);
        let class = ctx.global().get(&ctx, "Vec3").unwrap();
        ctx.struct_class::<Vec3>(&class).unwrap();
        assert_eq!(text(&ctx, "(() => { const v = up(new Vec3(1, 2, 3)); return [v instanceof Vec3, v.sum(), JSON.stringify(v)].join(' ') })()"), r#"true 7 {"x":1,"y":3,"z":3}"#);
        // The fast read of the instance's slots, on what the host made.
        assert_eq!(text(&ctx, "len(up(new Vec3(3, -1, 0)))"), "3");
        // Only a class of these fields is taken.
        let plain = ctx.global().get(&ctx, "Plain").unwrap();
        let e = ctx.struct_class::<Vec3>(&plain).unwrap_err();
        assert_eq!(e.to_string(), "TypeError: Vec3: not the constructor of a class with the number fields x, y, z");
        assert!(ctx.struct_class::<Vec3>(&Value::from(1)).is_err());
        // Another context has its own: a plain object there.
        let other = engine.context();
        def(&other, "up", |v: Vec3| v);
        assert_eq!(text(&other, "JSON.stringify(up([1, 2, 3]))"), r#"{"x":1,"y":2,"z":3}"#);
        // A struct as a callback's result.
        let cb: Callback<(), Vec3> = Callback::new(&ctx, &eval(&ctx, "() => new Vec3(1, 2, 3)")).unwrap();
        assert_eq!(cb.call(&ctx, ()).ok(), Some(Vec3 { x: 1.0, y: 2.0, z: 3.0 }));
        drop(cb);
        // As a callback's argument, made by the host outside any call: an instance too.
        let check: Callback<(Vec3,), String> = Callback::new(&ctx, &eval(&ctx, "(v) => (v instanceof Vec3) + ' ' + v.sum()")).unwrap();
        assert_eq!(check.call(&ctx, (Vec3 { x: 1.0, y: 2.0, z: 4.0 },)).ok().as_deref(), Some("true 7"));
        drop(check);
        // Made many times from one site (the function's fast entry), and after the class is named
        // anew: instances of the class named last.
        assert_eq!(text(&ctx, "(() => { let s = 0; for (let i = 0; i < 50; i++) { const v = up([i, 0, 1]); s += v instanceof Vec3 ? v.sum() : -1000 } return s })()"), "1325");
        ctx.eval("class V2 {\n  x: f64 = 0; y: f64 = 0; z: f64 = 0;\n  constructor(x: number, y: number, z: number) { this.x = x; this.y = y; this.z = z }\n}\nglobalThis.V2 = V2;", "v2.ts").unwrap();
        ctx.struct_class::<Vec3>(&ctx.global().get(&ctx, "V2").unwrap()).unwrap();
        assert_eq!(text(&ctx, "(() => { const f = () => up([1, 2, 3]); const a = f(), b = f(); return [a instanceof V2, b instanceof V2, b instanceof Vec3, JSON.stringify(b)].join(' ') })()"), r#"true true false {"x":1,"y":3,"z":3}"#);
        ctx.struct_class::<Vec3>(&class).unwrap();
        assert_eq!(text(&ctx, "up([0, 0, 0]) instanceof Vec3"), "true");
        // The signature says it.
        let up = ctx.global().get(&ctx, "up").unwrap();
        let sig = up.signature().unwrap();
        assert_eq!((sig.params[0].kind, sig.params[0].elem, sig.result.kind), (TypeKind::Struct, 3, TypeKind::Struct));
    }
    drop(engine);
    balanced();
}

/// A struct type's results of a class whose fields are exactly its numbers, which a host names in
/// a context: instances made as `new` makes one, while the layout of the class's fields holds; a
/// setter of a field's name put up the chain leaves the name out of the layout (the class's `new`
/// calls it), and the results are plain objects of the fields until it is gone. Only a class that
/// extends nothing, with exactly those fields, is taken.
#[test]
fn ordinary_classes_as_structs() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "up", |v: Vec3| Vec3 { y: v.y + 1.0, ..v });
        ctx.eval(
            "class Vec3 {\n  x: f64 = 0; y: f64 = 0; z: f64 = 0\n  constructor(x: number, y: number, z: number) { this.x = x; this.y = y; this.z = z }\n  sum(): f64 { return this.x + this.y + this.z }\n}\n\
             class Mixed { x: f64 = 0; y: f64 = 0; z: f64 = 0; name = 'm' }\n\
             class Few { x: f64 = 0; y: f64 = 0 }\n\
             class Hinted { x: number = 0; y: number = 0; z: number = 0 }\n\
             class Sub extends Vec3 {}\n\
             globalThis.Vec3 = Vec3; globalThis.Mixed = Mixed; globalThis.Few = Few; globalThis.Hinted = Hinted; globalThis.Sub = Sub;",
            "math.ts",
        )
        .unwrap();
        let class = ctx.global().get(&ctx, "Vec3").unwrap();
        ctx.struct_class::<Vec3>(&class).unwrap();
        let shown = "(() => { const v = up([1, 2, 3]); return [v instanceof Vec3, JSON.stringify(v), Object.keys(v).join()].join(' ') })()";
        assert_eq!(text(&ctx, "(() => { const v = up(new Vec3(1, 2, 3)); return [v instanceof Vec3, v.sum(), JSON.stringify(v)].join(' ') })()"), r#"true 7 {"x":1,"y":3,"z":3}"#);
        assert_eq!(text(&ctx, shown), r#"true {"x":1,"y":3,"z":3} x,y,z"#);
        // Made many times from one site: the class's shape, kept by its function.
        assert_eq!(text(&ctx, "(() => { let s = 0; for (let i = 0; i < 50; i++) { const v = up([i, 0, 1]); s += v instanceof Vec3 ? v.sum() : -1000 } return s })()"), "1325");
        // A setter of `y` on the class's prototype: no instance of the layout, a plain object.
        ctx.eval("Object.defineProperty(Vec3.prototype, 'y', { set(v) {}, get() { return -1 }, configurable: true })", "set.js").unwrap();
        assert_eq!(text(&ctx, shown), r#"false {"x":1,"y":3,"z":3} x,y,z"#);
        ctx.eval("delete Vec3.prototype.y", "unset.js").unwrap();
        assert_eq!(text(&ctx, shown), r#"true {"x":1,"y":3,"z":3} x,y,z"#);
        // A class of `number` fields is no class of these numbers; nor one of other fields, nor one
        // that extends another.
        for name in ["Mixed", "Few", "Hinted", "Sub"] {
            let c = ctx.global().get(&ctx, name).unwrap();
            let e = ctx.struct_class::<Vec3>(&c).unwrap_err();
            assert_eq!(e.to_string(), "TypeError: Vec3: not the constructor of a class with the number fields x, y, z", "{name}");
        }
    }
    drop(engine);
    balanced();
}

struct Sprite {
    x: Cell<f64>,
    name: String,
}

tsundere_vm::host_type!(Sprite);

#[test]
fn host_objects_and_typed_methods() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let sprite = ctx.class::<Sprite>("Sprite");
        sprite.method(&ctx, "moveBy", |s: &Sprite, dx: f64, dy: Option<f64>| s.x.set(s.x.get() + dx + dy.unwrap_or(0.0)));
        sprite.method(&ctx, "label", |s: &Sprite, ctx: &Context, prefix: &str| -> Result<String, Throw> {
            let n = ctx.global().get(ctx, "suffix")?.to_string(ctx)?;
            Ok(format!("{prefix}{}{n}", s.name))
        });
        sprite.getter(&ctx, "x", |s: &Sprite| s.x.get());
        sprite.setter(&ctx, "x", |s: &Sprite, x: f64| s.x.set(x));
        def(&ctx, "sprite", move |name: String| make(move |ctx| sprite.wrap(ctx, Sprite { x: Cell::new(0.0), name })));
        def(&ctx, "gap", |a: &Sprite, b: &Sprite| b.x.get() - a.x.get());
        def(&ctx, "named", |s: This<&Sprite>| s.name.clone());
        ctx.eval("globalThis.suffix = '!'; globalThis.a = sprite('a'); globalThis.b = sprite('b'); a.moveBy(1); b.moveBy(2, 3); b.x += 1;", "app.js").unwrap();
        assert_eq!(text(&ctx, "[a.x, b.x, gap(a, b), a.label('<'), named.call(b), a.moveBy.length].join()"), "1,6,5,<a!,b,1");
        assert_eq!(thrown(&ctx, "a.moveBy.call({}, 1)"), "TypeError: moveBy called on an object that is not an instance of its class");
        assert_eq!(thrown(&ctx, "Object.getOwnPropertyDescriptor(Object.getPrototypeOf(a), 'x').get.call(1)"), "TypeError: the getter of x called on an object that is not an instance of its class");
        assert_eq!(thrown(&ctx, "gap(a, {})"), "TypeError: gap: argument 2 is an object, not a Sprite");
        assert_eq!(thrown(&ctx, "named.call(5)"), "TypeError: named: this is a number, not a Sprite");
        assert_eq!(thrown(&ctx, "a.moveBy()"), "TypeError: moveBy: 1 argument required, 0 passed");
        let s = ctx.global().get(&ctx, "b").unwrap();
        assert_eq!(s.downcast(sprite).map(|s| s.x.get()), Some(6.0));
        // A method's signature: its instance first, as `this`.
        let m = eval(&ctx, "a.moveBy");
        let sig = m.signature().unwrap();
        assert_eq!(sig.params[0], TypeDesc { kind: TypeKind::Host, elem: 0, flags: TypeDesc::THIS });
        assert_eq!((sig.params[2].kind, sig.params[2].flags, sig.required), (TypeKind::F64, TypeDesc::OPTIONAL, 1));
        // `this` and the rest of the arguments, as they are.
        def(&ctx, "count", |this: This<&Value>, rest: Rest| format!("{:?} {}", this.type_of(), rest.len()));
        def(&ctx, "after", |first: u32, rest: Rest| first + rest.len() as u32);
        assert_eq!(text(&ctx, "[count.call({}, 1, 2, 3), count(), after(10, 'a', 'b'), after.length].join()"), "Object 3,Undefined 0,12,1");
    }
    drop(engine);
    balanced();
}

#[test]
fn signatures_and_the_raw_entry() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let set = ctx.function("setPosition", |id: u32, x: f32, y: f32, z: f32| id as f32 + x * 100.0 + y * 10.0 + z);
        let sig: &Signature = set.signature().unwrap();
        let kinds: Vec<TypeKind> = sig.params.iter().map(|p| p.kind).collect();
        assert_eq!(kinds, [TypeKind::U32, TypeKind::F32, TypeKind::F32, TypeKind::F32]);
        assert_eq!((sig.result.kind, sig.required, sig.flags), (TypeKind::F32, 4, 0));
        // A fallible one.
        let checked = ctx.function("checked", |x: f64| if x < 0.0 { Err(Throw::range_error("neg")) } else { Ok(x.sqrt()) });
        assert_eq!(checked.signature().unwrap().flags, Signature::FALLIBLE);
        // A unit and a boolean.
        let flag = ctx.function("flag", |a: bool, b: u8| a && b > 1);
        if !cfg!(feature = "dere") {
            // Compiled code is the raw entry's one caller: none without the JIT.
            for f in [&set, &checked, &flag] {
                assert!(f.signature().unwrap().raw.is_null(), "no JIT: no raw entry");
            }
        } else {
            assert!(!sig.raw.is_null(), "numbers in and out: a raw entry");
            // The raw entry, called as compiled code would.
            let data = tsundere_vm::shared::function_data(&set).unwrap();
            // SAFETY: the raw entry of this signature: (data, status, u32, f32, f32, f32) -> f32.
            let raw: unsafe extern "C" fn(*mut core::ffi::c_void, *mut u32, u32, f32, f32, f32) -> f32 = unsafe { core::mem::transmute(sig.raw) };
            let mut status = 0u32;
            // SAFETY: the function lives (`set`), no JS runs, the VM may be entered.
            assert_eq!(unsafe { raw(data, &mut status, 7, 1.0, 2.0, 3.0) }, 130.0);
            assert_eq!(status, 0);
            // The fallible one: its error is pending, the status says so.
            let sig = checked.signature().unwrap();
            // SAFETY: as above: (data, status, f64) -> f64.
            let raw: unsafe extern "C" fn(*mut core::ffi::c_void, *mut u32, f64) -> f64 = unsafe { core::mem::transmute(sig.raw) };
            let data = tsundere_vm::shared::function_data(&checked).unwrap();
            assert_eq!(unsafe { raw(data, &mut status, 16.0) }, 4.0);
            assert_eq!(unsafe { raw(data, &mut status, -1.0) }, 0.0);
            assert_eq!(status, 1);
            let pending = tsundere_vm::shared::take_pending(&ctx);
            assert_eq!(pending.to_string(&ctx).unwrap(), "RangeError: neg");
            // The unit and the boolean.
            let sig = flag.signature().unwrap();
            // SAFETY: (data, status, bool, u8) -> bool.
            let raw: unsafe extern "C" fn(*mut core::ffi::c_void, *mut u32, bool, u8) -> bool = unsafe { core::mem::transmute(sig.raw) };
            let data = tsundere_vm::shared::function_data(&flag).unwrap();
            status = 0;
            assert!(unsafe { raw(data, &mut status, true, 2) } && !unsafe { raw(data, &mut status, true, 1) } && status == 0);
        }
        // No raw entry where a parameter or the result is not a number or a boolean.
        for f in [
            ctx.function("a", |s: &str| s.len() as u32),
            ctx.function("b", |x: Option<f64>| x.unwrap_or(0.0)),
            ctx.function("c", |x: f64| Some(x)),
            ctx.function("d", |x: &[f32]| x.len() as u32),
            ctx.function("e", |ctx: &Context, x: f64| ctx.is_live(ctx.id()) && x > 0.0),
            ctx.function("f", |x: f64| [x, x]),
        ] {
            assert!(f.signature().unwrap().raw.is_null());
        }
        // The flags of the options, and the descriptions of views and the rest.
        let leaf = ctx.function_with("leaf", FunctionOptions::new().leaf(), |dst: &mut [u8], src: Option<&[f32]>, n: u32| dst.len() as u32 + n + src.map_or(0, |s| s.len() as u32));
        let sig = leaf.signature().unwrap();
        assert_eq!(sig.flags, Signature::LEAF);
        assert_eq!(sig.params[0], TypeDesc { kind: TypeKind::View, elem: TypedArrayKind::Uint8 as u8, flags: TypeDesc::MUTABLE });
        assert_eq!(sig.params[1], TypeDesc { kind: TypeKind::View, elem: TypedArrayKind::Float32 as u8, flags: TypeDesc::OPTIONAL });
        assert_eq!(sig.required, 3);
        let ctxs = ctx.function("ctxs", |_: &Context, _: This<f64>, a: u32, _: Rest| a);
        let sig = ctxs.signature().unwrap();
        assert_eq!(sig.params.iter().map(|p| (p.kind, p.flags)).collect::<Vec<_>>(), [(TypeKind::Context, 0), (TypeKind::F64, TypeDesc::THIS), (TypeKind::U32, 0), (TypeKind::Rest, 0)]);
        assert_eq!((sig.required, sig.result.kind), (1, TypeKind::U32));
    }
    drop(engine);
    balanced();
}

#[test]
fn host_typed_arrays_in_one_cell() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // A small one has its bytes in its cell, as `new T(n)` makes it; a large one a buffer.
        for n in [0usize, 3, 116, 117, 4096] {
            let bytes: Vec<u8> = (0..n * 4).map(|i| i as u8).collect();
            let t = ctx.typed_array(TypedArrayKind::Float32, &bytes).unwrap();
            let (p, len) = t.raw_bytes().unwrap();
            assert_eq!(len, n * 4);
            assert_eq!(t.with_bytes(|b| b.to_vec()), Some(bytes.clone()));
            ctx.global().set(&ctx, "t", &t).unwrap();
            // Its buffer when JS asks for it, the same every time, over the same bytes.
            assert_eq!(text(&ctx, "[t.length, t.byteOffset, t.buffer.byteLength, t.buffer === t.buffer].join()"), format!("{n},0,{},true", n * 4));
            assert_eq!(t.raw_bytes().unwrap().0, p, "the bytes stay where they are");
            if n > 0 {
                ctx.eval("new Uint8Array(t.buffer)[0] = 200;", "test.js").unwrap();
                assert_eq!(t.with_bytes(|b| b[0]), Some(200));
            }
        }
        assert!(ctx.typed_array(TypedArrayKind::Float32, &[0; 5]).is_err(), "no whole number of elements");
    }
    drop(engine);
    balanced();
}

#[test]
fn leaves_panics_and_late_functions() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let g = ctx.global();
        let leaf = FunctionOptions::new().leaf();
        g.set(&ctx, "add", ctx.function_with("add", leaf, |a: f64, b: f64| a + b)).unwrap();
        g.set(&ctx, "peek", ctx.function_with("peek", leaf, |ctx: &Context| drop(ctx.global()))).unwrap();
        // A leaf's arguments convert outside its promise (an object's `valueOf` runs).
        assert_eq!(text(&ctx, "add(1, { valueOf() { return 2 } })"), "3");
        // A leaf that enters the engine panics; the panic is resumed at the host's call.
        let r = catch_unwind(AssertUnwindSafe(|| ctx.eval("try { peek() } catch (e) { globalThis.seen = e.message }", "test.js")));
        let p = r.expect_err("the panic resumed");
        let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        assert!(what.contains("entered from a leaf function"), "{what}");
        assert_eq!(text(&ctx, "add(2, 2)"), "4", "the bar was taken back");
        // A typed function's panic, the same as an untyped one's.
        g.set(&ctx, "boom", ctx.function("boom", |x: u32| -> u32 { panic!("boom {x}") })).unwrap();
        let r = catch_unwind(AssertUnwindSafe(|| ctx.eval("try { boom(3) } catch (e) { globalThis.seen = e.message }", "test.js")));
        let p = r.expect_err("the panic resumed");
        assert_eq!(p.downcast_ref::<String>().map(String::as_str), Some("boom 3"));
        assert_eq!(text(&ctx, "seen"), "a native function panicked: boom 3");
        // A typed function made in a context the host drops runs on with that view.
        let old = engine.context();
        let f = old.function("id", |x: u32| x);
        drop(old);
        g.set(&ctx, "id", f).unwrap();
        assert_eq!(text(&ctx, "id(5)"), "5");
    }
    drop(engine);
    balanced();
}

#[test]
fn values_built_while_a_view_is_lent() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        // A `fn` lent a pixel slice builds the object it returns while the slice is out: the
        // constructors and the reads that run no JS, and `define` on what it made.
        fn stats<'a>(ctx: &Context<'a>, px: &'a [u8]) -> Result<Value<'a>, Exception<'a>> {
            let count = ctx.name("count");
            let o = ctx.object();
            o.define(ctx, "sum", px.iter().map(|&p| p as i32).sum::<i32>())?;
            o.define(ctx, count, px.len() as i32)?;
            o.define(ctx, "label", ctx.string("rgba")?)?;
            let list = ctx.array();
            list.define(ctx, 0u32, ctx.string("first")?)?;
            list.define(ctx, 1u32, 2.5)?;
            o.define(ctx, "list", &list)?;
            o.define(ctx, "pair", ctx.array_of([px[0] as f64, px[1] as f64]))?;
            o.define(ctx, "inner", ctx.object_of([(count, Value::from(1))])?)?;
            o.define(ctx, "copy", ctx.typed_array(TypedArrayKind::Uint8, &px[..2])?)?;
            let built = ctx.build(|b| -> Result<(), BuildFailed> {
                b.object()?;
                b.key(count)?;
                b.int(3)?;
                b.end()
            });
            o.define(ctx, "built", built.unwrap())?;
            assert_eq!((list.array_len(), list.get(ctx, 1u32)?.as_number()), (Some(2), Some(2.5)));
            assert_eq!(list.get(ctx, 0u32)?.with_str(str::len), Some(5));
            assert_eq!(o.keys(ctx).len(), 8);
            Ok(o)
        }
        def(&ctx, "stats", stats);
        let want = r#"{"sum":10,"count":4,"label":"rgba","list":["first",2.5],"pair":[1,2],"inner":{"count":1},"copy":{"0":1,"1":2},"built":{"count":3}}"#;
        assert_eq!(text(&ctx, "JSON.stringify(stats(new Uint8Array([1, 2, 3, 4])))"), want);
        // The same under the host's own lend.
        let pixels = ctx.typed_array(TypedArrayKind::Uint8, &[9, 8]).unwrap();
        let o = pixels
            .with_bytes(|px| {
                let o = ctx.object();
                o.define(&ctx, "first", px[0] as i32).map(|()| o)
            })
            .unwrap()
            .unwrap();
        assert_eq!(o.get(&ctx, "first").unwrap().as_number(), Some(9.0));
        // A closure's `make` runs once the views are given back: it may run JS.
        ctx.eval("globalThis.describe = (n) => ({ n, kind: 'pixels' });", "test.js").unwrap();
        def(&ctx, "described", |px: &[u8]| {
            let n = px.len() as i32;
            make(move |ctx| {
                let f = ctx.global().get(ctx, "describe").unwrap();
                f.call(ctx, &Value::undefined(), &[n.into()]).unwrap()
            })
        });
        assert_eq!(text(&ctx, "JSON.stringify(described(new Uint8Array(3)))"), r#"{"n":3,"kind":"pixels"}"#);
        def(&ctx, "written", |px: &mut [f32]| -> Result<_, Throw> {
            px[0] = 5.0;
            Ok(make(|ctx| {
                ctx.global().set(ctx, "after", true).unwrap();
                Value::from(1)
            }))
        });
        assert_eq!(text(&ctx, "(() => { const v = new Float32Array(1); return [written(v), v[0], after].join() })()"), "1,5,true");
        // A result that may borrow what was lent is made while it is: a `fn`'s text in the bytes;
        // a `make` beside text in a tuple runs then too, and may not run JS.
        fn ascii<'a>(b: &'a [u8]) -> &'a str {
            core::str::from_utf8(b).unwrap_or("?")
        }
        def(&ctx, "ascii", ascii);
        assert_eq!(text(&ctx, "ascii(new Uint8Array([104, 105]))"), "hi");
        def(&ctx, "both", |_px: &[u8]| {
            (
                "tag",
                make(|ctx| {
                    let _ = ctx.global().get(ctx, "describe");
                    Value::undefined()
                }),
            )
        });
        assert!(panicked(&ctx, "both(new Uint8Array(1))").contains(BARRED));
        // Every view was given back, after the panic too.
        assert_eq!(text(&ctx, "stats(new Uint8Array([1, 2])).sum"), "3");
        assert_eq!(pixels.with_bytes_mut(|b| b[0]), Some(9));
    }
    drop(engine);
    balanced();
}

#[test]
fn what_a_lent_view_still_refuses() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        ctx.eval("globalThis.view = new Float32Array(1);", "test.js").unwrap();
        // `set` runs a setter: refused while a slice is lent, before any of it runs.
        def(&ctx, "poke", |ctx: &Context, _px: &[f32], o: Value| {
            let _ = o.set(ctx, "x", 1);
        });
        assert!(panicked(&ctx, "poke(view, { set x(v) { globalThis.ran = 1 } })").contains(BARRED));
        assert!(panicked(&ctx, "poke(view, {})").contains(BARRED), "any `set`: it can run JS");
        // `define` where it can run JS: refused the same way.
        def(&ctx, "defineIn", |ctx: &Context, _px: &[f32], o: Value, k: Value, v: Value| -> Result<(), Throw> {
            o.define(ctx, &k, v)?;
            Ok(())
        });
        ctx.eval("globalThis.dense = (() => { const xs: f64[] = [1, 2]; return xs })();\nclass P { x: f64 = 0; constructor(x: number) { this.x = x } }\nglobalThis.P = P;", "types.ts")
            .unwrap();
        for code in [
            // A proxy: JS has its trap.
            "defineIn(view, new Proxy({}, {}), 'a', 1)",
            // A typed array: its element converts the value, into its bytes.
            "defineIn(view, new Float32Array(2), 0, 5)",
            // A key that is an object converts through its `toString`.
            "defineIn(view, {}, { toString() { globalThis.ran = 2; return 'k' } }, 1)",
            // A dense array converts an object through its `valueOf`.
            "defineIn(view, dense, 0, { valueOf() { globalThis.ran = 3; return 3 } })",
            // So does a typed field (an instance of its class's typed layout).
            "defineIn(view, new P(1), 'x', { valueOf() { globalThis.ran = 5; return 2 } })",
        ] {
            assert!(panicked(&ctx, code).contains(BARRED), "{code}");
        }
        assert_eq!(text(&ctx, "typeof ran"), "undefined", "nothing ran");
        // Where it cannot run JS it is allowed: the definition made, or a TypeError thrown.
        assert_eq!(text(&ctx, "(() => { const a = [1]; defineIn(view, a, 1, 'x'); defineIn(view, a, 'name', 2); return JSON.stringify([a, a.name]) })()"), r#"[[1,"x"],2]"#);
        assert_eq!(text(&ctx, "(() => { defineIn(view, dense, 1, '7'); return typeof dense[1] + dense[1] })()"), "number7");
        assert_eq!(text(&ctx, "(() => { const s = Symbol('s'), o = {}; defineIn(view, o, s, 1); return o[s] })()"), "1");
        // A function's `name`, made when it is first asked for, is the one redefined.
        assert_eq!(text(&ctx, "(() => { function f() {} defineIn(view, f, 'k', 2); defineIn(view, f, 'name', 'g'); return f.k + f.name + Object.getOwnPropertyNames(f).filter(n => n == 'name').length })()"), "2g1");
        assert_eq!(thrown(&ctx, "defineIn(view, class C {}, 'prototype', 1)"), "TypeError: Cannot redefine property: prototype");
        // No setter runs, inherited or not: the property is the object's own.
        assert_eq!(text(&ctx, "(() => { const o = Object.create({ set k(v) { globalThis.ran = 4 } }); defineIn(view, o, 'k', 4); return o.k + ' ' + typeof ran })()"), "4 undefined");
        assert_eq!(thrown(&ctx, "defineIn(view, Object.freeze({}), 'a', 1)"), "TypeError: Cannot define property a, object is not extensible");
        assert_eq!(thrown(&ctx, "defineIn(view, [1], 'length', 5)"), "TypeError: Cannot redefine property: length");
        assert_eq!(thrown(&ctx, "defineIn(view, 5, 'a', 1)"), "TypeError: Cannot define a property on a value that is no object");
        // A typed field given a number: defined, as its kind holds it.
        assert_eq!(text(&ctx, "(() => { const p = new P(1); defineIn(view, p, 'x', '2.5'); return typeof p.x + p.x })()"), "number2.5");
        assert_eq!(text(&ctx, "typeof ran"), "undefined", "nothing ran");
        // With no view lent, what can run JS runs: the dense array converts the object.
        let dense = ctx.global().get(&ctx, "dense").unwrap();
        dense.define(&ctx, 0u32, eval(&ctx, "{ valueOf() { return 6 } }")).unwrap();
        assert_eq!(text(&ctx, "typeof dense[0] + dense[0]"), "number6");
        let proxy = eval(&ctx, "new Proxy({}, {})");
        proxy.define(&ctx, "p", 1).unwrap();
        assert_eq!(proxy.get(&ctx, "p").unwrap().as_number(), Some(1.0));
    }
    drop(engine);
    balanced();
}

/// What a site makes of `expr` the first time (the generic call) and the second (the call's fast
/// entry, a function of views taking one), each a value's text or what it threw: one text when
/// the two agree, both apart when they do not.
fn twice(ctx: &Context<'_>, expr: &str) -> String {
    text(ctx, &format!("(() => {{ const f = () => {{ try {{ return String({expr}) }} catch (e) {{ return e.name + ': ' + e.message }} }}; const a = f(), b = f(); return a === b ? b : a + ' | ' + b }})()"))
}

#[test]
fn views_by_the_fast_entry() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let calls = Rc::new(Cell::new(0));
        def(&ctx, "sum", |xs: &[f32]| xs.iter().sum::<f32>());
        def(&ctx, "len", |xs: &[u8]| xs.len() as u32);
        def(&ctx, "scale", |k: f32, xs: &mut [f32]| xs.iter_mut().for_each(|x| *x *= k));
        def(&ctx, "dot", |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>());
        let c = calls.clone();
        def(&ctx, "copy", move |dst: &mut [f32], src: &[f32]| {
            c.set(c.get() + 1);
            let n = dst.len().min(src.len());
            dst[..n].copy_from_slice(&src[..n]);
        });
        def(&ctx, "fill", |a: &mut [i16], b: &mut [u16]| {
            a.fill(-1);
            b.fill(2)
        });
        def(&ctx, "maybe", |xs: Option<&mut [f32]>, x: Option<f64>| xs.map_or(-1.0, |v| {
            v.fill(x.unwrap_or(7.0) as f32);
            v.len() as f32
        }));
        def(&ctx, "top", |xs: &mut [u64]| xs.fill(u64::MAX));
        assert_eq!(twice(&ctx, "sum(new Float32Array([1, 2, 3]))"), "6");
        assert_eq!(twice(&ctx, "sum(new Float32Array([1, 2, 3, 4]).subarray(1, 3))"), "5");
        assert_eq!(twice(&ctx, "sum(new Float32Array(0)) + sum(new Float32Array(new ArrayBuffer(8), 8))"), "0");
        assert_eq!(twice(&ctx, "[len(new Uint8Array(3)), len(new Uint8ClampedArray(4)), len(new ArrayBuffer(5))].join()"), "3,4,5");
        assert_eq!(twice(&ctx, "(t => (top(t), String(t[0])))(new BigUint64Array(1))"), "18446744073709551615");
        // Refused by the ordinary call, with its messages: the fast entry takes none of them.
        assert_eq!(twice(&ctx, "len(new Int8Array(2))"), "TypeError: len: argument 1 is an Int8Array, not a Uint8Array (or a Uint8ClampedArray, an ArrayBuffer)");
        assert_eq!(twice(&ctx, "sum(new Float64Array(2))"), "TypeError: sum: argument 1 is a Float64Array, not a Float32Array");
        assert_eq!(twice(&ctx, "sum([1, 2])"), "TypeError: sum: argument 1 is an array, not a Float32Array");
        assert_eq!(twice(&ctx, "sum(new DataView(new ArrayBuffer(8)))"), "TypeError: sum: argument 1 is an object, not a Float32Array");
        assert_eq!(twice(&ctx, "sum(new ArrayBuffer(8))"), "TypeError: sum: argument 1 is an ArrayBuffer, not a Float32Array");
        assert_eq!(twice(&ctx, "sum(null)"), "TypeError: sum: argument 1 is null, not a Float32Array");
        assert_eq!(twice(&ctx, "sum()"), "TypeError: sum: 1 argument required, 0 passed");
        assert_eq!(twice(&ctx, "top(new BigInt64Array(1))"), "TypeError: top: argument 1 is a BigInt64Array, not a BigUint64Array");
        // Optional views and numbers: null and undefined lend nothing.
        assert_eq!(twice(&ctx, "[maybe(), maybe(null), maybe(undefined, 2)].join()"), "-1,-1,-1");
        assert_eq!(twice(&ctx, "(v => [maybe(v, 3), maybe(v, null), v.join()].join(' '))(new Float32Array(2))"), "2 2 7,7");
        assert_eq!(twice(&ctx, "maybe(new Float64Array(1), 1)"), "TypeError: maybe: argument 1 is a Float64Array, not a Float32Array");
        // Written in place; converting a later argument may run JS, before anything is lent.
        assert_eq!(twice(&ctx, "(v => (scale(3, v), v.join()))(new Float32Array([1, 2]))"), "3,6");
        assert_eq!(twice(&ctx, "(v => (scale({ valueOf() { v[0] = 10; return 2 } }, v), v[0]))(new Float32Array([1]))"), "20");
        // Two buffers, one read while the other is written; one buffer read twice.
        assert_eq!(twice(&ctx, "(a => (copy(a, new Float32Array([5, 6])), a.join()))(new Float32Array(2))"), "5,6");
        assert_eq!(twice(&ctx, "(a => dot(a, a))(new Float64Array([1, 2]))"), "5");
        assert_eq!(calls.get(), 2);
        // The same buffer written and read, through one array or two: refused, not called.
        let shared = "TypeError: copy: argument 2 views a buffer another argument views, and one of the two is written";
        assert_eq!(twice(&ctx, "(a => copy(a, a))(new Float32Array(2))"), shared);
        assert_eq!(twice(&ctx, "(b => copy(new Float32Array(b, 0, 2), new Float32Array(b, 8, 2)))(new ArrayBuffer(16))"), shared);
        assert_eq!(twice(&ctx, "(a => copy(a.subarray(0, 1), a.subarray(1)))(new Float32Array(2))"), shared);
        assert_eq!(twice(&ctx, "(a => copy(new Float32Array(a.buffer), a))(new Float32Array(2))"), shared);
        assert_eq!(twice(&ctx, "(b => fill(new Int16Array(b), new Uint16Array(b)))(new ArrayBuffer(8))"), "TypeError: fill: argument 2 views a buffer another argument views, and one of the two is written");
        assert_eq!(calls.get(), 2, "a refused call is not made");
        // An empty buffer shares no byte: two views of it are not refused.
        assert_eq!(twice(&ctx, "(b => copy(new Float32Array(b), new Float32Array(b)))(new ArrayBuffer(0))"), "undefined");
        assert_eq!(calls.get(), 4);
        // JS run while a view is lent: a panic, carried through JS and resumed at the host's call.
        def(&ctx, "peek", |ctx: &Context, _xs: &[f32]| {
            let _ = ctx.global().get(ctx, "x");
        });
        let r = catch_unwind(AssertUnwindSafe(|| ctx.eval("globalThis.seen = []; const f = () => { try { peek(new Float32Array(1)) } catch (e) { seen.push(e.message) } }; f(); f();", "test.js")));
        let p = r.expect_err("the panic resumed");
        let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        assert!(what.contains(BARRED), "{what}");
        let seen = text(&ctx, "seen.join(' | ')");
        assert_eq!(seen.matches("a native function panicked: JS cannot run").count(), 2, "{seen}");
        // An optional view given null lends nothing: JS may run.
        def(&ctx, "peekMaybe", |ctx: &Context, xs: Option<&[f32]>| -> Result<f64, Throw> {
            match xs {
                Some(xs) => Ok(xs.len() as f64),
                None => Ok(ctx.global().get(ctx, "x")?.to_number(ctx)?),
            }
        });
        ctx.eval("globalThis.x = 4;", "test.js").unwrap();
        assert_eq!(twice(&ctx, "peekMaybe(null) + peekMaybe(new Float32Array(3))"), "7");
        // A lending inside the call sees the call's views (`with_bytes` of the same buffer).
        let kept = ctx.persist(&eval(&ctx, "globalThis.shared = new Float32Array(2)"));
        let other = ctx.persist(&eval(&ctx, "new Float32Array(2)"));
        let k = ctx.persist(&ctx.global().get(&ctx, "shared").unwrap());
        def(&ctx, "readOwn", move |ctx: &Context, _xs: &[f32]| kept.get(ctx).with_bytes(|b| b.len()).unwrap_or(0) as u32);
        def(&ctx, "writeOwn", move |ctx: &Context, _xs: &[f32]| k.get(ctx).with_bytes_mut(|b| b.len()).unwrap_or(0) as u32);
        def(&ctx, "readOther", move |ctx: &Context, _xs: &mut [f32]| other.get(ctx).with_bytes_mut(|b| b.len()).unwrap_or(0) as u32);
        assert_eq!(twice(&ctx, "readOwn(shared)"), "8", "shared views nest");
        assert_eq!(twice(&ctx, "readOther(shared)"), "8", "another buffer is another borrow");
        assert!(panicked(&ctx, "const g = () => { try { writeOwn(shared) } catch (e) {} }; g(); g();").contains("borrowed already"));
        def(&ctx, "lendTwice", {
            let again = ctx.persist(&ctx.global().get(&ctx, "shared").unwrap());
            move |ctx: &Context, _xs: &mut [f32]| again.get(ctx).with_bytes(|b| b.len()).unwrap_or(0) as u32
        });
        assert!(panicked(&ctx, "const h = () => { try { lendTwice(shared) } catch (e) {} }; h(); h();").contains("borrowed mutably"));
        // A leaf lent a view: its arguments convert outside its promise; an entry panics.
        let leaf = FunctionOptions::new().leaf();
        ctx.global().set(&ctx, "leafSum", ctx.function_with("leafSum", leaf, |xs: &[f32]| xs.iter().sum::<f32>())).unwrap();
        ctx.global().set(&ctx, "leafPeek", ctx.function_with("leafPeek", leaf, |ctx: &Context, _xs: &[f32]| drop(ctx.global()))).unwrap();
        assert_eq!(twice(&ctx, "leafSum(new Float32Array([1, 2]))"), "3");
        assert!(panicked(&ctx, "const l = () => { try { leafPeek(new Float32Array(1)) } catch (e) {} }; l(); l();").contains("entered from a leaf function"));
        // Results: one that may borrow the bytes is made while they are lent (and may not run
        // JS); any other once they are given back (and may).
        fn ascii<'a>(b: &'a [u8]) -> &'a str {
            core::str::from_utf8(b).unwrap_or("?")
        }
        def(&ctx, "ascii", ascii);
        assert_eq!(twice(&ctx, "ascii(new Uint8Array([104, 105]))"), "hi");
        ctx.eval("globalThis.describe = (n) => ({ n, kind: 'pixels' });", "test.js").unwrap();
        def(&ctx, "described", |px: &mut [u8]| {
            px.fill(1);
            let n = px.len() as i32;
            make(move |ctx| {
                let f = ctx.global().get(ctx, "describe").unwrap();
                f.call(ctx, &Value::undefined(), &[n.into()]).unwrap()
            })
        });
        assert_eq!(twice(&ctx, "JSON.stringify(described(new Uint8Array(3)))"), r#"{"n":3,"kind":"pixels"}"#);
        def(&ctx, "both", |_px: &[u8]| {
            (
                "tag",
                make(|ctx| {
                    let _ = ctx.global().get(ctx, "describe");
                    Value::undefined()
                }),
            )
        });
        assert!(panicked(&ctx, "const m = () => { try { both(new Uint8Array(1)) } catch (e) {} }; m(); m();").contains(BARRED));
        // A host function that throws, with a view lent: given back all the same.
        def(&ctx, "fails", |xs: &mut [f32]| -> Result<(), Throw> {
            xs.fill(9.0);
            Err(Throw::range_error("no"))
        });
        assert_eq!(twice(&ctx, "fails(shared)"), "RangeError: no");
        // Elements not aligned for the host's type: the ordinary call's refusal.
        let bytes: &'static mut [u8] = Box::leak(vec![0u8; 9].into_boxed_slice());
        // SAFETY: the bytes are leaked: valid for good, touched only through the engine.
        let odd = unsafe { ctx.typed_array_external(TypedArrayKind::Float32, bytes.as_mut_ptr().add(1), 8, || {}) }.unwrap();
        ctx.global().set(&ctx, "odd", odd).unwrap();
        assert_eq!(twice(&ctx, "sum(odd)"), "TypeError: sum: the elements of argument 1 are not aligned in memory for the host's type");
        // Every bar and view was given back, after the panics too.
        assert_eq!(text(&ctx, "shared.join()"), "9,9");
        assert_eq!(twice(&ctx, "(v => (scale(2, v), v[0]))(new Float32Array([9]))"), "18");
        let t = ctx.global().get(&ctx, "shared").unwrap();
        assert_eq!(t.with_bytes_mut(|b| b.len()), Some(8));
        assert_eq!(text(&ctx, "(() => { const v = new Float32Array(1); for (let i = 0; i < 100; i++) scale(2, v); return v[0] })()"), "0");
    }
    drop(engine);
    balanced();
}

#[test]
fn typed_arrays_copied() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "total", |xs: Vec<f32>| xs.iter().sum::<f32>());
        def(&ctx, "count", |xs: Vec<u8>| xs.len() as u32);
        def(&ctx, "twice", |xs: Vec<f64>| xs.into_iter().map(|x| x * 2.0).collect::<Vec<f64>>());
        def(&ctx, "maybe", |xs: Option<Vec<i16>>| xs.map_or(-1, |x| x.len() as i32));
        assert_eq!(text(&ctx, "total(new Float32Array([1, 2, 3]))"), "6");
        assert_eq!(text(&ctx, "total(new Float32Array([1, 2, 3, 4]).subarray(1, 3))"), "5");
        assert_eq!(text(&ctx, "[count(new Uint8Array(3)), count(new Uint8ClampedArray(4)), count(new ArrayBuffer(5)), count(new ArrayBuffer(0))].join()"), "3,4,5,0");
        assert_eq!(text(&ctx, "(r => r instanceof Float64Array && r.join())(twice(new Float64Array([1, 2.5])))"), "2,5");
        assert_eq!(text(&ctx, "[maybe(), maybe(null), maybe(new Int16Array(2))].join()"), "-1,-1,2");
        // `&[T]`'s rule: a typed array of exactly `T`.
        assert_eq!(thrown(&ctx, "total([1, 2])"), "TypeError: total: argument 1 is an array, not a Float32Array");
        assert_eq!(thrown(&ctx, "total(new Float64Array(2))"), "TypeError: total: argument 1 is a Float64Array, not a Float32Array");
        assert_eq!(thrown(&ctx, "count(new Int8Array(2))"), "TypeError: count: argument 1 is an Int8Array, not a Uint8Array (or a Uint8ClampedArray, an ArrayBuffer)");
        // Nothing is lent: the closure runs JS, which may write the buffer; the copy is the host's.
        def(&ctx, "later", |ctx: &Context, xs: Vec<f32>, f: Value| -> Result<f64, Throw> {
            let r = f.call(ctx, &Value::undefined(), &[])?.to_number(ctx)?;
            Ok(xs[0] as f64 + r)
        });
        assert_eq!(text(&ctx, "(() => { const a = new Float32Array([1]); return later(a, () => { a[0] = 100; return a[0] }) })()"), "101");
        // A copy and a view of one buffer in one call: the copy is made before the view is lent.
        def(&ctx, "shift", |dst: &mut [f32], src: Vec<f32>| dst[1..].copy_from_slice(&src[..src.len() - 1]));
        assert_eq!(text(&ctx, "(() => { const a = new Float32Array([1, 2, 3]); shift(a, a); return a.join() })()"), "1,1,2");
        // Elements not aligned for the host's type are copied as they are.
        let bytes: &'static mut [u8] = Box::leak(vec![0u8; 9].into_boxed_slice());
        bytes[1..5].copy_from_slice(&2.5f32.to_ne_bytes());
        // SAFETY: the bytes are leaked: valid for good, touched only through the engine.
        let odd = unsafe { ctx.typed_array_external(TypedArrayKind::Float32, bytes.as_mut_ptr().add(1), 8, || {}) }.unwrap();
        ctx.global().set(&ctx, "odd", odd).unwrap();
        assert_eq!(text(&ctx, "total(odd)"), "2.5");
        // The signature: a typed array of `T` in.
        let sig = eval(&ctx, "total").signature().map(|s| s.params[0]).unwrap();
        assert_eq!(sig, TypeDesc { kind: TypeKind::View, elem: TypedArrayKind::Float32 as u8, flags: 0 });
    }
    drop(engine);
    balanced();
}

#[test]
fn lists_both_ways() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "sum", |xs: List<f64>| xs.iter().sum::<f64>());
        // An array, a typed array, an array-like; each element by ToNumber.
        for (arg, want) in [
            ("[1, 2.5, 3]", "6.5"),
            ("[1, '2', true, null, { valueOf() { return 4 } }]", "8"),
            ("[]", "0"),
            ("[1, , 3]", "NaN"),
            ("new Float32Array([1, 2])", "3"),
            ("new Int8Array([-1, 5])", "4"),
            ("{ length: 2, 0: 5, 1: 6 }", "11"),
            ("{ length: 1, get 0() { return 7 } }", "7"),
            ("{}", "0"),
        ] {
            assert_eq!(text(&ctx, &format!("sum({arg})")), want, "sum({arg})");
        }
        assert_eq!(thrown(&ctx, "sum(5)"), "TypeError: sum: argument 1 is a number, not an array");
        assert_eq!(thrown(&ctx, "sum('ab')"), "TypeError: sum: argument 1 is a string, not an array");
        assert_eq!(thrown(&ctx, "sum()"), "TypeError: sum: 1 argument required, 0 passed");
        assert_eq!(thrown(&ctx, "sum([1, Symbol()])"), "TypeError: sum: element 1 of argument 1 is a symbol, not a number");
        assert_eq!(thrown(&ctx, "sum([2n])"), "TypeError: sum: element 0 of argument 1 is a BigInt, not a number");
        assert_eq!(thrown(&ctx, "sum(new BigInt64Array(1))"), "TypeError: sum: element 0 of argument 1 is a BigInt, not a number");
        assert_eq!(thrown(&ctx, "sum([{ valueOf() { throw new RangeError('mine') } }])"), "RangeError: mine");
        assert_eq!(thrown(&ctx, "sum({ length: 1, get 0() { throw new Error('getter') } })"), "Error: getter");
        // In argument order, element by element.
        def(&ctx, "order", |a: List<f64>, b: f64| a.len() as f64 + b);
        assert_eq!(text(&ctx, "(() => { const log = []; const n = (x) => ({ valueOf() { log.push(x); return 0 } }); order([n('a0'), n('a1')], n('b')); return log.join() })()"), "a0,a1,b");
        // Each element type's own rule.
        def(&ctx, "strings", |xs: List<String>| xs.join("|"));
        def(&ctx, "flags", |xs: List<bool>| xs.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>());
        def(&ctx, "bytes", |xs: List<u8>| xs.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","));
        def(&ctx, "ints", |xs: List<i32>| xs.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","));
        def(&ctx, "holes", |xs: List<Option<f64>>| xs.iter().map(|x| x.map_or("-".to_string(), |x| x.to_string())).collect::<Vec<_>>().join(","));
        def(&ctx, "kinds", |xs: List<Value>| xs.iter().map(|v| format!("{:?}", v.type_of())).collect::<Vec<_>>().join(","));
        def(&ctx, "opt", |xs: Option<List<f64>>| xs.map_or(-1.0, |x| x.len() as f64));
        assert_eq!(text(&ctx, "strings(['a', 1, null, { toString() { return 'o' } }])"), "a|1|null|o");
        assert_eq!(thrown(&ctx, "strings(['a', Symbol()])"), "TypeError: strings: element 1 of argument 1 is a symbol, not a string");
        assert_eq!(text(&ctx, "flags([0, 1, '', 'x', NaN, -0, {}])"), "0101001");
        assert_eq!(text(&ctx, "bytes([300, -1, 255.9, '7'])"), "44,255,255,7");
        assert_eq!(text(&ctx, "ints(new Float64Array([2 ** 31, -1.5]))"), "-2147483648,-1");
        assert_eq!(text(&ctx, "holes([1, null, undefined, , 2])"), "1,-,-,-,2");
        assert_eq!(text(&ctx, "kinds([1, 'a', {}, null, () => 1])"), "Number,String,Object,Null,Function");
        assert_eq!(text(&ctx, "kinds(new Uint8Array([1]))"), "Number");
        assert_eq!(text(&ctx, "[opt(), opt(null), opt([1, 2])].join()"), "-1,-1,2");
        // Out: a plain array, its elements by their result rule.
        def(&ctx, "halves", |xs: List<f32>| xs.iter().map(|x| x / 2.0).collect::<List<f32>>());
        def(&ctx, "parts", |s: &str| List(s.split(',').map(str::to_owned).collect()));
        def(&ctx, "mixed", || List(vec![Some(1.5), None]));
        def(&ctx, "words", || List(vec!["a", "b"]));
        def(&ctx, "none", List::<f64>::default);
        assert_eq!(text(&ctx, "(r => Array.isArray(r) && !(r instanceof Float32Array) && r.join())(halves([1, 3]))"), "0.5,1.5");
        assert_eq!(text(&ctx, "JSON.stringify([parts('x,y'), mixed(), words(), none()])"), r#"[["x","y"],[1.5,null],["a","b"],[]]"#);
        // The signature: any value in, a value made out.
        let sig = eval(&ctx, "halves").signature().map(|s| (s.params[0].kind, s.result.kind)).unwrap();
        assert_eq!(sig, (TypeKind::Value, TypeKind::Made));
        // Too few arguments with `Missing::Empty`: undefined, as a typed array's.
        let f = ctx.function_with("listed", FunctionOptions::new().missing(Missing::Empty), |n: u32| List(vec![n]));
        ctx.global().set(&ctx, "listed", f).unwrap();
        assert_eq!(text(&ctx, "typeof listed() + ' ' + listed(4)"), "undefined 4");
    }
    drop(engine);
    balanced();
}

/// A function of numbers and booleans has one ordinary call for all of them (`call_plain`): an
/// argument that needs converting is converted there, in order, and the function then runs as it
/// does on numbers. What that call must keep: the order, the refusals and the answer to too few;
/// the function alive when a conversion drops it; the VM enterable from the closure (its frames
/// above the caller's arguments, not above the converted ones); a call inside a conversion.
#[test]
fn a_plain_function_s_ordinary_call() {
    let _t = turn();
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        def(&ctx, "mix", |a: f64, b: i32, c: bool, d: Option<u8>, e: Option<f32>| format!("{a} {b} {c} {d:?} {e:?}"));
        assert_eq!(text(&ctx, "mix('1.5', 2 ** 32 + 7.9, {}, '300', null)"), "1.5 7 true Some(44) None");
        assert_eq!(text(&ctx, "mix(true, '-1', '', undefined)"), "1 -1 false None None");
        assert_eq!(text(&ctx, "mix(null, NaN, 0, [9], '0.5', 'more')"), "0 0 false Some(9) Some(0.5)");
        // In order, each once; the first refusal ends the call, the rest not converted.
        ctx.eval("globalThis.seen = []; globalThis.o = n => ({ valueOf() { seen.push(n); return n } });", "test.js").unwrap();
        assert_eq!(text(&ctx, "mix(o(1), o(2), o(3), o(4), o(5)) + ' ' + seen"), "1 2 true Some(4) Some(5.0) 1,2,4,5");
        assert_eq!(thrown(&ctx, "globalThis.seen = []; mix(o(1), Symbol(), o(3), o(4))"), "TypeError: mix: argument 2 is a symbol, not a number");
        assert_eq!(text(&ctx, "seen"), "1");
        assert_eq!(thrown(&ctx, "mix(1, 2, 3, 4n)"), "TypeError: mix: argument 4 is a BigInt, not a number");
        assert_eq!(thrown(&ctx, "mix(1, { valueOf() { throw new RangeError('mine') } }, 3)"), "RangeError: mine");
        assert_eq!(thrown(&ctx, "mix('1', '2')"), "TypeError: mix: 3 arguments required, 2 passed");
        let empty = ctx.function_with("flag", FunctionOptions::new().missing(Missing::Empty), |a: f64, b: f64| a < b);
        ctx.global().set(&ctx, "flag", empty).unwrap();
        assert_eq!(text(&ctx, "[flag('1'), flag('1', '2'), flag('2', '1')]"), "false,true,false");

        // The closure enters the engine after its arguments were converted, some by JS that ran
        // deep: what it calls runs above the caller's frame and leaves its registers alone.
        def(&ctx, "apply", |ctx: &Context, n: u32, k: f64| {
            let f = ctx.global().get(ctx, "fib").unwrap();
            f.call(ctx, &Value::undefined(), &[Value::from(n as f64)]).unwrap().as_number().unwrap() * k
        });
        ctx.eval(
            "globalThis.fib = n => n < 2 ? n : fib(n - 1) + fib(n - 2);
             globalThis.deep = { valueOf() { return fib(6) } };
             globalThis.run = () => { let a = 'a', b = 'b', c = 'c'; const r = apply('10', deep) + apply(deep, '2'); return [a, b, c, r].join() };",
            "test.js",
        )
        .unwrap();
        assert_eq!(text(&ctx, "run()"), format!("a,b,c,{}", 55.0 * 8.0 + 21.0 * 2.0));
        assert_eq!(text(&ctx, "run()"), text(&ctx, "run()"));

        // A conversion that calls the function itself, and one that drops it: the call goes on
        // with the state it held.
        def(&ctx, "half", |x: f64| x / 2.0);
        assert_eq!(text(&ctx, "half({ valueOf() { return half({ valueOf() { return half('32') } }) } })"), "4");
        let dropped = Rc::new(Cell::new(false));
        struct Mark(Rc<Cell<bool>>);
        impl Drop for Mark {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let mark = Mark(dropped.clone());
        def(&ctx, "once", move |x: f64, y: f64| {
            let _ = &mark;
            x + y
        });
        ctx.eval("globalThis.gone = (f => { globalThis.once = undefined; return f })(once)(1, { valueOf() { globalThis.gone = undefined; return 2 } });", "test.js").unwrap();
        assert_eq!(text(&ctx, "gone"), "3");
        // A panic of the closure after a conversion: resumed at the host's call, as any other.
        def(&ctx, "boom", |x: u32| -> u32 { panic!("boom {x}") });
        assert_eq!(panicked(&ctx, "boom('4')"), "boom 4");
        assert_eq!(text(&ctx, "half('3')"), "1.5");
    }
    drop(engine);
    balanced();
}
