# Benchmarks

The same programs on tsundere (interpreted, and with its JIT), QuickJS, V8 (without and with its
JIT) and as native code (Rust); what a call of a host function costs on each; start-up. How to
run them, how they are measured, the numbers on x64, and older numbers on arm64.

## Running them

```
cargo build --release -p tsun-dev                                                 # the interpreter
cargo build --release -p tsun-dev --features dere --target-dir target/jit        # with the JIT
cargo build --release --manifest-path bench/native/Cargo.toml --target-dir target/native   # the Rust programs
bash bench/build-qjs.sh [path to lecodes-next]   # bench/engines/qjs.exe, QuickJS
bash bench/build-napi.sh                         # bench/engines/hostcalls.node, node's host functions
bun bench/compare.ts [filter] [--rounds N] [--save f.json] [--load f.json]   # this page's tables
bun bench/run.ts [filter] [--runs N]             # the interpreter's variants, quickly
```

`bench/compare.ts` prints this page's tables as markdown; an engine whose binary is missing is
skipped, `--save` keeps every run and `--load` prints the tables from them again. `bench/run.ts`
is the quick table of the interpreter's own variants against QuickJS: the builds with
`--features loop-dispatch` (`target/loop`) and `--features no-ic` (`target/noic`), and bun with
`BUN_JSC_useJIT=0`, best of 5.

`bench/native` is a crate of its own workspace, not a member of the engine's, so the engine's
builds never compile it; it has no dependencies.

On a phone (arm64 Android, nothing installed): `bash bench/phone/push.sh [path to lecodes-next]`
builds the engines with the NDK and pushes them with the programs, and `adb shell sh
/data/local/tmp/tsun-dev/run.sh` runs each 5 times pinned to the prime core.

## Method

- **Two sources per program.** `bench/<name>.js` is plain JavaScript, what a program written for
  any engine looks like; it runs on every engine. `bench/typed/<name>.ts`, where there is one, is
  the same algorithm with declared types (struct classes, `f64` / `i32`, typed arrays by class:
  [language.md](language.md), "Declared types"), what a program written for this engine looks
  like; it runs on tsundere only. The column heads say which: `tsun .js` and `tsun-jit .js` run
  the plain source, `tsun .ts` and `tsun-jit .ts` the typed one.
- **The time is taken inside the program**: `bench/driver.js` calls `main()` between two `now()`
  readings and prints the checksum and the milliseconds. The numbers leave out the process's
  start-up and parsing and compiling the source. The JIT compiles a function at a call
  ([jit.md](jit.md), "What is compiled, and when"), so since 8987749 the `tsun-jit` columns
  include the compile of what `main` calls; the tables of the 2026-12-05 run below were measured
  when it compiled every function before `main` ran and left that out, and their cells that
  changed since are marked with the new number (`old → new`). Start-up (an empty program's
  whole process) and what each run spent outside `main` are tables of their own.
- **Rounds.** Every program runs once on every engine per round, one engine after another; a cell
  is the best of the rounds, and the medians are tables of their own, so the noise shows.
- **Checksums.** Every engine's checksum of a program must equal the others' within 10^-9
  (relative), or the row is marked and `compare.ts` fails. The vector programs compute in doubles
  in every engine (random numbers by Park-Miller, exact in a double; rotations from a rational
  half-tangent, no `sin`), and in these runs every checksum is equal to the last bit.
- **Native** is the same algorithm in Rust, built with the workspace's release profile (opt-level
  3, fat LTO, one codegen unit), no `unsafe`, no SIMD intrinsics, no `target-cpu=native`, the data
  laid out as in the typed source (structs of `f64`; a matrix kept in floats is computed in doubles
  and rounded at the store, as a `Float32Array` store rounds). Inputs pass `black_box`. `strings`,
  `table` and `regexp` have no Rust version: they time the engines' library (JSON, ordered
  property tables, regular expressions), which in Rust would be crates.
- Every function of the tsundere build starts on a 64-byte boundary (`.cargo/config.toml`): without
  it the interpreter's times move by several percent from one build to the next with where the
  linker put the handlers. Compare two builds interleaved, not one run against an old number.

