//! `tsun-dev`: the repository's tool for its tests and benchmarks (tests/run.ts, tests/test262.ts,
//! bench/run.ts), published nowhere. A program uses the library, `tsundere-vm`.
//!
//! `tsun-dev run <file>` runs a script, through the library's embedding API as a host would
//! (`tsundere_vm::Engine`: the script evaluated in a context, then its jobs); `tsun-dev dis <file>`
//! prints its bytecode;
//! `tsun-dev verify <file>` compiles it and runs the bytecode verifier (`tsundere_core::verify`),
//! printing how long each took (with `--jit`, in a `dere` build, it then loads the module without
//! running it and compiles every function with the JIT: what compiled, its time and its size); `tsun-dev compile <file> -o <out>` writes its bytecode file
//! (`tsundere_vm::compile`). Each of the first three takes a bytecode file in place of a script: it
//! is loaded, not compiled. An exception that no handler catches prints `Uncaught ` and ToString
//! of the value on stderr and exits with 1. Messages carry the engine's prefix, `tsun: `.
//!
//! Built with the `dere` feature, `run` compiles typed functions with Cranelift (crates/jit).
//! Environment: `TSUN_BYTECODE=1` sends every script through a bytecode file (written, read back,
//! which verifies it); `TSUN_TREE=1` the same, the file made from the script's tree as a
//! bundler's is (`tsundere_vm::bundler::bytecode_tree`); `TSUN_VERIFY=1` verifies every module
//! before it runs (a module the verifier rejects is not run: an uncaught Error with the reason);
//! `TSUN_DERE=0` leaves the JIT out (the plain interpreter, same binary); the JIT's own switches
//! (`TSUN_DERE_LOG`, `TSUN_DERE_CLIF`, `TSUN_DERE_FUEL`) are listed in crates/jit. `TSUN_HOST=1`
//! puts typed host functions on `globalThis.host` before the script runs (`host`), for the cases
//! that test calls of a host's functions; `TSUN_HOST=bench` the functions of the host-call
//! benchmark (`bench/hostcalls`) on `globalThis.api` and in the bridge `bench`.

use tsundere_builtins::REALM;

fn main() {
    #[cfg(feature = "mem-limit")]
    limit::init();
    // The engine's own allocation the system refused: the tool's message and status, as before
    // the engine had a handler (`Engine::on_out_of_memory`). No allocation from here.
    tsundere_vm::Engine::on_out_of_memory(Some(|_| {
        use std::io::Write;
        let _ = std::io::stderr().write_all(b"tsun: error: out of memory\n");
        std::process::exit(1);
    }));
    let mut args: Vec<String> = std::env::args().collect();
    let stats = args.iter().any(|a| a == "--stats");
    let jit = args.iter().any(|a| a == "--jit");
    args.retain(|a| a != "--stats" && a != "--jit");
    let (cmd, path) = match args.as_slice() {
        [_, cmd, path] if cmd == "run" || cmd == "dis" || cmd == "verify" => (cmd.as_str(), path.as_str()),
        [_, cmd, path, o, out] if cmd == "compile" && o == "-o" => compile(path, out),
        #[cfg(feature = "fuzz")]
        [_, cmd, ..] if cmd.starts_with("fuzz-") => fuzz::main(&args),
        _ => {
            eprintln!("usage: tsun-dev run <file> | tsun-dev dis <file> | tsun-dev verify <file> | tsun-dev compile <file> -o <out>");
            std::process::exit(2);
        }
    };
    if cmd == "run" {
        run(path, stats);
    }
    let t0 = std::time::Instant::now();
    let module = module_of(path);
    if cmd == "verify" {
        let compiled = t0.elapsed();
        let t1 = std::time::Instant::now();
        let r = tsundere_core::verify::verify(&module);
        let verified = t1.elapsed();
        let words: usize = module.protos().iter().map(|p| p.code.len()).sum();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        match r {
            Ok(()) => {
                println!(
                    "ok: {} functions, {words} words; compile {:.2} ms, verify {:.2} ms",
                    module.protos().len(),
                    ms(compiled),
                    ms(verified)
                );
                if jit {
                    jit_all(module);
                }
                return;
            }
            Err(e) => {
                eprintln!("tsun: bytecode verification failed: {e}");
                std::process::exit(1);
            }
        }
    }
    print!("{}", tsundere_core::dis::module(&module));
}

