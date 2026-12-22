# Benchmarks

Twenty-one programs on tsundere, QuickJS, Hermes, V8 and as native Rust; what a call of a host
function costs; start-up. Measured 2026-12-22 on a desktop x64 (AMD Ryzen 9 9900X, Windows 11),
tsundere e3a5195, node v24.15.0, QuickJS 2026-06-04, Hermes hermes-v260318099.0.9 (the one React
Native 0.89 ships); "Through a bundler" and the charts 2026-12-15, on 79eeabd.

## Who is who

| Column | What runs |
|---|---|
| `tsun` | the interpreter. Strict: verifies everything, compiles nothing |
| `tsun-dere` | the same engine with its JIT (the `dere` feature). It warms only to code that declares its types |
| `qjs` | QuickJS |
| `hermes` | Hermes, React Native's engine: an interpreter of bytecode compiled ahead, with `-O` as React Native's release builds compile it. Its JIT is for arm64 and off by default: on x64 there is none |
| `v8-jitless` | `node --jitless`: V8's interpreter |
| `v8` | `node`: V8 with its JIT, the one to envy |
| `native` | the same algorithm in Rust, the one nobody catches |

## The programs

Milliseconds, the best of 7 rounds, timed inside the program. The first eleven programs have a
source with declared types (`bench/typed/*.ts`: classes of `f64` fields, `f64` / `i32`), which is what
both tsundere columns run; the other engines run the plain JavaScript (`bench/*.js`). The last
ten declare nothing, so `tsun` runs what everyone runs and `tsun-dere` has nothing to say.

| | tsun | tsun-dere | qjs | hermes | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|---|
| mandelbrot | 83.8 | 14.7 | 355 | 87.0 | 249 | 13.4 | 12.5 |
| intloop | 113 | 19.2 | 242 | 121 | 149 | 13.7 | 2.65 |
| fib | 205 | 84.2 | 533 | 296 | 389 | 51.2 | 13.9 |
| particles | 151 | 19.4 | 421 | 153 | 360 | 15.9 | 9.75 |
| mat4 | 97.1 | 26.5 | 312 | 123 | 294 | 8.31 | 3.75 |
| mat4struct | 160 | 50.2 | 556 | 170 | 378 | 15.7 | 2.98 |
| vecmath | 142 | 86.8 | 758 | 220 | 329 | 16.5 | 2.08 |
| nbody | 193 | 90.7 | 678 | 215 | 350 | 29.3 | 3.09 |
| raysphere | 67.2 | 47.5 | 259 | 79.0 | 136 | 10.2 | 1.18 |
| aspects | 280 | 139 | 718 | 338 | 563 | 31.5 | |
| events | 57.0 | 57.2 | 228 | 70.0 | 90.8 | 21.6 | |
| array | 89.0 | | 219 | 105 | 138 | 19.3 | 4.49 |
| classes | 179 | | 520 | 243 | 230 | 14.7 | 2.66 |
| collections | 75.4 | | 217 | 165 | 128 | 67.2 | 44.1 |
| concat | 64.8 | | 202 | 92.0 | 52.4 | 16.5 | 14.2 |
| json | 88.0 | | 738 | 297 | 193 | 198 | 327 |
| parser | 84.3 | | 301 | 149 | 91.9 | 25.7 | 24.5 |
| regexp | 92.1 | | 162 | 195 | 48.1 | 18.2 | |
| sort | 122 | | 464 | 1466 | 243 | 201 | 93.8 |
| strings | 98.9 | | 234 | 201 | 130 | 81.1 | |
| table | 86.5 | | 126 | 163 | 153 | 140 | |

The first eleven without their types: `tsun` on the plain JavaScript, the text Hermes runs.

| | tsun, plain | tsun, typed | hermes |
|---|---|---|---|
| mandelbrot | 152 | 83.8 | 87.0 |
| intloop | 115 | 113 | 121 |
| fib | 247 | 205 | 296 |
| particles | 204 | 151 | 153 |
| mat4 | 134 | 97.1 | 123 |
| mat4struct | 239 | 160 | 170 |
| vecmath | 207 | 142 | 220 |
| nbody | 197 | 193 | 215 |
| raysphere | 90.9 | 67.2 | 79.0 |
| aspects | 323 | 280 | 338 |
| events | 67.7 | 57.0 | 70.0 |

What the numbers say:

- **Against the interpreters, `tsun` wins**, the numeric programs with their types declared. It is
  1.5 to 8.4 times as fast as QuickJS on every program, 1.01 to 3.4 times as fast as Hermes (and
  12 times on `sort`), and faster than V8's interpreter on all but `concat` and `regexp`.
