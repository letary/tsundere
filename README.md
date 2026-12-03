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

Compile a file to bytecode, and run it:

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let code = std::fs::read_to_string("app.ts")?;
    // TypeScript or JavaScript (by the name) to a bytecode file.
    let file = tsundere_vm::compile(&code, "app.ts")?;
    std::fs::write("app.tsb", &file)?;
    // A bytecode file is verified when it is loaded; a script's text is compiled first.
    tsundere_vm::run(&std::fs::read("app.tsb")?, "app.tsb")?;
    Ok(())
}
```

A program is one script: a bundler has linked its modules (the engine has no `import`). `run` is
provisional: it runs a program to its end with the engine's builtins (`print`, `console`,
`Math`, ...) and gives back only how it ended. The embedding API (globals and native functions of
the host's, calls into the program) is not there yet. `tsundere_vm::file` reads a bytecode file
without running it: `is_bytecode`, `fits`, `preamble`, `with_preamble`, `verify`, `disassemble`,
the format's `VERSION`.

| Feature | What it adds |
|---|---|
| `compiler` (default) | `compile`, and `run` of text. Without it the library loads and runs bytecode files only and links no parser: what a device links when its programs are compiled elsewhere (about half the size). |
| `bundler` | `tsundere_vm::bundler`: a bundler's SWC tree and the declared types it collected, compiled to a file whose stacks name the source files, lines and real function names (`bytecode_tree`), and the check of its modules (`check`). Its tree is SWC's `swc_ecma_ast` 31 / `swc_common` 28, the versions `swc_core` 85 resolves, re-exported as `tsundere_vm::bundler::swc_ecma_ast` / `swc_common`. |
| `dere` | `run` compiles the functions with typed code to machine code with Cranelift (the JIT, the half of the engine that warms to the code it likes); `TSUN_DERE=0` leaves it off at run time. |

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

[test262](https://github.com/tc39/test262): **33,104 of 35,141 tests pass, 94.2 %** of the scope
the engine means to cover (December 2026).

The scope is fixed in `tests/test262.ts`, so the number moves only with the engine. Outside it,
on purpose, and not run:

- sloppy mode: every program is strict;
- modules: a bundler links the program before the engine sees it;
- code from text at run time (`eval`, `Function(text)`): the engine runs what a compiler made
  ahead;
- the features listed as `OUT_OF_SCOPE` there: shared memory and `Atomics`, BigInt, Temporal,
  decorators, several realms, the proposals not in the language yet.

That is 12,587 of the suite's 47,728 tests.

What still fails inside the scope: array elements that are accessors or not writable, some
Proxy invariants, the global object as `this`, a part of the early errors.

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