/// `tsun-dev run`: the program's top-level code in a context of an engine (with the `dere`
/// feature the engine installs the JIT), then the jobs it left (promise reactions) until none is.
/// An exception nothing caught is printed as `Uncaught ` and its ToString; `--stats` prints the
/// cells left once the engine is dropped, which are a leak.
fn run(path: &str, stats: bool) -> ! {
    let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let engine = tsundere_vm::Engine::new().unwrap_or_else(|e| die(&e.to_string()));
    let ctx = engine.context();
    match std::env::var("TSUN_HOST").as_deref() {
        Ok("1") => host::install(&ctx),
        Ok("bench") => host::bench(&ctx),
        _ => {}
    }
    let mut uncaught = run_in(&ctx, path, bytes);
    if uncaught.is_none() {
        loop {
            match ctx.run_jobs() {
                Ok(()) => break,
                // A job lets out only an engine or builtin fault; the others still run.
                Err(e) => drop(uncaught.get_or_insert_with(|| e.to_string())),
            }
        }
    }
    if let Some(e) = &uncaught {
        eprintln!("Uncaught {e}");
    }
    if stats {
        // Dropping the engine releases everything it made, so what is left is a leak.
        drop(ctx);
        drop(engine);
        let (allocs, frees) = tsundere_core::rt::cell_counts();
        eprintln!("cells: {allocs} allocated, {frees} freed, {} live", allocs - frees);
    }
    #[cfg(feature = "dere")]
    tsundere_jit::print_reports();
    std::process::exit(if uncaught.is_some() { 1 } else { 0 });
}

/// Runs a file in `ctx`: a bytecode file loaded, a script compiled (by the environment's switches,
/// through a bytecode file first); the text of an exception nothing caught.
fn run_in(ctx: &tsundere_vm::Context, path: &str, bytes: Vec<u8>) -> Option<String> {
    let load = |bytes: &[u8]| tsundere_vm::Program::from_bytes(bytes).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let r = if tsundere_core::bytecode::is_bytecode(&bytes) {
        ctx.run(&load(&bytes))
    } else {
        let src = String::from_utf8(bytes).unwrap_or_else(|_| die(&format!("{path}: the file is not UTF-8")));
        if std::env::var("TSUN_BYTECODE").as_deref() == Ok("1") {
            // Every script through a bytecode file, written and read back.
            let file = tsundere_vm::compile(&src, path).unwrap_or_else(|e| die(&e.to_string())).to_bytes();
            ctx.run(&load(&file))
        } else if std::env::var("TSUN_TREE").as_deref() == Ok("1") {
            // Every script parsed, and its tree compiled as a bundler's is.
            let cm = Default::default();
            let tree = tsundere_compiler::parse(&cm, &src, path).unwrap_or_else(|e| die(&e));
            let (file, _) = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &Default::default(), &Default::default(), &tsundere_vm::bundler::Options::default()).unwrap_or_else(|e| die(&e.to_string()));
            ctx.run(&load(&file))
        } else {
            match ctx.eval(&src, path) {
                Ok(v) => Ok(v),
                Err(tsundere_vm::Error::Thrown(e)) => Err(e),
                // A program that does not link: nothing ran; reported as `run` reports it, its
                // Error's text, and the engine dropped as after any run (`--stats`).
                Err(tsundere_vm::Error::Link(e)) => return Some(format!("Error: {e}")),
                Err(e) => die(&e.to_string()),
            }
        }
    };
    r.err().map(|e| e.to_string())
}