- **Hermes comes closest, and on plain arithmetic it is ahead.** Its compiler proves by itself
  where a value is a number and gives those operations instructions of their own (`MulN`,
  `AddN`): on the plain JavaScript it is 1.1 to 1.8 times as fast as `tsun` on `mandelbrot`,
  `particles`, `mat4`, `mat4struct` and `raysphere`. Declared, they are `tsun`'s again, by 1 %
  (`particles`) to 27 % (`mat4`). On the other sixteen `tsun` is ahead on the same text, by 3 %
  (`events`) to 3.4 times (`json`), and 12 times on `sort`; `fib`, whose numbers come in as a call's
  arguments, gets none of those instructions.
- **`tsun-dere` is 1.4 to 7.8 times `tsun`** where the types are declared (but on `events`, below): most on fields in
  place (`particles`) and loops of arithmetic (`intloop`, `mandelbrot`), least where every
  operation makes a new vector (`vecmath`, `nbody`, `raysphere`: the objects are still
  allocated, the methods still called; "Through a bundler", below, is the same code with them
  gone). Its column includes the compile: one cold run of `main`. It is 1.7 (`raysphere`) to 7.9
  (`particles`) times Hermes.
- **`aspects` is a game's frame as the LeCodes SDK runs it**, its loops written as chisel writes
  them. The methods a loop calls are not inlined here (no bundler named them); inlined
  (`TSUN_INLINE_OWN=1`), `tsun-dere` takes 65 ms, under half the cell (docs/jit.md, "A typed
  field's miss").
- **`events` is an app's touch events as the LeCodes SDK delivers them**: handlers subscribed in
  chains, an event made per call, listeners found in a `Map` and called from arrays, gestures
  tracked by closures. Little of it is arithmetic, so the types give 19 % and the JIT, on the one cold run of the
  cell, nothing: its compiling takes what its code gives back (57.2 ms against 57.0). `main` run
  again in the same process takes 46 ms, a fifth less than `tsun`. What it measures is calls,
  closures, `Map` and allocation.
- **Code that declares nothing is interpreted**, with the JIT or without. There V8's JIT is
  1.1 to 12.2 times as fast as `tsun` (and slower on `table`, `json` and `sort`).
- **V8's JIT is ahead of `tsun-dere`** on every typed program: least on `mandelbrot` (1.1 times),
  1.2 on `particles`, 1.6 on `fib`, most on `vecmath` (5.3).
- **`json` and `sort` are the engine's own code**, which no JIT speeds up: `JSON.stringify` and
  `JSON.parse` of what an API answers with (2000 records, 250 KB of text), and sorts of numbers,
  records and strings. `tsun` writes a plain object from its slots and makes a parsed one at its
  `}` with its final shape; a sort of numbers by `(p, q) => p - q` calls nothing, and their
  default order makes no strings (`bench/micro/builtins.js` times each of these alone, beside
  JavaScriptCore's interpreter).
- **Native code** is 1.2 (`mandelbrot`) to 67 times as fast as tsundere's best. Native `json` is
  `serde_json` with its dynamic `Value`, not a program that declares the document's type.
- **`regexp` takes one of two times on `tsun`**, 92 ms or 140, alternately (the median 140); the
  `dere` build, which interprets it the same way, took 90 every round this time, where on
  2026-12-15 it was the one that alternated. The cell is the best, as everywhere.

What each program stresses: `mandelbrot`, `intloop`, `fib` arithmetic, loops and calls;
`particles`, `mat4` fields and typed arrays read and written in place; `mat4struct`, `vecmath`,
`nbody`, `raysphere` small objects made per operation; `aspects` loops over instances of a few
classes, methods called per instance, a host written twice per instance; `events` handlers called
through listeners, an object per event; `array`, `classes`, `collections`,
`parser` everyday JavaScript (closures, polymorphic calls, `Map` / `Set`, exceptions); `concat`,
`strings`, `regexp`, `table`, `json`, `sort` the library (strings, regular expressions, JSON, big
objects, sorting).

## Through a bundler

tsundere's compiler and interpreter run the program they are given: they inline no method and
remove no object. (The JIT does both in one case, a call whose callee is known only where it
runs: a stored handler, a method of whatever object comes. [jit.md](jit.md), "Inlined callees"
and "Objects made for a body".) The rest is a
bundler's work, done before the engine sees the code: [chisel](https://github.com/letary/chisel)
writes a vector class's methods out at their calls and replaces a vector that does not escape by
its three numbers, and [`tsun`](https://github.com/den59k/tsun) runs a project through it. The
table above is the engine alone. These are the four programs that make an object per operation,
as written and through chisel (the typed source bundled, then run; V8 runs the JavaScript chisel
writes for the same bundle, its `f64(x)` / `i32(x)` defined as `+x` / `x | 0`). Best of 7, the
checksums the same. Measured 2026-12-15 with the table as it was then, whose columns as written
are these.

| | tsun | tsun, chisel | tsun-dere | tsun-dere, chisel | v8-jitless, chisel | v8 | v8, chisel | native |
|---|---|---|---|---|---|---|---|---|
| vecmath | 142 | 39.2 | 94.4 | 11.5 | 109 | 17.1 | 5.07 | 2.10 |
| nbody | 194 | 78.5 | 98.7 | 13.4 | 174 | 29.7 | 6.72 | 3.09 |
| raysphere | 68.3 | 21.8 | 52.3 | 5.97 | 59.9 | 10.5 | 7.93 | 1.19 |
| mat4struct | 159 | 130 | 56.2 | 17.7 | 335 | 15.9 | 14.2 | 3.00 |

- Through chisel `tsun` is 1.2 (`mat4struct`) to 3.6 times (`vecmath`) as fast as on the source
  as written, `tsun-dere` 3.2 (`mat4struct`) to 8.8 times (`raysphere`). What was slow was the
  allocation and the calls, not the arithmetic.
- chisel writes each method out at its call and keeps the intermediate vectors as numbers. `Vec3`
  says `implements Struct`, so a field declared `Vec3` is three numbers of the object that has it,
  and storing a vector into it (`a.vel = ...`) makes none: the loops of `vecmath` and `nbody`
  allocate nothing. Without the word such a field is a reference, and each store an object.
- V8 gains from the same bundle too, 3.4 times on `vecmath` and 4.4 on `nbody`, and on a first run
  it is ahead of `tsun-dere` by 1.2 (`mat4struct`) to 2.3 times (`vecmath`); on `raysphere`
  `tsun-dere` is ahead. Against V8's interpreter `tsun` is 2.2 to 2.8 times as fast on the same
  code.
- `mat4struct` gains least on `tsun`: a matrix of sixteen fields returned from every multiply
  mostly escapes. Compiled, its methods inlined, it gains 3.2 times.
- **`tsun-dere`'s column pays for its compile**, and here that is much of it: `raysphere` takes
  6.0 ms on its first run and 1.7 on its second. `main` run a second time, with nothing left to
  compile: `vecmath` 3.17 ms, `nbody` 7.23, `raysphere` 1.72, `mat4struct` 9.45 (`tsun`: 39.6,
  77.8, 21.9, 130). That is what a program that runs for longer than a blink gets: against V8's
  first run on the bundle, 1.1 times its time on `nbody`, and under it on `mat4struct` (0.7),
  `vecmath` (0.6) and `raysphere` (a fifth).
- `native` is where this ends: in Rust a vector is a value that is never allocated. It is 2 to 7
  times as fast as V8 on the bundle, 4 to 6 times `tsun-dere`.
- chisel here is its working tree of this date (past d6954ea), ahead of its last release.

## Calls of host functions

Nanoseconds per turn of a loop of 10,000,000 calls of `set4(id, x, y, z)`, a host function that
stores three floats (the typed source; the loop itself is the first row).

| | tsun | tsun-dere | native |
|---|---|---|---|
| the loop alone | 2.56 | 0.44 | |
| `api.set4(...)`, a property of a global object | 11.0 | 9.17 | |
| through a local (`const set4 = api.set4`) | 8.45 | 5.70 | |
| imported from `host:bench` with a declared signature | 7.72 | 1.83 | |
| the same Rust function called directly | | | 0.91 |

An imported function with a declared signature gets its numbers in machine registers from
compiled code: 1.4 ns above the loop ([host-imports.md](host-imports.md)). The loop alone was
0.26 ns on 2026-12-15 and is the same seven machine instructions now, a few bytes further into
their function, which is all that differs. The other engines' host
functions were not measured in this run (Hermes's command line has none to call).

## Start-up

An empty program's whole process, best of 7: `tsun` and `tsun-dere` 4.9 to 5.5 ms, QuickJS 3.4,
Hermes 9.3 (compiling the source included; React Native loads bytecode), a Rust program 3.4,
node 26 to 31.

## How it is measured

- The time is taken inside the program: `bench/driver.js` calls `main()` between two `now()`
  readings. It leaves out the process's start-up and compiling the source; `tsun-dere` compiles a
  function at a call, so its time includes that.
- Every program runs once on every engine per round, one engine after another; a cell is the
  best of the rounds.
- Every engine's checksum of a program must equal the others' within 10^-9, or the run fails.
- Hermes's command line has no `performance.now()`: its clock is `Date.now()`, whole
  milliseconds, as its cells show (under 1.3 % of any of them). It is built from source
  (`bench/build-hermes.sh`) with clang, as for Android and iOS: its interpreter is threaded
  (computed goto), which MSVC would make a switch. Its values are 64-bit, the build's default.
- `native` is built with the release profile (opt-level 3, fat LTO), no `unsafe`, no SIMD
  intrinsics, the data laid out as in the typed source. `strings`, `table` and `regexp` have no
  Rust version: they time each engine's library.
- Compare two builds interleaved, not one run against an old number: the interpreter's times move
  by a few percent with where the linker puts its handlers.

## Running them

```
cargo build --release -p tsun-dev                                           # tsun
cargo build --release -p tsun-dev --features dere --target-dir target/jit   # tsun-dere
cargo build --release --manifest-path bench/native/Cargo.toml --target-dir target/native
bash bench/build-qjs.sh [path to lecodes-next]   # bench/engines/qjs.exe
bash bench/build-hermes.sh [tag]                 # bench/engines/hermes.exe, from source
bash bench/build-napi.sh                         # node's host functions
bun bench/compare.ts [filter] [--rounds N] [--save f.json] [--load f.json]
bun bench/bundled.ts <chisel checkout> [rounds]   # "Through a bundler"
```

`bench/compare.ts` prints every table it measures (the medians, the plain sources on tsundere,
what each run spent outside `main` among them); an engine whose binary is missing is skipped.
`tsun-dev run bench/micro/collections.js` times `Map` / `Set` operations one by one (`get` and
`has` by kind of key, `for..of` over a map's values, keys and entries, `[k, v]` of maps, sets and
arrays of pairs), in nanoseconds per
operation and minus the same loop without the call; `node bench/micro/collections.js` gives
V8's. `tsun-dev run bench/micro/fields.ts` times a method on fields declared numbers, a class's
and a derived class's typed fields and the same declared `number`
([language.md](language.md), "Typed fields"), in nanoseconds per call (`TSUN_DERE=0` on the
`dere` build: interpreted); `bench/micro/literals.ts` the same of functions given object literals
made in a typed layout, an instance of a class with the same `f64` fields, a literal of `number`
hints and an ordinary literal through the typed declaration, and the making of each.
`bench/micro/elems.js`, `props.js` and `calls.js` time single instructions in the forms real code
gives them, in nanoseconds per operation and minus a loop that does the same without it: `x[k]`
by the kind of the key (an int32, an integral double, a string, a symbol) and `x[k] = v`; `x.name`
by the form its site takes (one shape, several, an inherited or an own getter, a `length`, a
read off a primitive, a dictionary); a native's call, a JS call, closures, `new`, a variable a
closure captures in one call of many, and `for..of` over an array, a string, a set, a map and a
generator. `bench/micro/builtins.js` times the builtins that walk a whole value natively, in whole
milliseconds a row: `JSON.stringify` and `JSON.parse` of an array of records and of one kind of
value at a time (strings, doubles, integers, records of integers, empty objects, nulls, one long
string, an indented text), and `sort` of numbers by `(p, q) => p - q` and without a comparator;
`BUN_JSC_useJIT=0 bun bench/micro/builtins.js` gives JavaScriptCore's interpreter, `node --jitless`
V8's. `bench/run.ts` is the quick table of the interpreter's own variants. On a phone (arm64 Android):
`bash bench/phone/push.sh`, then `adb shell sh /data/local/tmp/tsun-dev/run.sh`.

## CPU cycle charts

Both charts show the same ten programs on a common scale. Bars show mean worker-thread
cycles in `main()` over seven runs. The right column shows the share spent on JIT
compilation. Chisel runs before measurement.

**Without Chisel**

![CPU cycles by program and execution mode without Chisel](figures/cycles.png)

**With Chisel**

![CPU cycles by program and execution mode after Chisel optimization](figures/chisel.png)

A separate thread samples the engine at randomized intervals of 16–34 µs using
Windows `QueryThreadCycleTime`. It assigns the cycles since the previous sample
to whatever was active at the time of sampling, such as a bytecode instruction,
JIT-generated code, a runtime helper or the JIT compiler. The breakdown is a
statistical estimate. Profiling adds overhead, so we measure the timings in
the tables separately with profiling disabled.

Each command runs the benchmarks and writes one PNG in `docs/figures`.
Use Windows x64, the repository's Rust toolchain and Python 3.10+ with Matplotlib.
Only the second command needs a Chisel checkout with the release bytecode backend
built. You can also pass the path to its executable.

```sh
python bench/figures.py
python bench/figures.py --chisel ../chisel
```
