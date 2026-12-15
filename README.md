# tsundere

[![crates.io](https://img.shields.io/crates/v/tsundere-vm.svg)](https://crates.io/crates/tsundere-vm)

> It's not like I wanted to run your TypeScript or anything.

A TypeScript interpreter in Rust, small enough to embed and strict about what it runs: a program
is compiled to bytecode, the bytecode is verified, and only then does anything execute. It reads
the types you declare instead of throwing them away, and with its JIT (`dere`, the half that
warms to the code it likes) the typed parts become machine code.

```ts
class Vec3 {                                        // typed fields: doubles in their slots
  x: f64 = 0; y: f64 = 0; z: f64 = 0
  constructor(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z }
  dot(o: Vec3): f64 { return this.x * o.x + this.y * o.y + this.z * o.z }   // doubles, unboxed
}
let hits: i32 = 0                                   // an int32, always
```

To TypeScript `f64` and `i32` are aliases of `number`, so the
same file type-checks with `tsc` and runs anywhere. Here they are promises the engine keeps for
you: a value it cannot prove a number is converted where it flows into the typed place (`+x`,
`x | 0`), never a compile error.

## How fast

Milliseconds, x64, lower is better
([all seventeen programs and the method](https://github.com/letary/tsundere/blob/main/docs/benchmarks.md)):

| | tsundere | with&nbsp;`dere` | QuickJS | Hermes | V8,&nbsp;no&nbsp;JIT | V8 |
|---|---|---|---|---|---|---|
| `mandelbrot`: doubles in loops (typed) | 84 | 15 | 360 | 87 | 251 | 14 |
| `particles`: typed fields in place (typed) | 151 | 27 | 421 | 154 | 364 | 16 |
| `vecmath`: a new vector per operation (typed) | 143 | 96 | 779 | 225 | 333 | 17 |
| `classes`: plain JavaScript, no types | 183 | | 523 | 243 | 233 | 15 |

Among interpreters it is the fast one: 1.3 to 5.4 times QuickJS and 1.02 to 2.2 times Hermes on
every program of the suite. Hermes comes closest where it is told nothing: its compiler finds the
numbers itself, and `mandelbrot` without its types runs in 153 ms here and 87 on Hermes.
Against V8's JIT it mostly is not, and it does not pretend otherwise: `dere` compiles only code
that declares its types. Nor does the engine inline a method or remove an object: that is the
bundler's work, and through [chisel](https://github.com/letary/chisel) `vecmath` runs in 39 ms
interpreted and 24 with `dere`.

## Run a project

[`tsun`](https://github.com/den59k/tsun) is the command line built on this engine: it links a
project's modules with [chisel](https://github.com/letary/chisel) (the engine itself has no
`import`) and runs them. Binaries are on its
[releases](https://github.com/den59k/tsun/releases) page.

## Embed it in Rust

The library is [`tsundere-vm`](https://crates.io/crates/tsundere-vm). It needs **nightly Rust**
(the interpreter's dispatch is guaranteed tail calls), pinned in your project; on any other
compiler the build stops at once and says what to add.

```toml
# rust-toolchain.toml
[toolchain]
channel = "nightly-2026-11-18"

# Cargo.toml
[dependencies]
tsundere-vm = "0.1"
```

```rust
use tsundere_vm::{Engine, Program, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A build compiles the program once, to a verified bytecode file.
    let program = tsundere_vm::compile(&std::fs::read_to_string("app.ts")?, "app.ts")?;
    std::fs::write("app.tsb", program.as_bytes())?;

    // A host loads it (verified again: nothing in a file is trusted) and runs it.
    let engine = Engine::new()?;
    let ctx = engine.context();
    let log = ctx.function("log", |text: &str| println!("{text}"));   // a Rust closure, typed
    ctx.global().set(&ctx, "log", log)?;
    ctx.run(&Program::from_bytes(&std::fs::read("app.tsb")?)?)?;

    // Then it calls what the program left on the global object.
    let update = ctx.global().get(&ctx, "update")?;
    update.call(&ctx, &Value::undefined(), &[Value::from(0.016)])?;
    Ok(())
}
```

Native functions are Rust closures with typed parameters, host classes are JS objects that own a
Rust value and drop it exactly once, typed arrays are lent as slices, and what a program throws
comes back as an error with its stack. The tutorial and every rule are in the
[crate's documentation](https://docs.rs/tsundere-vm); the design is in
[docs/embedding.md](https://github.com/letary/tsundere/blob/main/docs/embedding.md).

| Feature | What it adds |
|---|---|
| `compiler` (default) | `compile` and `Context::eval`. Without it the library only runs bytecode files and links no parser: 1.9 MB instead of 3.9 |
| `dere` | the JIT (Cranelift), on x86-64 and arm64; `TSUN_DERE=0` leaves it off at run time |
| `bundler` | a bundler's SWC tree and the types it collected, compiled to a file |

A host that is not written in Rust uses the C API (`crates/capi`, `tsundere.h`).

## What it refuses

It is a language engine for programs compiled ahead, not a browser and not node:

- **No modules at run time**: a bundler links the program first (`tsun` does). A host's own
  functions are the exception: `import { draw } from "host:gl"`.
- **No code from text**: `eval` and `Function(text)` throw.
- **Strict mode only.**
- **No host APIs**: timers, `fetch`, `TextEncoder` are the host's to provide. No `Intl`, no
  `SharedArrayBuffer`.
- **One engine per process**, one thread at a time; a bytecode file runs on the version that
  wrote it.

The [full list, with why and what to do instead](https://docs.rs/tsundere-vm/latest/tsundere_vm/limits/).

## Conformance

[test262](https://github.com/tc39/test262): 34,178 of 36,231 tests pass, 94.3 % of the scope the
engine means to cover (December 2026). Outside the scope on purpose: sloppy mode, modules, code
from text, shared memory, Temporal, decorators.

## Versions

0.x: the embedding API may still change. One version for every crate; a change of the bytecode
file's format is a new minor version, and a patch version reads the files of its minor version.

## How it is built

[The language](https://github.com/letary/tsundere/blob/main/docs/language.md) (declared types,
typed fields, inference),
[values](https://github.com/letary/tsundere/blob/main/docs/values.md),
[objects](https://github.com/letary/tsundere/blob/main/docs/objects.md),
[bytecode and the verifier](https://github.com/letary/tsundere/blob/main/docs/bytecode.md),
[the interpreter](https://github.com/letary/tsundere/blob/main/docs/interpreter.md),
[the JIT](https://github.com/letary/tsundere/blob/main/docs/jit.md),
[host imports](https://github.com/letary/tsundere/blob/main/docs/host-imports.md),
[benchmarks](https://github.com/letary/tsundere/blob/main/docs/benchmarks.md).

Building, testing and releasing the engine:
[CONTRIBUTING.md](https://github.com/letary/tsundere/blob/main/CONTRIBUTING.md).

`TSUN_ATTITUDE=1` makes a refused bytecode file hear what the engine thinks of it.

## License

MIT