/// `verify --jit`: the module loaded (not run) and every function given to the JIT, as each would be
/// when its first closure is made; what compiled, the typed instructions compiled code runs, the
/// time and the machine code. `TSUN_DERE_LOG=1` lists each function.
#[cfg(feature = "dere")]
fn jit_all(module: tsundere_core::Module) {
    let mut vm = tsundere_core::Vm::new(&REALM);
    let protos = vm.load_module(module).unwrap_or_else(|e| die(&e));
    let (mut compiled, mut typed, mut typed_compiled, mut bytes, mut ms, mut slowest) = (0, 0, 0, 0, 0.0f64, (0.0f64, String::new()));
    let mut refused: std::collections::BTreeMap<String, usize> = Default::default();
    let mut with_typed = 0;
    for p in protos.iter_mut() {
        let r = unsafe { tsundere_jit::report(p) };
        typed += r.typed;
        with_typed += (r.typed > 0) as usize;
        match r.refused {
            None => {
                compiled += 1;
                typed_compiled += r.typed_compiled;
                bytes += r.bytes;
                ms += r.ms;
                if r.ms > slowest.0 {
                    slowest = (r.ms, p.name.clone());
                }
            }
            Some(why) => {
                // The reason without its numbers.
                let kind = why.split(" (").next().unwrap_or(&why).to_string();
                *refused.entry(kind).or_default() += 1;
            }
        }
    }
    println!(
        "jit: {compiled} of {} functions compiled ({with_typed} have typed instructions); typed instructions {typed_compiled} of {typed} in compiled code; {bytes} bytes of machine code; {ms:.1} ms (slowest {:.2} ms, {})",
        protos.len(),
        slowest.0,
        slowest.1
    );
    for (why, n) in refused {
        println!("  not compiled: {n} x {why}");
    }
}

#[cfg(not(feature = "dere"))]
fn jit_all(_: tsundere_core::Module) {
    die("--jit needs a build with the `dere` feature");
}

/// `TSUN_HOST=1`: typed host functions of the kinds a host has (`tsundere_vm`'s typed functions),
/// on `globalThis.host`, for the cases that test their calls (tests/cases/host-*): numbers of
/// every width, booleans, no argument, a result that throws, a leaf, one that calls back into
/// JS, one with `Missing::Empty`, results that are no number, and views of typed arrays.
mod host {
    use std::cell::Cell;
    use tsundere_vm::{Context, FunctionOptions, Missing, Struct, Throw, Value};

    /// A 3-vector result (`Struct`): an object of its fields, or an instance of the class of `f64`
    /// fields the script names with `host.structClass(C)`.
    #[derive(Clone, Copy)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }

