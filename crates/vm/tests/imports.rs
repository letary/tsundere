//! Host imports (the repository's docs/host-imports.md): a context's bridges, the link of a
//! program's imports (every problem in one error, nothing run), its typed calls, what a file
//! imports read with no engine, the bundler's declarations. With the core's `stats` feature each
//! test also checks that dropping the engine left no cell live.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Mutex;
use tsundere_vm::bundler::{self, HostElem, HostFunction, HostImports, HostParam, HostSignature, HostType, Options};
use tsundere_vm::{Context, Engine, Error, FunctionOptions, LinkError, ProblemKind, Program, Throw, TypeKind, Value};

static ONE: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn balanced() {
    let (allocated, freed) = tsundere_core::rt::cell_counts();
    assert_eq!(allocated, freed, "cells left live after the engine was dropped");
}

fn eval<'e>(ctx: &Context<'e>, expr: &str) -> Value<'e> {
    ctx.eval(&format!("globalThis.__r = {expr};"), "expr.js").unwrap_or_else(|e| panic!("{expr}: {e}"));
    ctx.global().get(ctx, "__r").unwrap()
}

/// The bridge `gl` of the tests: four numbers in, a number out; nothing out; text.
fn gl<'e>(ctx: &Context<'e>, last: Rc<Cell<(u32, f32, f32, f32)>>) {
    let gl = ctx.bridge("gl").level(4);
    gl.function("sum4", |id: u32, x: f32, y: f32, z: f32| id as f64 + x as f64 + y as f64 + z as f64);
    gl.function_with("set4", FunctionOptions::new().leaf(), move |id: u32, x: f32, y: f32, z: f32| last.set((id, x, y, z)));
    gl.function("name", |id: u32| format!("node{id}"));
    gl.function_untyped("any", 0, |_, _, args| Ok(Value::from(args.len() as f64)));
}

const DECL: &str = "declare module \"host:gl\" {\n  type Level = 3;\n  function sum4(id: u32, x: f32, y: f32, z: f32): f64;\n  function set4(id: u32, x: f32, y: f32, z: f32): void;\n  function name(id: u32): string;\n  const later: ((x: f64) => f64) | undefined;\n}\n";

#[test]
fn a_program_calls_the_functions_of_a_bridge() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let last = Rc::new(Cell::new((0, 0.0, 0.0, 0.0)));
        gl(&ctx, last.clone());
        let src = format!("{DECL}import {{ sum4, set4, name as nameOf, later, any }} from \"host:gl\";\n\
            let s: f64 = 0;\nfor (let i: i32 = 0; i < 10; i++) s = s + sum4(i, 0.5, 0.25, -1);\n\
            set4(7, 1.5, 2.5, -3.5);\n\
            globalThis.r = [s, nameOf(3), typeof later, any(1, 2, 3), sum4('2' as any, 1, 1, 1)].join(' ');\n");
        ctx.eval(&src, "app.ts").unwrap();
        assert_eq!(eval(&ctx, "r").to_string(&ctx).unwrap(), "42.5 node3 undefined 3 5");
        assert_eq!(last.get(), (7, 1.5, 2.5, -3.5));
        // The same program as a file: its imports, read with no engine and of the program.
        let file = tsundere_vm::compile(&src, "app.ts").unwrap();
        for imports in [tsundere_vm::file::imports(file.as_bytes()).unwrap(), file.imports()] {
            assert_eq!(imports.bridges.len(), 1);
            assert_eq!((imports.bridges[0].name.as_str(), imports.bridges[0].level), ("gl", 3));
            let names: Vec<(&str, bool)> = imports.functions.iter().map(|f| (f.name.as_str(), f.optional)).collect();
            assert_eq!(names, [("sum4", false), ("set4", false), ("name", false), ("later", true), ("any", false)]);
            let sig = imports.functions[0].sig.as_ref().unwrap();
            assert_eq!(sig.params.iter().map(|p| p.kind).collect::<Vec<_>>(), [TypeKind::U32, TypeKind::F32, TypeKind::F32, TypeKind::F32]);
            assert_eq!(sig.result.kind, TypeKind::F64);
            assert!(imports.functions[4].sig.is_none());
        }
        assert!(ctx.link(&file).is_ok());
        ctx.run(&file).unwrap();
        // A file of no imports needs nothing.
        assert!(tsundere_vm::file::imports(tsundere_vm::compile("1", "a.js").unwrap().as_bytes()).unwrap().functions.is_empty());
        assert!(matches!(tsundere_vm::file::imports(b"print(1)"), Err(Error::Load(_))));
    }
    balanced();
}

