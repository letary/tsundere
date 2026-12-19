# Embedding

How a host uses the engine: the crates and their roles, the features, the embedding API's model,
native functions, and what happens when something goes wrong. The API itself, with every
signature, rule and example, is the crate's documentation
([`tsundere_vm`](https://docs.rs/tsundere-vm/latest/tsundere_vm/)); this page is the map.

## Crates

| Crate | Package | Role |
|---|---|---|
| `crates/vm` | `tsundere-vm` | **The library**, the one a program depends on and the only one that promises anything: compile, the bytecode file, the engine, contexts, values, native functions, host classes, the bundler's entry. Its `limits` module lists what the engine leaves out. |
| `crates/core` | `tsundere-core` | Values, the heap, atoms, shapes, the interpreter, the bytecode file and its verifier, the native contract |
| `crates/compiler` | `tsundere-compiler` | SWC's parse, scope analysis, the declared types and their checks, bytecode generation |
| `crates/builtins` | `tsundere-builtins` | Every builtin, written against the native contract only; `#![forbid(unsafe_code)]` |
| `crates/regexp` | `tsundere-regexp` | The regular expression engine behind `RegExp`; knows nothing of the VM, no `unsafe` |
| `crates/jit` | `tsundere-jit` | The Cranelift JIT ([jit.md](jit.md)); built only through a `dere` feature |
| `crates/capi` | `tsundere-capi` | The C API, `crates/capi/include/tsundere.h`: a static library or a DLL; not published, built from a checkout |
| `crates/dev` | `tsun-dev` | The repository's command line for its tests and benchmarks; not published |

Every crate has one version. The crates behind `tsundere-vm` are published only because it needs
them and promise nothing. `tsundere-vm`'s `shared` module (hidden from the documentation) is the
layer the Rust API and the C API both stand on.

## Features

| Feature | Of | What it adds |
|---|---|---|
| `compiler` (default) | `tsundere-vm`, `tsundere-capi` | `compile`, `Context::eval`, `tsun_compile`. Without it the library runs bytecode files only and links no parser: what a device links when its programs are compiled elsewhere. |
| `bundler` | `tsundere-vm` | `tsundere_vm::bundler`: a bundler's SWC tree and declared types to a file (`bytecode_tree`), and the strict `check` of its modules. A change of the SWC versions it takes is a new minor version. |
| `dere` | `tsundere-vm`, `tsundere-capi`, `tsun-dev` | the JIT; `TSUN_DERE=0` leaves it off at run time |
| `interop` | `tsundere-vm` | the door between this API and the C API on one VM, for a host moving from one to the other |
| `stats` | `tsundere-core`, `tsundere-capi`, `tsun-dev` | counts cells: `tsun-dev run --stats`, `tsun_cell_counts` |
| `profile`, `profile-ops`, `profile-pairs` | `tsundere-core`, `tsundere-vm`, `tsundere-capi` | a measuring build: counts calls and samples which function runs; `profile-ops` also which instruction, at a store and a count per instruction; `profile-pairs` also which instruction follows which ("A measuring build" below). Never in a shipped build |
| `loop-dispatch`, `no-ic` | `tsundere-core`, `tsun-dev` | the interpreter's comparison builds ([interpreter.md](interpreter.md), [objects.md](objects.md)) |
| `mem-limit`, `fuzz` | `tsun-dev` | the process ends past `TSUN_MAX_MB`; the verifier's fuzzer ([bytecode.md](bytecode.md)) |

Which build a host runs is `tsundere_vm::info()` (`tsun_engine_info`, `tsun_engine_info_text`):
the version, the bytecode format and opcode table's fingerprint (a file loads only when both
match), optimised or not, the dispatcher, the JIT (not built in, switched off, on, or unable to
start and why), whether it compiles source, and the diagnostic features above it was built with.
Its `Display` is one line, for a host to log when it starts:

```text
tsundere 0.5.2 (bytecode 16, opcodes 3d744c45), optimized, tail dispatch, JIT on, compiler on
```

### A measuring build

A host built with `profile` answers two questions about a frame, on stderr, from where the host
enters the VM:

- `TSUN_CALLS_LOG=1`: a line a second, `tsun calls/s: js N (compiled N), native N, host N`.
- `TSUN_SAMPLE=<µs>` (25 is a good period): which functions the time goes to. A thread reads, in
  bursts of 30 ms with 60 to 120 ms of sleep between, a word the engine keeps up to date with what
  runs: a JS function, a builtin, a host function (through the trampoline or its fast entry), the
  collector, or nothing of the VM's. A function's share of the samples is its time without its
  callees; a stack is walked at the next call or return after a sample, for the time with them;
  calls are counted exactly. Once a second the engine prints `tsun prof:` lines:

  | line | what |
  |---|---|
  | `dump N t S dt S samples N stacks N` | the dump's number, the time since the first, its length, the samples and the stacks in it |
  | `kinds outside N js N builtin N host N fast N native N gc N prof N pseudo N entry N switch N call N after N` | the samples by what ran (`outside`: no VM code; `prof`: the profiler's own work) |
  | `name KEY KIND NAME	WHERE` | a function the first time it shows: a JS function's real name, `#` its index, and `file:line:col` when the file carries positions |
  | `s KEY SELF STACKS CALLS ROOTS` | a function in this dump: samples it ran in, stacks it was on, its calls, stacks it was the outermost function of |
  | `r KEY N`, `rt KEY NS RUNS` | the samples and the timed wall time of the host's entries into JS, by the function entered: the check of the sampled split |
  | `c NATIVE CALLER N` | a native's stacks by the JS function that called it |
  | `pairs N`, `pair BEFORE NAME N` | a `profile-pairs` build only, every tenth dump: the instructions of those ten dumps, and how many times NAME ran right after BEFORE (the 400 most run) |
  | `op NAME SAMPLES N` | a `profile-ops` build only: the samples that fell in JS code while an instruction of this opcode ran, and how many of them ran |
  | `jit code N help N host N` | with `dere`: the samples that fell in compiled code's own machine code, in a helper of the VM it called, and in a host function it called itself |
  | `jf KEY N` | the samples in the machine code of the function KEY |
  | `jh NAME BELOW N` | the samples in a helper called for an instruction of this opcode, by what ran below it (`vm`: the helper itself; `builtin`, `host`, `gc`...: what it called) |
  | `js KEY PC NAME BELOW N` | the same by call site (the function and the instruction's pc), the 100 sites with the most samples |

  Measured on a game at 155 frames a second: the phases with sampling on stay within 3 % of an
  unprofiled run, and the sampled split of a frame agrees with the timed one within 2 %.

Compiled code (`dere`) calls JS and host functions itself, past these counts: take the
per-function profile with `TSUN_DERE=0`. What compiled code itself costs is in the `jit`, `jf`,
`jh` and `js` lines: it keeps two words up to date (its function, and the instruction whose
helper it called), a store or two around each call it makes. The time is wall time.

The engine builds on nightly Rust only (the pinned nightly of `rust-toolchain.toml`): the
interpreter's dispatch needs guaranteed tail calls. `tsundere-core`'s build script stops a build
on another compiler with that advice.

## The model

- **`Engine`**: the VM with the builtins. **One engine per process**: the runtime state (heap,
  atoms, shapes) is the process's, under a lock the engine holds for its life, so a second
  `Engine::new` fails with `Error::EngineExists`. It runs on one thread at a time; it moves whole
  with `Engine::adopt_thread` (`Handover` carries what is `!Send`).
- **`Engine::shared`** runs a closure with the process's shared engine on the calling thread, one
  call at a time: for users of a process that cannot pass an engine around (tests on threads of
  their own, two libraries). It is made at the first call and never dropped, so in a process
  that uses it `Engine::new` fails for good. `Engine::leak` gives `&'static` for a host that keeps
  its engine for the process's life.
- **`Context`**: a global object and builtins of its own over the engine's one heap. Programs run
  in a context; values pass between contexts.
- **`Program`**: a bytecode file, verified when loaded (`Program::from_bytes`) or made by
  `compile`; plain bytes that go anywhere. `Context::run` runs one; `Context::eval` compiles and
  runs source with no file between (its output is trusted, not verified). Compiling or loading on
  a thread other than the engine's waits for the engine.
- **`Value`**: a counted handle to a JS value, tied to its engine by a lifetime and `!Send`, so it
  can neither outlive the engine nor leave its thread. Reading what a value is runs no JS; what
  can (`get`, `set`, `call`, `to_string`) takes the context it runs in and returns the
  `Exception` JS threw. `Persistent` keeps a value past its scope.
- **Jobs**: promise reactions run when the host says (`Context::run_jobs`, `run_job`). The host
  queues its own with them, in one order (`Context::enqueue_job` of a function and its arguments,
  `enqueue_closure` of a Rust closure: a host's `queueMicrotask`; `tsun_enqueue_job`).
  `Engine::on_rejection` hears unhandled rejections. `Engine::collect` runs the cycle collector,
  `set_auto_collect` tunes when it runs by itself ([values.md](values.md)).

## Contexts

A JS function belongs to the context its program ran in, and reads that context's globals
whoever calls it (its frame's constants carry its module's context: `crates/core/src/context.rs`).
What the host runs of it (a call, a `new`, a getter, a setter or a conversion one of the host's
operations runs) runs in that context, whichever context the host names. A generator resumes in
its own context; a job runs in the context of the code that queued it.

What is left of the difference from JS: **a call from JS keeps the caller's context current**, so
what is made while a function of another context runs (an array literal, a closure, an error the
VM raises) has the caller's builtins, where JS would use the function's realm. Making every
function carry its realm would put a test on every call; the host this is for crosses contexts at
its entries only.

**Dropping a context** frees what the VM holds of it by count (its globals, its modules'
top-level values); its prototypes, code and shapes go at the next collection that finds nothing
of it left. Its functions become late callbacks: the host's call of one is refused
(`Value::context_id` with `Context::is_live` tells beforehand), its jobs are dropped, and called
from JS it reads no globals. The refusal is told without its text, to drop a late timer quietly:
`Exception::context_freed()` on the error of `Value::call` / `construct`,
`CallError::ContextGone` from `Callback::call`, `tsun_refusal(ctx) == TSUN_REFUSED_FREED` after
`tsun_call` / `tsun_construct` (`tsun_function_context` with `tsun_context_live` beforehand). Only
the refused call is marked: a refusal a native function throws on is an exception of the call that
ran it.

## Native functions

- **Typed** (`Context::function`): a `'static` Rust closure or `fn` of typed parameters
  (`|id: u32, xs: &[f32], name: Option<&str>|`). Each argument is converted by one rule of its
  type, JS's own conversions; the result is made by its type, and an `Err` is thrown. A typed
  array is lent (`&[f32]`, `&mut [u8]`, borrowed per buffer like a `RefCell`) or copied
  (`Vec<f32>`); a plain array is converted element by element (`List<f64>`). The function carries
  its signature as data (`Signature`). The tables of parameters and results are in the crate's
  documentation, "Typed functions".
- **`Context::function_with`** takes `FunctionOptions`: what a call with too few arguments gets
  (`Missing`), and `leaf`, a promise not to enter the engine while the closure runs, which the
  engine holds it to (an entry panics).
- **Untyped** (`Context::function_untyped`): the context, `this` and the arguments as they are.
- **`Callback<A, R>`**: a JS function kept for later, called with typed arguments and result; it
  answers distinctly when its context is gone.
- **Bridges** (`Context::bridge`): the host's functions a program imports by name (`import {
  setPosition } from "host:gl"`), each linked into a module slot when the program is loaded, with
  its declared signature checked against the function's and the bridge's level against the one the
  program needs; a typed call of one has no lookup and, from compiled code, no guard but the slot's
  presence ([host-imports.md](host-imports.md)). `Program::imports` and `file::imports` list what a
  program needs before it is loaded.
- **`Struct`**: a Rust type that is the value of a class of `f64` / `i32` fields
  ([language.md](language.md), "Typed fields"): a parameter reads its fields, a result makes an
  instance of the class the host names (`Context::struct_class`). Implemented by hand.
- **Host classes** (`Context::class::<T>`): JS objects that own a Rust `T`, dropped exactly once
  when JS and the host are done with the object: native resources with no `dispose()`. Methods and
  accessors get the instance's `&T`. `host_type!` declares `T` so that `&T` is a parameter of any
  typed function (an instance of any class of `T`).
- **Re-entrancy.** A native function may call JS that calls it again, so closures are `Fn` and the
  context's methods take `&self`: changing state lives in a `Cell` or a `RefCell`.
- **Bytes.** Buffers made from a copy or, `unsafe`, over the host's memory with a release
  callback; their bytes lent to a closure (`Value::with_bytes`) while no JS runs. Bytes never move
  while their buffer lives ([objects.md](objects.md), "Typed arrays and buffers").

Underneath, every host function is one native, the trampoline, that finds its `HostFn` (closure,
signature) in the callee slot of its call window (`crates/core/src/host.rs`).

## When things go wrong

`crates/vm/src/limits.rs`, "Memory" and "Internal errors", is the authoritative text.

| What | What happens |
|---|---|
| a script does not compile | `Error::Compile`, `<file>:<line>:<column>: <what>`; nothing ran |
| a file of another version, damaged or refused by the verifier | `Error::Load` with the reason; nothing ran |
| a program's host imports do not link (a function, a level, a typed function's other signature) | nothing ran: `Error::Link` from `eval` and `Context::link`, an `Exception` whose `link_error()` is `Some` from `run`, `TSUN_REFUSED_LINK` from `tsun_refusal` after `tsun_eval`; every problem listed (kind, bridge, function, line: `LinkError`, `tsun_link_problems`) and in the text |
| JS throws and nothing catches | `Error::Thrown(Exception)`, with its message and `stack` |
| a form the engine cannot represent | a TypeError or RangeError the program may catch |
| a size the program chose that the system refuses (a buffer, an array, a string) | the RangeError JS engines raise, the operation undone |
| a native function panics | the panic is caught at the trampoline, thrown into JS as an `Error` (the JS below unwinds, its `finally` blocks run), and resumed at the host's outermost call into the engine, even if JS caught the error |
| the engine's own small allocation is refused (a page, an object's slots, a shape) | the host's handler (`Engine::on_out_of_memory`, `tsun_set_out_of_memory_handler`) runs, then the process ends as on any Rust allocation failure |
| an internal error (a bug of the engine, or a rule of the API broken that the types cannot express) | a panic. Leaving the interpreter while JS runs leaves frames and counts behind, so **the engine is broken**: every call into it panics, dropping it frees nothing, and no other engine can be made in the process. A host built with `panic = "unwind"` catches it at its call into the engine and runs nothing of it again; under a native function's frame (`extern "C"`) and across the C API it aborts. |

A host value's `Drop` and an external buffer's release run while the engine frees, where nothing
can unwind: a panic there aborts. The workspace's release profile is `panic = "abort"`, where any
panic ends the process at once.

**No limits of its own.** The engine refuses nothing the system grants and has no time limit per
context or per engine; the only budget is the native stack's (`Engine::set_stack_budget`).
Programs nobody vetted run in a child process with the operating system's limits (`tsun-dev`'s
`mem-limit` feature does it through a global allocator that ends the process past `TSUN_MAX_MB`).

## The C API

`crates/capi`: `include/tsundere.h` (its comments are the documentation), a static library for a
program with no other Rust in it, a DLL for one that already links a Rust static library (two
copies of `std` collide at the link). Build it from a checkout: `cargo build --release -p
tsundere-capi` (`--features dere` for the JIT, `--no-default-features` without the compiler).

- A value is a 64-bit word (`tsun_value`) with **QuickJS's ownership rules**: a returned value is
  owned by the caller (`tsun_release`), an argument is borrowed unless it says it consumes.
- A throw returns `TSUN_EXCEPTION` with the value pending until `tsun_take_exception`; a function
  returning `int` returns -1. Where nothing ran, `tsun_refusal(ctx)` says why without the text:
  after `tsun_eval`, `TSUN_REFUSED_LOAD` (source that does not compile, a file refused) or
  `TSUN_REFUSED_LINK` (the host imports do not link; `tsun_link_problems` lists them); after
  `tsun_call` / `tsun_construct`, `TSUN_REFUSED_FREED` (a late callback); else `TSUN_RAN`.
- Everything takes a context. `tsun_new` makes the VM and gives its first context (NULL while
  another VM lives), `tsun_context_new` / `tsun_context_free` more of them, `tsun_free` the end.
- Native functions with data and a number (`tsun_function`), with a declared signature
  (`tsun_function_typed`: what an import is checked against, and a fast entry when its parameters
  are numbers and booleans and it reads no `this`), bridges (`tsun_bridge_set`,
  `tsun_bridge_level`) and a file's imports (`tsun_bytecode_imports`), getters (`tsun_define_getter`),
  classes with an opaque pointer and a finalizer (`tsun_class`, `tsun_host_object`,
  `tsun_opaque`), typed arrays over the host's memory (`tsun_typed_array_external`), source or a
  bytecode file evaluated by `tsun_eval`, files made with no VM by `tsun_compile`, jobs queued
  (`tsun_enqueue_job`) and run one by one (`tsun_run_job`), a rejection hook, `tsun_collect`.
- The value layout is part of the header, so a host tests a type or reads a number inline.
- A panic never crosses `extern "C"`: an internal error aborts after its message on stderr.

`bun tests/capi.ts` compiles a C host against the header, links the library and runs it.