    impl Struct for V3 {
        const NAME: &'static str = "V3";
        const FIELDS: &'static [&'static str] = &["x", "y", "z"];
        fn from_fields(f: &[f64]) -> V3 {
            V3 { x: f[0] as f32, y: f[1] as f32, z: f[2] as f32 }
        }
        fn to_fields(&self, f: &mut [f64]) {
            f.copy_from_slice(&[self.x as f64, self.y as f64, self.z as f64]);
        }
    }

    pub fn install(ctx: &Context<'_>) {
        let host = ctx.object();
        let set = |name: &str, f: Value<'_>| host.set(ctx, name, f).expect("a property of a plain object");
        // The numbers by width: what each parameter makes of an argument shows in the result.
        set("sum4", ctx.function("sum4", |id: u32, x: f32, y: f32, z: f32| id as f64 + x as f64 + y as f64 + z as f64));
        set("ints", ctx.function("ints", |a: i32, b: u32, c: i16, d: u8| format!("{a} {b} {c} {d}")));
        set("ints2", ctx.function("ints2", |a: i8, b: u16, c: i64, d: u64| format!("{a} {b} {c} {d}")));
        set("mul", ctx.function("mul", |a: f64, b: f64| a * b));
        set("f32", ctx.function("f32", |x: f32| x));
        set("neg", ctx.function("neg", |x: f64| -x));
        set("half", ctx.function("half", |x: i32| x / 2));
        set("big", ctx.function("big", |x: u32| x));
        // Booleans: ToBoolean of anything.
        set("pick", ctx.function("pick", |c: bool, a: f64, b: f64| if c { a } else { b }));
        set("not", ctx.function("not", |b: bool| !b));
        // No argument: a counter.
        let n = Cell::new(0u32);
        set("count", ctx.function("count", move || {
            n.set(n.get() + 1);
            n.get()
        }));
        // A result that throws.
        set("sqrt", ctx.function("sqrt", |x: f64| if x >= 0.0 { Ok(x.sqrt()) } else { Err(Throw::range_error(format!("sqrt of {x}"))) }));
        // A leaf.
        set("leafAdd", ctx.function_with("leafAdd", FunctionOptions::new().leaf(), |a: f64, b: f64| a + b));
        // Too few arguments answer the empty value.
        set("twice", ctx.function_with("twice", FunctionOptions::new().missing(Missing::Empty), |x: f64| x * 2.0));
        // Not a leaf: calls `globalThis.handler(x)` and gives back its number; what it throws is
        // thrown on.
        set(
            "call",
            ctx.function("call", |ctx: &Context, x: f64| -> Result<f64, Throw> {
                let f = ctx.global().get(ctx, "handler")?;
                Ok(f.call(ctx, &Value::undefined(), &[Value::from(x)])?.to_number(ctx)?)
            }),
        );
        // Results that are no number.
        set("vec", ctx.function("vec", |x: f64| V3 { x: x as f32, y: 2.0, z: -1.5 }));
        set("arr3", ctx.function("arr3", |x: f64| [x as f32, 0.5, 2.0]));
        set("text", ctx.function("text", |a: u32, b: bool| format!("{a}:{b}")));
        set(
            "structClass",
            ctx.function("structClass", |ctx: &Context, c: &Value| -> Result<(), Throw> {
                ctx.struct_class::<V3>(c)?;
                Ok(())
            }),
        );
        views(ctx, &host);
        // The same functions, and more, in the bridge `test` at level 2, for the cases that import
        // them (`import { sum4 } from "host:test"`, tests/cases/host-import-*).
        let test = ctx.bridge("test").level(2);
        for name in ["sum4", "ints", "ints2", "mul", "f32", "neg", "half", "big", "pick", "not", "count", "sqrt", "leafAdd", "twice", "call", "vec", "arr3", "text", "structClass"] {
            let f = host.get(ctx, name).expect("a property of a plain object");
            test.insert(name, &f).expect("a native function");
        }
        // `set4` keeps what it was given, `last4` tells it (an array): a function of no result,
        // and its leaf.
        let last = std::rc::Rc::new(Cell::new((0u32, 0f32, 0f32, 0f32)));
        let keep = last.clone();
        test.function("set4", move |id: u32, x: f32, y: f32, z: f32| keep.set((id, x, y, z)));
        let keep = last.clone();
        test.function_with("set4Leaf", FunctionOptions::new().leaf(), move |id: u32, x: f32, y: f32, z: f32| keep.set((id, x, y, z)));
        test.function("last4", move || last.get());
        // Results of each number type, and a boolean.
        test.function("idU32", |x: u32| x);
        test.function("idI16", |x: i16| x);
        test.function("idU8", |x: u8| x);
        test.function("idI64", |x: i64| x);
        test.function("idU64", |x: u64| x);
        test.function("idF32", |x: f32| x);
        test.function("flag", |x: bool| x);
        // A NaN with a payload: what a value of it is, the engine's one NaN.
        test.function("oddNaN", || f64::from_bits(0xFFF8_0000_0000_0001));
        // Text, views, a callback, an optional parameter, a function of no signature.
        test.function("len", |s: &str| s.chars().count() as u32);
        test.function("upper", |s: String| s.to_uppercase());
        test.function("sumf", |xs: &[f32]| xs.iter().map(|x| *x as f64).sum::<f64>());
        test.function("fill", |xs: &mut [f32], v: f32| xs.iter_mut().for_each(|x| *x = v));
        test.function("apply", |ctx: &Context, f: tsundere_vm::Callback<(f64,), f64>, x: f64| -> Result<f64, Throw> {
            f.call(ctx, (x,)).map_err(|e| match e {
                tsundere_vm::CallError::Threw(e) => Throw::from(e),
                tsundere_vm::CallError::ContextGone => Throw::error("gone"),
            })
        });
        test.function("orZero", |x: Option<f64>| x.unwrap_or(0.0));
        test.function_untyped("loose", 1, |_, _, args| Ok(Value::from(args.len() as f64)));
        // Untyped too, for the cases that declare signatures for them: the first argument as it
        // came, and a string whatever the call.
        test.function_untyped("echo", 1, |_, _, args| Ok(args.first().cloned().unwrap_or_else(Value::undefined)));
        test.function_untyped("word", 0, |ctx, _, _| ctx.string("word").map_err(|e| e.into_value()));
        // Throws a value of its own, from a typed signature.
        test.function("fail", |x: f64| -> Result<f64, Throw> { if x < 0.0 { Err(Throw::type_error(format!("fail {x}"))) } else { Ok(x + 1.0) } });
        ctx.global().set(ctx, "host", host).expect("a global");
    }

    /// `TSUN_HOST=bench`: the functions of the host-call benchmark (bench/hostcalls,
    /// docs/benchmarks.md), the same as the QuickJS host's (bench/qjs_host.c), the node addon's
    /// (bench/napi/hostcalls.c) and bench/native's: `set4(id, x, y, z)` stores three floats in a
    /// table of 1024 positions, `getMatrix(id, out)` copies one of 64 matrices into `out`, and
    /// `sum()` adds up the table (the program's checksum). On the global object `api` and in the
    /// bridge `bench`.
    pub fn bench(ctx: &Context<'_>) {
        let pos: std::rc::Rc<[Cell<[f32; 3]>]> = (0..1024).map(|_| Cell::new([0.0; 3])).collect();
        let mats: Vec<[f32; 16]> = (0..64).map(|k| std::array::from_fn(|j| (k * 16 + j) as f32 * 0.5)).collect();
        let bench = ctx.bridge("bench");
        let keep = pos.clone();
        let set4 = bench.function("set4", move |id: u32, x: f32, y: f32, z: f32| keep[(id & 1023) as usize].set([x, y, z]));
        let get_matrix = bench.function("getMatrix", move |id: u32, out: &mut [f32]| {
            if let Some(out) = out.get_mut(..16) {
                out.copy_from_slice(&mats[(id & 63) as usize]);
            }
        });
        let sum = bench.function("sum", move || {
            pos.iter()
                .map(|p| {
                    let [x, y, z] = p.get();
                    x as f64 + y as f64 + z as f64
                })
                .sum::<f64>()
        });
        let api = ctx.object();
        for (name, f) in [("set4", set4), ("getMatrix", get_matrix), ("sum", sum)] {
            api.set(ctx, name, f).expect("a property of a plain object");
        }
        ctx.global().set(ctx, "api", api).expect("a global");
    }

    /// Typed functions of views of typed arrays (tests/cases/host-view-*): of each element type
    /// shared (`at_<t>`: an element, or null past the end) and mutable (`rev_<t>`: reversed in
    /// place, the length); nullable ones; two views (one written); a matrix written; one that
    /// throws after writing; one that is no leaf (JS called when no view is lent, or after the
    /// views are given back); a leaf; a text result made while the bytes are lent; `Missing::Empty`.
    fn views(ctx: &Context<'_>, host: &Value<'_>) {
        let set = |name: &str, f: Value<'_>| host.set(ctx, name, f).expect("a property of a plain object");
        macro_rules! each_type {
            ($($t:ty => $at:literal $rev:literal),* $(,)?) => {$(
                set($at, ctx.function($at, |xs: &[$t], i: u32| xs.get(i as usize).copied()));
                set($rev, ctx.function($rev, |xs: &mut [$t]| {
                    xs.reverse();
                    xs.len() as u32
                }));
            )*};
        }
        each_type! {
            i8 => "at_i8" "rev_i8", u8 => "at_u8" "rev_u8", i16 => "at_i16" "rev_i16", u16 => "at_u16" "rev_u16",
            i32 => "at_i32" "rev_i32", u32 => "at_u32" "rev_u32", f32 => "at_f32" "rev_f32", f64 => "at_f64" "rev_f64",
            i64 => "at_i64" "rev_i64", u64 => "at_u64" "rev_u64",
        }
        set("optLen", ctx.function("optLen", |xs: Option<&[f32]>| xs.map_or(-1, |x| x.len() as i32)));
        set(
            "optFill",
            ctx.function("optFill", |xs: Option<&mut [f64]>, x: f64| match xs {
                Some(xs) => {
                    xs.fill(x);
                    xs.len() as i32
                }
                None => -1,
            }),
        );
        set("optNums", ctx.function("optNums", |x: Option<f64>, y: Option<u32>, b: Option<bool>| (x, y, b)));
        set(
            "copy",
            ctx.function("copy", |dst: &mut [f32], src: &[f32]| {
                let n = dst.len().min(src.len());
                dst[..n].copy_from_slice(&src[..n]);
                n as u32
            }),
        );
        set("dot", ctx.function("dot", |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>()));
        set(
            "madd",
            ctx.function("madd", |k: f32, a: &[f32], out: &mut [f32]| {
                let n = a.len().min(out.len());
                for i in 0..n {
                    out[i] += k * a[i];
                }
                n as u32
            }),
        );
        set(
            "getMatrix",
            ctx.function("getMatrix", |id: u32, out: &mut [f32]| {
                for (i, x) in out.iter_mut().take(16).enumerate() {
                    *x = (id as f64 * 100.0 + i as f64) as f32;
                }
            }),
        );
        // Writes, then throws when the view is longer than 2.
        set(
            "checked",
            ctx.function("checked", |xs: &mut [f32]| -> Result<u32, Throw> {
                xs.iter_mut().for_each(|x| *x += 1.0);
                if xs.len() > 2 { Err(Throw::range_error(format!("too long: {}", xs.len()))) } else { Ok(xs.len() as u32) }
            }),
        );
        // Not a leaf: with a view, writes `x` into it; with none (null), calls
        // `globalThis.handler(x)`, which may do anything, and gives back its number.
        set(
            "viewCall",
            ctx.function("viewCall", |ctx: &Context, x: f64, xs: Option<&mut [f32]>| -> Result<f64, Throw> {
                match xs {
                    Some(xs) => {
                        if let Some(first) = xs.first_mut() {
                            *first = x as f32;
                        }
                        Ok(x)
                    }
                    None => {
                        let f = ctx.global().get(ctx, "handler")?;
                        Ok(f.call(ctx, &Value::undefined(), &[Value::from(x)])?.to_number(ctx)?)
                    }
                }
            }),
        );
        // Not a leaf: adds 1 to each element, then, the view given back, calls
        // `globalThis.handler(length)` and answers what it returns (undefined when it throws).
        set(
            "viewThen",
            ctx.function("viewThen", |xs: &mut [f32]| {
                xs.iter_mut().for_each(|x| *x += 1.0);
                let n = xs.len() as i32;
                tsundere_vm::make(move |ctx| {
                    let Ok(f) = ctx.global().get(ctx, "handler") else { return Value::undefined() };
                    f.call(ctx, &Value::undefined(), &[Value::from(n)]).unwrap_or_default()
                })
            }),
        );
        set("leafSum", ctx.function_with("leafSum", FunctionOptions::new().leaf(), |xs: &[f32]| xs.iter().map(|&x| x as f64).sum::<f64>()));
        fn ascii(b: &[u8]) -> &str {
            core::str::from_utf8(b).unwrap_or("?")
        }
        set("ascii", ctx.function("ascii", ascii));
        set(
            "matE",
            ctx.function_with("matE", FunctionOptions::new().missing(Missing::Empty), |id: u32, out: &mut [f32]| {
                out.iter_mut().for_each(|x| *x = id as f32);
                out.len() as u32
            }),
        );
    }
}