#[test]
fn a_program_that_does_not_link_runs_nothing_and_hears_every_problem() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        gl(&ctx, Rc::default());
        let src = "declare module \"host:gl\" {\n  type Level = 5;\n  function sum4(id: u32, x: f64, y: f32, z: f32): f64;\n  function any(x: f64): f64;\n  function set4(id: u32, x: f32, y: f32, z: f32): void;\n}\n\
            declare module \"host:audio\" { type Level = 1; }\n\
            import { sum4, any, nothere, set4 } from \"host:gl\";\nimport { play } from \"host:audio\";\nglobalThis.ran = true;\n";
        // `any` is untyped: it links to its declaration.
        let want = "the program does not link to its host:\n  gl: level 5 needed, the host has 4\n  audio: level 1 needed, the host has no such bridge\n  \
            gl.sum4: declared (u32, f64, f32, f32) -> f64, the host has (u32, f32, f32, f32) -> f64\n  \
            gl.nothere: the host has no such function\n  audio.play: the host has no such function";
        // The problems as a list: kind, bridge, function, line.
        let listed = [
            (ProblemKind::Level, "gl", None, "gl: level 5 needed, the host has 4"),
            (ProblemKind::Level, "audio", None, "audio: level 1 needed, the host has no such bridge"),
            (ProblemKind::Signature, "gl", Some("sum4"), "gl.sum4: declared (u32, f64, f32, f32) -> f64, the host has (u32, f32, f32, f32) -> f64"),
            (ProblemKind::Missing, "gl", Some("nothere"), "gl.nothere: the host has no such function"),
            (ProblemKind::Missing, "audio", Some("play"), "audio.play: the host has no such function"),
        ];
        let check = |e: &LinkError| {
            assert_eq!(e.to_string(), want);
            let got: Vec<_> = e.problems.iter().map(|p| (p.kind, p.bridge.as_str(), p.function.as_deref(), p.message.as_str())).collect();
            assert_eq!(got, listed);
        };
        let program = tsundere_vm::compile(src, "app.ts").unwrap();
        // Beforehand.
        match ctx.link(&program) {
            Err(Error::Link(e)) => check(&e),
            other => panic!("{other:?}"),
        }
        // `run`: an exception that says so, its value the plain Error of the text.
        let e = ctx.run(&program).unwrap_err();
        assert_eq!(e.message(), want);
        check(e.link_error().expect("the mark"));
        assert!(!e.context_freed() && e.stack().is_none());
        assert_eq!(e.value().get(&ctx, "name").unwrap().to_string(&ctx).unwrap(), "Error");
        assert!(e.value().get(&ctx, "problems").unwrap().is_undefined(), "no property added");
        match Error::from(e) {
            Error::Link(e) => check(&e),
            other => panic!("{other:?}"),
        }
        // `eval`: `Error::Link`.
        match ctx.eval(src, "app.ts") {
            Err(Error::Link(e)) => check(&e),
            other => panic!("{other:?}"),
        }
        assert!(eval(&ctx, "typeof ran").to_string(&ctx).unwrap() == "undefined");
        // What a program throws, the same text included, has no mark.
        let thrown = ctx.run(&tsundere_vm::compile(&format!("throw new Error({want:?});"), "throws.js").unwrap()).unwrap_err();
        assert!(thrown.link_error().is_none() && thrown.message() == want);
        assert!(matches!(Error::from(thrown), Error::Thrown(_)));
        // The engine goes on: a program that links runs.
        ctx.eval("import { sum4 } from \"host:gl\";\nglobalThis.ok = sum4(1, 1, 1, 1);", "ok.js").unwrap();
        assert_eq!(eval(&ctx, "ok").as_number(), Some(4.0));
        // A bridge's level raised: the level problem goes.
        ctx.bridge("gl").set_level(5);
        let Err(Error::Link(e)) = ctx.link(&program) else { panic!() };
        assert!(!e.to_string().contains("level 5"), "{e}");
        assert_eq!(e.problems.len(), 4);
        // A program run from inside a native function: its link's error is thrown on as the
        // plain Error, with no mark on what the outer program's run gives.
        let inner = ctx.function_untyped("inner", 1, |ctx, _, args| {
            let source = args.first().and_then(|s| s.with_str(str::to_owned)).unwrap_or_default();
            ctx.eval(&source, "inner.js").map_err(|e| e.into_value(ctx))
        });
        ctx.global().set(&ctx, "inner", inner).unwrap();
        let outer = ctx.run(&tsundere_vm::compile("inner('import { nothere } from \"host:gl\";');", "outer.js").unwrap()).unwrap_err();
        assert!(outer.link_error().is_none());
        assert!(outer.message().contains("gl.nothere: the host has no such function"), "{}", outer.message());
    }
    balanced();
}

