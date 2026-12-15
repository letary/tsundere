# Host imports

How a program calls its host's functions by import, as WebAssembly does: the program names what it
needs, the engine links each name to the host's function once, when the program is loaded, and a
call goes through a module slot with no lookup. The old way, a function on a global object
(`_creator.setPosition(id, x, y, z)`), stays as it was.

```ts
import { setPosition, getLayer } from "host:gl";
setPosition(id, x, y, z);
if (getLayer) getLayer(id); // an optional import the host may lack
```

## The program

- **`host:<bridge>` is no file.** Each name imported from it (`import { a, b as c }`) is a function
  of the host's bridge `<bridge>` (1 to 255 bytes), bound to an immutable module slot (assigning
  it is a compile error). Only named imports: a default or namespace import of a bridge is a
  compile error, and any other specifier stays the error it was (a bundler resolves those). One
  function imported under two names is one import.
- **Declarations** say what the program expects of each function: its signature, whether it is
  optional, and the least level of each bridge. A bundler passes them through the compile API
  (`tsundere_vm::bundler::Options::host`, `HostImports`; `check_with` for the check of a module as
  written). Without one, an ambient module of the same TypeScript source declares them:

```ts
declare module "host:gl" {
  type Level = 3;                                   // the least level of the bridge
  function setPosition(id: u32, x: f32, y: f32, z: f32): void;
  const getLayer: ((id: u32) => u32) | undefined;  // optional: the host may lack it
}
```

  The types read as the host's: `f64` / `number`, `f32`, `i32`, `u32`, `i16`, `u16`, `i8`, `u8`,
  `i64`, `u64`, `boolean`, `string`, a typed array's class, a function type, `void` as a result;
  anything else is a value the program does not describe. `x?:` or a union with `undefined` /
  `null` makes a parameter optional (a result: one that may be null). A function nobody declares
  is required and has no signature. The bundler's declaration of a function overrides the source's
  (`compile/host.rs`).

## The table

A module carries an import table (`tsundere_core::imports::Imports`): the bridges it names, each
with its least level, and the functions it imports, each with its bridge, its name, its declared
signature (`ImportSig`: `host::TypeDesc`s of the kinds a program can declare, `imports::DECLARED`)
or none, and whether it is optional. Each import is the type of exactly one module slot,
`SlotTy::Host(i)`.

In a bytecode file the table is the **host section**, right after the preamble and readable
without the rest (`bytecode`, its module comment): `tsundere_vm::file::imports`,
`Program::imports` and the C API's `tsun_bytecode_imports` list what a program needs before
anything is loaded, so a host can leave an engine the program does not use unstarted. The slot
table names an import's slot as type 4 and its index. The format's `VERSION` changed with the
layout (to 9), the opcode table's fingerprint with `CallI`.

The verifier (`verify.rs`) refuses a table a compiler would not make (an empty or repeated name, a
bridge index past the bridges, a function imported twice, a declared type that is no declared
kind, a rest that is not last), an import that is the type of no slot or of two, a slot of an
import past the table, a `SetMod` of an import's slot, and a `CallI` whose slot is no import, whose
import's signature is no typed call's, whose mode word says another count of arguments or another
representation of the result than the signature's (or any value), or whose arguments are not of
their representations.

## The link

`Vm::load` links a module's imports in the context it is loaded in, before anything of it is made
(`Vm::link`), against the bridges the host gave that context:

- a bridge the program needs at a level the host's is below: `gl: level 3 needed, the host has 2`
  (or `the host has no such bridge`, for a level above 0);
- a required function the bridge lacks: `gl.setPosition: the host has no such function`;
- a declared signature the host's function, which declares one, does not match:
  `gl.getMatrix: declared (u32, Float32Array) -> void, the host has (u32) -> f64`;
- an optional function the bridge lacks: no problem; its slot holds undefined.

What links, by what the program declares of a function and what the host's function is:

| the program | the host's function | the link |
|---|---|---|
| no signature (JavaScript, or a function nobody declares) | any | links |
| a signature | typed, the same signature (below) | links |
| a signature | typed, another signature | `declared ..., the host has ...` |
| a signature | untyped (`function_untyped`, `tsun_function`, a builtin) | links: the host converts its arguments, a typed call checks the result |
| anything required | none | `the host has no such function` |
| anything optional | none | links; the slot holds undefined |

So a host may give its functions signatures one at a time: a program that declares a function's
signature links both to a host whose function has that signature and to one from before, whose
function is still untyped.