/// Ends the process with a message.
fn die(what: &str) -> ! {
    eprintln!("tsun: {what}");
    std::process::exit(1);
}

/// The module of a file (`dis`, `verify`): a bytecode file's, loaded and verified, or a
/// script's, compiled.
fn module_of(path: &str) -> tsundere_core::Module {
    let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    if tsundere_core::bytecode::is_bytecode(&bytes) {
        return tsundere_core::bytecode::read(&bytes, &REALM.global_names()).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    }
    let src = String::from_utf8(bytes).unwrap_or_else(|_| die(&format!("{path}: the file is not UTF-8")));
    let globals = REALM.global_names();
    // `TSUN_BYTECODE=1`: every script goes through a bytecode file, written and read back.
    if std::env::var("TSUN_BYTECODE").as_deref() == Ok("1") {
        let bytes = tsundere_vm::compile(&src, path).unwrap_or_else(|e| die(&e.to_string())).to_bytes();
        return tsundere_core::bytecode::read(&bytes, &globals).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    }
    // `TSUN_TREE=1`: every script is parsed, and its tree compiled as a bundler's is
    // (`tsundere_vm::bundler::bytecode_tree`) to a bytecode file, read back.
    if std::env::var("TSUN_TREE").as_deref() == Ok("1") {
        let cm = Default::default();
        let tree = tsundere_compiler::parse(&cm, &src, path).unwrap_or_else(|e| die(&e));
        let (bytes, _) = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &Default::default(), &Default::default(), &tsundere_vm::bundler::Options::default()).unwrap_or_else(|e| die(&e.to_string()));
        return tsundere_core::bytecode::read(&bytes, &globals).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    }
    tsundere_compiler::compile(&src, path, &globals).unwrap_or_else(|e| die(&e.to_string()))
}

