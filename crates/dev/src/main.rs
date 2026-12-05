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
//! (`TSUN_DERE_LOG`, `TSUN_DERE_CLIF`, `TSUN_DERE_FUEL`) are listed in crates/jit.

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
                let mut m = compile(path);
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
                let mut vm = Vm::new(&REALM);
                let uncaught = vm.run_module(m).and_then(|()| vm.run_jobs()).err();
                if let Some(e) = &uncaught {
                    eprintln!("Uncaught {e}");
                }
                drop(vm);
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
            // No allocation from here: the message is static.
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