/// A signature declared for an untyped function: the program links, its typed calls give the
/// function the arguments as the declaration made them (a `u32` as its value), and hold its
/// result to the declared type at run time (in a typed loop, with the `dere` feature, from
/// compiled code). The same function given a signature later: a program of the same declaration
/// links to it too, and one of another declaration does not.
#[test]
fn a_declared_signature_links_to_an_untyped_function() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let gl = ctx.bridge("gl");
        gl.function_untyped("id", 1, |_, _, args| Ok(args.first().cloned().unwrap_or_else(Value::undefined)));
        gl.function_untyped("text", 0, |ctx, _, _| ctx.string("seven").map_err(|e| e.into_value()));
        let src = "declare module \"host:gl\" {\n  function id(x: u32): f64;\n  function text(): f64;\n}\nimport { id, text } from \"host:gl\";\n\
            const k: i32 = -7;\n\
            function sum(n: i32): f64 { let s: f64 = 0; for (let i: i32 = 0; i < n; i++) s = s + id(i); return s; }\n\
            globalThis.r = [id(4294967295), id(k), id(3000000000), sum(10), sum(10)].join(' ');\n\
            globalThis.t = () => { const x: f64 = text(); return x; };\n";
        let program = tsundere_vm::compile(src, "app.ts").unwrap();
        assert!(ctx.link(&program).is_ok());
        ctx.run(&program).unwrap();
        assert_eq!(eval(&ctx, "r").to_string(&ctx).unwrap(), "4294967295 4294967289 3000000000 45 45");
        for _ in 0..3 {
            let e = eval(&ctx, "(() => { try { return t(); } catch (e) { return e.name + ': ' + e.message; } })()");
            assert_eq!(e.to_string(&ctx).unwrap(), "TypeError: a host function returned string \"seven\", where the program declares a number");
        }
        // Given a signature: the same declaration links, another does not.
        gl.function("id", |x: u32| x as f64);
        assert!(ctx.link(&program).is_ok());
        let other = tsundere_vm::compile("declare module \"host:gl\" { function id(x: i32): f64; }\nimport { id } from \"host:gl\";\nid(1);\n", "other.ts").unwrap();
        let Err(Error::Link(e)) = ctx.link(&other) else { panic!() };
        assert_eq!(e.problems.len(), 1);
        assert_eq!(e.problems[0].message, "gl.id: declared (i32) -> f64, the host has (u32) -> f64");
    }
    balanced();
}

#[test]
fn a_bridge_takes_native_functions_and_keeps_its_own() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let b = ctx.bridge("b");
        assert_eq!(b.get_level(), 0);
        let js = eval(&ctx, "() => 1");
        let Err(Error::Link(e)) = b.insert("js", &js) else { panic!() };
        assert_eq!((e.problems[0].kind, e.to_string().as_str()), (ProblemKind::Refused, "b.js: a bridge's function is a native function of the host's"));
        assert!(matches!(b.insert("", &ctx.function("f", || 1.0)), Err(Error::Link(_))));
        let one = ctx.function("one", || 1.0);
        b.insert("v", &one).unwrap();
        assert!(b.get("v").unwrap().strict_equals(&one));
        let program = tsundere_vm::compile("import { v } from \"host:b\";\nglobalThis.got = () => v();", "a.js").unwrap();
        ctx.run(&program).unwrap();
        // Replaced: a program loaded before keeps what it linked, one loaded after gets the new.
        b.function("v", || 2.0);
        assert_eq!(eval(&ctx, "got()").as_number(), Some(1.0));
        ctx.run(&program).unwrap();
        assert_eq!(eval(&ctx, "got()").as_number(), Some(2.0));
        // A context's bridges are its own.
        let other = engine.context();
        let e = other.run(&program).unwrap_err();
        assert!(e.message().contains("b.v: the host has no such function"), "{}", e.message());
        drop(other);
        drop(one);
    }
    balanced();
}