| Column | Engine | Source |
|---|---|---|
| `tsun .js` | `target/release/tsun-dev`, the interpreter | plain |
| `tsun-jit .js` | `target/jit/release/tsun-dev`, the `dere` feature | plain |
| `tsun .ts` | the interpreter | typed |
| `tsun-jit .ts` | the JIT build | typed |
| `qjs` | QuickJS as the LeCodes desktop host links it (`bench/build-qjs.sh`: its `quickjs.lib`, clang-cl `/O2`) | plain |
| `v8-jitless` | `node --jitless` | plain |
| `v8` | `node` | plain |
| `native` | `target/native/release/bench-native` | Rust |

## The programs

| Program | What it stresses |
|---|---|
| `array` | a number array built with `push`, indexed, summed through callbacks that capture a variable |
| `classes` | classes with methods and getters, `super`, polymorphic calls, short-lived instances |
| `collections` | `Map` and `Set`: string and integer keys, deletes, `forEach` and `for..of` |
| `concat` | long strings built from short `+=` appends |
| `fib` | recursive calls, frames, int32 arithmetic |
| `intloop` | integer loops with no calls and no heap: counters, bit operations, an array by index |
| `mandelbrot` | doubles in nested loops, nothing on the heap |
| `mat4` | a tree of 255 nodes whose matrices are `Float32Array(16)`s, 400 frames: each node's world matrix its parent's times its own (gl-matrix's `multiply`), then 16 points transformed by every world matrix, divided by w |
| `mat4struct` | `mat4` with each matrix an object of 16 number fields and each point a `Vec3`; `mul` and `transform` return new objects |
| `nbody` | five bodies of two vectors: property access, a vector made per operation (plain: object literals; typed: struct classes) |
| `parser` | a tokenizer and a recursive-descent evaluator: closures, `switch`, strings by character, exceptions |
| `particles` | 4000 particles, each a position and a velocity `Vec3` and a mass, integrated in place for 500 frames under gravity, drag and an attractor: field reads and writes, nothing allocated |
| `raysphere` | 200 x 150 rays against 24 spheres, the nearest hit shaded: `Vec3` methods that return new vectors (`sub`, `dot`, `cross`, `normalize`) |
| `regexp` | sticky and global `exec` loops, `replace` with a function, `split`, `test`, `match` |
| `strings` | building, splitting, case mapping, slicing, a word-count table, a JSON round trip |
| `table` | objects as tables: one with tens of thousands of keys, many small ones with differing keys, JSON |
| `vecmath` | a `Vec3` class whose small methods return new vectors (`add`, `sub`, `scale`, `dot`, `length`): 1000 agents steering toward targets for 600 frames, seven new vectors per agent and frame |

The typed sources differ from the plain ones in declarations, and in what the typed rules ask for:

- `nbody`, `vecmath`, `particles`, `raysphere`, `mat4struct`: the classes `implements Struct`, with
  `f64` fields and fields of a struct type (`pos: Vec3`); methods and functions declare their
  parameters and results (`add(o: Vec3): Vec3`, `dot(o: Vec3): f64`); locals and counters are
  `f64` / `i32`, and a loop's bound is an `i32` local read once (`const n: i32 = ps.length`) where
  the plain source reads `ps.length` at each test.
- `mat4`: the parameters are `Float32Array`, `f64` and `i32`; the locals read from a matrix declare
  nothing and are inferred ([language.md](language.md), "Inference"); `i * 3` is written
  `i32(i * 3)`, the wrap the typed rules ask of a product of `i32`s.
- `fib`, `intloop`, `mandelbrot`: `f64` / `i32` declarations and `i32(...)` wraps.

## x64

A desktop x64, 2026-12-05: AMD Ryzen 9 9900X (12 cores, 24 threads), Windows 11 Pro. tsundere
5381d41; node v24.15.0 (V8 13.6.233.17-node.48); QuickJS 2026-06-04; rustc 1.102.0-nightly
(59cbdee2e 2026-11-17). 15 rounds of 28.4 to 30.8 s each. The machine was shared with other
builds that day, and the run began after 90 minutes of waiting for them to stop; while it ran, no
build ran and the other processes used under two of the 24 threads.

### The programs

Milliseconds, the best of 15 rounds, timed inside the program (start-up and the JIT's compile are
in the tables after this one). An empty cell: the engine has no source for that program.

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| array | 96.6 | 97.3 |  |  | 237 | 147 | 21.8 | 5.23 |
| classes | 201 | 200 |  |  | 557 | 250 | 17.2 | 2.77 |
| collections | 105 | 104 |  |  | 229 | 138 | 78.9 | 47.6 |
| concat | 70.4 | 69.6 |  |  | 217 | 60.0 | 20.1 | 13.9 |
| fib | 267 | 266 | 274 | 72.8 | 579 | 411 | 55.7 | 14.8 |
| intloop | 124 | 125 | 121 | 23.5 → 25.1 | 261 | 163 | 14.6 | 2.84 |
| mandelbrot | 164 | 165 | 89.3 | 14.8 | 380 | 269 | 14.3 | 13.2 |
| mat4 | 145 | 93.6 | 103 | 26.5 → 51.0 | 334 | 309 | 9.36 | 4.03 |
| mat4struct | 261 | 255 | 183 | 68.4 → 109 | 568 | 412 | 18.4 | 3.13 |
| nbody | 207 | 208 | 245 → 228 | 155 → 148 | 745 | 386 | 31.8 | 3.24 |
| parser | 94.3 | 95.1 |  |  | 329 | 98.9 | 31.0 | 26.3 |
| particles | 220 | 225 | 165 | 52.1 → 63.6 | 444 | 396 | 18.0 | 10.6 |
| raysphere | 97.6 | 97.3 | 80.7 → 74.0 | 45.2 → 68.9 | 280 | 143 | 12.6 | 1.28 |
| regexp | 97.9 | 100 |  |  | 180 | 51.8 | 20.3 |  |
| strings | 110 | 115 |  |  | 257 | 139 | 88.2 |  |
| table | 105 | 103 |  |  | 139 | 181 | 165 |  |
| vecmath | 231 | 227 | 188 → 167 | 141 → 133 | 798 | 368 | 21.0 | 2.18 |

- **Untyped code runs interpreted with the JIT too** (`tsun-jit .js` is `tsun .js`): the JIT
  compiles a function when enough of its instructions are typed ([jit.md](jit.md), "What is
  compiled, and when"), and JavaScript text gets no inference. The one exception here is `mat4`'s
  `transformPoints`, whose sixteen consecutive element reads are a `GetElems` run, which counts as
  typed reads (`TSUN_DERE_LOG=1`): 145 to 93.6 ms.
- **A vector per operation keeps its cost in compiled code**: each vector is still allocated and
  freed, and each method still a call (the JIT compiles each function alone and inlines no call).
  The JIT gains 1.3 to 1.8 times on `vecmath`, `nbody` and `raysphere`, 2.7 on `mat4struct` (a new
  matrix per multiply, a new point per transform), against 3.2 to 6.1 times on `fib`, `intloop`,
  `mandelbrot`, `mat4` and `particles`, whose loops are typed arithmetic and field and element
  reads.
- **`new Vec3(this.x + o.x, ...)` computes its arguments typed** since 8987749: an argument of
  `new` that is one operation is a typed region (`region_worth`, `crates/compiler/src/compile/structs.rs`;
  it was left as written, when the interpreter ran it about as fast either way). `main` run a
  second time, best of 7 interleaved rounds against 36176d5: `vecmath` 167 ms interpreted (180)
  and 115 compiled (133), `nbody` 227 (237) and 129 (146), `raysphere` 73.7 (76.3) and 39.0
  (43.0).
- **The cells marked `→`** are of 2026-12-05 too, 7 interleaved rounds of 31ea9b8 against
  36176d5 (`tsun-jit .ts`: with the compile, see above). `main` run a second time, the steady
  state, takes what it took before or less: `mat4` 25.0 ms (24.8 before), `mat4struct` 66.1
  (65.8), `particles` 50.1 (49.6), `intloop` 22.1 (22.1), `fib` 68.8 (69.1), `mandelbrot` 13.7
  (13.7); the whole process is in "Outside the timed part".
- **The typed `nbody` is slower interpreted than the plain one** (245 against 207 ms, as in the
  measurements before these); not investigated.
- tsundere's interpreter is 1.3 to 3.6 times as fast as QuickJS on every program's plain source,
  and faster than V8 without its JIT on all but `regexp` and `concat`.
- V8 with its JIT is faster than tsundere's JIT on every typed program but `mandelbrot` (equal),
  by 1.3 (`fib`) to 6.7 times (`vecmath`), and than its interpreter on every plain program but
  `table`.
- Native code is 1.1 (`mandelbrot`) to 72 times (`classes`) as fast as tsundere's best; the Rust
  versions' vectors are `Copy` values, never allocated.

### Ratios

The other engine's time over tsundere's (best times): above 1, tsundere is faster. tsundere's time
is the typed program on the JIT where there is one, else the plain program on the JIT build; the
JIT's speed-up is the same source interpreted over compiled.

| | tsundere ran | JIT speed-up | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|
| array | plain | 0.99 | 2.44 | 1.51 | 0.22 | 0.05 |
| classes | plain | 1.01 | 2.79 | 1.25 | 0.09 | 0.01 |
| collections | plain | 1.02 | 2.21 | 1.33 | 0.76 | 0.46 |
| concat | plain | 1.01 | 3.12 | 0.86 | 0.29 | 0.20 |
| fib | typed | 3.76 | 7.94 | 5.65 | 0.76 | 0.20 |
| intloop | typed | 5.16 | 11.13 | 6.93 | 0.62 | 0.12 |
| mandelbrot | typed | 6.05 | 25.76 | 18.20 | 0.97 | 0.90 |
| mat4 | typed | 3.90 | 12.62 | 11.68 | 0.35 | 0.15 |
| mat4struct | typed | 2.68 | 8.29 | 6.03 | 0.27 | 0.05 |
| nbody | typed | 1.58 | 4.82 | 2.49 | 0.21 | 0.02 |
| parser | plain | 0.99 | 3.46 | 1.04 | 0.33 | 0.28 |
| particles | typed | 3.17 | 8.51 | 7.60 | 0.34 | 0.20 |
| raysphere | typed | 1.79 | 6.19 | 3.17 | 0.28 | 0.03 |
| regexp | plain | 0.98 | 1.79 | 0.52 | 0.20 |  |
| strings | plain | 0.96 | 2.23 | 1.21 | 0.77 |  |
| table | plain | 1.01 | 1.34 | 1.75 | 1.60 |  |
| vecmath | typed | 1.33 | 5.67 | 2.62 | 0.15 | 0.02 |
| geometric mean, every program | | 1.75 | 4.73 | 2.68 | 0.37 | 0.10 |
| geometric mean, the typed programs | | 2.90 | 8.88 | 5.84 | 0.37 | 0.09 |
| geometric mean, the plain programs | | 0.99 | 2.33 | 1.12 | 0.37 | 0.11 |

In short: on the typed programs the JIT is 2.9 times as fast as the interpreter, and tsundere 8.9
times as fast as QuickJS and 5.8 times as fast as V8 without its JIT; it takes 2.7 times V8's time
with its JIT and 11 times native code's. On the plain programs it is 2.3 times as fast as QuickJS
and 1.1 times as fast as V8 without its JIT, and takes 2.7 times V8's time.

### Calls of host functions

Nanoseconds per iteration of a loop of 10,000,000 calls, the loop's own cost included (its row is
the loop with no call), best of 15 rounds. The host's functions are the same in every engine:
`set4(id: u32, x: f32, y: f32, z: f32)` stores three floats in a table of 1024 positions, and
`getMatrix(id: u32, out: Float32Array)` copies one of 64 matrices (16 floats) into the program's
array. tsundere's are typed functions of `tsundere-vm` (tsun-dev's `TSUN_HOST=bench`); QuickJS's
are C functions that read their arguments as the LeCodes host's bridges do (`JS_ToUint32`,
`JS_ToFloat64`, the typed array's bytes through its buffer: `bench/qjs_host.c`); node's are a
Node-API addon (`bench/napi`); native's are the same Rust functions called directly, each a real
call (`#[inline(never)]`). The programs are `bench/hostcalls`.

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| the loop alone | 4.70 | 4.75 | 2.73 | 0.388 | 12.2 | 6.08 | 0.279 | 0.000 |
| `set4`: `api.set4(...)`, a property of a global object | 12.0 | 12.1 | 11.7 | 11.0 → 9.71 | 31.9 | 34.6 | 22.5 |  |
| `set4`: through a local (`const set4 = api.set4`) | 9.27 | 9.39 | 8.94 | 3.94 | 30.2 | 31.9 | 22.5 |  |
| `set4`: imported from `host:bench`, declared |  |  | 8.19 | 1.84 |  |  |  |  |
| `set4`: called directly (Rust) |  |  |  |  |  |  |  | 0.992 |
| `getMatrix`: `api.getMatrix(...)` | 10.8 | 11.0 | 10.8 | 13.8 → 12.3 | 38.7 | 44.4 | 34.9 |  |
| `getMatrix`: through a local | 8.02 | 8.17 | 7.72 | 6.31 | 35.6 | 42.8 | 34.7 |  |
| `getMatrix`: imported, declared |  |  | 7.40 | 5.89 |  |  |  |  |
| `getMatrix`: called directly (Rust) |  |  |  |  |  |  |  | 0.798 |

