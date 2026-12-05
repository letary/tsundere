# Benchmarks

The benchmark suite, how to run it, and the current numbers on each platform. Every engine runs
the same program text and prints the same checksum; a number is the minimum of 5 runs, in
milliseconds, timed inside the script.

## Running them

```
cargo build --release                                                         # tsun, tsun-typed
cargo build --release -p tsun-dev --features dere          --target-dir target/jit    # tsun-jit
cargo build --release -p tsun-dev --features loop-dispatch --target-dir target/loop   # tsun-loop
cargo build --release -p tsun-dev --features no-ic         --target-dir target/noic   # tsun-noic
bash bench/build-qjs.sh [path to lecodes-next]   # bench/engines/qjs.exe, the QuickJS baseline
bun bench/run.ts [filter] [--runs N]             # the table; an engine whose binary is missing is skipped
```

`bench/run.ts` runs each `bench/<name>.js` with `bench/driver.js`, which calls `main()` between
two `now()` readings. Its engines:

| Column | Engine |
|---|---|
| `tsun` | `target/release/tsun-dev` on the JavaScript program |
| `tsun-typed` | the same on `bench/typed/<name>.ts`, the program with declared `f64` / `i32` types (only the programs that have one) |
| `tsun-jit` | `target/jit/release/tsun-dev` (the `dere` feature) on the typed program |
| `tsun-loop`, `tsun-noic` | the `loop-dispatch` and `no-ic` builds on the JavaScript program |
| `qjs` | QuickJS as the LeCodes desktop host links it (`bench/build-qjs.sh`: its `quickjs.lib`, clang-cl `/O2`) |
| `v8-nojit` | `node --jitless` |
| `jsc-nojit` | `bun` with `BUN_JSC_useJIT=0` |

The programs:

| Program | What it stresses |
|---|---|
| `fib` | recursive calls, frames, int32 arithmetic, dispatch |
| `mandelbrot` | doubles in nested loops, nothing on the heap |
| `nbody` | plain objects `{x, y, z}`: property access, short-lived allocations and their release (typed: struct classes, a vector made per operation as well) |
| `array` | a number array built with `push`, indexed, summed through callbacks that capture a variable |
| `intloop` | integer loops with no calls and no heap: counters, bit operations, an array by index |
| `classes` | classes with methods and getters, `super`, polymorphic calls, short-lived instances |
| `parser` | a tokenizer and a recursive-descent evaluator: closures, `switch`, strings by character, exceptions |
| `strings` | building, splitting, case mapping, slicing, a word-count table, a JSON round trip |
| `concat` | long strings built from short `+=` appends |
| `table` | objects as tables: one with tens of thousands of keys, many small ones with differing keys, JSON |
| `collections` | `Map` and `Set`: string and integer keys, deletes, `forEach` and `for..of` |
| `regexp` | sticky and global `exec` loops, `replace` with a function, `split`, `test`, `match` |

Every function of the build starts on a 64-byte boundary (`.cargo/config.toml`): without it the
interpreter's times move by several percent from one build to the next with where the linker put
the handlers, which makes a change's cost unreadable. Compare two engines interleaved, not one
run against an old number.

On a phone (arm64 Android, nothing installed): `bash bench/phone/push.sh [path to lecodes-next]`
builds the engines with the NDK and pushes them with the programs, and `adb shell sh
/data/local/tmp/tsun-dev/run.sh` runs each 5 times pinned to the prime core.

## x64

A desktop x64 on Windows. The untyped columns are from 2026-12-01 (`qjs` is QuickJS 2026-06-04).
The typed columns are the newest measurements of the typed programs on the same machine, December 2026
(the `tsun-jit` cells of `fib` and `intloop` on 2026-12-05, after the JIT's direct calls; `nbody`'s
typed cells on 2026-12-05, its typed program then new). A
blank cell was not measured in these runs; `collections` and `regexp` were not part of them.

| | tsun | tsun-loop | tsun-noic | tsun-typed | tsun-jit | qjs | v8-nojit | jsc-nojit |
|---|---|---|---|---|---|---|---|---|
| fib | 268 | 257 | 265 | | 63.2 | 538 | 379 | 363 |
| mandelbrot | 153 | 154 | 153 | 85.2 | 13.8 | 359 | 251 | 160 |
| nbody | 188 | 187 | 256 | 239 | 143 | 679 | 352 | 256 |
| array | 92 | 93 | 103 | | | 232 | 144 | 106 |
| intloop | 117 | | | 113.5 | 21.5 | 244 | | |
| classes | 193 | | | | | 524 | 232 | 324 |
| parser | 91 | | | | | 306 | 93 | 126 |
| strings | 40 | | | | | 93 | 54 | 58 |
| concat | 11 | | | | | 33 | 11 | 17 |
| table | 96 | | | | | 130 | 164 | 156 |

For scale: node with its JIT runs the same Mandelbrot in 13.5 ms, intloop in 13.8 ms and nbody in
about 30 ms.

## arm64

A Xiaomi 11T (MediaTek Dimensity 1200), Android 14, pinned to the prime core, 2026-12-01. `qjs` is
the same QuickJS source built with the NDK's clang at `-O3`. The typed columns are `mandelbrot`
and `intloop` with declared types, interpreted and compiled by the JIT from a command-line
binary.

| | tsun | tsun-loop | tsun-typed | tsun-jit | qjs |
|---|---|---|---|---|---|
| fib | 569 | 1044 | | | 950 |
| mandelbrot | 254 | 295 | 175 | 42 | 887 |
| nbody | 413 | 605 | | | 1507 |
| array | 204 | 339 | | | 514 |
| intloop | 226 | 307 | 211 | 130 | 641 |

The tail-call dispatcher matters more here than on x64: the `loop { match }` form
(`tsun-loop`) is slower on every program, by up to 1.8 times on `fib`.