#[test]
fn a_freed_context_lets_go_of_its_bridges() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let shell = engine.context();
        for i in 0..20 {
            let app = engine.context();
            app.bridge("gl").level(3).function("sum4", |id: u32, x: f32, y: f32, z: f32| id as f64 + x as f64 + y as f64 + z as f64);
            app.eval(&format!("{DECL}import {{ sum4 }} from \"host:gl\";\nglobalThis.f = () => sum4({i}, 1, 1, 1);"), "app.ts").unwrap();
            let f = app.global().get(&app, "f").unwrap();
            assert_eq!(f.call(&app, &Value::undefined(), &[]).unwrap().as_number(), Some(i as f64 + 3.0));
            drop(f);
            drop(app);
            engine.collect();
        }
        drop(shell);
    }
    balanced();
}

fn p(ty: HostType) -> HostParam {
    HostParam { ty, optional: false }
}

/// Files as a bundler hands them over.
fn tree(src: &str, name: &str) -> (tsundere_vm::bundler::swc_ecma_ast::Module, tsundere_vm::bundler::swc_common::sync::Lrc<tsundere_vm::bundler::swc_common::SourceMap>) {
    let cm: tsundere_vm::bundler::swc_common::sync::Lrc<tsundere_vm::bundler::swc_common::SourceMap> = Default::default();
    (tsundere_compiler::parse(&cm, src, name).unwrap(), cm)
}

#[test]
fn a_bundler_declares_the_host_functions() {
    let _t = turn();
    {
        let mut fns = HashMap::new();
        fns.insert("sum4".to_string(), HostFunction { signature: Some(HostSignature { params: vec![p(HostType::U32), p(HostType::F32), p(HostType::F32), p(HostType::F32)], result: p(HostType::F64) }), optional: false });
        fns.insert("fill".to_string(), HostFunction { signature: Some(HostSignature { params: vec![p(HostType::TypedArray(HostElem::Float32)), p(HostType::F32)], result: p(HostType::Void) }), optional: false });
        fns.insert("later".to_string(), HostFunction { signature: None, optional: true });
        let host = HostImports { functions: HashMap::from([("gl".to_string(), fns)]), levels: HashMap::from([("gl".to_string(), 2), ("audio".to_string(), 0)]) };
        // A minified tree: the locals renamed, the typed loop's numbers typed by the table.
        let (module, cm) = tree("import { sum4 as a, fill as b, later as c } from \"host:gl\";\nlet s = 0;\nfor (let i = 0; i < 10; i++) s += a(i, 0.5, 0.25, -1);\nconst xs = new Float32Array(3);\nb(xs, 2);\nglobalThis.r = [s, xs.join(), typeof c].join(' ');\n", "/app.js");
        let (file, _) = bundler::bytecode_tree(&module, &cm, &Default::default(), &Default::default(), &Options { debug: true, host: host.clone() }).unwrap();
        let imports = tsundere_vm::file::imports(&file).unwrap();
        assert_eq!(imports.bridges.iter().map(|b| (b.name.as_str(), b.level)).collect::<Vec<_>>(), [("gl", 2), ("audio", 0)]);
        assert_eq!(imports.functions.iter().map(|f| (f.name.as_str(), f.optional, f.sig.is_some())).collect::<Vec<_>>(), [("sum4", false, true), ("fill", false, true), ("later", true, false)]);
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let gl = ctx.bridge("gl").level(2);
        gl.function("sum4", |id: u32, x: f32, y: f32, z: f32| id as f64 + x as f64 + y as f64 + z as f64);
        gl.function("fill", |xs: &mut [f32], v: f32| xs.iter_mut().for_each(|x| *x = v));
        ctx.run(&Program::from_bytes(&file).unwrap()).unwrap();
        assert_eq!(eval(&ctx, "r").to_string(&ctx).unwrap(), "42.5 2,2,2 undefined");
        // The check of a module as written takes the declarations: a typed result is typed.
        let (module, cm) = tree("import { sum4 } from \"host:gl\";\nlet x: f64 = sum4(1, 2, 3, 4);\n", "/app.ts");
        let strict = |host: &HostImports| bundler::check_with(&module, &cm, &Default::default(), &Default::default(), host);
        let declared = strict(&host);
        assert!(declared.errors.is_empty() && declared.implied.is_empty());
        // Without them the result is any value, which the typed place converts (an implied gate).
        let bare = strict(&HostImports::default());
        assert!(bare.errors.is_empty());
        assert_eq!(bare.implied.len(), 1);
    }
    balanced();
}