/// `tsun-dev compile`: the script's bytecode file.
fn compile(path: &str, out: &str) -> ! {
    let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let bytes = if tsundere_core::bytecode::is_bytecode(&bytes) {
        // A bytecode file: loaded (which verifies it) and passed on as it is.
        tsundere_core::bytecode::read(&bytes, &REALM.global_names()).unwrap_or_else(|e| die(&format!("{path}: {e}")));
        bytes
    } else {
        let src = String::from_utf8(bytes).unwrap_or_else(|_| die(&format!("{path}: the file is not UTF-8")));
        tsundere_vm::compile(&src, path).unwrap_or_else(|e| die(&e.to_string())).to_bytes()
    };
    std::fs::write(out, bytes).unwrap_or_else(|e| die(&format!("{out}: {e}")));
    std::process::exit(0);
}

/// The verifier's mutation fuzzer (`tests/verify-fuzz.ts`): one random change to a compiled
/// module's bytecode at a time (`tsundere_core::fuzz`), chosen by a seed.
///
/// - `tsun-dev fuzz-scan <file> <first seed> <count>`: compiles once, and for each seed applies its
///   change, verifies, and undoes it; prints `accept <seed> <change>` for each change the verifier
///   accepted, then a summary line.
/// - `tsun-dev fuzz-run <file> <seed>`: compiles, applies the seed's change, verifies (exit 10 if the
///   verifier rejects it) and runs the changed module. A crash here is a hole in the verifier.
#[cfg(feature = "fuzz")]
mod fuzz {
    use tsundere_builtins::REALM;
    use tsundere_core::Vm;