Every problem of one load is collected into one error, a line each (`the program does not link to
its host:` and the lines). The module is not kept and nothing of it runs; the engine goes on. A
slot the link filled holds that function until its context is freed; nothing writes it.

**The mark.** A host tells "this program never started: it does not link" from a program's throw
without reading the text, and has the problems as a list (`imports::LinkError`: each
`LinkProblem` its kind, `Level` / `Missing` / `Signature`, its bridge, its function, none for a
level, and its line), on every surface:

| surface | what it answers |
|---|---|
| `Context::link(&program)` (beforehand) | `Err(Error::Link(e))`, `e.problems` |
| `Context::eval(source, name)` | `Err(Error::Link(e))`, as for a script that does not compile: nothing was thrown |
| `Context::run(&program)` | an `Exception` whose `link_error()` is `Some(&e)` (`None` for anything JS threw); `Error::from` of it, what `?` makes, is `Error::Link` |
| `tsun_eval` | `TSUN_EXCEPTION`, then `tsun_refusal(ctx) == TSUN_REFUSED_LINK` and `tsun_link_problems(ctx, fn, user)` calls `fn(user, kind, bridge, function, line)` per problem (`TSUN_LINK_LEVEL`, ...) |

```rust
match ctx.run(&program) {
    Ok(_) => {}
    Err(e) => match e.link_error() {
        // It never started: each problem by kind, bridge and function.
        Some(link) => link.problems.iter().for_each(|p| report(p.kind, &p.bridge, p.function.as_deref(), &p.message)),
        None => crashed(&e), // what the program threw
    },
}
```

```c
if (tsun_eval(ctx, src, len, "app.js") == TSUN_EXCEPTION) {
  if (tsun_refusal(ctx) == TSUN_REFUSED_LINK) tsun_link_problems(ctx, on_problem, user);
  tsun_release(tsun_take_exception(ctx));
}
```

The exception's value is the plain `Error` of the text it always was, with no property added: no
code of the program saw it (it never started), and a property is what any program could put on an
error of its own, so it would mark nothing a host could trust. The marks are the host's own:
`link_error` is set only where the engine refused the load, and `tsun_refusal` is written by
`tsun_eval` as it returns, so the one an outer program's run gives is its own even when a native
function it called ran an inner program that did not link (whose error it threw on as any).

**What "matches" means** (`imports::matches`), for a host's function that declares a signature.
The host's arguments are its parameters but the context and `this`. They must be as many as the
declared ones, each of the same *class* with the same optional flag; the count of required
arguments and the result's class and flag must be the same. A class is: each number type alone
(`f32` is no `f64`, `u32` no `i32`: an unboxed call passes the representation the host's raw
entry takes); `boolean`; a string (`&str`, `String`, `&CStr`); a typed array of one element kind
(`Uint8ClampedArray` is `Uint8Array`'s, as `&[u8]` takes both); a function; a rest; void; and
everything else as one class (`Value`, a kept value, an instance of a host class, a `Struct`, a
made value, a tuple). Strict where calls depend on it, loose only where the host's own conversion
decides at run time anyway.

A function that declares no signature matches any declaration. Nothing depends on it: it has no
fast or raw entry, it converts its arguments itself, and the one thing a typed call trusts, the
result's representation, is checked at run time (`op_calli`, below). What it gets and gives:

- **Arguments**, from a typed call, as the declaration made them, as numbers: a double for `f64`,
  `f32`, `i64`, `u64` (as the program had it: no rounding to a single, no cut to 64 bits); an
  int32 for `i32` and the narrower integers (an `f64` cut by ToInt32, as for any typed call: the
  narrower conversions give the same of it as of the value); for `u32` its value from 0 to
  2^32 − 1 (the int32 its register holds is made the number it stands for, `untyped_args`); a
  boolean's argument as the program passed it. From any other call, the arguments as they are.
- **The result** of a typed call: a number where the declaration has a number type (a double
  for `f64`, `f32`, `u32`, `i64`, `u64`, any number; an integer of 32 bits for `i32` and the
  narrower types, an int32 or a double that is one), or a TypeError: `a host function returned
  string "x", where the program declares a number`; the value as it is where the declaration
  has `boolean` or `void`, which a typed call holds as any value. No range is checked (a `u8`
  result of 300 is 300): a typed register holds what its representation holds, nothing else.

## Calls

- **A typed call** (`CallI A Bx` + a mode word): an import whose declared signature takes only
  numbers and booleans (none optional) and gives a number, a boolean or nothing, called with
  exactly its arguments, each number argument an `f64` / `i32` expression or a literal. The
  arguments go to the window in typed registers: a double for `f64`, `f32`, `i64`, `u64`; an int32
  for the integer types up to 32 bits (an `f64` argument cut by `ToI32`, which is the host's own
  ToInt32; a literal folded likewise); a value for a boolean. The result is typed the same way (a
  `u32`, `i64` or `u64` as a double, which holds each of its values), so it flows into typed code
  with no gate. The mode word is the argument count and the result's representation (any value
  for a result the program drops: no conversion).