/// A host function that throws or panics under a typed loop (with the `dere` feature compiled code
/// calls its raw entry): the throw is the program's to catch, the panic comes out of the host's
/// call into the engine, and the engine goes on.
#[test]
fn a_throw_and_a_panic_of_an_imported_function() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let b = ctx.bridge("p");
        b.function("check", |x: f64| -> Result<f64, Throw> { if x < 0.0 { Err(Throw::range_error("negative")) } else { Ok(x * 2.0) } });
        b.function("boom", |x: f64| -> f64 {
            if x > 5.0 {
                panic!("boom at {x}")
            }
            x
        });
        let src = "declare module \"host:p\" { function check(x: f64): f64; function boom(x: f64): f64; }
import { check, boom } from \"host:p\";
            function sum(n: i32): f64 { let s: f64 = 0; for (let i: i32 = 0; i < n; i++) { try { s = s + check(f64(i) - 3); } catch (e) { s = s + 100; } } return s; }
            function blow(n: i32): f64 { let s: f64 = 0; for (let i: i32 = 0; i < n; i++) s = s + boom(f64(i)); return s; }
            globalThis.sum = (n) => sum(i32(n));
globalThis.blow = (n) => blow(i32(n));
";
        ctx.eval(src, "p.ts").unwrap();
        for _ in 0..3 {
            assert_eq!(eval(&ctx, "sum(10)").as_number(), Some(342.0));
        }
        let e = ctx.eval("sum(-5)", "neg.js");
        assert!(e.is_ok());
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.eval("blow(10)", "blow.js").map(drop)));
        let p = caught.expect_err("the panic comes out of the host's call");
        assert_eq!(p.downcast_ref::<String>().map(String::as_str), Some("boom at 6"));
        assert_eq!(eval(&ctx, "blow(4)").as_number(), Some(6.0));
    }
    balanced();
}

/// A test of an optional import's presence (`if (f) ... else ...`) answers the same in a function
/// run often (compiled, where the JIT is built in: the branch the host does not take is left to
/// the interpreter, `plan::cold_call`) as in one run once: for an import the host has and for one
/// it lacks, tested either way round.
#[test]
fn a_presence_test_of_an_optional_import_takes_the_host_s_branch() {
    let _t = turn();
    {
        let engine = Engine::new().unwrap();
        let ctx = engine.context();
        let opt = ctx.bridge("opt").level(1);
        opt.function("twice", |x: f64| x * 2.0);
        let src = "declare module \"host:opt\" {\n  type Level = 1;\n  const twice: ((x: f64) => f64) | undefined;\n  const thrice: ((x: f64) => f64) | undefined;\n}\n\
            import { twice, thrice } from \"host:opt\";\n\
            function a(x: f64): f64 { if (twice) return twice(x); return -1; }\n\
            function b(x: f64): f64 { if (thrice) return thrice(x); return x + 0.5; }\n\
            function c(x: f64): f64 { if (!twice) return -2; return twice(x) + 1; }\n\
            function d(x: f64): f64 { return thrice ? thrice(x) : twice ? twice(x) + 2 : -3; }\n\
            const once = [a(1), b(1), c(1), d(1)].join();\n\
            let s: f64 = 0;\nfor (let i: i32 = 0; i < 30000; i++) s = s + a(i) + b(i) + c(i) + d(i);\n\
            globalThis.r = once + ' ' + s + ' ' + [a(1), b(1), c(1), d(1)].join();\n";
        ctx.eval(src, "app.ts").unwrap();
        // a = 2i, b = i + 0.5, c = 2i + 1, d = 2i + 2: 7i + 3.5 each turn.
        let sum = 7.0 * (29999.0 * 30000.0 / 2.0) + 3.5 * 30000.0;
        assert_eq!(eval(&ctx, "r").to_string(&ctx).unwrap(), format!("2,1.5,3,4 {sum} 2,1.5,3,4"));
    }
    balanced();
}
