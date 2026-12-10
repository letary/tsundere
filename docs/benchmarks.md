# Benchmarks

Seventeen programs on tsundere, QuickJS, V8 and as native Rust; what a call of a host function
costs; start-up. Measured 2026-12-10 on a desktop x64 (AMD Ryzen 9 9900X, Windows 11), tsundere
62a67cc, node v24.15.0, QuickJS 2026-06-04.

## Who is who

| Column | What runs |
|---|---|
| `tsun` | the interpreter. Strict: verifies everything, compiles nothing |
| `tsun-dere` | the same engine with its JIT (the `dere` feature). It warms only to code that declares its types |
| `qjs` | QuickJS |
| `v8-jitless` | `node --jitless`: V8's interpreter |
| `v8` | `node`: V8 with its JIT, the one to envy |
| `native` | the same algorithm in Rust, the one nobody catches |

## The programs

Milliseconds, the best of 7 rounds, timed inside the program. The first nine programs have a
source with declared types (`bench/typed/*.ts`: classes of `f64` fields, `f64` / `i32`), which is what
both tsundere columns run; the other engines run the plain JavaScript (`bench/*.js`). The last
eight declare nothing, so `tsun` runs what everyone runs and `tsun-dere` has nothing to say.

| | tsun | tsun-dere | qjs | v8-jitless | v8 | native |
|---|---|---|---|---|---|---|
| mandelbrot | 83.8 | 14.8 | 360 | 249 | 13.5 | 12.6 |
| intloop | 114 | 18.6 | 243 | 151 | 13.9 | 2.70 |
| fib | 206 | 84.9 | 547 | 397 | 51.7 | 14.0 |
| particles | 154 | 38.0 | 416 | 357 | 16.0 | 9.84 |
| mat4 | 97.8 | 28.5 | 312 | 289 | 8.40 | 3.78 |
| mat4struct | 167 | 60.9 | 542 | 381 | 16.2 | 3.00 |
| vecmath | 154 | 107 | 768 | 345 | 17.3 | 2.11 |
| nbody | 211 | 118 | 682 | 351 | 29.5 | 3.12 |
| raysphere | 68.9 | 54.9 | 262 | 137 | 10.8 | 1.19 |
| array | 91.0 | | 222 | 142 | 19.6 | 4.45 |
| classes | 182 | | 525 | 233 | 14.9 | 2.69 |
| collections | 75.7 | | 218 | 127 | 67.4 | 44.6 |
| concat | 65.6 | | 204 | 53.0 | 16.6 | 13.6 |
| parser | 87.6 | | 307 | 91.9 | 26.5 | 24.5 |
| regexp | 90.2 | | 163 | 48.3 | 18.5 | |
| strings | 98.8 | | 236 | 131 | 82.7 | |
| table | 97.0 | | 129 | 160 | 145 | |

What the numbers say:

- **Against the interpreters, `tsun` wins.** It is 1.3 to 5.0 times as fast as QuickJS on every
  program, and faster than V8's interpreter on all but `concat` and `regexp`.
- **`tsun-dere` is 1.3 to 6.1 times `tsun`** where the types are declared: most on loops of
  arithmetic (`mandelbrot`, `intloop`), least where every operation makes a new vector
  (`vecmath`, `nbody`, `raysphere`: the objects are still allocated, the methods still called;
  "Through a bundler", below, is the same code with them gone).
  Its column includes the compile: one cold run of `main`.
- **Code that declares nothing is interpreted**, with the JIT or without. There V8's JIT is
  1.1 to 12 times as fast as `tsun` (and slower on `table`).
- **V8's JIT is ahead of `tsun-dere`** on every typed program but `mandelbrot` (about equal): by
  1.6 times on `fib`, 2.4 on `particles`, 6.2 on `vecmath`.
- **Native code** is 1.2 (`mandelbrot`) to 68 times as fast as tsundere's best.

What each program stresses: `mandelbrot`, `intloop`, `fib` arithmetic, loops and calls;
`particles`, `mat4` fields and typed arrays read and written in place; `mat4struct`, `vecmath`,
`nbody`, `raysphere` small objects made per operation; `array`, `classes`, `collections`,
`parser` everyday JavaScript (closures, polymorphic calls, `Map` / `Set`, exceptions); `concat`,
`strings`, `regexp`, `table` the library (strings, regular expressions, JSON, big objects).

## Through a bundler

