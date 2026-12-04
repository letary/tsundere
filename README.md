# tsundere

> It's not like I wanted to run your TypeScript or anything.

A TypeScript interpreter in Rust: SWC's tree compiled to register bytecode, NaN-boxed values,
reference counting with a cycle collector, shapes and inline caches in the bytecode. Strict on
the outside (bytecode is verified before it runs, declared `f64` / `i32` types are enforced,
a file of another engine is refused), fast once it lets the code in.

How it is built, what was measured and what is open:
[ARCHITECTURE.md](https://github.com/letary/tsundere/blob/main/ARCHITECTURE.md).

> **Placeholder:** the link to the releases of `tsun`, the runner for TypeScript projects built on
> this engine, goes here.

## Use it from Rust

The library is [`tsundere-vm`](https://crates.io/crates/tsundere-vm). It builds on **nightly Rust
only**: the engine uses features stable Rust does not have yet (guaranteed tail calls for the
interpreter's dispatch among them), on the nightly pinned in the repository's
`rust-toolchain.toml` (`nightly-2026-11-18`). Pin the same in your project:

```toml
# rust-toolchain.toml
[toolchain]
channel = "nightly-2026-11-18"
```

```toml
# Cargo.toml
[dependencies]
tsundere-vm = "0.1"
```

## Embedding

An `Engine` is the VM with the builtins (`console`, `Math`, `JSON`, promises, typed arrays, ...);
programs run in a `Context` of it, a global object and builtins of its own; a `Value` is a JS
value the host owns, tied to its engine by a lifetime. A program is one script: a bundler has
linked its modules (the engine has no `import`).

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
  its type; `Err` throws. One that takes its arguments as they are is `function_untyped`. They
  may be re-entered (they call JS that calls them), so their state is in a `Cell` or a
  `RefCell`. A panic in one unwinds the JS below it as an exception and comes back to the host's
  call into the engine.
- **Host classes** (`ctx.class::<T>(name)`): JS objects that own a Rust `T`, dropped exactly once
  when JS and the host are done with the object: how a host hands out native resources with no
  `dispose()`. Methods and accessors on the class's prototype get the instance's `&T`.
- **Bytes**: ArrayBuffers and typed arrays made from a copy or (`unsafe`) over the host's memory
  with a release callback; their bytes lent to a closure while no JS runs.
- **Contexts** keep programs apart (what one does to `Array.prototype` the next does not see) over
  one heap: values pass between them. A `Persistent` keeps a value past its scope (a callback for
  later); `Engine::collect` frees cycles; `Engine::on_rejection` hears unhandled rejections.

The crate's documentation has the tutorial and every rule. `tsundere_vm::file` reads a bytecode
file without running it: `is_bytecode`, `fits`, `preamble`, `with_preamble`, `verify`,
`disassemble`, the format's `VERSION`.

| Feature | What it adds |
|---|---|
| `compiler` (default) | `compile` and `Context::eval` (a script run with no file between). Without it the library loads and runs bytecode files only and links no parser: what a device links when its programs are compiled elsewhere (about half the size). |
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

A declared type is proven when the program is compiled, never trusted: a value of another kind
flowing into it is a compile error, and `f64(x)` / `i32(x)` convert where the program means to.
Code that declares nothing stays ordinary JavaScript. The rules, and what the interpreter does
with them: [ARCHITECTURE.md](https://github.com/letary/tsundere/blob/main/ARCHITECTURE.md),
"Types".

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

## Working on the engine

The layout of the crates is in ARCHITECTURE.md ("Layout"). The repository's own tool for its tests
and benchmarks is `tsun-dev` (`crates/dev`, published nowhere): `tsun-dev run app.ts`,
`tsun-dev compile app.js -o app.tsb`, `tsun-dev dis <file>`, `tsun-dev verify <file>`.

```
cargo build --release                    # target/release/tsun-dev
cargo test
bun tests/run.ts                         # the test net: every case on every executor
bun tests/test262.ts ../test262          # test262, a checkout of it beside the repo
bun tests/capi.ts                        # the C API from C
bun bench/run.ts                         # the benchmarks, against QuickJS and others
```

The toolchain is the pinned nightly of `rust-toolchain.toml`. One cargo command at a time.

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

## License

MIT