- **Any other call** of an import (dynamic arguments, too few or too many, an import with no
  typed signature, the function as a value) is the plain call of the slot's value (`GetMod`,
  `Call`): the host converts its arguments, with its order, its `valueOf` calls, its messages and
  its rule for a missing one, exactly as a call of the same function taken from an object.
- **The interpreter's `CallI`** reads the slot (no lookup), keeps the function in R[A] for the call
  (a window's callee slot), and calls its fast entry on the window as it is (a typed register's
  bits are a number); a native without one goes through the trampoline, with `this` undefined (a
  function of no signature first gets its `u32` arguments as their values, `untyped_args`). An
  undefined slot is the TypeError of calling undefined. A number result is held as the mode says,
  checked: one of no number where one is due (an untyped function's, a C function's that breaks
  its signature) is a TypeError, and never reaches a typed register.
- **Compiled code** knows the function when it is compiled (the link put it in the slot, and the
  slot holds it or, once its context is freed, undefined), so the guard is one test of the slot
  for an object, and the fast entry and its data are constants (`codegen`, `call_import`;
  `host_fast`): no load or test of the callee's descriptor. A plain call whose callee the block
  read from an import's slot gets the same (`plan::Direct::host`). The one test stays because a
  freed context's closure may still run with its slot undefined. An optional import costs its
  presence test only where the program tests it, and the branch of that test this host does not
  take is not compiled (docs/jit.md, "A typed field's miss"): compiled code leaves there. A function with neither a raw nor a fast entry
  (an untyped one) is called by the instruction's handler, a step: the interpreter's `CallI` as
  above, its result in R[A] in the mode's representation, which compiled code reads back into its
  typed register.

## The unboxed call

A typed call (`CallI`) of a function whose signature has a raw entry (`Signature::raw`: `r
raw(data, status, a1, ..., an)`, which `tsundere-vm` built with the JIT makes for a typed function
of numbers and booleans, and a C host may give `tsun_function_typed`) is made by compiled code with
the numbers in machine registers (`codegen`, `raw_import`): no argument window, no boxing, no fast
entry.

