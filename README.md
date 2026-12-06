# tsundere

> It's not like I wanted to run your TypeScript or anything.

A TypeScript interpreter in Rust: SWC's tree compiled to register bytecode, NaN-boxed values,
reference counting with a cycle collector, shapes and inline caches in the bytecode. Strict on
the outside (bytecode is verified before it runs, declared `f64` / `i32` types are enforced,
a file of another engine is refused), fast once it lets the code in.

How it is built and what was measured, in [`docs/`](https://github.com/letary/tsundere/tree/main/docs):
[the language](https://github.com/letary/tsundere/blob/main/docs/language.md),
[embedding](https://github.com/letary/tsundere/blob/main/docs/embedding.md),
[values](https://github.com/letary/tsundere/blob/main/docs/values.md),
[objects](https://github.com/letary/tsundere/blob/main/docs/objects.md),
[bytecode](https://github.com/letary/tsundere/blob/main/docs/bytecode.md),
[the interpreter](https://github.com/letary/tsundere/blob/main/docs/interpreter.md),
[the JIT](https://github.com/letary/tsundere/blob/main/docs/jit.md),
[benchmarks](https://github.com/letary/tsundere/blob/main/docs/benchmarks.md).

> **Placeholder:** the link to the releases of `tsun`, the runner for TypeScript projects built on
> this engine, goes here.

## Use it from Rust

The library is [`tsundere-vm`](https://crates.io/crates/tsundere-vm). It builds on **nightly Rust
only, `nightly-2026-11-18`**: the engine uses features stable Rust does not have yet (guaranteed
tail calls for the interpreter's dispatch among them), and the `rust-toolchain.toml` of a
dependency does not choose your compiler. Pin the same nightly in your project:

```toml
# rust-toolchain.toml, beside your Cargo.toml
[toolchain]
channel = "nightly-2026-11-18"
```

```toml
# Cargo.toml
[dependencies]
tsundere-vm = "0.1"
```

On stable Rust or an older nightly the build stops before anything compiles, with that advice:

```text
error: tsundere-core@0.1.0: tsundere needs nightly Rust (nightly-2026-11-18): it uses features stable Rust does not have yet, guaranteed tail calls among them. This compiler is rustc 1.95.0 (2026-04-14).
error: tsundere-core@0.1.0: Pin it in a rust-toolchain.toml beside your Cargo.toml (a dependency's own does not apply to your build):
error: tsundere-core@0.1.0:     [toolchain]
error: tsundere-core@0.1.0:     channel = "nightly-2026-11-18"
```

A newer nightly builds it, with no promise (the unstable features can change): checked through
`nightly-2026-12-04`.

Before "X does not work": [what the engine leaves out, and why](https://docs.rs/tsundere-vm/latest/tsundere_vm/limits/)
(also below).

## Embedding

An `Engine` is the VM with the builtins (`console`, `Math`, `JSON`, promises, typed arrays, ...);
programs run in a `Context` of it, a global object and builtins of its own; a `Value` is a JS
value the host owns, tied to its engine by a lifetime. A program is one script: a bundler has
linked its modules (the engine has no `import` but the host's functions':
[docs/host-imports.md](docs/host-imports.md)).

```rust
use tsundere_vm::{Engine, Program, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A build compiles the program once: TypeScript or JavaScript (by the name) to a bytecode
    // file, verified.
    let program = tsundere_vm::compile(&std::fs::read_to_string("app.ts")?, "app.ts")?;
    std::fs::write("app.tsb", program.as_bytes())?;

    // A host loads it (verified again: nothing in a file is trusted) and runs it in a context,
    // with functions of its own on the global object.
    let program = Program::from_bytes(&std::fs::read("app.tsb")?)?;
    let engine = Engine::new()?;
    let ctx = engine.context();
    // A typed function: its arguments converted by their types, its signature kept as data.
    let log = ctx.function("log", |text: &str| println!("{text}"));
    ctx.global().set(&ctx, "log", log)?;
    ctx.run(&program)?;
    ctx.run_jobs()?; // promise reactions run when the host says

    // Then the host calls what the program left on the global object.
    let update = ctx.global().get(&ctx, "update")?;
    update.call(&ctx, &Value::undefined(), &[Value::from(0.016)])?;
    Ok(())
}
```

- **Values** are counted references: `clone` is one more owner, dropping one less. They cannot
  outlive their engine nor leave its thread; one engine exists in a process at a time. Reading
  what a value is runs no JS; what can run JS (`get`, `set`, `call`, `to_string`, ...) takes the
  context it runs in and fails with the `Exception` JS threw, with its message and its stack.
- **Native functions** are `'static` Rust closures of typed parameters (`|id: u32, xs: &[f32],
  name: Option<&str>|`), each argument converted by one documented rule and the result made by
  its type; `Err` throws. A typed array is lent (`&[f32]`, `&mut [u8]`) or copied (`Vec<f32>`),
  a plain array converted element by element (`List<f64>`), both ways. One that takes its
  arguments as they are is `function_untyped`. They may be re-entered (they call JS that calls
  them), so their state is in a `Cell` or a `RefCell`. A panic in one unwinds the JS below it as
  an exception and comes back to the host's call into the engine.
- **Host classes** (`ctx.class::<T>(name)`): JS objects that own a Rust `T`, dropped exactly once
  when JS and the host are done with the object: how a host hands out native resources with no
  `dispose()`. Methods and accessors on the class's prototype get the instance's `&T`.
- **Bytes**: ArrayBuffers and typed arrays made from a copy or (`unsafe`) over the host's memory
  with a release callback; their bytes lent to a closure while no JS runs (values are still made
  and their properties defined, `Value::define`, meanwhile).
- **Contexts** keep programs apart (what one does to `Array.prototype` the next does not see) over
  one heap: values pass between them. A `Persistent` keeps a value past its scope (a callback for
  later); `Engine::collect` frees cycles; `Engine::on_rejection` hears unhandled rejections.
- **One engine per process**, run by one thread at a time (`Engine::adopt_thread` moves it).
  Users of a process that cannot pass one engine around share the process's: `Engine::shared`
  runs a closure with it on the calling thread, one call at a time, made at the first call and
  kept for the process.

### Writing tests

`cargo test` runs a binary's tests on threads of one process, where a second `Engine::new` fails
while the first lives. Each test takes a turn of the shared engine and makes its own context:

```rust
#[test]
fn adds() -> Result<(), Box<dyn std::error::Error>> {
    tsundere_vm::Engine::shared(|engine| {
        let ctx = engine.context();
        ctx.eval("globalThis.sum = 1 + 2;", "test.js")?;
        assert_eq!(ctx.global().get(&ctx, "sum")?.as_number(), Some(3.0));
        Ok(())
    })?
}
```

Nothing of a turn (a context, a value) outlives it, so no test sees another's globals; programs
compiled outside a turn run in any. The shared engine is never dropped: in a test binary that uses
it `Engine::new` fails, so a test that needs an engine of its own goes in a file of its own.

The crate's documentation has the tutorial and every rule. `tsundere_vm::file` reads a bytecode
file without running it: `is_bytecode`, `fits`, `preamble`, `with_preamble`, `verify`,
`disassemble`, the format's `VERSION`.

| Feature | What it adds |
|---|---|
| `compiler` (default) | `compile` and `Context::eval` (a script run with no file between). Without it (`default-features = false`) the library loads and runs bytecode files only and links no parser (no SWC: 44 crates in its tree instead of 123): what a device links when its programs are compiled elsewhere. The crate's `examples/run`, a clean release build (x64, 8 jobs): 3.9 MB built in 49 to 67 s with the compiler, 1.9 MB in 18 to 19 s without (two runs). |
| `bundler` | `tsundere_vm::bundler`: a bundler's SWC tree and the declared types it collected, compiled to a file whose stacks name the source files, lines and real function names (`bytecode_tree`), and the check of its modules (`check`). Its tree is SWC's `swc_ecma_ast` 31 / `swc_common` 28, the versions `swc_core` 85 resolves, re-exported as `tsundere_vm::bundler::swc_ecma_ast` / `swc_common`. |
| `dere` | The engine compiles the functions with typed code to machine code with Cranelift (the JIT, the half of the engine that warms to the code it likes); `TSUN_DERE=0` leaves it off at run time. |

The other crates (`tsundere-core`, `-compiler`, `-builtins`, `-regexp`, `-jit`) are published only
because the library needs them. They are internal to it and promise nothing.

## Declared types

To TypeScript `f64` and `i32` are aliases of `number` (`type f64 = number`), and `Struct` an empty
interface; the engine reads them:

```ts
function lerp(a: f64, b: f64, t: f64): f64 { return a + (b - a) * t }   // doubles, unboxed

let hits: i32 = 0                                                       // an int32, always
hits = i32(hits + 1)                       // `hits + 1` can overflow: an f64, which `hits` refuses

class Vec3 implements Struct {                                          // one layout for life
  x: f64; y: f64; z: f64
  constructor(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z }
}

const samples: f64[] = [0.5, 1, 2]                                      // a dense array of doubles
```

They make code faster, and with the JIT (the `dere` feature) much faster. Milliseconds on x64
(Windows, December 2026; the benchmark suite and how to run it:
[docs/benchmarks.md](https://github.com/letary/tsundere/blob/main/docs/benchmarks.md)):

| | untyped | typed, interpreted | typed, compiled (`dere`) | node (V8's JIT) |
|---|---|---|---|---|
| Mandelbrot (`f64` locals) | 154.2 | 85.2 | 13.8 | 13.5 |
| N-body over a `Body` struct class (`f64` locals) | 95.6 | 86.1 | 24.2 | 6.3 |
| a `Mat4` (`m: f64[]`): invert, invert, translate, determinant | 123.2 | 96.8 | 69.0 | 6 |
| 1,000 vectors × 300 steps of method calls, `Vec3` a struct class | 180 | 90 | | |

When a value does not match:

- **A typed variable, parameter or result** is proven when the program is compiled, never
  trusted: a flow the compiler cannot prove (a value read from an object, `JSON.parse`'s result)
  is a compile error at its place that names the fix, `f64(x)` / `i32(x)`. `i32` arithmetic that
  can overflow is an `f64` unless wrapped, `i32(a + b)`. A function used as a value (a method, an
  arrow, what the host calls) converts its typed parameters on entry, as the gates do.
- **Struct fields and dense array elements** are predictions behind a guard: anything else takes
  the code as written, with the same result. Every store converts (`v.x = "2.5"` stores 2.5);
  adding a property to a struct instance is a TypeError, and so is a write that would leave a hole
  in a dense array.
- **The gates** never fail: `f64(x)` is `+x`, `i32(x)` is `x | 0`.

A `.ts` source compiled by `compile` or `Context::eval` needs no declaration of these names; a
project that type-checks with `tsc` declares them (the engine accepts and ignores it):

```ts
type f64 = number
type i32 = number
interface Struct {}
declare function f64(x: unknown): f64
declare function i32(x: unknown): i32
```

With `dere`, a function at least a tenth typed is compiled with Cranelift at a call: at its first
one when it has a loop, else at its second (a function called once, as start-up code is, is not
compiled); the rest stays interpreted (untyped code gains nothing compiled). It runs on x86-64
(Windows, Linux) and arm64 (Android, macOS); iOS never has it; `TSUN_DERE=0` leaves it off at run
time. The crate's documentation, "Declared types", has the rules with an example;
[docs/language.md](https://github.com/letary/tsundere/blob/main/docs/language.md) ("Declared
types") and [docs/jit.md](https://github.com/letary/tsundere/blob/main/docs/jit.md), how they
are built.

## Versions

One version for every crate. A bytecode file belongs to the engine that wrote it: it carries the
format's version and a fingerprint of the opcode table, and another engine refuses it, so a host
and the compiler that feeds it are built from the same version. **A change of the file's format is
a new minor version**, as is a change of the SWC versions the `bundler` feature takes; a patch
version reads the files of its minor version.

## Conformance

[test262](https://github.com/tc39/test262): **34,141 of 36,231 tests pass, 94.2 %** of the scope
the engine means to cover (December 2026).

The scope is fixed in `tests/test262.ts`, so the number moves only with the engine. Outside it,
on purpose, and not run:

- sloppy mode: every program is strict;
- modules: a bundler links the program before the engine sees it;
- code from text at run time (`eval`, `Function(text)`): the engine runs what a compiler made
  ahead;
- the features listed as `OUT_OF_SCOPE` there: shared memory and `Atomics`, Temporal,
  decorators, several realms, the proposals not in the language yet.

That is 11,497 of the suite's 47,728 tests.

What still fails inside the scope: array elements that are accessors or not writable, some
Proxy invariants, the global object as `this`, detached buffers, a part of the early errors.

## What is not there

Each checked against the engine; the [crate's documentation](https://docs.rs/tsundere-vm/latest/tsundere_vm/limits/)
has why and what to do instead.

- **Modules** (`import`, `export`, `import()`, top-level `await`): a compile error, but for a
  host's functions (`import { f } from "host:gl"`). Bundle to one script first (esbuild
  `--format=iife`, or the `bundler` feature with an SWC tree).
- **Code from text**: `eval(text)` and `Function(text)` throw. The host compiles with
  `Context::eval`.
- **Sloppy mode**: every program is strict (`with`, octal literals: compile errors). Assigning a
  global the program does not declare is a compile error even when the host defined it: write
  `globalThis.x = v`.
- **`Intl`** and locale data; **`SharedArrayBuffer` / `Atomics`**; Temporal, `ShadowRealm`,
  decorators, `using`, `Float16Array`, resizable or transferred (detached) buffers,
  `structuredClone`, `FinalizationRegistry`, `RegExp.$1`; `debugger`; a function's source text.
- **Host APIs** (`setTimeout`, `queueMicrotask`, `TextEncoder`, `fetch`, `URL`, `process`): not the
  engine's; the host provides them as native functions. `Date` is in UTC; `Math.random` has a fixed
  seed (replace it).
- **Forms the engine cannot represent** throw an error that says so (`... is not supported by
  this engine`), which the program may catch: an accessor or a non-default attribute on an array
  element, an array's `length` made read-only alone (TypeError), more than 2^24 holes added at
  once, an `i32` loop counter stepped past the int32 range (RangeError). Nothing a program does
  ends the process: a buffer, an array or a string the system has no memory for is a RangeError
  too; only an internal error of the engine (a panic) and its own small allocations failing
  (`Engine::on_out_of_memory`) do.
- **The embedding**: one engine per process (`Engine::shared` for tests and libraries), one thread
  at a time, no memory or time limit per context (a child process with the system's limits), a
  bytecode file runs only on the version that wrote it, 64-bit targets only tested.

## Working on the engine

The crates and their roles are in
[docs/embedding.md](https://github.com/letary/tsundere/blob/main/docs/embedding.md) ("Crates").
The repository's own tool for its tests and benchmarks is `tsun-dev` (`crates/dev`, published
nowhere): `tsun-dev run app.ts`, `tsun-dev compile app.js -o app.tsb`, `tsun-dev dis <file>`,
`tsun-dev verify <file>`.

```
cargo build --release                    # target/release/tsun-dev
cargo test
bun tests/run.ts                         # the test net: every case on every executor
bun tests/test262.ts ../test262          # test262, a checkout of it beside the repo
bun tests/capi.ts                        # the C API from C
bun bench/run.ts                         # the benchmarks, against QuickJS and others
```

The other builds the scripts look for (the test net's executors, which `tests/run.ts` lists and
skips when their binary is missing; test262's; the fuzzer's):

```
cargo build --release -p tsun-dev --features loop-dispatch  --target-dir target/loop
cargo build --release -p tsun-dev --features stats          --target-dir target/stats
cargo build --release -p tsun-dev --features dere           --target-dir target/jit
cargo build --release -p tsun-dev --features dere,stats     --target-dir target/jit-stats
cargo build --release -p tsun-dev --features mem-limit      --target-dir target/limit   # test262
cargo build --release -p tsun-dev --features mem-limit,fuzz --target-dir target/fuzz    # bun tests/verify-fuzz.ts
```

The toolchain is the pinned nightly of `rust-toolchain.toml`. One cargo command at a time in a
target directory (`tests/check.sh` runs its builds at once, each in its own).

| Name | What it is |
|---|---|
| `tsun-dev` | The repository's command line for its tests and benchmarks. |
| `tsun` | The engine's short prefix: the C API's functions (`tsun_eval`; the header is `tsundere.h`), the environment variables (`TSUN_VERIFY=1`), the messages (`tsun: ...`). |
| `dere` | The cargo feature that links the Cranelift JIT for typed functions; `TSUN_DERE=0` switches it off at run time. |
| `.tsb` | A bytecode file. The extension is a convention: a file is known by its first bytes (`\0tsu`). |
| `tsundere-vm` | The library (`crates/vm`). Behind it: `tsundere-core` (values, objects, the interpreter, the file, the verifier), `-compiler`, `-builtins`, `-regexp`, `-jit`. |
| `tsundere-capi` | The C API (`crates/capi`, `include/tsundere.h`): a static library or a DLL for a host that is not written in Rust, built from a checkout (`cargo build --release -p tsundere-capi`; `--features dere` links the JIT). |

`TSUN_ATTITUDE=1` makes a refused bytecode file hear what the engine thinks of it. The plain
message still follows.

### Checking a change

`tests/check.sh` builds what a level needs and runs its checks, a line per step in the summary and
each step's output in `target/check/`; it exits with 1 when any step failed.

```
tests/check.sh quick                                  # while working
tests/check.sh accept --t262-base <file> [--fuzz]     # before a branch is merged
tests/check.sh release --t262-base <file>             # before commits are handed over for a push
```

| Level | When | What | From nothing | After a one-line edit of crates/core |
|---|---|---|---|---|
| `quick` | while working | the default and `dere` builds; the net on the 11 executors they give | 1.5 min | 25–40 s |
| `accept` | before a branch is merged | the six builds and test262's at once; then, at once: the net on all 15 executors, `cargo test` (and tsundere-vm's with `dere`), `tests/capi.ts`, test262; `--fuzz`: a sample of the fuzzer, every 8th change the verifier accepts | 5.5 min | 1.5–2.5 min, 3 min with `--fuzz` |
| `release` | before a push; after a change of the verifier or of the file's format | all of accept in the release profile, the whole fuzzer, then the benchmarks alone | 57 min | 57 min |

The times are of a 24-thread machine (Ryzen 9 9900X, Windows). The same checks one after another
in the release profile take 22–24 minutes for accept's part, the fuzzer 53 more. In `release` the
fuzzer is 54 of the 57 minutes; everything else runs beside it.

`quick` and `accept` build in the `check-fast` profile (Cargo.toml): the release profile's
settings (opt-level 3, `panic = "abort"`, no debug assertions) without the whole-program LTO, in
16 codegen units, built incrementally. The net gives the same results on it as on the release
builds, at the same speed; the builds are under `target/.../check-fast/`, and the scripts of
`tests/` take them with `TSUN_CARGO_PROFILE=check-fast`. What only `release` sees: the release
builds themselves (what LTO across the crates does to the code), the fuzzer's other 7 of 8
accepted changes, and the benchmarks.

The test262 baseline is a result file of an earlier run: `target/check/t262.txt`, which accept
and release leave, or `bun tests/test262.ts ../test262 --out <file>` on the main branch. A test
whose outcome differs is run again alone once the other steps are done (under their load a test
can reach the time limit), and the check fails when it still differs. Without a baseline the step
reports the totals. `bun tests/test262-diff.ts <before> <after>` compares two result files.

### Releasing

`bash scripts/release.sh [version] [--dry-run]` publishes the six crates to crates.io, each after
the ones it depends on, from a clean `main` that GitHub has: it runs the acceptance check, builds
every crate from the archive crates.io will get, publishes, then tags the commit (`v0.1.0`) and
pushes the tag. `--dry-run` does all the checks and publishes nothing. A version is published once;
a change of the bytecode file's format is the next minor version ("Versions", above).

## License

MIT