- **Imported and declared, compiled**, `set4` costs 1.84 ns, 1.45 above the loop's: the numbers
  go to the function's raw entry in machine registers ([host-imports.md](host-imports.md), "The
  unboxed call"). `getMatrix` takes a typed array, so its import is no typed call but the plain
  call of the import's slot, the function known to compiled code: 5.89 ns, against 6.31 through a
  local. Interpreted, the three forms of `set4` cost 11.7, 8.9 and 8.2 ns (the loop 2.7).
- **`api.f(...)` reads the global `api` at every call.** In compiled code that read was a step
  (the interpreter's handler called from compiled code), and `api.getMatrix(...)` took 13.8 ns
  compiled against 10.8 interpreted; since 8c86e96 it is a call of the handler's lookup
  (`vmj::get_global`), and the row is 12.3 against 10.1 (7 interleaved rounds of 31ea9b8; `set4`
  9.71 against 11.0). Compiled code runs fewer instructions for it than the interpreter (x64,
  perf stat: 284 an iteration against 333) and more cycles (55 against 49): it writes the global
  object and the method it reads to the frame with their counts and releases the ones of the pass
  before, at every pass. Not fixed: hoisting the global (`const a = api`) or importing the
  function avoids it.
- **A typed setter called from a loop that declares nothing** (bench/hostcalls/setter-*.ts, the
  shape of a 3D SDK's `node.scale = s`, added after this run): ns an iteration, 7 interleaved
  rounds, interpreted / compiled at 36176d5 / compiled at 31ea9b8: `node.scale = 1.5` (a
  `typeof` test, an import's typed call) 23.2 / 29.6 / 15.2; `node.position = v` (three untyped
  helpers read the vector) 49.2 / 61.7 / 48.1. Compiled code met the setter, an inherited
  accessor, on the generic path (a lookup, then a native's nested call); it enters it as a call
  now ([jit.md](jit.md), "Typed code and guards").
- QuickJS takes 30 to 39 ns per iteration (its loop alone 12), node 22 to 35 with its JIT (its loop
  0.3) and 32 to 44 without: a Node-API call costs about 22 ns even from V8's optimized code.
- The native rows are a call that is not inlined: 0.99 and 0.80 ns. The loop with no call is
  computed at compile time there (0.000).

### Start-up

An empty program's whole process (`function main() { return 0 }` and the driver), from the
harness's spawn to the exit, best / median of 15. The tables above do not include it.

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| empty program | 5.68 / 6.65 | 6.04 / 6.80 | 5.69 / 6.34 | 5.53 / 6.81 | 3.98 / 4.59 | 45.6 / 47.5 | 41.1 / 43.2 | 4.35 / 4.70 |

The smallest process here, QuickJS's host, takes 4.0 ms; tsundere's takes about 1.7 ms more, with
or without the JIT, and node's about 37 ms more.

### Outside the timed part

Each run's process wall time less its timed `main`, best of 15: start-up, compiling the source,
the JIT's compile of what it compiles before `main`, and the exit.

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| array | 6.46 | 6.98 |  |  | 4.75 | 49.5 | 45.5 | 4.49 |
| classes | 6.72 | 7.13 |  |  | 4.96 | 47.4 | 41.9 | 4.37 |
| collections | 6.64 | 7.36 |  |  | 5.18 | 49.5 | 46.6 | 4.71 |
| concat | 6.92 | 6.97 |  |  | 5.03 | 47.2 | 42.8 | 4.49 |
| fib | 6.75 | 6.88 | 6.82 | 8.81 → 6.67 | 4.80 | 46.4 | 40.6 | 4.32 |
| intloop | 6.78 | 6.96 | 6.80 | 11.8 → 6.92 | 5.35 | 46.5 | 44.0 | 4.51 |
| mandelbrot | 6.16 | 6.88 | 6.73 | 8.21 → 6.66 | 4.90 | 46.8 | 40.8 | 4.16 |
| mat4 | 7.02 | 20.1 | 7.11 | 47.1 → 8.17 | 5.21 | 46.6 | 41.2 | 4.39 |
| mat4struct | 6.79 | 7.42 | 7.56 | 77.2 → 8.99 | 5.20 | 49.0 | 41.9 | 4.23 |
| nbody | 6.80 | 7.09 | 7.32 | 41.7 → 8.36 | 5.08 | 45.7 | 41.9 | 4.39 |
| parser | 22.9 | 25.2 |  |  | 4.84 | 45.7 | 41.9 | 4.55 |
| particles | 6.85 | 7.02 | 7.41 | 30.3 → 8.10 | 5.12 | 46.1 | 41.7 | 4.32 |
| raysphere | 6.85 | 7.03 | 7.58 | 49.9 → 8.45 | 5.19 | 47.2 | 43.8 | 4.10 |
| regexp | 6.90 | 7.34 |  |  | 4.94 | 46.3 | 42.5 |  |
| strings | 7.03 | 6.99 |  |  | 4.87 | 46.6 | 42.4 |  |
| table | 8.05 | 7.82 |  |  | 5.00 | 51.0 | 47.8 |  |
| vecmath | 7.40 | 7.43 | 7.50 | 33.1 → 7.98 | 4.92 | 47.3 | 42.5 | 4.28 |

- **The JIT compiled every typed function when its closure was made, before `main` ran**, those
  never called too, and here that took up to 70 ms. Since f4ffaf3 it compiles a function at a
  call (at its first when it has a loop, else at its second), and with Cranelift's verifier off
  (a quarter of the compile time) less: the cells marked `→` (9 rounds of 31ea9b8). `tsun-dev
  verify <file> --jit` times the compile alone (best of 3, at 36176d5): `mandelbrot` 1.2 ms,
  `fib` 1.4, `intloop` 4.4, `particles` 22.5, `vecmath` 26.4, `nbody` 34.6, `mat4` 40.0,
  `raysphere` 44.0, `mat4struct` 68.6. The typed program's whole process, ms, best of 7
  interleaved rounds (36176d5 → 31ea9b8; the interpreter of 36176d5 in brackets): `raysphere`
  90.8 → 77.2 (83.3), `mat4` 68.7 → 58.7 (105), `mat4struct` 137 → 120 (181), `nbody` 184 → 156
  (243), `particles` 76.5 → 70.8 (163), `vecmath` 162 → 140 (188), `fib` 76.6 → 75.7 (268),
  `intloop` 32.6 → 31.6 (120), `mandelbrot` 21.0 → 20.6 (90.4): shorter with the JIT than without
  for every one, `raysphere` too, which was not.
- `parser` spends 16 ms more outside `main` on tsundere than the other programs do, after `main`
  returns, and less with less work (9 ms in all with a tenth of the iterations); not investigated.

### Every function compiled (`TSUN_DERE_ALL=1`)

A test mode that overrides the planner (the test net's `jit-all` executors): every function is
compiled at its first call, typed or not, with Cranelift's verifier on. The plain programs, ms,
best of 5 interleaved rounds (2026-12-05: the interpreter and every function compiled, at 3f8ccdf;
every function compiled at 36176d5). "Again": `main` run a second time, timed (the steady
state); "whole": the process, the compile of every function in it.

| | interpreted, again | all, again, 36176d5 | all, again | interpreted, whole | all, whole, 36176d5 | all, whole |
|---|---|---|---|---|---|---|
| array | 92.9 | 76.0 | 76.0 | 104 | 98.7 | 98.3 |
| classes | 199 | 217 | 178 | 210 | 255 | 216 |
| collections | 104 | 98.8 | 99.5 | 115 | 143 | 146 |
| concat | 68.4 | 64.0 | 65.6 | 76.3 | 86.8 | 86.8 |
| fib | 260 | 196 | 195 | 276 | 216 | 211 |
| intloop | 123 | 105 | 103 | 130 | 123 | 122 |
| mandelbrot | 162 | 75.2 | 74.9 | 171 | 91.2 | 91.7 |
| mat4 | 143 | 94.8 | 96.2 | 153 | 188 | 192 |
| mat4struct | 255 | 201 | 194 | 270 | 276 | 270 |
| nbody | 209 | 157 | 152 | 220 | 201 | 207 |
| parser | 92.2 | 94.5 | 96.3 | 120 | 146 | 149 |
| particles | 216 | 140 | 140 | 224 | 183 | 187 |
| raysphere | 96.8 | 77.5 | 74.2 | 105 | 143 | 134 |
| regexp | 99.6 | 99.3 | 96.8 | 109 | 140 | 137 |
| strings | 111 | 117 | 119 | 118 | 148 | 152 |
| table | 102 | 109 | 106 | 123 | 144 | 143 |
| vecmath | 222 | 210 | 183 | 232 | 259 | 233 |

- **`classes`** ran slower with every function compiled (217 against 199 ms) and now runs faster
  (178): its getter (`lengthSq`) was called through the generic path, its polymorphic calls
  (`s.step()`, `this.area()`) through the VM at each change of class, its constructors' adds
  (`this.x = x`) through `vmj::set_prop` ([jit.md](jit.md), "Typed code and guards", "Calls").
- **`strings`, `parser` and `table` run slower in this mode** (7, 4 and 4 %), and the planner
  compiles none of their functions (no typed instruction). What they do runs in compiled code
  through the VM, mostly as steps, each about 30 instructions more than the interpreter's
  dispatch of the same handler: `TSUN_DERE_COUNT=1` under this mode lists, of `strings`, a
  string's read by index (`GetElem`) and write (`SetElem`), `%` and `&` of untyped numbers
  (`Mod`, `ModK`, `BitAnd`), calls of a string's methods through the VM, a million of each; of
  `parser`, reads of a string's characters (`GetElem`) and their comparisons (`JLe`, `JNLe`),
  `ModK`, `ToNumeric`, `ToStr`; of `table`, `for..in` (`ForInNext`), reads and writes by a
  string key, `+` of strings. A mode that compiles what the planner refuses is exempt from the
  rule by what it is for: it runs every compiled path the test net has.
- **The whole process** is longer than interpreted for the programs whose functions are many and
  untyped: their compile (every one, the verifier on) is most of the difference.

### The spread

The medians of the same 15 rounds. Half the cells' medians are within 4% of their best, nine in
ten within 8%; the widest is V8's `vecmath` (26%).

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| array | 99.3 | 101 |  |  | 244 | 155 | 23.2 | 6.00 |
| classes | 206 | 209 |  |  | 588 | 269 | 19.2 | 2.97 |
| collections | 109 | 112 |  |  | 240 | 145 | 84.3 | 54.0 |
| concat | 71.7 | 72.3 |  |  | 226 | 62.9 | 23.9 | 14.6 |
| fib | 274 | 277 | 290 | 76.6 | 602 | 423 | 56.6 | 16.0 |
| intloop | 130 | 128 | 128 | 24.5 | 272 | 167 | 15.7 | 3.12 |
| mandelbrot | 172 | 172 | 93.4 | 15.5 | 391 | 282 | 15.2 | 14.1 |
| mat4 | 150 | 97.1 | 108 | 27.4 | 351 | 319 | 10.1 | 4.16 |
| mat4struct | 268 | 270 | 192 | 72.0 | 593 | 433 | 21.8 | 3.36 |
| nbody | 215 | 219 | 257 | 161 | 776 | 397 | 34.7 | 3.42 |
| parser | 99.4 | 98.0 |  |  | 336 | 103 | 32.7 | 26.7 |
| particles | 231 | 232 | 171 | 53.8 | 459 | 409 | 19.2 | 11.1 |
| raysphere | 101 | 101 | 84.7 | 47.5 | 290 | 152 | 13.5 | 1.33 |
| regexp | 99.3 | 103 |  |  | 183 | 54.8 | 23.6 |  |
| strings | 116 | 120 |  |  | 268 | 146 | 93.6 |  |
| table | 115 | 116 |  |  | 144 | 190 | 171 |  |
| vecmath | 237 | 234 | 198 | 144 | 827 | 413 | 26.5 | 2.31 |

Host calls, ns per iteration, the medians:

| | tsun .js | tsun-jit .js | tsun .ts | tsun-jit .ts | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|---|
| the loop alone | 4.86 | 4.93 | 2.86 | 0.409 | 12.6 | 6.43 | 0.306 | 0.000 |
| `set4`: `api.set4(...)`, a property of a global object | 12.5 | 12.5 | 12.2 | 11.4 | 33.0 | 36.1 | 23.8 |  |
| `set4`: through a local (`const set4 = api.set4`) | 9.54 | 9.47 | 9.21 | 4.05 | 31.5 | 33.5 | 23.6 |  |
| `set4`: imported from `host:bench`, declared |  |  | 8.58 | 1.88 |  |  |  |  |
| `set4`: called directly (Rust) |  |  |  |  |  |  |  | 1.01 |
| `getMatrix`: `api.getMatrix(...)` | 11.4 | 11.3 | 11.1 | 14.2 | 39.9 | 46.1 | 36.2 |  |
| `getMatrix`: through a local | 8.31 | 8.32 | 8.02 | 6.59 | 36.6 | 44.2 | 36.1 |  |
| `getMatrix`: imported, declared |  |  | 7.66 | 6.17 |  |  |  |  |
| `getMatrix`: called directly (Rust) |  |  |  |  |  |  |  | 0.820 |

## arm64

Not measured again: numbers of 2026-12-01, with the programs and the harness of then
(`bench/run.ts`, the minimum of 5 runs; `concat` and `strings` were smaller then, and the vector
programs did not exist). A Xiaomi 11T (MediaTek Dimensity 1200), Android 14, pinned to the prime
core. `qjs` is the same QuickJS source built with the NDK's clang at `-O3`. The typed columns are
`mandelbrot` and `intloop` with declared types, interpreted and compiled by the JIT from a
command-line binary.

| | tsun | tsun-loop | tsun-typed | tsun-jit | qjs |
|---|---|---|---|---|---|
| fib | 569 | 1044 | | | 950 |
| mandelbrot | 254 | 295 | 175 | 42 | 887 |
| nbody | 413 | 605 | | | 1507 |
| array | 204 | 339 | | | 514 |
| intloop | 226 | 307 | 211 | 130 | 641 |

The tail-call dispatcher matters more here than on x64: the `loop { match }` form
(`tsun-loop`) is slower on every program, by up to 1.8 times on `fib`.