- **Arguments** are made from their typed registers as the host's own conversion makes them: a
  double as it is or cut to a single (`fdemote`, Rust's `as f32`), to a 64-bit integer saturating
  with NaN 0 (`fcvt_to_*_sat`, Rust's `as i64` / `as u64`); an int32 as it is or cut to its width
  (extended by the C convention); a boolean's value to its truthiness (`truthy`). The verifier
  proved each register's representation, so nothing is tested.
- **The result** is taken back as `finish` would make its value: a single widened, a `u32`, `i64`
  or `u64` made a double, a narrower integer extended to an int32, a NaN made the one NaN
  (`Value::number`: a NaN with a payload would read as a pointer), a boolean as `true` /
  `false`; then held as the mode says.
- **The VM is made enterable** before every raw call, as before a native's (`Vm::native.top` past
  this frame's registers, one store): a function that calls back into JS, makes a value or throws
  enters the VM, and so does a leaf's panic, which the entry makes an error. Nothing else is
  synced: a heap value is never only in a machine register, and nothing the callee runs reads
  this frame's typed registers.
- **`status`** (a stack slot, 0 before the call) is 1 when the function threw and 2 when it
  panicked (the panic kept for the host's outermost call); either way the exception is pending,
  and compiled code leaves with `JIT_THROW` at the call, where the interpreter unwinds as for any
  call.
- **The fuel mode** sends every third pass of the slot's test to the instruction's handler; the
  `stats` and `profile` builds call the VM's hook (the collector's stress, the count) first, as
  before any native.

## The host

Rust (`tsundere-vm`): a context's bridges.

```rust
let gl = ctx.bridge("gl").level(4);
gl.function("setPosition", |id: u32, x: f32, y: f32, z: f32| engine.set(id, x, y, z));
gl.function_with("now", FunctionOptions::new().leaf(), || clock());
let f = gl.function("len", |x: f64, y: f64| x.hypot(y)); // also a value: put it on an object too
gl.insert("old", &existing_native)?;                        // any native function, the C API's too
```

`Bridge::function` makes a typed function (`TypedFn`, one closure per function, as
`Context::function`) and puts it in the bridge; the function is returned for the host to keep or
to put on an object as well. A bridge holds native functions only, a count each, and goes with its
context. A function replaced in a bridge is what later loads link to; a loaded program keeps what
it linked.

C (`tsundere.h`): `tsun_bridge_set(ctx, "gl", "setPosition", fn)`, `tsun_bridge_level(ctx, "gl",
4)`, and `tsun_function_typed`, a `tsun_function` with a `tsun_signature` (the parameters' and the
result's `tsun_typedesc`, the required count, `TSUN_SIG_LEAF` / `FALLIBLE`, and
`TSUN_SIG_NO_THIS`, which gives a function of numbers and booleans a fast entry that calls it with
`this` undefined), and optionally its raw entry. `tsun_bytecode_imports` lists a file's bridges and
imports.

## Costs

Instructions per call (x64, user space, `perf stat` under WSL of `crates/capi/examples/native_calls`,
(1,000,000 iterations − none) / 1,000,000, best of 3; a loop that calls nothing is 70 interpreted
and 8 compiled). Compiled: the raw entry, and in brackets the fast entry (`TSUN_DERE_RAW=0`); the
old way's rows are the same with and without this change.

| the call | interpreted | compiled |
|---|---|---|
| `set4(id: u32, x: f32, y: f32, z: f32)` by import, typed (`CallI`) | 246 | 55 (95) |
| the same, a leaf | 250 | 59 (99) |
| the same by import, not declared (`GetMod`, `Call`: the fast entry, one test) | 249 | 116 |
| the old way: through a local of `globalThis.set4` / by its global name / as `api4.set4` | 250 / 309 / 355 | 134 / 243 / 288 |
| by import: no argument (`-> u32`) / one `u32` / two `f64` (`-> f64`) | 130 / 157 / 187 | 50 / 49 / 56 (47 / 57 / 76) |
| the old way, through a local: the same three | 134 / 161 / 198 | 79 / 96 / 118 |

Nanoseconds per iteration, the same example timed (best of 7 rounds; a loop that calls nothing is
2.3 ns interpreted and 0.2 compiled; a Ryzen 9 9900X under WSL, so read them against each other):

| the call | interpreted | compiled |
|---|---|---|
| `set4` by import, typed | 6.9 | 2.2 (2.5) |
| the same, a leaf | 7.1 | 2.3 (2.9) |
| the same by import, not declared | 7.1 | 3.0 |
| the old way: local / global name / `api4.set4` | 7.5 / 8.8 / 10.1 | 4.9 / 8.2 / 12.1 |
| by import: no argument / one `u32` / two `f64` | 3.8 / 4.6 / 5.7 | 2.2 / 2.1 / 2.3 (2.2 / 2.1 / 2.3) |
| the old way, through a local: the same three | 4.0 / 5.1 / 6.3 | 2.8 / 3.9 / 3.8 |

## Source

- `crates/core/src/imports.rs`: the table, `matches`, the bridges, `Vm::link`, `LinkError`; `vm.rs`
  (`load`, `NotRun`, `SlotTy::Host`, `Proto::import_of`); `bytecode` (the host section);
  `verify.rs`, `verify/flow/rules.rs` (`CallI`); `interp/calls.rs` (`op_calli`, `untyped_args`);
  `interp/jit` (`import_target`, `calli_result`).
- `crates/compiler/src/compile/host.rs`: the imports, the ambient declarations, `HostImports`,
  the typed call.
- `crates/jit/src/plan/` (`Class::CallI`, `Direct::host`), `codegen` (`call_import`,
  `host_fast`, `typed_result`).
- `crates/vm/src/bridge.rs` (`Bridge`, `Context::link`), `lib.rs` (`file::imports`, `bundler`);
  `crates/capi/src/lib.rs` (`tsun_function_typed`, `tsun_bridge_*`, `tsun_bytecode_imports`,
  `tsun_refusal`, `tsun_link_problems`); `crates/vm/src/error.rs` (`Exception::link_error`).
- Tests: `tests/cases/host-import-*` (tsun-dev's bridge `test`, `TSUN_HOST=1`, against the model
  `tests/host/test.mjs`, which `tests/run.ts` gives node for `host:` under `--bless`),
  `crates/vm/tests/imports.rs`, `crates/capi/tests/host.c`.