    fn compile(path: &str) -> tsundere_core::Module {
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("tsun: {path}: {e}");
            std::process::exit(2);
        });
        tsundere_compiler::compile(&src, path, &REALM.global_names()).unwrap_or_else(|e| {
            eprintln!("tsun: {e}");
            std::process::exit(2);
        })
    }

    pub fn main(args: &[String]) -> ! {
        let num = |s: &String| s.parse::<u64>().unwrap_or_else(|_| {
            eprintln!("tsun: {s} is not a number");
            std::process::exit(2);
        });
        match args {
            [_, cmd, path, first, count] if cmd == "fuzz-scan" => {
                // A VM exists while the verifier runs, as where a module is loaded: the verifier
                // checks the globals' slots against its realm.
                let _vm = Vm::new(&REALM);
                let mut m = compile(path);
                let (first, count) = (num(first), num(count));
                let mut accepted = 0;
                for seed in first..first + count {
                    // SAFETY: the change is undone before the next one; nothing runs.
                    let change = unsafe { tsundere_core::fuzz::mutate(&mut m, seed) };
                    if tsundere_core::verify::verify(&m).is_ok() {
                        accepted += 1;
                        println!("accept {seed} {}", change.what);
                    }
                    unsafe { tsundere_core::fuzz::undo(&mut m, change) };
                }
                println!("scanned {count} rejected {} accepted {accepted}", count - accepted);
                std::process::exit(0);
            }
            [_, cmd, path, seed] if cmd == "fuzz-run" || cmd == "fuzz-show" => {
                // An engine with tsun-dev's host functions, on `host` and in the bridge `test`
                // (`TSUN_HOST=1`), so that a changed module's imports link and its calls of them run.
                let engine = tsundere_vm::Engine::new().unwrap_or_else(|e| {
                    eprintln!("tsun: {e}");
                    std::process::exit(2);
                });
                // Compiled before the host's names are interned, as `fuzz-scan` compiles it: the
                // same atoms, so the same seed changes the same module.
                let mut m = compile(path);
                let ctx = engine.context();
                super::host::install(&ctx);
                // SAFETY: the changed module runs only if the verifier accepts it.
                let change = unsafe { tsundere_core::fuzz::mutate(&mut m, num(seed)) };
                eprintln!("change: {}", change.what);
                if let Err(e) = tsundere_core::verify::verify(&m) {
                    eprintln!("rejected: {e}");
                    unsafe { tsundere_core::fuzz::undo(&mut m, change) };
                    std::process::exit(10);
                }
                if cmd == "fuzz-show" {
                    eprintln!("accepted");
                    print!("{}", tsundere_core::dis::module(&m));
                    unsafe { tsundere_core::fuzz::undo(&mut m, change) };
                    std::process::exit(0);
                }
                change.keep();
                let uncaught = tsundere_vm::shared::run_module(&ctx, m).err();
                if let Some(e) = &uncaught {
                    eprintln!("Uncaught {e}");
                }
                drop(ctx);
                drop(engine);
                std::process::exit(if uncaught.is_some() { 1 } else { 0 });
            }
            _ => {
                eprintln!("usage: tsun-dev fuzz-scan <file> <first seed> <count> | tsun-dev fuzz-run <file> <seed> | tsun-dev fuzz-show <file> <seed>");
                std::process::exit(2);
            }
        }
    }
}