tsundere runs the program it is given: it inlines no method and removes no object. That is a
bundler's work, done before the engine sees the code: [chisel](https://github.com/letary/chisel)
writes a vector class's methods out at their calls and replaces a vector that does not escape by
its three numbers, and [`tsun`](https://github.com/den59k/tsun) runs a project through it. The
table above is the engine alone. These are the four programs that make an object per operation,
as written and through chisel (the typed source bundled, then run; V8 runs the JavaScript chisel
writes for the same bundle). Best of 7, the checksums the same. Measured 2026-12-06 (tsundere
a11f661), before the table above: its columns as written are that day's.

| | tsun | tsun, chisel | tsun-dere | tsun-dere, chisel | v8-jitless, chisel | v8 | v8, chisel | native |
|---|---|---|---|---|---|---|---|---|
| vecmath | 167 | 38.9 | 110 | 24.1 | 108 | 16.9 | 5.9 | 2.09 |
| nbody | 224 | 78.3 | 128 | 41.1 | 171 | 30.5 | 6.9 | 3.09 |
| raysphere | 72.7 | 22.2 | 60.2 | 15.2 | 56.4 | 10.7 | 8.6 | 1.18 |
| mat4struct | 172 | 135 | 82.7 | 58.9 | 295 | 15.9 | 14.0 | 2.99 |

- With the objects gone, `tsun` alone is faster than `tsun-dere` was with them: 39 ms against
  110 on `vecmath`. What was slow was the allocation and the calls, not the arithmetic.
- V8 gains from the same bundle (it removes most of those objects itself, not all), so it stays
  ahead of `tsun-dere` on a first run: by 1.8 to 6 times here. Against V8's interpreter `tsun` is 2 to 2.8 times
  as fast on the same code.
- `mat4struct` gains least: a matrix of sixteen fields returned from every multiply mostly
  escapes.
- **`tsun-dere`'s column pays for its compile**, and here that is much of it: `raysphere`'s
  `render` alone takes 7 ms to compile, in a program that then runs 4. `main` run a second time,
  with nothing left to compile: `vecmath` 12.9 ms, `nbody` 26.3, `raysphere` 3.9, `mat4struct`
  34.4 (`tsun`: 39.6, 79.5, 22.2, 135). That is what a program that runs for longer than a blink
  gets: 2 to 4 times V8's time on the bundle, and on `raysphere` under half of it.
- `native` is where this ends: in Rust a vector is a value that is never allocated, which is what
  the bundler makes of it here. It is 2 to 7 times as fast as V8 on the bundle, 11 to 20 times
  `tsun-dere`.
- chisel here is its main branch of this date, ahead of its last release.

## Calls of host functions

Nanoseconds per turn of a loop of 10,000,000 calls of `set4(id, x, y, z)`, a host function that
stores three floats (the typed source; the loop itself is the first row).

| | tsun | tsun-dere | native |
|---|---|---|---|
| the loop alone | 2.57 | 0.26 | |
| `api.set4(...)`, a property of a global object | 11.0 | 10.3 | |
| through a local (`const set4 = api.set4`) | 8.34 | 5.27 | |
| imported from `host:bench` with a declared signature | 7.83 | 1.68 | |
| the same Rust function called directly | | | 0.91 |

An imported function with a declared signature gets its numbers in machine registers from
compiled code: 1.4 ns above the loop ([host-imports.md](host-imports.md)). The other engines'
host functions were not measured in this run.

## Start-up

An empty program's whole process, best of 7: `tsun` and `tsun-dere` 6.0 to 6.6 ms, QuickJS 3.9, a
Rust program 4.4, node 28 to 32.

## How it is measured

- The time is taken inside the program: `bench/driver.js` calls `main()` between two `now()`
  readings. It leaves out the process's start-up and compiling the source; `tsun-dere` compiles a
  function at a call, so its time includes that.
- Every program runs once on every engine per round, one engine after another; a cell is the
  best of the rounds.
- Every engine's checksum of a program must equal the others' within 10^-9, or the run fails.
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
bash bench/build-napi.sh                         # node's host functions
bun bench/compare.ts [filter] [--rounds N] [--save f.json] [--load f.json]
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
generator. `bench/run.ts` is the quick table of the interpreter's own variants. On a phone (arm64 Android):
`bash bench/phone/push.sh`, then `adb shell sh /data/local/tmp/tsun-dev/run.sh`.