/// The `mem-limit` build: the process ends (exit code 3) when it has more than `TSUN_MAX_MB`
/// megabytes allocated. For running programs nobody vetted (test262) many at a time: a test
/// that allocates without bound must not take the machine with it.
#[cfg(feature = "mem-limit")]
mod limit {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Limited;
    static USED: AtomicUsize = AtomicUsize::new(0);
    static MAX: AtomicUsize = AtomicUsize::new(usize::MAX);

    pub fn init() {
        if let Some(mb) = std::env::var("TSUN_MAX_MB").ok().and_then(|s| s.parse::<usize>().ok()) {
            MAX.store(mb << 20, Ordering::Relaxed);
        }
    }

    fn charge(size: usize) {
        if USED.fetch_add(size, Ordering::Relaxed) + size > MAX.load(Ordering::Relaxed) {
            // The limit is lifted first: the message is static, but the first use of stderr
            // allocates its lock on macOS (and what `exit` runs may allocate anywhere), and that
            // allocation would come back here and write again, until the stack ran out.
            MAX.store(usize::MAX, Ordering::Relaxed);
            use std::io::Write;
            let _ = std::io::stderr().write_all(b"tsun: over the memory limit (TSUN_MAX_MB)\n");
            std::process::exit(3);
        }
    }

    unsafe impl GlobalAlloc for Limited {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            charge(l.size());
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            USED.fetch_sub(l.size(), Ordering::Relaxed);
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
            if new > l.size() {
                charge(new - l.size());
            } else {
                USED.fetch_sub(l.size() - new, Ordering::Relaxed);
            }
            unsafe { System.realloc(p, l, new) }
        }
    }
}

#[cfg(feature = "mem-limit")]
#[global_allocator]
static ALLOC: limit::Limited = limit::Limited;
