# tsundere: architecture plan for the prototype

A TypeScript interpreter in Rust (100% nightly). The prototype exists to answer one question:
can an interpreter built this way beat QuickJS by 1.5–2x on game-style code? The answer on x64 is
in "Results"; the sections before it describe the design as built.

Reference designs: QuickJS (value ownership, atoms, shapes, upvalues) and Luau (register bytecode,
inline caches, a fast interpreter without a JIT).

## The engine and a bundler

A bundler (chisel is the one that exists) changes the program; the engine executes it. What
turns a program into another program that is still ordinary JS (linking, fusing method chains,
inlining, minifying) is the bundler's: every engine gains from it. How a tree runs (the layout
of values and objects, the instructions, the checks at run time, the JIT) is the engine's. One
table beside the tree passes between them (`compile_tree`): the declared number types, the
struct classes, the predictions, the functions' real names; the engine decides what of it to
trust and checks it. The engine knows no SDK and no class by name: a struct class of an author
is treated as any other.

## Scope of the language

- Always strict mode, modules only. No `eval`, `with`, `Function()`, `arguments` (a rest
  parameter replaces it).
- Input is TypeScript (a `.ts` file; any other file is parsed as JavaScript); types are parsed
  and kept as hints, never trusted (see "Type hints").
- Prototype subset: numbers, booleans, strings (literals, template literals, `+`, comparisons,
  `length`, indexing, string keys) and the conversions between them and objects (ToPrimitive
  calls the program's `valueOf` / `toString`), `typeof`, `let` / `const` / `var`, functions
  (objects with properties of their own), closures, `this` (in arrows too), `if` / `while` /
  `for` / `do..while` / `for..of` / `for..in`, `switch`, labels, destructuring, default and rest
  parameters, spread, `?.`, `??`, `**`, `==` (see "The rest of the language"), object literals
  (methods, accessors, computed keys, spread), property get / set, `in`, `delete`, arrays,
  `print`, a clock; `throw`, `try` / `catch` / `finally`, the error constructors, `new`,
  `instanceof`, classes (see "Exceptions", "Classes and objects"); the builtins on the native
  contract (see 12); BigInt (see 15), with its typed arrays (`BigInt64Array`,
  `BigUint64Array`) and DataView's BigInt accessors.
- Not in the engine: modules (a bundler links the program), `eval` and `Function()` from
  source, `with`, `Temporal`. A runtime error is a JS exception; what is not supported yet is
  rejected when the program is compiled, or prints a message and exits.

## Layout

```
crates/vm       tsundere-vm, the library a program uses: compile, the bytecode file, the
                embedding API (engine, contexts, values, native functions, host classes), the
                bundler's entry (`bundler` feature); the embedder of the crates below
crates/compiler SWC parse -> scope analysis -> bytecode compiler
crates/core     value, heap, atoms, shapes, interpreter, the native contract
crates/builtins the builtins, on the native contract only (no `unsafe`)
crates/regexp   the regular expression engine behind `RegExp`; knows nothing of the VM (no `unsafe`)
crates/jit      the Cranelift JIT for typed code (only through the `dere` feature)
crates/capi     the C API (`include/tsundere.h`): the engine as a static library or a DLL, on
                tsundere-vm's shared layer
crates/dev      tsun-dev run <file> [--stats] | dis <file> | verify <file> | compile <file> -o <out>:
                the repository's tool for its tests and benchmarks (published nowhere)
bench/         the benchmark programs, the runner (run.ts), the QuickJS baseline host
tests/         the regression net (run.ts) and its cases
```

```
cargo build --release                                                       # target/release/tsun-dev.exe
cargo build --release -p tsun-dev --features loop-dispatch --target-dir target/loop
cargo build --release -p tsun-dev --features no-ic         --target-dir target/noic
cargo build --release -p tsun-dev --features stats         --target-dir target/stats
cargo build --release -p tsun-dev --features dere           --target-dir target/jit
cargo build --release -p tsun-dev --features dere,stats     --target-dir target/jit-stats
bun tests/run.ts [filter]    # every executor whose binary exists
tsun-dev verify <file> --jit # (a dere build) every function compiled: what, how long, how big
cargo build --release -p tsun-dev --features mem-limit,fuzz --target-dir target/fuzz
bun tests/verify-fuzz.ts     # the verifier's mutation fuzzer ("The bytecode verifier")
bash bench/build-qjs.sh      # the baseline: links the LeCodes desktop host's quickjs.lib
bun bench/run.ts [filter]    # the table; engines whose binary is missing are skipped
```

## Core decisions

### 1. Value: 8 bytes, NaN-boxed

- A double is stored as is (NaNs canonicalised). Everything else lives in the quiet-NaN space:
  16-bit tag + 48-bit payload.
- Tags: int32, the specials (undefined, null, false, true, and the reserved `EXCEPTION`), object,
  string, closure cell (`0xFFFA`: refcounted, never an object; only the cell opcodes and closure
  creation handle one), BigInt (`0xFFFB`, "15. BigInt"), and a symbol (its property key, an
  immediate: "Symbols"). Heap tags are grouped so that "is refcounted" is one unsigned compare.
- The hardware default NaN (`0xFFF8_0000_0000_0000`) stays a double and the tags start right
  above it, so results of `+ - * /` are stored without a NaN check. Doubles from anywhere else go
  through `Value::number`.
- `Value` is the raw `Copy` form the interpreter keeps in registers; counts are moved by hand
  there. Outside the VM crate it is opaque and stays on its thread (not `Send` / `Sync`): its bits
  can be read, a value made from a number or a primitive, anything else only through `unsafe`
  (`Value::from_bits`), and every public function that reads the cell a value points to is
  `unsafe` with its contract written down. Bytecode is trusted the same way: `Proto::new` and
  `Module::new` are `unsafe` (the compiler vouches for its output), and the verifier proves what
  the interpreter assumes of a module ("The bytecode verifier"). The 16-byte layout was not
  tried: the float benchmark already matches JavaScriptCore.
- 48-bit payload needs untagged pointers. Android's allocator tags the top byte of heap pointers,
  so on Unix the heap chunks come from mmap, never from `malloc`.

### 2. Memory: reference counting + a cycle collector

- Non-atomic count in the object header; the VM is `!Send`.
- Registers own their values. Reading a register as an operand is a borrow: no count traffic.
  Numbers never touch a count. A write releases what the register held.
- A dead temporary keeps its reference until the register is overwritten or the frame returns.
  That delays a release compared to QuickJS; where it matters the compiler can emit a kill.
- Allocator: size-class free lists (16-byte steps up to 512) over 1 MB chunks. A free cell keeps
  a header marked free. A larger cell (a long string, a closure that captures 59 or more
  variables, an object with more than 62 inline slots) is a block of its own (the system
  allocator; mmap on Unix), freed by the size its kind recomputes.
- An array's elements ("Array storage", below) are in its own cell when it is made with its
  length known, else in a block of the size classes (a cell of kind `KIND_ELEMS`, which the heap
  walk passes over: its array names its elements), and only past 63 elements in a block of the
  system allocator. A typed array's bytes are in its own cell up to 464 of them (`typedarray.rs`,
  "Where the bytes are"; "13. JIT", "Typed arrays made and filled at once").
- Cycle collector (not written): trial deletion, but over the chunks instead of a list of
  objects: the free mark tells cells apart, so an object carries no list links (QuickJS spends
  16 bytes and a list insert per object on them). It cannot be built on the allocator as it is:
  nothing lists the chunks, a free cell does not record its size class, and large cells (strings,
  and closures and objects past 512 bytes, which do hold references) are outside the chunks. A
  chunk list, a size class per chunk and a list of the large cells come first.
- The heap is a process-wide static in the prototype: one VM at a time (`Vm::new` checks), and a
  reentrant lock that the VM holds for its life and the compiler's entry points (`tsundere_core::build`)
  take, so that compiling on another thread waits instead of racing.

### 3. Atoms

Property names are interned to a `u32`, keyed by their WTF-8 bytes (a JS string can hold lone
surrogates; a well-formed name is plain UTF-8). The compiler interns the names it sees; a string
used as a key at run time is interned once and remembers its atom. Only a write interns: a read
looks the name up without inserting it (`rt::find_wtf8`), since a name never interned is on no
shape, so a loop over missing keys does not grow the table (atoms are never freed). A number key on a plain object
is the atom of its decimal string (`o[1]` is `o["1"]`); integer atoms (a tag bit, no hashing) are
not built.

The table is open addressing over slots that hold an atom and the hash of its name, at most half
full; the hash is a fast non-cryptographic one (a word of the name at a time, folded multiplies),
since a fresh string used as a key (`counts[w]` with `w` just made) is hashed in place on every
lookup, and a probe compares the hash before the bytes. A shape's key table (past 8 keys) hashes
atoms with a multiply.

### 4. Objects and shapes

- Object = header + shape pointer + inline slots; an overflow array only past the inline capacity.
  An object literal allocates the exact size class, so `{x, y, z}` is one allocation. **A/B**
  against QuickJS's separate property array.
- Shape = a node in a transition tree (parent + added atom and flags -> child). It also holds the
  prototype, so a method lookup through the prototype is guarded by the receiver's shape alone,
  and each slot's flags (an accessor, not enumerable, read-only, not configurable), so a cached
  slot is always a data property, and whether properties can be added (`extensible`: a closed
  object's shape is a transition of its own, "Classes and objects"). A realm prototype is held without a count (statics keep it until the VM is
  dropped); one of the program's (a class's, a function's `prototype`) is counted by every object
  whose shape descends from a root marked `counted` (see "Classes and objects").
- Lookup inside a shape: linear scan up to 8 properties, a hash table above.
- A child shape copies its parent's key list, which is fine for a record and ruinous for a table
  (8,000 keys on one object took 455 ms and 639 MB). So past 64 properties an object gets a
  **dictionary shape**: a shape of its own, outside the tree, changed in place on every add,
  delete or redefinition and freed with the object. A delete leaves a hole instead of moving the
  slots after it; the holes are squeezed out when they are half of the slots. No cache is ever
  proved by a dictionary shape (it changes under its address, and the address is reused after it
  is freed, while a tree shape never changes and is never freed): the places that would record
  one refuse it (`shape.rs`, "Dictionary shapes"). The same 8,000 keys now take 2 ms.
- Shapes are never freed, and a shape's transitions are a table once there are more than 8: a
  program that makes many small objects under keys of its own invention still grows the tree
  without bound (each such object is below the dictionary limit).
- A function's properties grow from roots of their own (prototype `Function.prototype` or a parent
  class, no inline slots), so no cache proved on an object matches a function; they live in the
  function's overflow array, at the same offset as an object's.

**Array storage** (`object.rs`, "Storage" at `Array`). An array is a cell of 48 bytes (its shape,
its named properties, `len`, `cap`, `elems`, `holes`) and its elements, which every reader reaches
through `elems`, wherever they are:

- *In its own cell*, after the struct, when it is made with its length known: a literal (`NewArr`,
  `NewArrK`), `new Array(n)` (its holes), whatever a builtin or the VM makes from a list (`slice`,
  `map`, a spread, a rest parameter, `Object.keys`). The cell takes the size class of its elements
  and uses all of it (`[a, b, c]` is an 80-byte cell with room for 4), up to 58 elements, the
  largest cell of the size classes; `hdr.c` says how many, which the free needs. One allocation
  and one free make and drop the array.
- *In a block of the size classes* once it grows past that room (`array_grow`: twice the room, 4 at
  least): a cell of kind `KIND_ELEMS` (a header, then up to 63 values), which the heap walk meets
  and passes over (`gc.rs` names an array's elements through `elems`, as it always did). The
  cell's own room is left unused. `[]` has none, so `[]` and its first pushes take a cell and a
  block.
- *In a block of the system allocator* past 63 elements, grown by `realloc` to powers of two.

What the three share: `elems` points at the elements, `cap` is the room there, a block is freed by
`free_elems` (none when `elems` is the cell's own room; by `cap`, a size class's or the system's).
Nothing else changed: the dense kinds, holes, `length` writes, the closed bits and every native that
reads elements see `elems` and `len` as before, and a move out of the cell copies the values with
their counts. Measured (x64, Windows, 2 million in a loop, the previous engine with its `[]` fixed:
it called `copy_nonoverlapping` with a null pointer, undefined behaviour that the build turned into
an allocation of 0 bytes per `[]`, never freed, 62 ns):

| | before | after |
|---|---|---|
| `[i, 1, 2]` | 23.2 ns | 6.8 |
| `[0, 1, 2]` (a template) | 20.5 | 5.1 |
| 16 numbers | 35.2 | 19.4 |
| `f64[]` of 16 | 48.8 | 31.2 |
| `new Array(16)` | 96.7 | 17.5 |
| `[]` and 4 `push`es | 47.5 | 33.0 |

The element block was the cost (the system allocator's `malloc` and `free` about 19 ns of the 23 on
Windows, and a call of `memcpy` for three values); `new Array(n)` now makes its holes at once
(`Cx::array_of_holes`) instead of setting `length` through the generic path and growing three times.
Memory: `[a, b, c]` is 80 bytes in one cell, where it was 48 and a 24-byte block of the system
allocator (with that allocator's header, 16 bytes on Windows); a `Mat4` (`m: f64[]` of 16) is 32 +
176 bytes, where it was 32 + 48 + 128 and a header.

### 5. Inline caches

- The cache lives in the bytecode, in the words after the instruction: a property read or write
  is 7 words (the instruction, the atom, the receiver's shape, a slot address, the prototype
  epoch). No separate feedback array to load.
- The generic opcode rewrites itself on first hit (quickening). Proved by the receiver's shape
  alone: `GetPropOwn` / `SetPropOwn` (own inline slot), `GetPropExtra` / `SetPropExtra` (own slot
  of the overflow array: an object past its inline capacity, a function), `GetArrLen`. Proved by
  the shape and the **prototype epoch**: `GetPropProto` (a data slot of an object anywhere up the
  chain, read through its cached address), `SetPropAdd` (a new property into a free inline slot
  of an extensible object, where the write meets no setter and no read-only property of that name
  up the chain: the cached shape is the child, its parent the guard), `GetPropGetter` /
  `SetPropSetter` (an inherited accessor). A write is never cached for a shape with a read-only
  slot.
- The prototype epoch (`shape.rs`) is one counter that stands for "no prototype changed its
  layout": an object that is some shape's prototype has a shape of a lineage of its own
  (`is_proto`), every change of such an object's shape moves the counter, and so does an object
  becoming a prototype (a root is found by its prototype's address, which a new object can
  reuse). A cached add is never proved for a prototype, so the only fast path that changes a
  shape never needs to move it. The cost of the scheme is that a program which keeps changing
  prototypes loses every chain cache each time; class definitions do it at start-up only.
- An inherited getter or setter runs as a frame, not as a nested run of the interpreter
  (`interp/accessors.rs`): the frame is built above the caller's registers with the property
  instruction's address below it, and returns to one of two instructions that belong to no
  function (`GetterEnd`, `SetterEnd`), which finish the property instruction in the caller. So a
  recursion through accessors is bounded by the register stack like any call. An own accessor,
  and one that is not a JS function, take the generic path.
- A site's own cache holds one shape. A site that misses on a second shape becomes `GetPropPoly`
  / `SetPropPoly` for good and asks a table the runtime shares (`interp/poly.rs`): direct-mapped
  by (shape, atom), 2048 entries, each one of the answers above with the same proof. A method of
  a base class that reads `this.x` on every subclass's instances pays a hash and three compares
  per access there, instead of a lookup and a rewrite of the instruction whenever the shape
  changes. What no shape proves (an own accessor, an array's length at such a site) is looked up
  every time.
- A property that nothing on the receiver's chain has is cached too (`props::ABSENT`): as the
  cached form of a slot up the chain (`GetPropProto`, and its entry of the shared table) whose
  address is a static that holds undefined, so the shape and the epoch prove it as they prove a
  prototype's slot, and compiled code reads it as one. The names some kind of receiver answers
  without its shape (`length`, `name`, `prototype`, `__proto__`, a typed array's `byteLength`,
  `byteOffset`, `buffer` and a number's text) are never cached so: a typed array and an object
  made with its prototype can share a shape. `src.m ?? src` of a typed array and `v.x ?? v[0]` of
  an array were the whole chain's lookup each time (about 300 instructions); they are a shape
  compare, an epoch compare and a load.
- An object literal is one instruction: its final shape is computed at compile time and embedded,
  so `NewObj` allocates and moves the values in, with no transitions at run time.
- Bytecode therefore embeds shape pointers and atom ids, which mean something only in the process
  that made them: it cannot be saved, or compiled ahead of time, as it is. Doing either needs the
  atoms and literal shapes as a table the code refers to by index, and the caches cleared.
- Adding a property past the inline capacity takes the generic path, uncached.
- A shape with more than 8 keys finds a key through a hash table (one multiplication per atom).
  An object past 64 properties has a dictionary shape and is never cached ("Objects and shapes").
- The `no-ic` feature keeps every site generic: N-body 256 ms without caches, 188 ms with.

### 6. Bytecode: register-based, fixed 32-bit words

- `op:8 A:8 B:8 C:8`, plus `op:8 A:8 Bx:16` and an optional following AUX word (cache index,
  wide operands).
- Per-function constant table. Up to 250 registers per frame: the compiler rejects a function
  that needs more (no wide-operand form exists).
- Specialised forms from the start: op-with-constant (`AddK`), compare-and-jump (`JmpLt`),
  small-int immediates.
- A conditional jump is one instruction (compare and jump) plus an AUX word with the offset;
  loops test at the bottom, so an iteration costs one of them.
- Opcodes are declared once, in a table (`for_each_op!` in `interp/mod.rs`): name, the words the
  instruction occupies (data, the one place `opcode::len` reads), and the path of its
  `#[inline(always)]` body in the submodule of its topic (`interp/numbers.rs`, `props.rs`, ...,
  each with its own imports). The table generates the enum and both dispatchers from the same
  bodies; the encoders check their field widths in debug builds.

### 7. Dispatch

- Primary: one function per opcode, `become` to the next handler, state (`pc`, `base`, `vm`) in
  argument registers. Nightly: `explicit_tail_calls`, a preserve-none calling convention.
- Fallback: `loop { match }` generated from the same handler bodies.
- Slow paths are out-of-line functions that take and return values; the state struct never
  escapes by reference, or it would leave the registers.
- On x64 the two measured the same while the opcode set was small. With about 120 opcodes the
  loop form fell behind on call-heavy code (`fib`: 453 ms against 269) and stayed level elsewhere:
  one function holding every opcode is at the mercy of the compiler's register allocation, a
  function per opcode is not. Tail calls are the dispatcher; the loop stays as the fallback for
  a target without them. On arm64 the gap is everywhere: the loop form is 1.2–1.8x slower on
  every benchmark (see the arm64 results), and slower than QuickJS on `fib`.

### 8. Frames and calls

- One contiguous register stack owned by the VM. A frame is a window on it.
- The caller builds the window `callee, link, link, this, args...` in consecutive registers; the
  callee's base is `this` (register 0, parameters from 1). No argument copy, no heap allocation
  per call. The two link slots hold the return pc and the caller's base as raw pointers.
- A call with a spread (`CallSpread`) gets its arguments as an array the compiler built and
  moves them into the window first; a rest parameter is gathered on the cold path of a call
  (see "The rest of the language").
- Nothing initialises a new frame: slots above a live frame hold either a value that needs no
  release or a dead reference the caller still owns, and a return releases what is left in the
  callee's window. The compiler guarantees that everything above a call window is dead.
- A JS -> JS call does not recurse on the native stack: the handler jumps to the callee's first
  instruction. Consequence: a generator or async function is a frame window moved to the heap,
  not a second native stack.
- The native stack is re-entered only when a native function calls back into JS.

### 9. Closures

A local that an inner function uses lives in a heap cell from its declaration on; the register
holds the cell, and a closure holds the cells it captured. Both functions reach the variable
through the cell, so a return has nothing to close (Lua-style open upvalues would add a check to
every return). The cell is created at the start of the variable's block: a loop body gets a fresh
one per iteration, which is the per-iteration binding of `let`. A scope-aware pass (`Captures`)
decides which locals are captured before a function is compiled; the rest are plain registers.
A captured `for (let ...)` head variable is copied to a fresh cell before each update, the same
way. `this` is such a variable too, named "this" at register 0: an arrow that reads it makes the
enclosing function box register 0, and reaches it as an upvalue.

### 10. Numbers

int32 and double. An arithmetic handler tests "both int32" (add with overflow check), then "both
double", then calls the cold generic path.

### 11. Types

Measured first, with an experiment (since removed): a switch made the compiler treat every
number inside a function as a double / an int32 without proof and emit unchecked opcodes
(`AddF`, `JLtW`, ...; an int32 result still tests for overflow). Unsound, but it priced the tag
checks.

| | generic | assumed | gain |
|---|---|---|---|
| mandelbrot (`f64`) | 151 ms | 83 ms | 1.82x |
| intloop (`i32`) | 117 ms | 100 ms | 1.17x |
| fib (`i32`) | 258 ms | 247 ms | 1.04x |

So `f64` is worth building and `i32` is marginal: an int32 pair is already one test, while a
double costs a failed int test, two range tests and the int / double mixing that literals cause
(`2 * x`). Knowing a value is `f64` also lets a literal next to it compile as a double.

The design decided on. Built so far: annotations on `let` / `const`, parameters and results,
the checking pass, the gates, the loop-counter proof (`crates/compiler/src/compile/`, whose module headers
list the rules; `crates/compiler/tests/typed.rs` guards the rejections). With declared types
(`bench/typed/`) Mandelbrot runs in 87 ms against 161 ms untyped, intloop in 113 ms against 127:
the ceiling the experiment measured.


- **Two types the VM understands: `f64` and `i32`** (the plugin contract's aliases of `number`,
  so a browser runs the same source unchanged). `number` stays dynamic, on the generic path:
  code that does not use the two types is neither checked nor slowed.
- **The compiler trusts them because it enforces them.** tsc cannot: to it both are `number`. A
  pass of our own rejects any flow into an `f64` / `i32` place that is not a literal, arithmetic
  on typed values, another typed place, or a typed function's result. The same holds for an
  object or array type that contains such fields: no `as`, no `any` in either direction. With
  that, typed code needs no guards, no second copy of the bytecode and no fallback.
- **One gate, written by the programmer: `f64(x)` / `i32(x)`.** They are ordinary SDK functions
  (`+x`, `x | 0`), so the result is the same in a browser; in the VM they are the only place a
  typed value is checked or converted at run time, and they convert as the functions do: a value
  that is not a number goes through ToNumber (a string parsed, an object's `valueOf` called), so
  typed code computes what its untyped text does. An implicit flow from `any` or `number` is a
  compile error. (Chosen because it is the smaller mechanism; relaxing it later to an automatic
  check at the boundary accepts strictly more programs.)
- **`i32` overflow is proved or made explicit.** A sum whose range the compiler can bound (a loop
  counter under `i < n`, `i * 4 + 1` under `i < 16`: "The counter proof, widened") stays `i32`;
  any other `i32` arithmetic has type `f64` unless it is wrapped: `i32(a + b)`. Never a silent
  wrap, so never a result a browser would not produce.
- **What soundness also needed** (found while building):
  - a typed local cannot be used before its declaration, checked by source order: its register
    may still hold a stale reference, and an `f64` operation on those bits would forge a pointer;
  - a typed cell or module slot is created holding a zero of its type, since an inner function
    can read it before the declaration runs;
  - a function with typed parameters or result is a module-level declaration, called directly by
    name with exactly its parameters, never used as a value, and every path of it returns; any
    other function (a method, an arrow) converts its typed parameters at its entry ("Functions
    called as values", below);
  - `&&` and `||` are dynamic, and so is a bitwise operator with a dynamic operand outside a
    converting tree ("Inference"): a typed place needs a gate around them. A bitwise operator
    converts an `f64` operand as JS does (ToInt32). `?:` flows into a typed place branch by branch, each branch checked as a
    value of its own, and is typed as an operand when both branches are (`i32` with `f64` is an
    `f64`); a comma expression has the type of its last part. (Both are what a minifier makes of
    `if (c) return a; return b;` and of the statements before a `return`: "Types from a bundler".)
- **Typed fields are a struct class's** ("Struct classes", below): a class that implements
  `Struct`, whose fields are `f64` / `i32`, read and written unchecked where the program predicts
  one, behind a guard. A field declared `x: f64` on any other class is rejected (a field is
  dynamic). Arrays of numbers are dense arrays (`f64[]`, `i32[]`) and typed arrays, their elements
  read and written the same way ("Dense arrays", below).
- **Locals are inferred** ("Inference", below): a local that declares no type is typed by what
  flows into it, so an author writes types at declarations only. The SDK's own math types
  (`Vec2`, `Vec3`, `Quat`, `Mat4`) are struct classes.

**Types from a bundler.** An app reaches the engine through a bundler (chisel), which strips
TypeScript's syntax when it parses a module, then links and minifies: the tree it hands over
(`compile_tree`, "Positions in the sources") has no annotation left, and its names are the
minifier's. The types travel beside the tree as a table (`compile::Types`, `compile/table.rs`):
each `f64` / `i32` by where its node starts, which the linker and the minifier keep as they keep
the places real names are found by: a variable's or a parameter's name, a function's node for its
result. The compiler takes an entry where an annotation would stand and holds it to every rule
above: a table's type is an annotation's (a tree stripped into a table compiles to the bytecode of
its annotated source, instruction for instruction: `crates/compiler/tests/table.rs`).

- **Lenient.** The minified tree is not the modules: a function inlined into an expression, a
  value of another kind flowing into a typed variable. An error of the rules there is no error of
  the program: it names the entries it is about (the place of a flow, a function's signature, the
  variables of a typed operand), they are dropped (compiled untyped) and the tree is compiled
  again, until a compile meets none; what depended on a dropped entry meets an error of its own in
  the next compile and is dropped in turn. An error that names no entry drops all of them, and
  eight compiles that keep finding errors end the same way: what fails then is the tree's own. The
  types never make a build fail. *Why a kept type is sound*: the compile that is kept met no error
  with its entries, so each typed binding, parameter and result in it passed the same checks an
  annotation passes, on the tree that runs; those checks never relied on how the source was made.
  The verifier then proves the typed operands from the bytecode alone, as for any module.
- **The gates** in a tree are the SDK's functions under the minifier's names. The table names their
  declarations (`TypeTable::gates`); a call of one compiles to `ToF64` / `ToI32` when the declaration
  is the gate's JS form, `return +x` / `return x | 0`, so the instruction computes what the call
  would.
- **The author's errors.** `check` compiles one module as the bundler parsed it (imports and
  exports taken for what they bind, the signatures of its typed imports given) with the table held
  strictly: each error is reported at its place in the source, and the compile goes on after most of
  them, so one check reports each place once. chisel runs it before linking, and an error fails the
  build. One implementation of the rules serves both.
- **What a minifier does to typed code**, measured on two typed samples through chisel with
  `minify: true`: (1) the Mandelbrot and int-loop above as an app, (2) a 3-module app of typed
  helpers, a noise field and a particle system with dynamic fields behind gates. Of the types the
  modules declare, how many have their node in the tree the engine compiles, and how many it
  compiles typed:

  | | (1) | (2) |
  |---|---|---|
  | declared | 26 | 59 |
  | the minifier's own tree: in it, typed | 20, 11 | 49, 0 |
  | the calls of typed functions and gates kept: in it, typed by the rules as they were | 26, 18 | 58, 38 (with the counter proof's change below) |
  | typed with the three forms below | 26 | 58 |

  The minifier inlines a gate as `+x` / `0 | x` (a dynamic value to these rules: every flow from
  the heap dies, and with it all of the second sample) and a function called once into its caller
  as a function expression (its parameters and result gone). So chisel minifies the tree it hands
  over a second time with those calls marked `/*#__NOINLINE__*/` (the text is the minifier's own
  first minification). In that tree three forms remained: an inner loop's counter given the outer
  one's name (the counter proof saw two writes), a loop step joined with the statements before it
  into a comma expression (`u = ..., r = t, c++`), and `return c ? a : b` / `return (h = ..., h ^ h
  >> 16)` for `if`s and statements before a `return`. The proof now leaves out a scope that binds
  the counter's name and a nested function (a register counter is named by none: `Captures` would
  have made it a cell), and takes a comma expression's parts as statements; `?:` and `,` are typed
  as above. The one type left out of the tree in the second sample is a `const` used once, inlined
  into the typed expression that read it.

**Typed fields, measured.** What exists: nothing; a field's value is a `Value` in a slot behind a
shape, a read is a dynamic value that typed code gates. On an N-body over mutable objects (five
bodies `{x, y, z, vx, vy, vz, m}`, the pairs' force loop reading and writing fields; minimum of 5,
x64):

| | interpreter | JIT |
|---|---|---|
| untyped | 93 ms | 94 ms |
| typed locals, every field read through `f64(...)` | 98 ms | 97 ms (not compiled: it leaves at the first `GetProp`) |
| every field a typed local of one function (35, the pairs unrolled) | 32 ms | 32 ms (not compiled: it leaves at its first load, and at each `Math.sqrt` call) |

The field traffic is the cost (93 against 32 ms), and in the interpreter typed fields would not
remove it: a typed read is still the cached `GetProp`, less the gate's test, a few % on this loop.
What they would buy is the JIT: a read and a write proved by the shape compile to a guarded load
and store, and the force loop runs compiled, as Mandelbrot does (6.3x there); with `Math.sqrt`
compiled in too (an intrinsic, not a call) an estimate is 10-20 ms. What they would take: a slot
type on the shape, set by a typed class's constructor; a store of another kind (any untyped
code, `Object.assign`, `defineProperty`, `delete`) takes the object to an untyped shape, so the
generic store paths and every cached store from untyped code test it; a typed read (`GetPropF`)
proved by the shape, a gate on a miss; the verifier's rules, the file's opcodes (a `VERSION`),
and the JIT's guarded loads and stores. The SDK's `Vec3` is mutable by any code, so its typed
fields would live on the demoting path.

**Struct classes.** A class that implements the SDK's `Struct` (an empty interface, a global type
like `f64`) and declares its fields `f64` / `i32` has one shape for life, each field in an inline
slot that always holds a number of its kind; the compiler reads and writes a field as an unchecked
number where the program says the value is probably such an instance, behind a guard. No
decorator, no new syntax: for TypeScript and every other engine it is an ordinary class.

```ts
export class Vec3 implements Struct {
  x: f64
  y: f64
  z: f64
  add(v: Vec3Like): Vec3 { return new Vec3(this.x + cx(v), this.y + cy(v), this.z + cz(v)) }
}
```

- **The class** (`tsundere_core::structs`, `shape.rs` "Struct shapes"). Its constructor's proto lists
  the fields (`Proto::struct_fields`: name and kind, in slot order; in the file, part of the
  function's record), and `new` gives the instance its struct shape: the fields its first keys, in
  inline slots, each `FIXED`, the shape not extensible, `kinds` saying what each slot holds, every
  slot a zero of its kind. A field without an initialiser defines nothing (a slot starts as 0);
  one with an initialiser is written in `%init`. Once its members are defined the prototype is
  closed (`ClassClose`, as `Object.freeze`): a method found on it stays the one found.
- **Every store converts**, from any code, as a `Float64Array` element's does (`+x`, `x | 0` for an
  `i32`): the generic write (`set_prop_slow`, `set_named`, which the builtins, `Object.assign`,
  `Reflect.set` and the C API reach) runs ToNumber first, then writes the number; the cached form
  of an untyped write (`SetPropNum`) converts a number in place; `defineProperty` of a value is
  converted the same; the shared cache is never filled for such a slot (a site that sees several
  shapes looks the write up). What cannot keep the invariant is refused by JS's own rules (a field
  is `FIXED`, the shape closed: `delete`, an accessor, a new property, a new prototype are
  TypeErrors) or moves the object to an ordinary shape of the same layout, its slots still numbers
  (`freeze`, a field made read-only, the object made a prototype); an internal key (a private name,
  a `WeakMap`'s entry) keeps the kinds. A class that extends a struct class is refused when it is
  made (a TypeError).
- **Predictions** (`compile/structs.rs`): a variable or a parameter declared with the class, or
  with a union alias that has it as its one struct member (`Vec3Like = Vec3 | readonly [number,
  number, number] | number[]`), a `let` / `const` initialised with such a value (when it declares
  no type), `new C(...)`, `this` in the class's methods, the result of a function or a method
  declared to return the class. A prediction is a hint and never a type.
- **Guarded reads** (`GetFieldF` / `GetFieldW`, `interp/fields.rs`): `p.x` where `p` is `this` or
  a variable predicted a struct with a field `x`; `p.x ?? e` (a field is a number: `e` never runs);
  and `h(p)` where `h` is a module-level helper `(p) => p.x ?? e` the module never assigns, made
  before the call can run (the SDK's `cx`). The instruction compares the receiver's shape with the
  one it caches; on another shape its slow path proves the shape (a struct's whose slot C is the
  field of that name and kind) and caches it, or jumps to its miss.
- **Regions.** A tree of typed operations whose leaves are guarded reads, literals and typed
  variables is compiled twice: typed (the unchecked instructions of "Types"), and as written;
  every guard's miss jumps to the start of the second copy. A region does nothing before its last
  guard that running it again could tell (it reads variables and fields and computes), so a program
  where TypeScript lied computes exactly what its untyped text does. Its value leaves it as a
  value (a double on the typed path) or, as a gate's argument, converted. A lone field read in an
  untyped expression stays a property read: the cache serves it as fast.
- **Guarded writes** (`SetFieldF` / `SetFieldW`): `p.x = e` / `p.x op= e` where the value is such a
  tree: computed typed and written; the write's miss is the generic write of the same value, a
  guard's miss in the value the assignment as written.
- **`new` without its call** (`NewStruct`, `compile/fresh.rs`, `interp/calls.rs`): a struct class
  whose instances get nothing but their fields (no parent, no initialiser, no private member) and
  whose constructor, on the path a call's constant arguments choose through its tests of its
  parameters' truthiness, only stores parameters into fields up to its end or a `return;`
  (`StorePath`: the SDK's `if (own) { this.m = src; return }`), is made at such a `new` of the
  class known at the call (its name, never assigned; the class's own name inside it) with no frame:
  `NewStruct A B C` + the constructor's function, which argument each field takes and which fields
  make an array dense, and a miss. When R[A] is a closure of that function and each number field's
  argument a number, the instance is made as `new` makes it (`func::new_this`) and each field takes
  its argument (a reference's count moved out of the window, a number as its kind holds it, an array
  for an `f64[]` / `i32[]` field made dense first, as the constructor's store makes it); else it
  jumps to the `new` as written (`NewSelf`, `NewEnd`), placed after the statement as a converting
  read's stub is, having done nothing. Why it is the same program: the constructor would run
  nothing but those stores, and an instance no code has seen cannot tell when it was made. A
  hoisted function compiled before the class names its constructor once it is (`fix_new_structs`;
  one whose class failed its rules after all becomes a jump to its miss). The verifier proves the
  words (a base class's constructor of a struct of at most eight fields, each argument inside the
  window and taken by one field at most, only a reference field making an array dense) and the
  window as `NewSelf`'s, spent after it; the callee is tested at run time.
- **The rules**, errors at their place in a module as written (`check`; a bundler's tree drops a
  struct that does not keep them, which compiles as an ordinary class): every field `f64` or
  `i32`, under a plain name; no `extends`, nothing extending it; no `delete` of a field of a
  declared struct, no assignment to `C.prototype.m`, where the compiler sees them.
- **The verifier** knows the kind of a field instruction's register by its opcode and checks a
  struct's field list (a base class's constructor, at most 32 fields, distinct names, each `F64`
  or `I32`); the slot is proved at run time by the guard's fill, as a property cache's slot is.

What differs from a browser is only what goes around TypeScript: a non-number stored in a field
becomes a number, a property added is a TypeError, a field read before the constructor writes it
is 0. The text path (a device's fallback compiler, which sees no marker) compiles the class as an
ordinary one: `struct-text.js` is `struct-fields.ts` as a bundler prints it, with the same output.

*Measured* (x64, the plain interpreter, minimum of 7; each program prints the same in every
form). The untyped text is the same program without the marker, as the text path compiles it:

| | untyped text | struct |
|---|---|---|
| swarm: the SDK's style, pure methods (`sub`, `scale`, `scaleAndAdd`, `dot`), 1,000 vectors x 300 steps | 180 ms | 90 ms |
| in place: fields read and written through `pos[i]`, 1,000 x 1,000 | 64 | 64 |
| N-body over `Body` objects, the arithmetic untyped | 94.5 | 91.9 |
| the same, `f64` locals and `f64(bi.x - bj.x)` | | 84.2 (gated reads of plain objects: 99.4) |

Where swarm's time went, taken apart: the SDK's `cx(v)` written out by hand in the untyped text,
146 ms (its calls were 34 ms); with the fields declared but not defined as well (`declare x`,
no `%init`), 91 ms. So nearly all of the gain is two things the struct changes besides its
arithmetic: the fields `x; y; z;` of an ordinary class are defined (undefined) by a call of the
class's `%init` for every `new`, which a struct's fields without an initialiser do not need (its
instance is made with its final shape), and the helpers' calls are folded on a hit. The unchecked
arithmetic and the guards in place of the cached reads are about 2 % (91 to 88-90 ms): an
interpreter's arithmetic on doubles is one test cheaper typed, a guard costs a dispatch as a
cached read does. In place gains nothing: `pos[i]` is predicted nothing (an element's type is not
read) and `dt` is a dynamic local, so no region forms. A method call on a struct costs what a
call does: 10 million `v.lengthSq()` take 191 ms, the same through a function 193 ms, the body
written out 134 ms.

A `new Vec3(x, y, z)` takes 37 ns where the same class untyped takes 67 (5 million in a loop): the
struct's instance is made with its final shape and its stores are cached converting writes
(`SetPropNum`, a number stored as it is), where the untyped one's `%init` defines three fields and
its constructor writes them again.

**With chisel's chain fusion** (on in every LeCodes build): fusion rewrites `a.add(b).scale(s)` into
arithmetic on `a.x`, `b.y`, ... and one `new Vec3(x, y, z)`, on the locals it proves hold a Vec3.
Those locals reach the table as predictions (`chisel_core::structs`, by where their names start:
the minifier splits a `let` from its value, which an inference from the value would lose), so
fusion's reads are guarded reads, the arithmetic between them a region, and its `new Vec3` the
cheap constructor above. Its hoisted temps (`__chisel_N`) stay dynamic: they hold what no rule
proves a number (`Math.hypot`'s result, the caller's scale factor), and a temp of a region's value
could be typed only with a gate's conversion on the miss path, which the untyped text does not do.
A LeCodes app on the SDK's `Vec3` (best of 3 x 5 runs):

| | text, no fusion | text, fusion | struct, no fusion | struct, fusion |
|---|---|---|---|---|
| swarm (method calls on vectors out of arrays) | 62.2 ms | 61.1 | 40.1 | 39.4 |
| chains on locals (`a.cross(up).add(a.scale(0.25)).normalize()` ...) | 174.7 | 77.2 | 112.0 | 49.7 |
| fields in place | 20.6 | 20.7 | 18.0 | 18.0 |

Fusion and the struct compose: the chains run 3.5x faster with both, 2.3x with fusion alone.

On the drift bundle (the SDK's `Vec3` and `Quat` in the tree, `Vec2` shaken off), built as LeCodes
builds it, with fusion: 424 predictions declared over the modules (41 of them fusion's), the 144
whose node is in the tree all taken; 106 field reads guarded (63 of them fusion's, of the 84 it
wrote: the rest are a field read alone in untyped code, which stays a property read; 14 a `cx` call
or a `??` folded) and 2 writes. Without fusion, 129 predictions and 41 guarded reads. Ermine (no
vector chains): 68 predictions in the tree, 95 guarded reads (70 folded), 4 writes. The text of
both bundles is byte for byte what it was (its source map moves with the SDK's lines); the bytecode
files grow by 984 and 816 bytes (184,547 to 185,531 and 414,193 to 415,009; brotli 80,661 to
80,979 and 227,493 to 228,215): the regions' code as written, which they carry beside the typed
copy.

*A method call without its lookup*, on a struct (whose prototype is closed): measured above, a
method's cached lookup costs what loading a function from a module slot does, so a call that
skipped it would gain nothing measurable; the call itself (a frame, a return) is the cost, which
only inlining removes. A cache of the callee keyed by the receiver's shape alone would also be
unsound: a root is found by its prototype's address, so a new prototype at a dead one's address
gets its shapes (the prototype epoch exists for that), and such a call would enter a freed closure.

*Fusion beyond its role map.* Fusion lowers the methods its vocabulary names, each by a lowering
written for its role. Lowering any pure method of a struct class would take: the method's body in
the tree as one `return new C(e1, ..., en)` or one `return e` (the SDK's are), its parameters
substituted by the receiver's and the arguments' components (a struct argument by its fields, a
`Vec3Like` one by `cx(v)` only where fusion proves a struct, else not at all), a temp for every
parameter read more than once (as `simplify` does), the method being the class's own (its
prototype is closed, so no other one can answer: no override, no monkey-patching), and the
receiver's class known at the call (a prediction, guarded: a miss runs the call). That is
inlining in the bundler; the engine would see its output as regions, as it sees fusion's now.

**Dense arrays.** The annotation `f64[]` / `i32[]` (also `Array<f64>`, `readonly f64[]`, an alias of
one; for TypeScript `number[]`) on a variable, a class's field or a function's result says the
place holds a dense array: an array whose elements are numbers of one kind, stored as that kind,
with no hole, whose length changes. No new type, no new name: everything a program observes of it
is an ordinary array's (`Array.isArray`, iteration, spread, JSON, `length`, every method).

- **The kind** (`tsundere_core::dense`, `object::DENSE_F64` / `DENSE_I32`): a bit of the array's
  header beside its holes and closed bits. Each element is a `Value` as before, a double for `f64`
  (an integer too: `[1, 2]` holds 1.0 and 2.0) and an int32 for `i32`, so the element paths, the
  builtins and the collector read it as they read any array; what the kind adds is that every
  store converts and nothing makes a hole.
- **Every store converts**, from any code, as a `Float64Array` element's does (`+x`, `x | 0`):
  `SetElem`'s fast path converts a number in place (a second test after the ordinary array's,
  which costs that array nothing), the generic write (`interp::set_element`: `Reflect.set`, the
  builtins' and the C API's `set_index`, `defineProperty` of a value) runs ToNumber, then writes
  the number to the array looked at again, `push` converts its numbers and sends anything else the
  generic way. The typed instructions write a value of the kind already.
- **No holes**: a write past the end with a gap, `length` made longer, `delete` of an element are
  TypeErrors that name the index and the length ("Cannot write index 7 of an f64[] array of
  length 5: a dense array has no holes"). A write at the length appends; `pop`, `shift`, `splice`,
  `length` made shorter remove from the end (the builtins that move elements delete only the last
  one, which on a dense array they pop: `builtins/array.rs`, `delete_index`).
- **Reflection**: `freeze`, `seal` and `preventExtensions` take the array out of its kind for good
  (`object::close_array`): it is an ordinary closed array, its elements still numbers, and JS's
  meaning is kept exactly; typed code that predicted it misses from then on. `defineProperty` of
  an element with an accessor or with attributes other than writable, enumerable and configurable
  is what it is on any array (`unsupported`). A dense array never leaves its kind by itself.
- **Stores into annotated places** (`ToDense`, `compile/structs.rs` "Dense stores"): a variable or
  a field declared `f64[]` / `i32[]`, and a result so declared, make the array stored into them
  dense, in place: no copy, so every holder of the array sees the same one. That one mechanism is
  the creations too: an array literal, `new Array(n)` and `Array(n)` (its holes become zeros: n
  zeros, not n holes), `new Array(n).fill(v)`, `Array.from(...)`, `[]`, what `slice` / `map` /
  `concat` / `filter` return. The conversion runs no code: a number as the kind holds it, a hole 0,
  another primitive as ToNumber gives it, an object or a symbol NaN (0 for `i32`). A closed array,
  a dense array of the other kind and anything that is no array are left as they are (their reads
  miss). A parameter so declared is a prediction only: the caller's array is the caller's.
- **Dense where made** (`compile/fresh.rs`): an array literal passed to a module-level function or
  class, known by its name at the call (never assigned, no local of that name between), whose
  parameter is first named, on the path the call's constant arguments choose through the callee's
  tests of its parameters (`if (own)`), by its store into a dense place (`this.m = src` of a
  constructor, or passing it on to such a callee), is made dense right after it is made (`ToDense`):
  the store's `ToDense` then finds it of its kind, and compiled code makes it dense at once. Nothing
  between the two can reach the literal (it is a register of the caller, then a parameter no
  statement before the store names; a function that names `arguments` or `eval` has none) and the
  conversion runs no code, so the program is the same. The SDK's `new Mat4([...16], true)`, which
  the bundler writes for `fromArray([...16])`, and `fromArray` itself. Not: a parameter declared
  `f64[]` alone (a prediction), a method or a call through a value (no rule without a guard is sound
  where the callee is unknown: a dense array is strict, so an ordinary `number[]` made dense would
  throw where JS makes a hole), a `slice()` or `new Array(n)` passed (not provably fresh).
  *Why in place and not a guarded slot*: a slot whose reads are guarded would be correct too, but
  the creations need the conversion anyway (a literal is an ordinary array until something makes
  it dense), and one mechanism serves both; the place's reads hit from the first store on; and the
  only array that changes is the one the program said holds numbers.
- **Reads and writes in typed code** (`interp/elements.rs`): a place declared so is a prediction,
  as a struct's is. `a[i]` in a region is `GetElemF` / `GetElemW`: the header's kind and the index
  (an int32, or a double that is one, below the length) are the guard, then a raw load, typed, with
  no gate; `a.length` is `GetLenW`, an int32; `a[i] = e` with a typed value and nothing guarded in
  it (a typed local, a literal, arithmetic on them: a pixel's `a[p + 1] = g`) is one instruction,
  `SetNumF` / `SetNumW`, with no miss: an element below the length of a typed array, a dense array
  or an open array without holes written at once (converted as the receiver converts), anything
  else the generic write of the same value; `a[i] = e` / `a[i] op= e` with a guarded read in it is
  `SetElemF` / `SetElemW` (an `i32` into an `f64[]` widens), the receiver and the index evaluated
  first, as JS evaluates them. Every miss is the code as written: an ordinary array, a tuple, a
  typed array, an array-like, a hole, an index past the end or no integer compute what the untyped
  text does. An index is a literal, a typed operation or a variable (read again, no code run).
- **Build errors** (`check`, at the place in the module as written): `delete a[i]`, `a[a.length + k]
  = e` with a positive literal `k`, `a.length = n` past the length of the literal the variable was
  made with (when nothing else in the module changes it), and a literal of an annotated place with
  an element that is no number or a hole. The rest fails at run time with the message above.
- **Accepted deviations**, only these: the rules above where a program does what the annotation
  forbids (a non-number stored becomes a number, a hole is a TypeError), and `new Array(n)` under
  the annotation reads 0 where JS reads `undefined`. The text path compiles the arrays as ordinary.

**Typed arrays** get the same guarded element instructions from an annotation with the class's
name (`Float32Array`, `Uint8ClampedArray`, ...: `GetTypedF` / `GetTypedW`, `SetTypedF` /
`SetTypedW`). A read gives the element as its type has it, whatever the program predicted: a
double (`GetTypedF`, every type of numbers) or an int32 (`GetTypedW`, the types whose values are
int32s; the others miss); a write converts as the element type does (wraps, clamps and rounds to
even, rounds to a float). An index past the end, negative or no integer misses: a read is
undefined, a write does nothing, as the untyped text does. A `BigInt64Array` or `BigUint64Array`
given where one of these was predicted misses every guarded read and write (its elements are no
numbers), and `SetNumF` / `SetNumW` take the generic write: the code as written meets the BigInt
("15. BigInt", "Its typed arrays"). The compiler knows no hint by their names: a place declared
with one is dynamic.

**Wider predictions** (`compile/structs.rs`): an array declared `Vec3[]` predicts its elements, so
`pos[i].x` is a guarded read; a class's field (a struct's or an ordinary class's) and an annotated
object type's property declared with a struct class, `f64[]` or a typed array predict what they
hold, so `this.vel.x` and `this.m[0]` are guarded reads too. A class whose fields are declared so
predicts its instances (`new`, `this` in its methods, a method's result), as a struct class does.

- **Member receivers**: the outer read is part of the region, read with no code run: `GetFieldV`,
  an own data property in an inline slot of a plain object's shape (the instruction's cache finds
  the slot and proves it), and `GetElemV`, an element of an array without holes below its length.
  Each misses where the program's code could run: an accessor, a proxy, a hole, a dictionary. A
  helper's call on a predicted object (`arr(m)`, `m.m ?? m`) is the same read with a miss where the
  value is nullish, which the helper's `??` would see. The purity rule this needs: the receiver
  read of a region runs no code (a getter on the path runs in the code as written, once), and a
  write's receiver is evaluated first, once, outside the region.

**References in a struct.** A struct class's field declared with a hint (`pos: Vec3`, `m: f64[]`, a
typed array, an ordinary class with hinted fields) is a reference: a slot of the struct's shape
like the others (`FIXED`, there from `new`, undefined until written) of kind `Dyn`, which holds any
value and is never converted (`structs::kind` names only the number kinds, and every path that
converts asks it). Its reads in a region are `GetFieldV`; it predicts what its hint says, so
`p.pos.x` is a guarded read through it. A field declared with anything else (`name: string`) is
still an error of the rules. So a struct may hold an author's `class Particle implements Struct {
pos: Vec3; life: f64 }`, and the SDK's `Mat4` is one: `implements Struct`, its one field `m: f64[]`.

**A gate of an element** (`f64(a[i])`, `i32(a[i])`) is one instruction, `GetNumF` / `GetNumW` (with
a small index in the instruction, `GetNumFI` / `GetNumWI`), which means `+a[i]` / `a[i] | 0` whatever
`a` is: a number of an array without holes or of a typed array is read and converted at once,
anything else takes the generic read and the gate's conversion (a getter, a proxy, a hole, a
string run what they run). No prediction and no region: where it stands alone (`const a00: f64 =
f64(a[0])`, the SDK's `Mat4`) it is the cheapest typed read there is, one dispatch as an untyped
`a[0]` is. Inside a region it stays the region's guarded read, which runs no code.

**Consecutive gates** of one array are one instruction, `GetNumsF A B C` (C = s | (n - 1) << 4):
`R[A + k] = f64(R[B][s + k])` for k below n (at most 16), what n `GetNumFI` read. The compiler grows
a `GetNumFI` into it where the next read is of the next element of the same array into the next
register and nothing may jump between them (`convert::get_num_imm`, `FnCtx::label`): the sixteen
reads of a `Mat4` method that the bundle declares in one statement. A dense `f64[]` array or a typed
array that has them all is read at once, each element as `Value::number` gives it; anything else element after
element as each `GetNumFI` reads it (the generic read and the conversion run code and raise as
theirs: the registers before that element's are written). The verifier keeps R[B] out of the
registers written (the slow path holds it borrowed throughout).

**Keys computed from typed values.** An element's key computed from typed variables and literals
with `+`, `-`, `*` (`s[q - r - 4]`) is computed with the generic instructions (`structs::key_any`):
on numbers they run no code and give the same number, an int32 where it is one, where the typed
instructions would widen each int32 to a double first (an `i32 + i32` is an `f64`: three
instructions for an index, where the generic one is one).

Consecutive untyped reads `a[0]`, `a[1]`, ... into consecutive registers grow the same way into
`GetElems A B C` (`expr::get_elem_imm`): `[s[0], ..., s[15]]`, the SDK's `new Mat4(float32Array)`.
An array without holes or a typed array that has them all is read at once, each element as
`GetElemI` gives it; anything else element after element as `GetElemI` reads each.

**Typed arrays in untyped code**: `GetElem` and `SetElem` read and write a typed array's element at
an int32 index below its length in their own body, after the array's tests (the generic path was
an out-of-line call and a numeric key's parse); `from`, `new T(x)` and `set` of an array or a
typed array of numbers convert them in one pass, `of` of numbers writes them at once, any other
value one by one, converted ("13. JIT", "Typed arrays made and filled at once").

*Measured* (x64, the plain interpreter, the best of runs; each program prints the same in every
form). The untyped text is the bundle's text, as the text path compiles it; the bytecode is the
tree with the table. LeCodes apps built by the CLI with chisel's fusion:

| | before (text, the previous engine) | untyped text | bytecode |
|---|---|---|---|
| `a.mul(b)`, 100,000 | 36.6 ms | 34.1 | 32.6 |
| a `mul` chain with `fromTranslation`, `rotateY` and a projection | 234.8 | 215.8 | 211.9 |
| `invert`, `invert`, `translate`, `determinant` | 132.2 | 125.2 | 94.8 |
| `compose` → `decompose` → `compose` | 140.6 | 114.7 | 110.8 |
| `new Mat4(float32Array)` | 14.9 | 10.4 | 11.0 |
| `float32Array.set(mat.m)` | 12.7 | 5.9 | 5.8 |
| `Float32Array.from(mat.m)` | 33.7 | 27.7 | 27.5 |
| both edges, a matrix element changed between | 28.4 | 16.4 | 17.1 |
| the struct step's vector app: swarm | 66.2 | 48.0 | 41.0 |
| chains | 80.6 | 58.5 | 50.7 |
| fields in place | 21.0 | 21.3 | 18.7 |

Where the time of `mul` goes: 16 + 16 element reads (one `GetNumFI` each), 112 typed operations,
the array literal of 16 values and its `ToDense`, a call of `fromArray` and a `new Mat4`: about 150
dispatches at 2 ns. The unchecked arithmetic is cheaper per instruction than the generic one by
about the cost of a tag test, which an interpreter's dispatch dwarfs: typed `mul` runs as fast as
the untyped text, `invert` (more arithmetic per read) 25 % faster. Unrolling `mul` (one literal of
16 products in place of a loop over `out[i]`) took it from 60 to 34 ms in both forms. What would
change it is the JIT ("13. JIT").

The image loop (`img.js`: grayscale and a 3x3 blur of a 1024x1024 RGBA `Uint8ClampedArray`; its
TypeScript form declares the arrays with their class and the counters `i32`):

| | before | untyped text | bytecode |
|---|---|---|---|
| grayscale | 39 ms | 28 (31 built) | 30 |
| 3x3 blur | 237 | 186 (189 built) | 180 |

The struct step's in-place case (1,000 vectors x 1,000 steps, `vbench.ts`) took 64-65 ms and
takes 65 as written: `pos[i]` is now predicted (its array is `Vec3[]`), but its arithmetic goes to
dynamic locals, and a region whose value leaves as a value is formed only where it is worth its
jump (a fold, or two typed operations: `region_worth`). With the locals declared (`const dx: f64
= f64(t.x - p.x)`, `const dt: f64 = 0.01`) the writes become regions: 55 ms.

The image loop gained in both forms from the typed-array paths of `GetElem` / `SetElem`; typed, its
reads are guarded and its arithmetic unchecked, about as fast as the untyped instructions there.

On the game bundles, built as LeCodes builds them (fusion on, the SDK's `Mat4` a struct whose `m` is
`f64[]`): drift has 462 struct predictions declared over the modules, 168 with their node in the
tree, 167 taken, 89 guarded field reads and 2 writes; 575 hints declared (most of them the SDK's,
shaken off), 135 in the tree, 134 taken, 7 dense stores, 80 guarded element reads and 4 writes;
the 105 `f64` / `i32` of `Mat4`'s typed code all typed, none dropped. Ermine (no `Mat4` left in its
tree): 68 predictions taken, 94 guarded field reads, 80 hints taken, 2 member receivers. The text
of Ermine is byte for byte what it was; drift's is 2,144 bytes longer (440,530 to 442,674), the
SDK's own edit of `mat4.ts`. The bytecode files are smaller, the `%init` functions gone: drift
185,531 to 184,077 bytes (brotli 80,973 to 80,765), Ermine 415,009 to 412,440 (225,756 to 225,394);
both verify.

Checked: the net with every executor (the new cases: `dense-methods`, `dense-guards`,
`dense-strict` (the engine's output, its deviations), `dense-gates`, `dense-err-*`,
`struct-members`, `typed-array-guards`, `class-fields-inline`), `cargo test` (a table's hints
compile as the annotations they were: `crates/compiler/tests/table.rs`), the C API, test262 the same
33,104 passes, test for test, as before. The benchmarks against the branch point (interleaved,
the minimum of 15): `array` +1.2 %, `classes` -0.2 %, `table` +0.8 %, `regexp` +1.7 % (no change
of its code: the noise of two builds), the rest within 1 %.

**Inference.** An author writes types only at declarations (fields, parameters, results, `f64[]`):
a local that declares none is typed by what flows into it (`compile/infer.rs`). It is a `let` /
`const` of a function that no closure captures (a register), or a module's own `const` (or a
`let` no code writes: a minifier makes a module's `const` one) that a typed value initialises (its
slot typed). Inference never makes an error: what it cannot type stays dynamic. It is on for
TypeScript sources and for a bundler's tree, off for JavaScript text, which the text path compiles
untyped as before. Generators and async functions infer nothing and make no converting read (a
stub placed after its statement could hold their `yield`).

- *Flows.* *Exact*: a typed value (`ety`: a literal, typed arithmetic, a typed variable or
  parameter, a typed call's result, a gate); a tree of guarded reads with an operation in it (`a.x
  - b.x`: its reads convert, below); a call whose result is a number (`Math.f(...)` of the realm's
  `Math`, a method of a predicted instance declared to return a number type, read `ToF64`); a
  branch the test narrows (`typeof v === "number" ? v : ...`, the test one instruction, `JTypeOf`:
  "13. JIT", "The cheap part"). *Converted*: a lone guarded read of a
  field or an element (`const x = a[i]`), and `let x;` (undefined). Anything else (a call, a
  string, `**`, a logical assignment, a pattern, a `for..of` head) leaves the variable dynamic.
  Its type is the join of its flows' (`i32` < `f64`). Integer arithmetic that no range keeps in
  int32 (a step `i++` / `i += k` no loop proves, `(y * w + x) * 4` of `i32`s) stays dynamic,
  computed by the generic instructions (an int32 while it fits, a double past it, as JS computes it):
  as fast as an `i32` in the interpreter, and an index of it stays an int32, where an `f64` would
  make every key a double (the plain image blur took 233 ms that way, 171 ms this way). Such a local
  is known to hold a number (`Inf::numeric`), so a guarded element read may take it in its index.
- *Converting reads* (`compile/convert.rs`): a guarded read whose value flows into a typed local
  converts on a miss, as a gate written around it would, and execution goes on in typed code: no
  restart, no untyped copy of the tree, so typed code spans statements. An element is one
  instruction, `GetNumF` (`+a[i]` whatever `a` is), and so is a field read alone (`GetFieldNF`,
  `GetFieldNW`: `+p.x`, below). A field read with a default or through a helper (`GetFieldF`; an
  `i32` one `GetFieldW` widened) and a `length` (`GetLenW`) miss to a *stub*: the read as written
  (`p.x ?? e`, a field helper's call given the receiver already read), its conversion into the read's register, a
  jump back. The receiver is read once, as written. A stub is compiled where its read is (its names
  resolve there) and placed after the read's statement, behind one jump over all of the statement's
  stubs: inside the same `try` ranges, and one jump per statement on the hot path, as a region has.
  A read converts what it is read as: a double (`+x`) for a field or an element of either kind
  (`x | 0` would make `undefined` 0, which arithmetic does not), an int32 for a `length` (every
  array, typed array and string has one, so the conversion changes nothing a legal program holds).
  A tree's reads convert one by one; arithmetic on `+x` computes what it computes on `x` for every
  number and for `undefined`, so a tree's value is the text's: an exact flow.
- *Uses.* A converted local holds NaN where the text holds `undefined`, so it is typed only if no
  use of it can tell (`infer.rs`, `Use`); an exact one has no such limit:

  | use of a converted local | typed | why |
  |---|---|---|
  | `-` `*` `/` `%` `**`, a bitwise operator, unary `-` `+` `~` `!` | yes | ToNumeric(undefined) is NaN |
  | `<` `<=` `>` `>=`, with anything | yes | NaN and undefined compare false alike |
  | `+` with a number (typed, a literal, a guarded read) | yes | |
  | `+` with anything else | no | a string concatenates "undefined" |
  | `===` `!==` `==` `!=` with a number that is no converted value | yes | |
  | the same with `undefined`, `null`, another converted value | no | `undefined === undefined` |
  | a test (`if`, a loop's, `?:`'s, `!`, `&&` / `||` in a test), the left of `||` | yes | both falsy; a truthy one is the same number |
  | `&&`'s value, `??`, `typeof` | no | |
  | a typed local, a checked call's typed parameter, a typed result, a typed array's element, `Math.f(x)`, an index read | yes | the place converts, or nothing can tell |
  | a struct's field, a dense array's element | no | a prediction: the object may be a plain one (TypeScript is structural; an `f64[]` parameter takes a `number[]`) |
  | a key written (`o[x] = v`) | no | a property `NaN` is not one `undefined` |
  | a call's argument, an untyped place, a template, `x.toFixed()`, `return` from an untyped function | no | the value as it is |
  | another inferred local | as that one | it is then converted too |

- *The decision* is a fixpoint over the function's own code, before it is compiled
  (`infer_locals`): the walk keeps the compiler's scopes as compiling does, with placeholder
  bindings, so `ety`, the predictions and the counter proof answer as they will for the code; each
  round assumes the candidates' types so far (`i32` for one not met yet) and joins the flows it
  meets; a type only rises, so the rounds end; then the integer arithmetic no range keeps is left
  generic and the rounds run again. Nested functions are not walked: a local one of them names is
  a cell, no candidate. The compile classifies each flow again with the same functions
  (`infer_to`), so what the walk accepted compiles typed.
- *The accepted deviation*, and only this one: on a miss, a value that is no number in a place
  declared to hold numbers, which only a program that lied to TypeScript puts there, is converted
  at its read when it flows into an inferred local: earlier than the text converts it. A string
  adds where the text concatenates (`"5" + 1` is 6); an object's `valueOf` runs at the read, not
  where the text uses the value (`get p, valueOf p, get q, valueOf q` where the text has `get p,
  get q, valueOf p, valueOf q`). `undefined`, `null` and booleans compute the same through
  arithmetic either way, and a probe of a hole (`=== undefined`, `??`) keeps its local dynamic, its
  read exact. Everywhere a value stays dynamic, its reads are exact as before (a region restarts).
  `tests/cases/infer-strict.ts` prints each deviation; `infer-uses`, `infer-misses` and
  `infer-flows` print what the untyped text prints for every legal case.

Where a converting tree may flow besides an inferred local: into a declared typed place (a typed
result, a typed argument, a declared local), which held such a tree to a gate before (`return this.x
* cx(v)` in a method declared `: f64`). A gate `f64(...)` still restarts its region on a miss: it
means `+x` of the value as written.

**The counter proof, widened** (`compile/counter.rs`). A counter is an `i32` (declared or
inferred) tested by `i < E`, `i <= E`, `i > E`, `i >= E` (or with the sides swapped) and stepped
by `i++` / `i += k` (`--`, `-= k` downward), `k` a positive int32 literal. The bound needs a range
(`range_of`): an `i32` (the int32 range), a literal, a `length` (below `MAX_LENGTH`), a constant
made from them (`h - 1`, an `f64`, has one). Each step runs at most once per passed test, so it
stays in int32 when, `lo` / `hi` the bound's extremes: `i < E` with `+= k` needs `hi + k - 1 <=
2^31 - 1` (any `i32` bound for `k = 1`), `<=` needs `hi + k <= 2^31 - 1`, `>` with `-= k` needs `lo -
k + 1 >= -2^31`, `>=` needs `lo - k >= -2^31`. `MAX_LENGTH` is 2^31 - 2^16, the engine's limit for an
array (one grown past it ends the program, at 16 GB of values), a typed array (its buffer) and a
string (2^29), so a counter steps by up to 2^16 under a `length`; an array-like's `length` is what
the program says, and a counter that passes 2^31 - 1 behind one ends the program at its step
(`int_overflow`), as any proved step that overflows. While its loop is compiled the counter has a
range, from its start (a `for` head's initialiser) to the bound and the step, and `a + b`, `a - b`,
`a * b` of int32s whose range `range_of` proves inside int32 are `i32`s computed with the wrapping
instructions (`AddIW` for a small literal), which nothing overflows: `p + 1`, `i * 4 + 1` under `i <
16`, `a.length - 1` (a product that can be -0, a zero times a negative, is not). Elsewhere integer
arithmetic is a double, or generic (above). `i < a.length` of a predicted array compares int32s,
the `length` a converting read. Not proved: `<=` an `i32` that may be 2^31 - 1, `+= 8` under one
that may be 2^31 - 2, a counter written in its body, a `do..while` (`infer-counters.ts` runs them
past 2^31 - 1 exactly as the text does).

**Functions called as values** (a method of any class, an object literal's, an arrow, a function
expression, a function declared in a function) may declare `f64` / `i32` parameters and results
(`objects::gated`). No call of one can be checked, so a typed parameter is a gate at its entry (`ToF64`
/ `ToI32` in place, before a closure's cell takes it): one instruction per typed parameter per
call, 1.5 ns in the interpreter (10 million calls of a one-line method `add(v: f64) { this.k = v
}`: 80 ms untyped, 95 typed; the JIT compiles it); the result is held to its type as a
module-level typed function's is. Its proto carries no signature (the verifier trusts
nothing of its parameters). A value that is no number is converted at the entry, the same accepted
deviation: a string is a number from then on, an object's `valueOf` runs once there, `undefined` is
NaN (0 for an `i32`), an `i32` given 1.5 holds 1 (`typed-methods-gates.ts`). A call of such a
method on a predicted instance is a number to the inference (`d.dot(c)` types `d`). A generator or
an async function cannot declare them.

**Bitwise operators on `f64`s** convert them as JS does (ToInt32) where that was an error: `x | 0`
of an `f64` is the bit operator's own `i32(x)`. In a converting tree a bitwise operator also takes
a dynamic operand when the other runs no code (`(h * 31 + s.charCodeAt(i)) | 0` is an `i32`). A
dense `i32[]` element or an `i32` field takes an `f64` value through `op=` (`a[i] += 0.5`), converted
as the store converts it; the assignment's value and a miss's generic write keep the `f64`.

*Measured* (x64, the plain interpreter, the best of 3 runs of each app, each part its own best of
5; the checksums the same in every form). *Before* is the branch point with the SDK as the last
step left it (`mat4.ts`'s methods written with `const a00: f64 = f64(a[0])`); *after* is this engine
with the SDK written plainly (types at its declarations only, no gate in a method). The untyped
text is the bundle's text on the text path:

| | before: text | before: bytecode | after: text | after: bytecode |
|---|---|---|---|---|
| `Mat4.mul` alone | 34.0 ms | 31.4 | 29.2 | 31.9 |
| a `mul` chain with `rotateY` and a projection | 212.6 | 208.6 | 200.7 | 210.3 |
| `invert`, `invert`, `translate`, `determinant` | 123.1 | 92.3 | 119.9 | 91.9 |
| `compose` → `decompose` → `compose` | 114.3 | 109.1 | 110.3 | 102.5 |
| vector swarm (method calls on vectors out of arrays) | 47.6 | 40.4 | 47.7 | 32.1 |
| vector chains (fusion) | 56.0 | 48.9 | 56.3 | 48.6 |
| vector fields in place | 20.5 | 18.3 | 20.8 | 16.7 |
| image grayscale, written with `i32(...)` / written plainly | 30 | 29 | 30 / 31 | 30 / 30 |
| image 3x3 blur, written with `i32(...)` / written plainly | 184 | 177 | 183 / 184 | 173 / 171 |
| the struct step's in-place case written plainly / with `f64` locals and gates | | 64 / 55 | | 55 / 55 |

As expected, the interpreter changes little: what matters is that the plain code now reaches the
typed instructions the annotated code did. Typed instructions on each function's hot path (from
`pc 0`, a guard's miss not taken), annotated before against plain after: `Mat4.mul` 144 and 144
(of 153), `invert` 160 and 160, `determinant` 61 and 61, `translate` 47 and 47, `compose` 40 and
46, `rotate` 0 and 117, `transformDirection` 0 and 27, `Quat.mul` 0 and 36, `Quat.fromEuler` 0 and
126, `Vec3.dot` 3 and 11 (all of it), `Vec3.sub` 3 and 9; the in-place loop 46 and 46 (plain: 0
before); grayscale 12 and 17, the blur 36 and 31 (its index arithmetic is generic in the plain
form, where `i32(y * w + x)` declared it). The swarm gained most (40 to 32 ms): the field helpers
`cx(v)` are now found by scope (`writes_binding`) where before any assignment of the name anywhere
in the bundle (a minifier reuses `t`, `e`, `r`) hid them, so more of them fold.
The text of the plain `mat4.ts` is faster than the annotated one's (`Mat4.mul` 34 to 29 ms):
there the minifier inlined each gate as `+a[0]`, a conversion per read.

Typed from entry to return (every instruction on the hot path one the JIT compiled then): no
function of the apps or the game bundles. With the guarded loads and stores of "What the JIT
needs" item 1, a few small ones (`Vec3.dot`, the field helpers); since the JIT runs whole
functions (below and "13. JIT"), all of them. What ended typed code first, in the
functions that have some: a property read (`this.m`: `GetProp`), a module slot (`GetMod`: `Math`,
a helper, a constant), an upvalue (`GetUp`), a default parameter's test (`JNeK`), a new cell; then
calls, allocations (`fromArray([...])`, `new Vec3`) and the stores of untyped code. On the bundles,
typed instructions on the hot paths: drift 604 to 1,234 of about 29,000, Ermine 128 to 577 of about
45,500; functions with typed code: drift 25 to 81, Ermine 34 to 153.

On the game bundles built as LeCodes builds them: drift types 265 locals by inference, makes 175
converting reads and keeps 104 regions; Ermine 253, 22 and 64. The text of Ermine is byte for byte
what it was; drift's is 1,382 bytes shorter (442,674 to 441,292), the SDK's own edit of `mat4.ts`.
The bytecode files grow: drift 184,077 to 186,122 bytes (brotli 80,865 to 81,815), Ermine 412,440
to 412,962 (225,443 to 225,926); both verify. Inference's share, against the same engine with it
off (drift 184,818 bytes, 143 regions; Ermine 412,476, 69): 1,304 and 486 bytes. It removes 39 of
drift's regions and 5 of Ermine's (the rest are values that stay values: an argument, a property
written), and a lone field read into a typed local is a guarded read and a stub (`GetFieldF`, then
`GetProp`, `ToF64`, a jump: 14 words) where it was one cached read (7); a `Math` call gains its
`ToF64`. The rest of drift's growth is the field helpers found by scope: with inference off, 28
regions became 143, each a fold that replaces a helper's call and carries the call as written.

*Since built*: a lone converting read of a field (`p.x` alone, no `??`, no helper) is one
instruction, `GetFieldNF` / `GetFieldNW` (an `I32` field read as a double), 4 words: the guard and
the proof of `GetFieldF`, and as its slow path the read as written (a getter nested, a primitive's
prototype, the TypeError of undefined and null) and ToNumber, so it computes what `GetProp` and
`ToF64` computed, with no stub and no miss (`interp/fields.rs`; the file's `VERSION` 8). drift's
bundle has 96 of them, where 96 stubs were: 189,829 to 188,737 bytes (brotli 83,441 to 82,855);
Ermine's 4: 413,088 to 413,048 (brotli 225,709 to 226,361). The vector app's 3,570 to 3,350, the
N-body's 2,994 to 2,725. *And*: a field helper whose statement, and every module statement before
it, runs no code (a function or a class defined, a declaration of literals, functions and names:
`structs::inert`) folds wherever its calls are, before its statement in the text included (a
class's methods above it): no call can come before it is made. Both bundles define their helpers
before their classes, so neither changes.

Checked: the net with every executor (the new cases: `infer-flows`, `infer-uses` (each kind of
use that types or un-types a local, every probe of a hole exact), `infer-misses` (tuples, plain
objects, ordinary and typed arrays where `f64[]` is declared, holes, past the end, getters in
order, every kind of `length`), `infer-counters` (the widened forms, and the ones not proved run
past 2^31 - 1 as the text does), `infer-strict` (the engine's output: the deviations),
`typed-methods`, `typed-methods-gates` (the engine's output), `typed-bitwise-f64`), `cargo test`
(`crates/compiler/tests/infer.rs`: the typed instructions are where they should be and not where a use
forbids them), the C API, test262 the same 33,104 passes, test for test, as before. The benchmarks
against the branch point (interleaved, the minimum of 9): the typed columns `intloop` 113.1 to
113.3 ms, `mandelbrot` 85.4 to 85.0, on the JIT 63.8 to 64.0 and 13.0 to 13.0; the plain programs,
whose bytecode is the same (inference is off for JavaScript text), within 2 % (`parser` +2.0 %,
`fib` +1.6 %, the rest within 1.5 %). `regexp` read 5 % slower while a typed array's `length` was
in `GetLenW`'s own body, its bytecode unchanged: code placement; with that path in a function of
its own it is within noise.

**What the JIT does with this code** (built since: "13. JIT"). The list that stood here, item by item:

1. *Guarded loads and stores*: built. A struct field's guard compares the receiver's shape with the
   instruction's cache word, read from the code at run time (the cache is empty when the function
   is compiled), and its miss is the handler (which proves a new shape and caches it, or takes the
   jump); a receiver that is no plain object misses at once. A dense array's and a typed array's
   guard is the handler's own test, inline, and its miss is the jump. `GetNumF` / `W` read an
   element of an array without holes or of a typed array (bytes, int32s, floats) inline, the rest
   through the handler; reads of one array in a row (a `Mat4`'s sixteen) test the index alone.
   `GetLenW` is inline.
2. *Intrinsics*: built: `Math.sqrt`, `abs`, `floor`, `ceil`, `trunc`, `round`, `sign`, `min` /
   `max`, and `sin` / `cos` through the builtins' `libm`, behind a test that the callee is the
   builtin.
3. *Calls into the VM that are not exits*: built, and more general than listed: any instruction
   whose handler stays on its frame runs through that handler (a step), a property's slow path
   through the VM's (a getter nested), `ToDense` and the array literals through the VM's functions.
4. *Allocation*: built ("13. JIT", "Allocation"): array literals, templates and object literals
   are made inline (a dense literal dense at once), and `new` makes its instance inline and enters
   the constructor's compiled code; a struct class's constructor that is mostly stores is
   compiled.
5. *Calls*: built: a call runs the callee on the caller's window (a compiled callee entered at
   once), not inlined.

The prologues that ended typed code first are inline: a read of `this.m` takes the cached own slot
or prototype slot, module slots and upvalues are loads, a default parameter's `JNeK` a compare of
bits. Measured on the apps and bundles of this section (x64, ARCHITECTURE "13. JIT" has the
table): `Mat4.mul`, `invert`, `determinant`, `translate`, `compose`, `rotate`, `Quat.mul`,
`fromEuler` and the vector methods compile from entry to return with no step on their paths; what
they still ask of the VM is their calls and `new`.

### 12. Native function contract

Every builtin is a safe Rust function written against one interface, `tsundere_core::native`
(`crates/core/src/native.rs` and its submodules). The builtins are a crate of their own,
`crates/builtins` (`tsundere-builtins`; how to write one: its `README.md`), which sees only the VM's
public API and forbids `unsafe`: the compiler enforces that a builtin uses the contract and nothing
else, which matters once many authors add builtins in parallel.

```rust
fn(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw>
```

- **`Handle`** is a value that owns one reference: `Clone` and `Drop` are the count operations.
  It has the bits of the raw `Value` (`repr(transparent)`), so the interpreter lends the frame's
  registers out as `this` and `args` without copying; the frame owns them for the call.
  `args.get(i)` reads a missing argument as undefined; there is no indexing to go out of range.
- **`Throw`** is the token for "an exception is pending in the VM"; only `Cx` makes one. A
  `Handle` excludes exactly the bits of `Value::EXCEPTION` (a pattern type), so
  `Result<Handle, Throw>` is 8 bytes and `Err` is the sentinel itself: `call_native`, the one
  place a native is called, converts nothing and tail-jumps into it.
- **`Cx`** is the VM seen through the contract (`repr(transparent)` over `Vm`): strings, arrays
  and objects, the conversions (`string::convert`'s), property access by name and by index (the
  interpreter's generic paths, entered through `interp/natives.rs`), `call`, the throws, `catch`,
  `is_construct`, a constructor's instance (`new_instance`, which takes its prototype from the new
  target: `class E extends Error`), a bound function (`bind`), an error not thrown (`new_error`).
  Properties are named by text or by a `Name` interned once (`cx.name`, `Name::LENGTH`); elements
  are read and written by index (`get_index`, `set_index`). What only reads a value (kind tests,
  `as_f64`, ToBoolean, `===`, SameValue, SameValueZero) is a `Handle` method. The numeric
  meanings several parts share (ToInt32, ToLength, `exponentiate`, ...) are `tsundere_core::number`'s.
- **Calling back into JS.** `call_native` records where the call's arguments end (`Vm::native`);
  by the frame rules everything above is free. `Cx::call` builds a host pseudo-frame there and
  runs the interpreter on it, nested (`Vm::call_at`; `Vm::call` from the host is the same at the
  bottom of the stack). An exception the callee does not catch stops at the pseudo-frame (no
  `Proto`) and comes back as `Err(Throw)`, still pending, so `?` hands it to the unwinder of the
  frame that called the native. The nesting is bounded by native stack, not by a level count: the
  host's entry (`Vm::call`) records the stack position, and `call_at` and the recursive
  conversions (an array inside an array, an error whose message is an error) raise JS's
  stack-overflow RangeError once the stack has grown past the VM's budget
  (`DEFAULT_STACK_BUDGET`, 256 KB, `Vm::set_stack_budget`). A level through `map` takes about
  0.65 KB on x64 (about 400 levels); the rest of a 1 MB main thread is margin for what runs
  between two checks.
- **Registration is data**, handed to the VM by the embedder: `tsundere_builtins::REALM` (a
  `native::Realm`) lists the global bindings in slot order, as `Global::Function`,
  `Global::Object(&Table)` (`Math`) or `Global::Class(&Class)`: a constructor with a prototype
  made from a table, inheriting from an intrinsic or from `Object.prototype` (`Object`, `Array`,
  `String`, `Number`, `Boolean`, the error constructors), and the prototypes no constructor
  carries yet (`Function.prototype`). A `Table` holds `(name, function, length)` entries,
  number- and string-valued properties and getters (`Map.prototype.size`, an accessor with no
  setter), all of them hidden (not enumerable); a class's statics are own hidden properties of
  its constructor and its prototype's `constructor` points back at it, as in JS. `Vm::new(&REALM)` makes the objects (`realm.rs`): `Object.prototype` and
  `Function.prototype` first, empty, so that everything made after them inherits from them, then
  the rest; it checks that every `Intrinsic` the VM needs exists (the prototypes of arrays,
  strings, numbers, booleans and each error kind it raises). The compiler gets only the names, `tsundere_compiler::compile(src, name,
  &REALM.global_names())`, so it knows nothing of how builtins are made; `run_module` checks that
  a module was compiled for its VM's globals. A property read on a string looks up
  `String.prototype` after the string's units and `length`, one on a number or a boolean
  `Number.prototype` / `Boolean.prototype`; a function's `length` is its
  parameter count before the first default or rest (a native's table entry), its `name` the name
  it was declared with, the binding or property it was defined into, or its table entry's. The builtins follow the spec's steps, so the array methods work on any
  array-like, deleting its properties as `delete` does (`Cx::delete`); a hole they would make
  in an array ends the program (`unsupported`). A builtin that defines (JSON.parse,
  `Object.fromEntries`) uses `Cx::create_data_property`, which runs no setter, apart from
  `Cx::set`.
- **The count balance got stricter**: dropping the VM also frees the builtins and the host
  closure, so `--stats` must end with nothing live (it was the runtime's 3 cells).

Cost, interleaved against the previous commit, both built with every function aligned to 64
bytes: the five benchmarks within 0.7%; a loop that does nothing but call `Math.sqrt` 5.7%
slower, one of `push` calls 5.7% (about 0.4 ns a call). `call_native` is 8 instructions against
4 (it stores where the call's arguments end), a result goes through `Handle::number`'s int32
test (`Value::literal`, now one `cvttsd2si` on x64), `push` tests the array-length limit the
old one did not, and on Windows a native that can call out of line keeps a stack frame (no
shrink-wrapping under Windows unwind info). The no-ic build's `array` is 5% slower: without
caches every `a.push` looks among 8 methods of `Array.prototype` instead of 1. Two placements
were measured and avoided: passing the `Native` to `call_native` instead of its function made
`op_call` spill `pc` on every JS call (`fib` +3%), and a function's `length` tested before the
own lookup in `get_prop_slow` cost the no-ic N-body 5%.

What a builtin can still get wrong without `unsafe`, none of it corrupting memory: keep a `Throw`
after another raise, or return one with nothing pending (JS then sees `undefined` thrown); leak a
handle (`mem::forget`, a static: the count balance reports it); keep a `CycleGuard` (the array
stays marked as being joined); end the process through `unsupported` or a panic (`substring`
out of range; panics abort).

### 13. JIT

`crates/jit`, linked into `tsun-dev`, `tsundere-vm` and `tsundere-capi` by their `dere` feature;
`TSUN_DERE=0` leaves it out of the same binary. It compiles typed code with Cranelift. A spike first
answered whether that pays (typed Mandelbrot 86 ms interpreted, 13.5 ms compiled; Cranelift adds
4.4 MB to the binary); the engine as built enters compiled code from the call opcode:

- **A compiled function stays a closure.** `JIT_COMPILE` is asked once per `Proto`, when its
  first closure is made, and the closure carries the entry (`Closure::entry`). The call opcode
  builds the frame exactly as for an interpreted call, then calls the entry, which returns the
  index of the instruction at which the interpreter continues that frame, or that index with
  `JIT_THROW`: the instruction raised, the exception is pending, and the interpreter unwinds from
  it as if it had run the instruction itself (`JitEntry` in `object.rs` is the contract).
- **Compiled code is a fast-forward of the interpreter that runs the whole function.** It starts at
  pc 0 and executes every instruction: the typed ones, moves, constants, module slots, captured
  variables, truthiness, nullish and equality jumps, generic `+ - * /`, comparisons and `-x` on
  numbers inline; property reads and writes, struct fields, dense and typed array elements,
  lengths and element gates with an inline fast path; calls and `new` through the VM; any other
  instruction whose handler stays on its frame through that handler (a *step*). It leaves only at
  a return, with an exception, before an instruction no step may run (a generator's, `Throw`, a
  spread call, `DerivedRet`), at a proved loop step that overflows (the interpreter reports it),
  and at a call or an accessor when the native stack is low (below). The interpreter finishes the
  activation after an exit; nothing re-enters compiled code in the middle of a function.
- **Steps** (`interp/jit.rs`, behind `tsundere-core`'s `jit` feature): `STEPS[op](pc, base, vm)`
  runs one instruction through its `#[inline(always)]` handler, the same body the dispatchers
  have, and returns the index of the instruction the handler went on to. Compiled code stores what
  the instruction reads and writes before (`plan::effects`, the verifier's rules; an opcode not
  listed: every register) and treats what it writes as the frame's after. An exception the
  handler raises is not unwound: the unwinder sees `Vm::jit_step_base` (the frame a step runs on)
  and leaves the state as it is, and the step reports `JIT_THROW`. The instructions that push or
  pop a frame are not steps (`steppable`): calls, returns, an accessor entered as a frame, the
  generators', `Throw`.
- **Why steps and not re-entry at loop headers.** Re-entry would let the interpreter jump back into
  compiled code where a loop starts after an exit: it needs a test on the interpreter's backward
  jumps (every loop of every program pays it) or a new opcode, an entry per loop header that
  rebuilds the registers' representations from the frame, and still loses everything between an
  exit and the next header. A step keeps compiled code in its loop with its values in machine
  registers, costs nothing to code that is not compiled, covers about 150 opcodes with one
  mechanism built from the handlers themselves (no second implementation to keep in step), and
  makes an exception an exit at the instruction that raised it, so the unwinder always starts
  from a frame compiled code has stored. The price: a step costs what interpreting the instruction
  does plus a call, so untyped code gains nothing from being compiled (below, what is compiled).
- **Calls** (`vmj::call`, `vmj::construct`): the callee runs on the window the caller built, as the
  interpreter enters it, but its return address is `JIT_RET`, a `Halt` that belongs to no function
  and ends the nested run the call is; compiled code then finds the result in the callee slot. A
  compiled callee is entered at once and makes its return itself (`JIT_DONE`, below), or, a
  function with a rest parameter, a generator, an async function, stops at it and the call does it
  (`op_ret`), with no run of the interpreter. A callee that raises with no handler of its own
  unwinds up to `JIT_RET`, where the unwinder stops (`throw.rs`): the call reports the exception
  and compiled code leaves with `JIT_THROW` at its call. The interpreter's calls recurse on no
  native stack; compiled code's do, so when the native stack is within 64 KB of the VM's budget a
  call does nothing and compiled code leaves at it (`CALL_LEAVE`): the interpreter makes the call,
  and a deep recursion through compiled functions goes on interpreted from there instead of
  running out of stack (`jit-calls`: 5,000 levels, about 450 of them compiled). A property read
  or write that would run an inherited accessor nested (where the interpreter enters it as a
  frame) leaves the same way.
- **Returns** (`JIT_DONE`, `ret_done`): a compiled `Ret` / `RetUndef` puts the result in the callee
  slot (a frame register's count moves out with it), gives back the count on the callee, and
  releases the registers compiled code may have left a heap value in (`Plan::heap`: `this`, the
  parameters, what an instruction it executes writes through, a call's result, a step's writes):
  every return of a function jumps to one block that does it (laid out after the function's other
  code: in the middle of it, it moved `intloop`'s loops to 14 % more cycles), eight such registers
  inline there, more through `vmj::release_list`. `op_ret` looped over the whole frame instead (a typed
  function's registers are mostly doubles compiled code never stores: `Mat4.invert`'s 58, 49 of
  them). What else the frame's slots hold is the caller's to release (`calls::release_window`, in
  the interpreter's call, the VM's and a direct call): arguments past the parameters, and the
  caller's own dead registers the frame overlaps (every other slot holds what it held at the
  entry, which above the caller's registers is nothing: every frame that returns or unwinds
  releases its own); the caller goes on at its return address.
- **Allocation** (`codegen.rs`, "Allocation"): an array literal (`NewArr`, the template of
  `NewArrK`) and an object literal (`NewObj`, its shape a word of the code, fixed when the module
  was loaded) take a cell off the heap's free list of their size class in machine code, as
  `rt::alloc` does, write the header, the shape and the values moved in, and are the VM's
  allocation only when the list is empty (`vmj::new_array`, `vmj::new_object`; the `stats` build's
  cell counter is kept by compiled code too). An array literal whose next instruction makes it
  dense (`ToDense` of the same register) and whose values compiled code holds as numbers of the
  kind is made dense at once, its int32s widened, so the `ToDense` finds it of its kind; a
  template of numbers (`NewArrK`) the same, each number as `dense::make` converts it. `NewSelf`
  of a constructor makes the instance itself when the constructor's proto caches its instance
  (`func::new_this`'s fast path, its checks done in machine code: the closure's shape, its
  `prototype` the object the instance's shape was made for and still a prototype): the cell off the
  free list the proto names (`Proto::inst_free`), a struct's fields at their zeros
  (`Proto::inst_zeros`), the count on the prototype, `this` and the save register, the new target
  in the VM for a constructor that reads it; then the constructor's compiled code is entered from
  machine code and its return made there (`direct_call`, `JIT_DONE`), or the VM enters it.
  `NewStruct` (§11, "Struct classes") is made the same way with no constructor at all: the callee
  tested against the constructor's proto (a constant), each number field's argument tested a
  number, the instance off the proto's free list, its fields stored. A struct class's constructor
  is compiled whatever its instructions (`Mat4`'s copies its source: compiled, `new Mat4(buf)`
  took 13 ns more while calls and returns went through the VM, and takes 7 ns less since). Nothing
  between a pop and the store of the new value can collect, so the frame rules hold. Measured (x64,
  2 million in a loop, compiled): `[i, 1, 2]` 22.3 to 4.4 ns, 16 numbers 26.1 to 7.5, an `f64[]` of
  16 39.3 to 8.3, `{x, y, z}` 8.7 to 4.3, `new` of a struct of three `f64` 21.7 to 17.5, `new` of an
  empty class 15.2 to 9.9. *Calls* do not enter compiled code directly: measured with
  `direct_call` at every call, a loop of typed calls went from 7.4 to 6.5 ns a call, the apps did
  not move, a method's call lost 2.5 ns (11.7 to 14.4) and drift's machine code grew by 8 to 17 %.
- **Typed arrays' builtins** (`plan::natives`): `new T(n)` of a typed array's constructor made
  inline, `T.from(x)`, `t.set(x)`, `Array.from(t)` as the VM's lean forms, each recognised by the
  builtin's native function as the `Math` ones are ("Typed arrays made and filled at once", below).
- **`Math`'s functions** (`plan::intrinsics`): a call whose callee was read as `Math.sqrt`, `abs`,
  `floor`, `ceil`, `trunc`, `round`, `sign`, `min` / `max` (of two), `sin` or `cos` is computed
  inline when the callee is that builtin (its `Native::f`, taken from the realm's table, so what a
  program does to `Math` cannot fool it) and the arguments are numbers: Cranelift's IEEE operations,
  and the builtins' own `libm` for `sin` and `cos`, with `Value::number`'s NaN, so the result is
  the builtin's to the bit. Any other callee, or argument, makes the call.
- **Registers are SSA variables**, and a forward dataflow knows each one's representation at every
  instruction (`plan.rs`, "Representations"): the frame's (loaded once, when first read), an int,
  a double, or boxed `Value` bits of a number or a primitive. *Every value that may be a heap value
  is written to the frame at once*, with its count, as the interpreter's `set` would: so compiled
  code holds nothing the frame does not hold but numbers and primitives, a call into the VM may run
  anything (JS, the cycle collector) while compiled code waits, an exit's stores take no counts,
  and an instruction the VM runs needs only the registers it reads stored. Paths that disagree
  meet in the frame, or boxed; a register no path to an edge has written takes the other edge's
  representation (its zero there), and one no instruction from a block on reads before writing it
  is dead there (`plan::liveness`, over the whole function, `try` handlers included): exits and
  joins store only live registers.
- **What is compiled**: a function whose code reachable from pc 0 is at least a tenth typed
  instructions. Untyped code runs about as fast compiled as interpreted and costs compile time and
  code memory (`TSUN_DERE_ALL=1` compiles every function). Bytecode that breaks the typed contract
  (a typed register read on a path where nothing wrote it, an int read by a `..F` opcode, ...)
  keeps the function in the interpreter; so does any IR Cranelift rejects.
- **The test modes.** With `TSUN_DERE_FUEL=n` compiled code counts the boundaries between the
  instructions it executes, process-wide, and leaves at every nth, and every third guard it passes
  takes its slow path (a field's shape, an array's kind, a property's cache, a `Math` callee): what
  the fast path computes, the slow one must too. The test net runs every case with the JIT, without
  it, with fuel 1, 7 and 100, with every function compiled (`jit-all`, also with fuel 7), and with
  the count balance check (also with fuel 7); `TSUN_GC_STRESS=1` on the stats builds collects at
  every native call, which compiled code's calls into the VM pass through. `TSUN_DERE_LOG=1` lists
  what was compiled, where it can leave and what it steps through; `TSUN_DERE_COUNT=1` counts, at
  each site, the steps, calls, slow property paths and exits compiled code takes, and prints the
  busiest; `TSUN_DERE_SKIP=a,b` leaves functions interpreted; `tsun-dev verify <file> --jit`
  compiles every function of a module without running it.

The rules for growing it:

- The JIT's only input is bytecode. It never sees the AST.
- One way out: compiled code can stop before any instruction, store its registers to the frame
  and give the interpreter that instruction's index. An opcode the JIT does not know is such an
  exit (or a step, when its handler stays on its frame), so the JIT can grow one opcode at a time
  and never has to know them all. This works because a register holds a valid value at every
  instruction boundary.
- The JIT is optional: without it, and with it switched off (`TSUN_DERE=0`), the same programs
  give the same output. iOS never has it.
- Slow paths are the interpreter's own: a step runs the handler, a call or a property's slow path
  the functions the handlers call; only fast paths are generated.
- Compiled code relies on what the verifier proves (the kinds of typed registers, a typed
  function's parameters) and on what its own guards test at run time, nothing else.

*arm64.* Nothing in the JIT is x64's: every call into the VM goes through an `extern "C"`
function by its address with the target's C calling convention, loads of the code's inline caches
are unaligned-safe, frames larger than a page are probed inline, and executable memory is
Cranelift's (`cranelift-jit` maps it writable, then read-execute, and keeps the instruction cache
coherent). `tsun-dev` and `tsundere-capi` with `dere` build for `aarch64-linux-android` with the
NDK's clang as the linker (`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER`, cargo-ndk 's wrapper
panicked here): 7.5 MB and 5.5 MB (`.so`). A command-line binary runs it on a phone (the shell's
SELinux domain); an app's process (`untrusted_app`) needs `execmem` for anonymous executable
memory, which recent Android denies to apps that target recent API levels: there Cranelift's
`finalize_definitions` fails, the function stays interpreted, and the program runs as without the
JIT. A dual mapping of one `memfd` (written through one view, executed through another), as ART's
JIT does, is the way around that; not built.

*Measured* (x64, Windows; milliseconds, the minimum of 3 runs of each program, each part its own
best of 5 or 3 inside; every engine prints the same checksums, and so does the JIT with fuel 1, 7
and 100 and with every function compiled). The apps are LeCodes apps built by the CLI with
chisel (fusion on, the SDK's `Vec3`, `Quat` and `Mat4` struct classes, `Mat4.m` an `f64[]`):
the *text* is the bundle's `app.js` on the text path (untyped), the *bytecode* its `app.tsb` (the
tree and the types table); node and QuickJS run the same `app.js`. The N-body is `nbody-text.js`
(plain objects) and the same program with a `Body` struct class (`implements Struct`, fields
`f64`), its locals inferred, then declared `f64`.

| | text | bytecode, interpreted | bytecode, compiled | node | node `--jitless` | QuickJS |
|---|---|---|---|---|---|---|
| `Mat4.mul` alone | 29.1 | 31.3 | 12.9 | 2 | 59 | 61.7 |
| a `mul` chain with `rotateY` and a projection | 200.9 | 217 | 165.4 | 19 | 271 | 433 |
| `invert`, `invert`, `translate`, `determinant` | 123.2 | 96.8 | 69.0 | 6 | 165 | 256 |
| `compose` → `decompose` → `compose` | 114.5 | 107.6 | 112.6 | 15 | 124 | 334 |
| both edges, a matrix element changed between | 20.5 | 20.9 | 18.7 | 2 | 21 | 41 |
| vector swarm (method calls on vectors out of arrays) | 45.6 | 32.9 | 26.7 | 5 | 58 | 152 |
| vector chains (fusion) | 56.5 | 48.5 | 34.8 | 7 | 72 | 162 |
| vector fields in place | 20.7 | 16.8 | 4.7 | 5 | 39 | 41 |
| image grayscale, 1 MP (`iapp`, with `i32(...)` / `iclean`, plainly) | 31 / 32 | 30 / 31 | 11 / 9 | 1 / 1 | 38 / 42 | 73 / 90 |
| image 3x3 blur, 1 MP | 186 / 193 | 174 / 187 | 58 / 68 | 9 / 9 | 243 / 228 | 324 / 313 |
| N-body, struct (inferred / `f64` locals) | 95.6 | 91.9 / 86.1 | 49.1 / 24.2 | 6.3 | 218 | 182 |
| typed Mandelbrot (`bench/typed`, `bench/run.ts`) | 154.2 | 85.2 | 13.8 | 13.5 | 252.0 | 359.9 |
| typed intloop | 117.1 | 113.5 | 21.5 | 13.8 | 153.7 | 245.0 |

What is left in them (`TSUN_DERE_COUNT=1`): the matrix and vector functions run from entry to
return with nothing but their calls and `new` going through the VM (`mul` and `invert` end in
`fromArray(...)`, an interpreted call that makes a `Mat4`); `chain` makes about 16 calls and 10
objects per iteration and is 5 % slower compiled than interpreted: a call from compiled code to an
interpreted function is a nested run (about 1.5 ns more than the interpreter's own call), and the
array literal's elements come from the system allocator in both. The image loops and the in-place
vector loop make no call into the VM at all. The node column is its JIT (the apps read
`Date.now`, whole milliseconds), the reference for what is left.

On the game bundles (`tsun-dev verify --jit`, every function compiled as its first closure would
be): drift, 52 of its 1,221 functions (81 have typed instructions; 29 are under a tenth typed), and
1,200 of its 1,331 typed instructions are in compiled code; 750 KB of machine code, 167 ms (the
slowest function, `lookAt`, 15 ms). Ermine, 40 of 1,205 (153 with typed instructions, 113 under a
tenth), 241 of 595 typed instructions, 300 KB, 71 ms. With every function that has a typed
instruction compiled, they were drift 81 functions, 1.2 MB, 300 ms, and Ermine 153, 4.8 MB, 1.2 s:
the tenth is what keeps the big untyped functions (Ermine's `solve`, 851 instructions, 14 typed,
440 KB) out. Code is about 150 bytes of machine code per instruction compiled (an inline path, a
slow path, its exits); a compile takes 0.5–15 ms after a one-time warm-up. `tsun-dev` is 3.8 MB
without `dere`, 8.5 MB with it (x64); 4.8 and 7.5 MB for aarch64-linux-android.

Against the JIT before this step (the same benchmarks, `bench/run.ts`): intloop 64 → 21.5 ms
(`fill` and `sumArray` no longer leave at their first property and element read), Mandelbrot 13.0
→ 13.8 ms: its inner loop compiles to the same instructions as before (one stack store fewer),
and neither the functions' alignment nor the code before the loop moves the 5 %; not explained.
The interpreter's columns are within 1.5 % of the branch point's.

**Allocation in compiled code, measured** (the apps rebuilt with the file's `VERSION` 8; x64,
Windows; the minimum of 5 interleaved runs, each part its own best inside the program; the
branch point with its `[]` fixed, then this engine; two runs of the measurement give the ranges).
Compiled: `Mat4.mul` alone 12.0 → 11.8-12.0 ms, the `mul` chain 142-143 → 133-135, `invert` 53 →
50-52, `compose` → `decompose` → `compose` 92-95 → 89, a `Mat4` made from a `Float32Array` 11.2 →
8.4-9.1, the vector swarm 7.3 → 7.0, the N-body over `Vec3` methods 125 → 122 (and 137 in one build
of the same sources: below), the image loops unchanged (they make nothing). Interpreted: `mul` chain 194 → 178, `invert` 83 → 79, `compose` 96 → 87, the
`Float32Array` edge 18.6 → 16.1; the blur of the image app 177 → 185-194 ms with the same bytecode
and none of its handlers changed (the opcodes the converting read added moved where the linker put
the handlers; placing them elsewhere in the table did not bring it back).

*Code placement*. Two effects of where code lies, measured and not removed: the N-body over `Vec3`
methods runs at 137 ms compiled, and at 124 ms when `TSUN_DERE_COUNT` adds a counter increment
before each call (the same build, the same bytecode; on Linux the same code takes 122 ms either
way). Its hot function executes 36,000 instructions per step at 5.8 a cycle (`perf stat`): it is
bound by the front end, where a counter's few bytes move the loops across fetch boundaries.
Mandelbrot's 13.0 / 13.8 ms is the other side: its inner loop is bound by the latency of its two
loop-carried floating-point chains (`x*x - y*y + x0` and `2*x*y + y0`, three dependent operations
each): 9.7 cycles and 20.6 instructions an iteration measured (`perf stat`, the 800-pixel run less
the 400-pixel one, 23 million iterations), the chains' bound about 9; no instruction off the chains
(the overflow test of `i++`, the materialised `4.0`, the moves) changes it, and the 5 % between
runs is the clock (boost) of the moment.

*Lazy compilation* (compile a function at its Nth call): not built. drift's compiled functions are
its per-frame math (`lookAt`, `mul`, the vector methods), which the first frames call: compiling
at the first call moves drift's 210 ms (59 functions, 942 KB, `tsun-dev verify --jit`) from the
load to the first frames, where it is a stall, and removes only the functions never called, which
cannot be counted without the LeCodes host. Compiling at the Nth call (N > 1) would leave a
function with a hot loop that runs once (a benchmark part, a level load) interpreted throughout, as
there is no entry into compiled code in the middle of a function.

drift compiles 59 functions as before, 942 KB of machine code (939 KB before) in 210 ms (193;
compile times move by 10 % between runs): the inline paths of the literals and of `new` grow its
code, the converting reads in one instruction shrink it. Ermine: 40 functions, 326 KB (310), 76 ms
(71).

**What is left, against V8** (x64; ns per iteration as the difference of a run over 2N and one
over N, so start-up and compile cancel; node's JIT the same way, from `performance.now()`;
instructions and cycles per iteration from `perf stat` on Linux, the same difference; cells and
calls through the VM per iteration from the `stats` build and `TSUN_DERE_COUNT`):

| | ns: tsundere | ns: node | instructions: tsundere / node | cycles: tsundere / node | cells | calls through the VM |
|---|---|---|---|---|---|---|
| `a.mul(b).m[5]` (`mulOnly`) | 108 | 25 | 3,198 / (noise) | 578 / (noise) | 2 | 2 |
| the same, all 16 elements read | 129 | 19 | 3,415 / 581 | 682 / 96 | 2 | 2 |
| the same, `a` changing every iteration | 105 | 21 | 3,241 / 397 | 764 / 111 | 2 | 2 |
| `mul` chain | 1,581 | 208 | 26,079 / 4,833 | 7,912 / 1,125 | 13 | 5 (and 3 property reads) |
| `invert` | 528 | 55 | 11,313 / 1,127 | 3,523 / 277 | 6 | 7 |
| `compose` → `decompose` → `compose` | 968 | 134 | 18,595 / 3,336 | 4,118 / 1,813 | 10 | 6, and interpreted calls |
| vector swarm, one vector | 70 | 35 | 2,335 / 566 | 368 / 120 | 2 | 2 |
| N-body over `Vec3` methods, one step | 1,378 | 274 | 36,388 / 6,777 | 6,234 / 1,740 | 26 | 26 |
| image grayscale, one pixel | 10.9 | 1.1 | 398 / 36 | 58 / 4.1 | 0 | 0 |
| image 3x3 blur, one pixel | 55 | 9 | 2,027 / 288 | 336 / 53 | 0 | 0 |

(node's counts are node 18 on Linux, whose `mulOnly` difference came out negative: its JIT's tiering
within the run is larger than the work.)

V8 does the whole product in every form of `mulOnly` (19-25 ns whether one element or all 16 is
read, or `a` changes): the benchmark lets it skip nothing measurable, and the gap is 4-7x, where the
apps' best-of-five times (whole milliseconds) had it at 6x. Where the time goes (the Linux profile,
Cranelift's compile left out): `mulOnly`, the compiled `mul` itself (32 guarded element reads, 112
floating-point operations, the literal of 16 made inline) 24 %, the calls and returns through the VM
26 % (`a.mul(b)` from the loop enters compiled code through `vmj::call`, about 7 ns; `mul` calls
`fromArray`, an interpreted arrow, about 13 ns, whose `new Mat4(m, true)` and constructor run
interpreted), the frees of the two cells 8 %, the `ToDense` the constructor makes of the 16
products 7 % (the literal is an argument in `mul`, so nothing makes it dense at its creation), the
rest under 1 % each. The `mul` chain and `invert` are the same mix with more of it (18-19 % calls
and returns, 5 % frees, 5-7 % `ToDense`, and `slice` of the identity through the builtins' generic
copy, 5 %). The compose chain is mostly interpreted code (16 % in the interpreter's handlers,
`Math.hypot` 9 %, untyped `decompose`). The swarm and the N-body are 57-77 % compiled code, 7-11 %
the `typeof x === "number"` of `Vec3`'s constructor (`TypeOf` makes the string and a compare
follows), 5-7 % frees. The image loops are compiled code (77-88 %) and an out-of-line ToInt32 (10 %
of grayscale): taken apart, grayscale's three reads and arithmetic cost 5.8 ns a pixel, its three
writes 4.9 (generic `SetElem`: the index `p + 1` is a generic sum, so the write takes the dispatch of
every kind of receiver), the loop 0.2. Each typed read tests the receiver's tag, kind and element
type and the index; the first three are the same every iteration (the array is a parameter no code
in the loop writes) and could be tested once before the loop.

Next, by the share each measured: (1) the calls and returns of small untyped functions and
constructors on the hot paths (`fromArray`, `Mat4`'s constructor): 18-26 % of the matrix parts,
which inlining in the JIT, or compiling them with typed calls, would remove; (2) `typeof v ===
"literal"` as a test of the tag inline (no string made): 7-11 % of the vector parts; (3) a literal
passed to an `f64[]` parameter made dense where it is made (5-7 % of the matrix parts); (4) the
image loops' loop-invariant guards tested once before the loop, an inline ToInt32 (10 % of
grayscale), typed writes for `a[p + k]` with `p` a proved counter (writes are 45 % of grayscale);
(5) frees (4-8 %): a free that finds the size and what to release without reading the shape.
Behind all of them is the instruction count, 4 to 11 times node's for the same work (the table):
every value that may be a heap value is written to the frame with its count and the old value's
release, at every call-out and every exit, which is the price of compiled code that the VM can stop
anywhere; and each guarded access tests what an earlier one in the same iteration proved.

**The cheap part of that list, built** (items 2 to 5; item 1, the calls, is the next step's):

- *`typeof x === "literal"` as a test of the tag* (`JTypeOf` / `JNTypeOf A B` + jump,
  `interp/ops.rs`): B names one of the eight strings `typeof` gives (`TYPEOF_NAMES`), and the
  instruction jumps when `typeof R[A]` is (is not) that one: a number is an int32 or a double tag, a
  string, a symbol and a BigInt their tag, a boolean `TRUE` / `FALSE`, "object" `null` or an object that is not
  callable, "function" a function's kind (a closure, a native, a bound one) or a proxy of a callable;
  no string is made. The compiler emits it for `typeof x` compared with a string literal by `===`,
  `!==`, `==` or `!=` in either order (`typeof` gives a string, so the loose forms are the strict
  ones), as a condition and as a value, wherever it appears, the narrowing of inference included; a
  string `typeof` never gives folds to unequal with the operand
  still evaluated (a name in its dead zone still raises), and a name declared nowhere still reads the
  global object (`GetGlobal` with C = 1). Compiled code tests the tag inline (a compiled number is a
  number at compile time). The SDK's `Vec3` / `Quat` constructors (`"number" == typeof x ? ...`)
  and `Mat4.scale` were a `TypeOf` (an atom's string, its count) and a call of `strict_eq`.
- *Dense where made* ("11. Types", "Dense arrays"): compiled code made an array literal that the
  next instruction makes dense dense at once already; the compiler now puts that `ToDense` right
  after the literals `new Mat4([...16], true)` and `fromArray([...16])` pass, so the constructor's
  `ToDense` finds the array of its kind (an inline test where it called `dense::make`). A template of
  numbers (`NewArrK`) followed by `ToDense` is made dense at once too. In the interpreter the
  `ToDense` moves from the constructor to the call: one more dispatch (`new M([...16], true)`
  interpreted: 59.6 to 61.6 ns).
- *Pixel loops*: (a) **a typed value written to an element** is one instruction, `SetNumF` /
  `SetNumW` A B C (`interp/elements.rs`), with no miss: an element below the length of a typed
  array (converted as its element type converts), of a dense array (as its kind holds it) or of an
  open array without holes is written at once, anything else takes the generic write of the same
  value, which may run code and raise (the verifier's rule: a raise). The compiler emits it for `a[i] =
  e` where `a` is a predicted dense or typed array and `e` is typed with nothing guarded in it (a
  typed local, a literal, arithmetic on them): the image loops' `a[p + 1] = g` and `d[o + 3] = 255`,
  which were the generic `SetElem` (whose compiled form tested an ordinary array, then a dense one,
  then a typed one). (b) **ToInt32 inline**: a truncation to an i64, whose low 32 bits are the answer
  below 2^63 in magnitude (NaN truncates to 0), the VM's function past it (cold): the gate, `GetNumW`
  of a double, and a double stored into an `Int8` / `Uint8` / `Int32` / `Uint32` array (which went
  through the handler). (c) **typed arrays found at the entry** (`Plan::invariant`): `this` and a
  parameter that no instruction compiled code executes writes hold their entry value wherever
  compiled code runs (a step that may write any register, a call whose window holds it, count as
  writes; an exit's instruction does not: compiled code never resumes after it), and a typed
  array's kind, element type, data and length never change while it lives (no buffer moves,
  shrinks or detaches). So compiled code reads them once at its entry for such a register that an
  element access reads as its array, and each access of it tests the index alone; one that held no
  typed array at the entry holds none at any access (its guarded reads and writes go straight to
  their miss). The fuel mode forces that test's slow path as any guard's. Measured on the plain
  blur, the facts kept in four values (whether, element type, data, length) beat reloading the last
  three at each access (54 against 58 ms), and a general path kept behind the fast one (for a
  register that is not a typed array) cost 30 % (the blur's 9 reads, each with a second path: 85 ms)
  where going to the miss directly costs nothing.
- *Not built*: **the same for dense arrays**. Their kind leaves only through `freeze`, `seal` and
  `preventExtensions`, which any code can run, and their length and elements' block change with any
  append (a generic write at the length, `push`, through any call or slow path). A sound form: a
  forward analysis of the plan's blocks whose fact, a register holding a dense array of a kind with
  its length and elements' block (SSA values on the edges, block parameters at joins), is made on a
  guard's hit and killed by a write of the register and by every instruction that may run code or
  write an array (calls, steps, slow paths, generic element writes); at a loop's header the entry
  edge brings no fact, so it would help only within an iteration (what `num_cache` does within a
  block), and testing before the loop needs the loop's bound proved against the length and a second
  copy of the loop for the other case. Not simple: described and left. A local written once at the
  entry (`const a = this.m`) is not an invariant register either (only `this` and the parameters
  are); the image loops' arrays are parameters. **Frees**: an object's free needs its shape anyway
  (an instance holds a count on its prototype, which the shape names, and its overflow and dictionary
  state are the shape's), and the inline slots past its properties are not initialised (a cell off
  the free list), so the slots to release need the shape's key count too: finding the size class
  without the shape would save one dependent load of a line the free reads anyway. A summary word
  at the shape's head (its live inline slots, its size, whether it is counted, a dictionary, has an
  overflow) would need every change of a shape's keys to keep it: not a contained change; left.

*Measured* (x64, Windows; the apps built by the bundler's main with its second inlining step,
once against the branch point and once against this engine, so only the engine differs; the
minimum of 5 interleaved runs, 9 for the matrix app, each part its own best inside the program;
the checksums the same everywhere; node once). Milliseconds, branch point -> this engine:

| | text | bytecode, interpreted | bytecode, compiled | node `--jitless` | node |
|---|---|---|---|---|---|
| vector swarm | 16.3 -> 13.6 | 13.4 -> 10.6 | 7.2 -> 5.8 | 25.3 | 3.4 |
| vector chains, fields in place | 23.7 -> 23.3, 20.4 -> 20.9 | 19.7 -> 19.8, 16.7 -> 16.5 | 11.2 -> 11.2, 4.4 -> 4.4 | 27.9, 38.8 | 6.3, 6.2 |
| N-body over `Vec3` methods (`nbvec`) | 228.8 -> 186.5 | 185.5 -> 162.1 | 140.3 -> 102.4 | 284.3 | 25.4 |
| `Mat4.mul` alone | 26.0 -> 25.9 | 28.0 -> 28.6 | 8.8 -> 7.7 | 68.7 | 1.8 |
| a `mul` chain with `rotateY` and a projection | 111.4 -> 112.2 | 108.0 -> 107.7 | 100.5 -> 101.1 | 216.7 | 13.1 |
| `invert`, `invert`, `translate`, `determinant` | 99.6 -> 100.3 | 71.1 -> 72.0 | 54.3 -> 52.4 | 180.8 | 5.5 |
| `compose` -> `decompose` -> `compose` | 90.5 -> 83.2 | 81.6 -> 72.7 | 85.3 -> 76.0 | 115.4 | 11.6 |
| both edges | 15.3 -> 14.3 | 15.8 -> 15.3 | 16.8 -> 14.7 | 22.5 | 2.5 |
| `qapp`: `mulRead`, `mul3` (`quat`, `edges` the same) | 54.4 -> 55.2, 31.9 -> 31.9 | 60.2 -> 61.1, 26.8 -> 26.8 | 54.3 -> 51.9, 14.1 -> 12.5 | 83.7, 63.1 | 7.4, 0.4 |
| image grayscale, 1 MP (`iapp` / `iclean`) | 31 -> 29 / 31 -> 30 | 30 -> 29 / 30 -> 30 | 11 -> 11 / 9 -> 5 | 36 / 41 | 1 / 1 |
| image 3x3 blur, 1 MP | 185 -> 185 / 190 -> 185 | 176 -> 176 / 174 -> 181 | 57 -> 48 / 66 -> 53 | 241 / 244 | 10 / 10 |

The micro costs (`micro.ts` of this step: ns per iteration as the difference of a loop over 2N and
over N, the best of 5 each):

| | text | bytecode, interpreted | bytecode, compiled | node `--jitless` | node |
|---|---|---|---|---|---|
| `typeof x === "number"`, `x` one of four kinds | 11.6 -> 7.6 | 11.0 -> 7.1 | 7.5 -> 2.6 | 10.0 | 0.5 |
| `new` of a struct whose constructor tests it (`Vec3`'s form) | 45.1 -> 41.5 | 38.9 -> 34.4 | 25.0 -> 20.7 | 54.6 | 2.6 |
| `new M([16 products], true)` | 56.2 -> 55.9 | 59.6 -> 61.6 | 39.8 -> 27.3 | 108.2 | 4.8 |
| `fromArray([16 products])` | 64.1 -> 64.2 | 67.0 -> 69.6 | 49.5 -> 38.1 | 121.4 | 4.8 |
| a pixel's three stores `a[p + k] = g` | 16.9 -> 16.9 | 18.4 -> 18.0 | 6.1 -> 5.1 | 26.0 | 0.8 |

The interpreter gains the `typeof` tests (a `TypeOf` and a string compare become one tag test) and
loses a dispatch where a literal is made dense at the call; its blur of `iclean` reads 4 % slower
with no handler of its loop changed (the four opcodes added move where the linker puts the
handlers: the same effect "Allocation in compiled code, measured" saw), `iapp`'s the same. The mul
chain does not move: its literals are made dense at once, but the two `new Mat4()` of
`fromTranslation` still convert `IDENTITY.slice()` (`dense::make`, 3 % of it), and the rest is the
calls.

The gap, again (the gap analysis's one-part apps rebuilt by the same bundler: ns per iteration as
the difference of a run over 2N and one over N, the minimum of 7; instructions and cycles per
iteration from `perf stat` on Linux, the same difference, the best of 3; the image parts per pixel
of the 1 MP image):

| | ns: tsundere | ns: node | instructions | cycles |
|---|---|---|---|---|
| `a.mul(b).m[5]` (`mulOnly`; the bundler now inlines `mul` and keeps element 5) | 9 -> 10 | 2 | 390 -> 390 | 43 -> 39 |
| `mul` chain | 1,135 -> 1,111 | 133 | 16,006 -> 16,151 | 5,695 -> 5,734 |
| `invert` | 556 -> 539 | 52 | 9,215 -> 8,900 | 2,783 -> 2,723 |
| `compose` -> `decompose` -> `compose` | 873 -> 766 | 110 | 17,987 -> 16,353 | 4,023 -> 3,441 |
| vector swarm, one vector | 71 -> 62 | 31 | 2,335 -> 1,866 | 364 -> 299 |
| N-body over `Vec3` methods, one step | 1,339 -> 984 | 262 | 36,388 -> 30,634 | 6,204 -> 5,160 |
| image grayscale, one pixel (`i32(...)` gates / plainly) | 10.6 -> 10.5 / 8.4 -> 4.6 | 1.1 | 398 -> 355 / 370 -> 222 | 59 -> 59 / 52 -> 29 |
| image 3x3 blur, one pixel | 54.1 -> 45.5 / 63.3 -> 50.4 | 8.9 / 8.5 | 2,011 -> 1,685 / 2,243 -> 2,009 | 316 -> 272 / 346 -> 307 |

What is now the largest share in each: the matrix parts are still their calls and returns
(`Mat4`'s constructor interpreted, `RetUndef`, `enter`: item 1), then frees (3 %), the
`slice()` copies' conversion (3 %) and `Math`'s builtins; the vector parts are compiled code (70-78
% of the N-body) and frees (9 %, now the largest share outside compiled code: the `typeof`'s
`loose_eq_primitive` and `atom_string`, 6 %, are gone); the image loops are compiled code
throughout, the plain grayscale 222 instructions a pixel against node's 36: the generic index
arithmetic where no range keeps it in int32 (the blur's `q - r - 4`, the gated grayscale's `p + 1`
of an `i32` that is no proved counter: boxed sums and their conversion to an index at each access),
and the clamped store's conversion; with `i32` counters (`iclean`'s grayscale) the accesses test
only their index.

On the game bundles (built as LeCodes builds them): drift has 127 `typeof` tests (of its 137
`TypeOf`) and 7 literals made dense where made (its dense stores 7 to 14), Ermine 91 tests (of
96) and none; neither has a typed value written to an element alone. Their text is byte for byte
what it was (147,385 and 607,797 bytes); the bytecode files shrink: drift 189,767 to 188,591 bytes
(brotli 83,286 to 82,769), Ermine 413,021 to 412,137 (226,391 to 226,196); both verify. `verify
--jit`: drift compiles the same 62 functions (1,016,536 to 1,016,728 bytes of machine code),
Ermine the same 40 (326,016 to 329,592).

The file's `VERSION` stays 8: the opcode table gained `JTypeOf`, `JNTypeOf`, `SetNumF` and
`SetNumW`, after the others (no number moved); its fingerprint in the header changes, so a file of
the branch point is refused as another version.

**One call of a matrix method** (`const inv = node.worldMatrix.invert()`: a matrix really made
and kept). The benchmark calls one method per iteration on a matrix of a ring of 64 and stores the
result into another ring the end reads (`out[i & 63] = src[i & 63].invert()`; `mul(src[i + 7])`,
`determinant()` summed, `translate(vec3)`, `new Mat4(float32Array)`, `Mat4.compose(vec3, quat,
1.5)`), so neither the bundler nor any engine can dissolve it, and each call frees the matrix it
replaces. Per call: ns as the difference of a run over 2N and one over N (x64, Windows, the minimum
of 7 interleaved), instructions and cycles from `perf stat` (Linux) the same way; the caller is a
compiled loop (`i` a proved counter).

Where one compiled `invert` went, before (2,184 instructions; profile shares of the steady state
scaled to the count, so each part is to within a few %):

| part | before | after |
|---|---|---|
| `invert`'s own code: entry and exit, `this.m`, the 16 reads, 110 operations, the literal, `new` | 850 | 560 |
| the constructor: entered through the VM, run interpreted (`NewTarget`, `ToDense` calling `dense::make`, `SetPropOwn`, `RetUndef`), its return over its 22 registers | 330 | 0 (`NewStruct`) |
| `invert`'s call and its return through the VM (`op_ret` over 58 registers) | 520 | 110 |
| the free of the matrix the result replaces (and its array, through the queue, its 16 elements tested) | 250 | 220 |
| the caller's loop (two module slots, the element read and write, the method's lookup) | 140 | 140 |

What each step removed, compiled (interpreted) instructions per call of `invert`: `NewStruct`
2,184 -> 1,707 (6,496 -> 6,101); compiled returns 1,707 -> 1,406; `GetNumsF` 1,406 -> 1,234 (6,101
-> 5,574); the free of a dense array with its object 1,234 -> 1,051 (5,574 -> 5,391); the
interpreter's return testing four registers at a time and `ToDense` of numbers in one pass (5,391
-> 5,186), the rest (an own property past the inline slots read inline, the one release block)
1,051 -> 1,063 compiled. `translate` also
lost its `slice()` through the builtins' generic copy (`Cx::slice_holeless`: 4,837 -> 1,892), and a
struct class's constructor is compiled whatever it does (`new Mat4(buf)`).

| ns / instructions / cycles per call | compiled, before | compiled, after | node | interpreted, before | interpreted, after |
|---|---|---|---|---|---|
| the loop alone | 3.9 / 138 / - | 3.9 / 138 / - | 0.6 / 25 / - | 9.5 / 322 / 44 | 9.5 / 322 / 46 |
| `invert` | 67.6 / 2,184 / 379 | 34.9 / 1,063 / 175 | 20.2 / 521 / 104 | 214 / 6,496 / 1,199 | 182 / 5,186 / 887 |
| `mul` | 79.6 / 2,520 / 475 | 43.2 / 1,248 / 206 | 18.7 / 528 / 133 | 305 / 6,840 / 1,590 | 239 / 4,980 / 1,216 |
| `determinant` | 26.1 / 856 / 168 | 16.9 / 534 / 88 | 3.6 / 125 / 8 | 77 / 2,463 / 392 | 64 / 1,895 / 322 |
| `translate` | 218 / 4,837 / 837 | 58.3 / 1,892 / 292 | 15.4 / 445 / 66 | 282 / 7,117 / 1,208 | 131 / 3,958 / 657 |
| `new Mat4(float32Array)` | 89.9 / 2,938 / 462 | 79.3 / 2,542 / 449 | 9.9 / 330 / 44 | 98.6 / 3,235 / 516 | 89.6 / 2,908 / 475 |
| `compose` | 71.9 / 2,338 / 408 | 42.0 / 1,445 / 213 | 13.6 / 423 / 111 | 122 / 3,969 / 618 | 104 / 3,307 / 496 |

The other engines on the bundle's text, ns per call: `invert` QuickJS 630, node `--jitless` 556,
JSC without its JIT (iOS's engine as an app runs it) 385; `mul` 585, 546, 338; `determinant` 235,
196, 115; `translate` 781, 257, 219; `new Mat4(float32Array)` 258, 173, 268; `compose` 421, 238, 228.
The interpreter runs `invert` in 182 ns on the bytecode file, 292 on the text.

On the benchmark apps (against the branch point, compiled): `Mat4.mul` alone 7.8 -> 4.3 ms, the
`mul` chain 102.5 -> 75.1, `invert` 52.2 -> 23.2, `qapp`'s `mulRead` 53.0 -> 27.2; interpreted the
same 28.3 -> 23.1, 108.5 -> 83.8, 74.8 -> 51.9, 60.8 -> 38.9; the vector parts within noise but the
N-body over `Vec3` methods (99.4 -> 93.0 compiled). `Float32Array.from(mat.m)` reads 10 % slower in
every column (26.4 -> 29.1 ms, the text as well) with 1.3 % more instructions and no handler of its
path changed: where the linker puts the handlers, as "Allocation in compiled code, measured" saw.
drift has 10 `NewStruct`s and 7 `GetNumsF`s (188,591 -> 188,375 bytes, brotli 82,769 -> 82,656);
Ermine none. Machine code (`verify --jit`): drift 1,017,152 -> 1,013,312 bytes, Ermine 329,592 ->
359,928 (each compiled function's one release block: `ret_done`).

What V8 does in its 521 instructions that we do in 1,063 (its optimized `invert`: a map check of
`this` and of its `m`'s elements kind, the length loaded once, 16 loads each with a bounds compare,
the arithmetic, then the three objects bump-allocated with the constructor inlined, about 250 in
all; the loop's 25 and the scavenges the rest), each remaining item with what it would take:

- the call and the return through the VM (`vmj::call`, `enter`, `release_window`) and the
  caller's stores of the window: about 110. A direct entry of a callee's compiled code from the
  caller (`direct_call` for `Call` / `CallM`, measured: `invert` -24, `determinant` -43, `compose`
  +46, `translate` +17 instructions: left out) or inlining `invert` into its caller (the bundler
  keeps a method of more than 120 nodes a call; the JIT does not inline).
- counts and frees: the count on `this.m`, the frame's slots released at the return (`Plan::heap`),
  the free of the matrix replaced and of its array (`free_one`: its shape's keys, the prototype's
  count, the size class): about 260. A young generation that frees nothing per object would remove
  them; not a change of this engine's design.
- each element read made canonical (a NaN as `Value::number` gives it): about 50. A dense `f64[]`
  array may hold the hardware's default NaN (a typed operation's result stored as it is), which
  the interpreter's read turns into the canonical one; compiled code must do the same. Every store
  into a dense array canonicalising instead (the typed stores, `SetElemF`, the literals made dense
  at once, `push`) would let a read skip it.
- the entry's and exit's saves of the callee-saved registers (on Windows xmm6-15 as well: 40
  instructions where Linux has 14) and the spills of 110 operations on 16 registers: compiled code
  is called with the platform's C convention; an internal one would take a trampoline.
- `NewStruct`'s tests (the callee's proto, the proto's cached instance shape and free list, its
  prototype still the one: about 12 loads and compares) where V8 checks a map: a test of the
  closure against the constructor alone would need the instance shape fixed per closure.
- `new Mat4(float32Array)`: `src.m ?? src` of a typed array misses the property cache each time
  (no cache proves a property absent: about 300 instructions in `get_prop_slow`), then 16 element
  reads and the literal made dense; a cache of an absent name under the prototype epoch would serve
  it (and `v.x ?? v[0]` of an array). Built since, with the reads in one instruction: "Typed arrays
  made and filled at once", below (2,542 to 1,371 instructions).

The SDK's source needed no change. `translate` written as a literal (as `scale` is) measured, ns
per call on the bundle: tsundere compiled 60.0 -> 57.8, interpreted 134 -> 122, node 15.4 -> 12.5,
QuickJS 781 -> 370, but node `--jitless` 257 -> 330 and JSC without its JIT 221 -> 238: with
`slice()` of a dense array a copy now, kept as it was.

The file's `VERSION` stays 8: the opcode table gained `NewStruct` and `GetNumsF` after the others
(no number moved), and its fingerprint in the header changes. Checked: the net with every executor
(the new cases `struct-new-direct` (every path of a constructor, a number field given no number
against `Reflect.construct`, fewer arguments, initialisers, no constructor, `new.target`, a throw),
`dense-read-runs` (dense, ordinary, short, typed, getters in order, one that throws midway, an array
made shorter), `arr-slice-holeless`), `cargo test`, the C API, test262 test for test as before.

**Typed arrays made and filled at once** (the SDK's edges: `Node.matrix`'s setter copies a matrix
into the node's `Float32Array(16)` with `set`, its getter makes a `Mat4` of it, `worldPosition`
makes a `Float32Array(3)` per read, `toFloat32Array()` is `Float32Array.from(this.m)`).

What a typed array cost: `new Float32Array(16)` was five allocations, three of them the system
allocator's (the bytes, the `Buffer`, the box of the host data's fat pointer) and two cells (the
`ArrayBuffer`'s host object, the typed array), two lookups of a root shape in the shapes'
`HashMap` (SipHash) and two linear searches of the realm's classes: 130 ns, about 2,570
instructions. `from` and `new T(x)` went through the iterator protocol into a `Vec` of handles and
converted them one by one (280 ns); `Array.from(t)` and `[...t]` made an iterator object and called
its `next` per element (650 to 800 ns for 16).

- *The bytes in the array's cell* (`typedarray.rs`, "Where the bytes are"): an array made with
  bytes of its own (`new T(n)`, `from`, `of`, `new T(x)`, `slice`, `map`, `filter`, ...) keeps them
  after its struct when they fit the size classes (464 bytes: 116 floats, 58 doubles), `hdr.b`
  `OWN_BYTES`, `buffer` undefined. One cell of the size classes makes the array, one free drops it.
  Its `ArrayBuffer` is made the first time the program asks for it (`buffer`, `subarray`, the
  `DataView` of it: `buffer_of`), over the same bytes, an instance of `ArrayBuffer.prototype` (a new
  optional intrinsic), and the array holds it from then on, so `t.buffer === t.buffer`, properties
  on it stay, a `WeakMap` keyed by it finds it. `slice` of the same type copies the bytes where they
  are (`Cx::copy_typed_bytes`) instead of asking both arrays for their buffers; the host's views
  (`buffer_extent`, `typed_array_data`) need no buffer either. A larger array, and a view of a
  buffer the program made, has its buffer from the start, as before.
- *Bytes never move*: the hosts' raw pointers (`tsun_typed_array_data`, `tsun_array_buffer_data`,
  `Value::raw_bytes`) and compiled code's data pointer read once at a function's entry stay good
  for the life of what they came from, and a cell never moves. What needed care is the cell's life
  once a buffer was made over its bytes, since the buffer can outlive the array (`t.buffer` kept,
  `t` dropped). The two share the cell, with no count from the buffer to the array (so no cycle
  the counts could not free): `LENT` in `hdr.b` says a buffer was made; the array's free with
  `LENT` set releases its properties and its buffer and leaves the cell as bytes (`KIND_BYTES`,
  which the heap walk passes over); the buffer's drop frees a cell of that kind, or, when the array
  still lives (the collector empties dead cells in any order), clears `LENT` so the array's free
  frees it. `crates/vm/tests/embed.rs` (`own_bytes_stay_where_they_are`) holds a raw pointer through
  collections, a buffer made later, the array dropped, a view kept, and cycles through the buffer.
- *One pass from an array* (`typedarray::source_of`, `store_source`, `Cx::typed_array_from`,
  `Cx::set_from`): `T.from(x)`, `new T(x)` and `t.set(x)` where `x` is an array without holes (a
  dense `f64[]` read as doubles, an `i32[]` as int32s, an ordinary one whose every element is a
  number) or a typed array convert its elements in one loop per element type (a float narrowed, the
  integers' wrap, `Uint8ClampedArray`'s clamp and round to even; an int32 never through a double),
  what writing them one by one as values gives, to the bit: an element of a typed source is read
  as its value is (a NaN the canonical one), a double of an array as it is. Only where nothing could
  tell: `from` and `new T(array)` iterate their source, so they take it at once only when its
  `[Symbol.iterator]` (where the lookup finds it, not an accessor) is the realm's
  (`Array.prototype.values`, `%TypedArray%.prototype.values`) and so is `%ArrayIteratorPrototype%.next`
  (`realm::plain_iteration`); a map function, a hole, an element that is no number (ToNumber may run
  the program's `valueOf`) or a subclass's `from` take the protocol as before. `set` never iterates:
  it takes any such source, and one whose bytes overlap the array's is read first. `new T(typedArray)`
  no longer iterates its source at all (InitializeTypedArrayFromTypedArray: a patched iterator is
  not seen, as JS has it); it still copies by values, not bytes.
- *The other way*: `Array.from(t)` and `[...t]` of a typed array whose iteration is the realm's
  make the array at once (`typedarray::to_array`, `interp::spread`), each element as reading it
  gives it. `GetNumsF` reads a typed array's run at once, and the untyped reads of consecutive
  elements into consecutive registers are one instruction, `GetElems` ("11. Types").
- *Absent names* ("5. Inline caches"): `src.m ?? src` of the `Mat4` constructor given a typed
  array is a cached miss.
- *Compiled code* (`plan::natives`, `codegen::native_call`): a `NewSelf` of one argument whose
  callee was read from a module slot holding one of the realm's typed arrays' constructors when the
  function is compiled, and a `CallM` of one argument whose callee was read as a property named
  `from` or `set`, test at run time that the callee is the builtin (its `Native::f`, from the
  realm's tables, as the `Math` intrinsics: a global reassigned, or a constructor of another type
  under the name, takes the call). `new T(n)` with `n` a `LoadI` that fits a cell is made inline:
  the cell off its size class's free list, the header, the shape the state keeps for the element
  type (`realm::typed_shape`, null until the first array of the type was made the VM's way), the
  data pointer, length and the zeroed bytes stored in machine code; with another `n`, the VM's
  `typed_new`. `T.from(x)`, `Array.from(t)` and `t.set(x)` call the VM's lean forms
  (`vmj::typed_from`, `array_from`, `typed_set`), which do what the builtins do for the operands
  they take, or nothing (0), and the call follows. Each leaves the window as the call would (R[A]
  the result, the callee released; a `new`'s new target and save register undefined). `GetElems`
  and `GetNumsF` of a `Float32Array` or `Float64Array` (and an array without holes for `GetElems`)
  read inline, one test of kind, element type and length for all; and the element registers of a
  `GetElems` whose next instruction is the literal that takes them are left out of the return's
  releases (`Plan::heap`). The fuel mode forces each of these tests' slow path as any guard's.

*Measured* (the benchmark `tall` of this step: one operation per iteration, its result kept in a ring
of 64 that the end reads, so nothing dissolves it; the SDK's `Mat4` built by the bundler's main
against each engine. ns per operation on Windows (x64) as the difference of a loop over 2N and one
over N, the median of 9 interleaved runs, each part its own best of 5 inside; instructions per
operation from `perf stat` on Linux, the same difference, the best of 3; the loop itself is the
first row, included in every other):

| per operation | compiled: ns, instructions | interpreted: ns, instructions | node | node `--jitless` | QuickJS |
|---|---|---|---|---|---|
| the loop alone (a ring move) | 4.0 -> 3.9, 116 -> 116 | 13.9 -> 13.6, 308 -> 308 | 0, 26 | 14.3, 540 | 16.6 |
| `new Float32Array(3)` | 130 -> 12.2, 2,569 -> 301 | 135 -> 23.0, 2,645 -> 711 | 13.9, 382 | 29.4, 896 | 116 |
| `new Float32Array(16)` | 128 -> 12.4, 2,577 -> 307 | 134 -> 22.4, 2,653 -> 708 | 15.1, 382 | 31.2, 896 | 116 |
| `Float32Array.from(f64[16])` | 272 -> 24.6, 5,884 -> 735 | 278 -> 30.7, 5,862 -> 974 | 53.3, 1,580 | 71.5, 2,273 | 1,135 |
| `new Float32Array(f64[16])` | 278 -> 30.0, 5,918 -> 973 | 291 -> 32.8, 5,959 -> 1,057 | 50.3, 1,514 | 68.0, 2,210 | 960 |
| `buf.set(f64[16])` | 52.9 -> 10.1, 1,393 -> 300 | 56.8 -> 17.9, 1,497 -> 601 | 17.5, 780 | 31.1, 1,232 | 139 |
| `Float64Array.from(f64[16])` | 269 -> 25.2, 5,692 -> 719 | 274 -> 31.2, 5,868 -> 957 | 235, 4,448 | 299, 5,087 | 1,180 |
| `Uint8Array.from(i32[64])` | 533 -> 32.0, 12,846 -> 851 | 536 -> 38.2, 12,674 -> 1,090 | 60.6, 1,795 | 78.2, 2,453 | 3,498 |
| `Array.from(f32[16])` | 785 -> 34.5, 20,070 -> 1,067 | 874 -> 40.2, 20,002 -> 1,309 | 358, 8,402 | 419, 9,032 | 788 |
| `[...f32[16]]` | 689 -> 35.7, 19,211 -> 1,142 | 695 -> 41.0, 19,391 -> 1,322 | 222, 6,890 | 231, 7,362 | 761 |
| `[s[0], ..., s[15]]` of a `Float32Array`, made dense | 42.1 -> 26.7, 1,405 -> 750 | 55.7 -> 37.6, 1,738 -> 1,233 | 8.0, 272 | 135, 4,965 | 153 |
| `new Mat4(float32Array)` | 88.7 -> 44.3, 2,546 -> 1,371 | 92.5 -> 64.1, 2,908 -> 2,144 | 9.8, 330 | 173, 6,009 | 277 |
| `mat.toFloat32Array()` | 286 -> 27.0, 5,925 -> 787 | 296 -> 32.8, 5,929 -> 1,041 | 53.7, 1,589 | 71.9, 2,319 | 1,142 |
| `worldPosition` without the bridge: a `Float32Array(3)` read into a `Vec3` | 171 -> 33.0, 3,416 -> 1,041 | 177 -> 58.7, 3,865 -> 1,880 | 14.4, 466 | 88.9, 2,990 | 363 |
| `node.matrix = m` without the bridge: the node's buffer, `buf.set(matArr(m))` | 84.3 -> 46.1, 2,356 -> 1,460 | 74.0 -> 34.2, 1,976 -> 1,080 | 19.4, 810 | 43.6, 1,803 | 181 |
| `node.matrix` without the bridge: `new Mat4(this._sync())` | 132 -> 78.6, 3,624 -> 2,445 | 118 -> 86.4, 3,430 -> 2,666 | 10.4, 343 | 184, 6,599 | 323 |

The text (the bundle's `app.js` on the text path) moves as the interpreted column does (`new
Float32Array(16)` 134 -> 23 ns, `from` 288 -> 41, `new Mat4(f32)` 93 -> 66). What is left: of
`new Mat4(f32)` compiled (1,371 instructions), the constructor's entry and return through the VM
and its interpreted-call protocol (`enter`, the window), the literal's `ToDense` (`dense::make` over
the sixteen doubles, 7 %) and the free of the matrix and the array a ring slot replaces (7 %); the
accessor paths of `node.matrix` are a nested call from compiled code, which is why its setter runs
faster interpreted (the interpreter enters an accessor as a frame). The literal made dense at once
from a typed array's run (the `GetElems`, `NewArr` and `ToDense` as one) would take the `ToDense`
and the sixteen frame stores off; it spans three instructions the plan and the code generation keep
apart: not built.

The matrix app (`mapp`, ms for 100,000; text, interpreted, compiled): `fromF32` (`new Mat4(f32)`)
8.6 -> 6.1, 8.8 -> 6.2, 7.4 -> 4.3; `setBack` (`buf.set(m)`) 5.9 -> 2.7, 5.7 -> 1.9, 5.4 -> 1.1;
`f32From` (`Float32Array.from(m)`) 27.3 -> 3.6, 26.8 -> 2.7, 26.4 -> 2.3; `edge` (both, an element
changed between) 16.9 -> 9.1, 17.1 -> 8.3, 17.0 -> 5.7; the `mul` chain compiled 77.5 -> 69.7 and the
compose chain 79.7 -> 72.9 (`arr(b)`'s `b.m ?? b` of a literal array, now a cached miss); the rest,
the vector apps (`vapp`, `qapp`, `nbvec`) and the image loops (`iapp`, `iclean`) within the noise of
two runs (2 %, and 3 % on the interpreted blur, whose handlers did not change). `bench/run.ts`'s
programs: the same instruction counts interpreted (`perf stat`, within 0.1 %), the JIT column within
0.5 %.

Memory (the peak private bytes of a program that keeps 100,000 of them, less one that keeps 200,000,
per array, the array that holds them included): `Float32Array(3)` 289 -> 116 bytes,
`Float32Array(16)` 336 -> 148, `Float64Array(16)` 400 -> 212, `Uint8Array(64)` 336 -> 148,
`Float32Array(200)` (past the cell) 1,088 -> 1,088. The peaks of the benchmark apps did not move
(within 0.1 MB but `qapp` compiled, 25.4 -> 26.9 MB private, its compiled code).

The file's `VERSION` stays 8: the opcode table gained `GetElems` after the others (no number moved).
Checked: the net with every executor (the new cases `typed-own-bytes`, `typed-from-arrays`,
`typed-from-nan` (the engine's NaN bits, by hand), `typed-builtins-jit` (each lean form and what
must take the call), `arr-elems-runs`, `prop-absent-cache`), the stats builds with
`TSUN_GC_STRESS=1` on them, `cargo test` (with `own_bytes_stay_where_they_are`), the C API, test262
the same 33,104 passes, test for test and message for message (the typed arrays' and buffers'
1,592 that run among them, `DataView`'s included; `new T(typedArray)` not iterating its source
changed no outcome).

**Direct calls of typed natives** (designed, not built; what it rests on is built: `tsundere-vm`'s
typed functions, 2026-12-04). A host function declared with Rust types (`ctx.function("setPosition",
|id: u32, x: f32, y: f32, z: f32| ...)`) carries its signature as data, `HostFn::signature`
(`host::Signature`): each parameter's kind (`TypeKind`: the numbers by width, `Bool`, `Str`, `View`
with its element type, `Value`, `Struct`, the context, `this`, the rest; flags `OPTIONAL`, `MUTABLE`,
`THIS`), the result's, how many arguments it requires, its flags (`LEAF`, `FALLIBLE`,
`MISSING_EMPTY`), and, when every parameter and the result is a number or a boolean, `raw`: a
monomorphised `extern "C" fn(data, status: *mut u32, a1, ..., an) -> r` that takes the raw scalars
(`f32` a single in a float register, `u32` an integer register, `bool` a byte) and returns the raw
result, the closure inlined into it; `data` is the `HostFn`'s. The signature lives in the
function's own state, so it lives as long as the function object. The conversion rules each kind
stands for are written once, in `tsundere-vm`'s typed functions (the crate's table): they are what
compiled code does inline.

- *Which calls qualify.* A call whose callee is a host function with a `raw` entry and whose
  arguments at the site are at least `required` (fewer: the generic call, which throws or answers
  the empty value). Strings, values, structs, callbacks and the context are not raw: converting
  them can run JS or needs the engine, so those functions take the generic call (they gain from
  the typed form all the same, below). Views are the next kind to make raw: a pointer and a length
  per view, two words, with the checks the typed call makes (the element type, the alignment, and
  no buffer written by one view and lent to another in the same call, which compiled code tests by
  the arrays' extents at the call, or the entry by registering the views as it does now).
- *The guard*, as the `Math` intrinsics' (`plan::intrinsics`): a call whose callee was read from a
  module slot or a property that holds such a function when the caller is compiled is only a hint.
  At run time: the callee is an object of kind `NATIVE`, its `Native::f` is the host trampoline (a
  constant), its `Native::host->signature` is the descriptor seen when compiling (the address of the
  function's own signature: two loads and a compare), so the raw entry and the representations are
  known constants. Each argument converts by its kind: from a register whose representation is an
  int or a double with no test (`f32`: `fdemote`; `i32` and the narrower: the int's own bits, a
  double's `to_int32` with NaN, the infinities and out-of-range values out of line), from boxed bits
  after an is-a-number test, and anything else (a string, an object, whose conversion may run JS)
  jumps to the generic call before anything was done. `bool` takes ToBoolean of a number inline.
- *What the callee may do.* A **leaf** (`FunctionOptions::leaf`, `Signature::LEAF`) promised not to
  enter the engine: no value made, nothing called, no context made or dropped. The raw entry holds
  it to that (it bars every entry for the call, as a build's driver is barred: an entry panics), so
  compiled code calls it with nothing synced: its registers stay in machine registers, nothing it
  knows (a shape, a slot) is invalidated, and the call is as cheap as a call of a Rust function plus
  the status test. A **non-leaf** function may make values, call JS (which may run anything, a
  collection included) or throw: compiled code makes the VM enterable first, as `vmj::call` does
  (the frame's heap values are stored already, by the representations' rule; the native stack top
  above the frame, the instruction's index for a stack trace), and treats the call as one that may
  run anything; the window, the trampoline and the boxing of arguments and result are what it saves.
- *Throws and panics.* `status` is a word in the caller's frame, left alone on success: 1 when the
  function threw (its `Result::Err`, or the empty-check of nothing: a raw call has its arguments),
  the exception pending in the VM; 2 when it panicked (an Error pending, the panic kept for the
  host's outermost call, as the typed call does). Either leaves compiled code with `JIT_THROW` at
  the call instruction, as a failing `vmj::call` does; the result word is then meaningless. A leaf
  whose result is no `Result` can only set 2.
- *Results in registers.* `f64` is a double register (the `Float` representation), `f32` one
  promoted, `i32` and the narrower an int (`Int`), `u32` an int when it fits and a double
  otherwise, `i64` / `u64` a double, `bool` the boxed boolean or the truthiness a branch tests,
  `()` undefined. A vector result (the bridges' `@out N`, a typed function's `[f32; N]`) is
  returned through a pointer to N slots in the caller's frame (a hidden first argument: one form on
  every ABI, where two floats in `xmm0:xmm1` would be one ABI's); compiled code then makes the
  `Float32Array` inline as it makes `new T(n)` (the cell off its free list, the floats stored from
  the slots), or, where the plan proves the array never escapes (`const p = getPosition(id)` read
  by index and dropped: the SDK's `worldPosition`), reads the slots and makes no array (an escape
  analysis the plan does not have yet). A `Struct` result the same way into `NewStruct`'s inline
  instance. The `@into` form (`|id: u32, out: &mut [f32]|`) needs no result at all once views are
  raw: the program's array's data pointer is the argument.

What the typed form gives before any of it (`crates/capi/examples/native_calls.rs`: a typed loop
calls the function, read into a local, 2,000,000 times; ns a call on Windows x64, the best of 7
interleaved rounds, the loop included; instructions a call in user space on Linux x64, `perf stat`
of 1,000,000 calls less 0, the best of 3, the loop included):

| a call of | interpreted: ns, instructions | compiled loop: ns, instructions |
|---|---|---|
| nothing (the loop alone) | 2.7, 66 | 0.2, 8 |
| an empty JS function of 4 arguments | 9.0, 291 | 8.6, 246 |
| a setter of 4 numbers, untyped with the bridges' hand decoding | 16.3, 472 (474 before this step) | 13.2, 380 (382) |
| the same, typed (`\|id: u32, x: f32, y: f32, z: f32\|`) | 11.4, 343 | 8.0, 251 |
| the same, typed, a leaf | 11.9, 348 | 8.5, 256 |
| the same through the C API (`tsun_number_of`, `tsun_to_number`) | 11.2, 329 | 8.0, 237 |
| a sum of a `Float32Array(4)` (`&[f32]`) | 16.1, 474 | 15.0, 427 |
| a 3-vector as a `Float32Array`, untyped (`ctx.typed_array`) | 25.4, 661 (1,710 before) | 23.0, 609 (1,658) |
| the same, typed (`[f32; 3]`) | 22.8, 618 | 21.2, 566 |
| a 3-vector as an array (`(f32, f32, f32)`) | 36.0, 677 | 37.1, 625 |
| a 3-vector as an object of its fields (a `Struct`, no class named) | 23.5, 688 | 22.0, 636 |
| a 3-vector as an instance of its struct class | 25.6, 768 | 23.9, 716 |
| a 3-vector written into the program's `Float32Array` (`&mut [f32]`, `@into`) | 17.1, 520 | 16.0, 462 |

The host's call of a kept function of one number (Rust loop, no JS loop): `Callback<(f64,), f64>`
19.8 ns, 597 instructions; `Persistent::with` and `Value::call` 20.3, 599. What changed besides the
typed path: a host's small typed array is one cell (`host::typed_array_copy`, used by
`Context::typed_array`, a build's bytes and the C API's `tsun_typed_array`: 1,710 to 661
instructions for the untyped vector), a struct result's object shape is found once per context
(`Context::struct_literal`), and the last view given back is popped, not searched. What is left of a
typed call over an empty JS function's is about 50 instructions (the trampoline, the function's
`Rc`, the conversions); the rest is the call protocol both pay, which only a direct call removes. An
interpreter-side shortcut (a call of a raw entry from `call_native`) would take the trampoline and
the boxing, 20 to 40 instructions of 280, and needs a dispatch per signature the core cannot
generate: not built.

### 14. Strings

- **A string is a refcounted heap cell tagged `0xFFF9`**, never an object for `is_object`: the
  common header (kind `KIND_STRING`, a flag bit for "wide"), the length in UTF-16 code units, the
  atom once the string has been used as a key, then the units inline: a byte each (Latin-1) unless
  one is above 255, else UTF-16 (lone surrogates kept). Immutable as far as the program can see
  (an append in place writes only a string nothing else holds). Small strings come from the size
  classes, longer ones from a block of their own.
- **The empty string and the 256 one-unit Latin-1 strings are cells in the binary**, never
  allocated or freed (their count starts at 2^31, which no program comes back down from), and every
  constructor gives them for that content: `s[i]`, `charAt`, `split("")`, `for..of` over a
  string and a one-character constant allocate nothing.
- **Equality asks the cells first**: the same cell, different lengths, two atoms (an atom names
  one content); then short units compare inline, without a `memcmp` call. `<` on two strings
  skips ToPrimitive.
- **One module**, `crates/core/src/string/`: the only code that knows the layout (creation,
  comparison, concatenation, the atom of a string), and in `string::convert` the only definition of
  ToString, ToNumber with StringToNumber, ToPropertyKey, the canonical array index of a key and
  `typeof`. The interpreter's slow paths, `print`, the property paths and the compiler's
  constants call it.
- **The numeric fast paths are unchanged.** An operand that is not a number takes the out-of-line
  slow path that used to be a fatal error (`interp/coerce.rs`): ToNumber for `- * / %`, the
  comparisons, unary `-` and `+`, the bitwise operators, `++` / `--` (`Incr`: ToNumeric and a
  step of one, where `+` would concatenate; "15. BigInt"); for `+` with a string or an object on either side,
  concatenation. An object converts through ToPrimitive (`string/primitive.rs`), which calls the
  program's `valueOf` / `toString` (see "Classes and objects"); where the realm has no such
  method yet, an object's fixed text (`[object Object]`, an array's join, an error's `name:
  message`) is what JS's default `toString` gives. `<` on two strings compares code units, `===`
  compares contents; `==` is not supported. The typed gates `f64(x)` / `i32(x)` convert as `+x`
  and `x | 0` do (11).
- **Concatenation**: no ropes. `a + b` makes a new flat string (or gives the other side when one
  is empty). `s += x` and `s = s + x` (an `Add` whose result replaces its left operand's
  register) append in place when that register holds the only count of the string and its block
  has room, and reset the string's atom; otherwise the copy goes into a block of a power of two of
  bytes (`hdr.b` records it), so a loop of appends copies O(log n) times. A string held anywhere
  else (another register, a constant, a property, the atom table, a static string) has a count
  above 1 and is copied; so is one in a module slot or a captured variable's cell, whose `+=`
  loads it into a register first: such a loop stays quadratic. A template literal is one `StrCat`
  of its parts (never in place); a substitution is converted on the spot (`ToStr`) unless every
  later one is a literal, which is JS's order (a conversion runs the program's `toString`, which a
  later substitution can see).
- **Literals are constants of their function**, one cell per distinct content, owned by the
  `Proto` and released with it (dropping the VM drops its modules).
- **Keys.** `o[s]` on a plain object interns the string once; a number key is the atom of its
  decimal string. On an array or a string a canonical index string (`"0"`, `"12"`) is the element,
  `"length"` the length; `o["0"]` in the source compiles to element access. A string's own
  properties are its units and `length`; any other name is looked up on `String.prototype` (12).
  These keyed paths are generic and uncached.
- **`typeof`** answers with strings the atom table keeps (`rt::atom_string`), released at the end
  of a run so that the count balance sees nothing live.
- Known differences from JS, each a skip-marked case: ToString of a function is a fixed text, not
  the source (`str-function-tostring`); four string methods only (`str-methods`).

### 15. BigInt

Added for a published app whose bundle the engine refused: interest masks of up to 64 bits built
with `e | 1n << BigInt(t)`, tested with `(M & n) === n`, toggled with `M ^= i` and `M & ~n`, read
from and written to a hex text (`tests/cases/bigint-app-masks.js`).

- **A BigInt is a refcounted, immutable heap cell tagged `0xFFFB`** (the heap tag that was
  reserved), never an object and never a number: the common header (kind `KIND_BIGINT`, `a` the
  sign, `b | c << 8` the count of limbs), then the magnitude in 64-bit limbs, least significant
  first, with no zero limb at the top; zero has no limb and no sign (`crates/core/src/bigint.rs`).
  A cell of up to 63 limbs comes from the size classes, a larger one is a block of its own that,
  like a long string's, no list names: a BigInt holds no reference, so the collector never looks
  at one (`gc.rs`), and the heap walk passes over it.
- **Two forms, one cell.** A value of at most one limb (|x| < 2^64 in either sign: every mask of
  up to 64 bits, an id, a timestamp) is a 16-byte cell, the smallest size class, and an operation
  whose operands are both of that form computes in 128-bit integers, where none of them
  overflows: a sum, a difference, the product of two magnitudes, `/` and `%` (truncated, the
  remainder with the dividend's sign, as JS's), the bitwise operators (an `i128` is a two's
  complement form), a shift by less than 64 one way and by any count the other, `**` while the
  power fits 128 bits; a quotient and a remainder of magnitudes below 2^128 too (`x * k % m`).
  Anything else works on magnitudes of any length (`bigint/mag.rs`, 450 lines
  with its tests): schoolbook addition, subtraction and multiplication, Knuth's algorithm D
  for division (128-bit intermediates), square-and-multiply, the bitwise operators limb by limb on
  the two's complement forms one limb longer than the longer operand, shifts by limbs and bits (a
  right shift of a negative value rounds toward -infinity: one further from zero when a set bit is
  shifted out). A result is made without zero limbs at the top, so it is in the small form again
  as soon as it fits one.
- **The limit is 2^20 bits** (315,653 decimal digits, 128 KB a value): a result past it is a
  RangeError ("Maximum BigInt size exceeded", V8's message for its own limit of 2^30 bits), raised
  before the work when the size is known first (a shift, a power, a product). A literal past it is
  a compile error, a text past it no BigInt (`BigInt(s)`'s SyntaxError). The schoolbook algorithms
  are quadratic: correctness over speed for the large form, which no app of the platform needs.
- **Text and numbers.** ToString is the decimal digits (a small value's written on the stack: radix
  10 by a constant divisor, a power of two by shifts); a large value's `toString(radix)` divides by the largest power of the radix a limb holds, again and
  again, and StringToBigInt multiplies and adds by the same power. To a number: the top 64 bits
  with a sticky bit below the rounding position, converted by the hardware's ties-to-even and
  scaled (exact; an infinity past the largest double). From a number: its mantissa shifted, for an
  integral one (anything else is NumberToBigInt's RangeError).
- **Where the engine meets one** is where it met any value that is no number: no fast path
  changed. The arithmetic and bitwise opcodes' slow paths take ToNumeric (`interp/coerce.rs`,
  `string::convert::to_numeric`): two BigInts compute a BigInt, a BigInt and a number are V8's
  TypeError ("Cannot mix BigInt and other types, use explicit conversions"); ToNumber of one
  (unary `+`, `Math.f`, a typed array's store) is a TypeError, and so is `>>>`. `<` and `==`
  compare a BigInt with a number by mathematical value and with a string through StringToBigInt;
  `===`, SameValue and SameValueZero compare BigInts by value; `0n` is falsy; `typeof` is
  `"bigint"`, a tag test like the others (`JTypeOf`). A bitwise operator converts a double operand
  out of line as it did, and sends anything else to one call for both operands (it was one per
  operand). `++` and `--` are an opcode
  of their own, `Incr A B C` (ToNumeric, then `- C`, C encoded as `SubI`'s; a BigInt steps by the
  BigInt of -C): they were `SubI` (`x - (-1)`, so that a string converts), which a BigInt meets
  with the mixing TypeError; a postfix update's old value is `ToNumeric`, where it was `ToNum`
  (unary `+`). On numbers both are what `SubI` and `ToNum` were, instruction for instruction.
- **Keys and collections.** A BigInt key is its decimal text, an array's element when that is an
  index (`a[1n]`); `{ 1n: x }` names "1". `Map` and `Set` key a BigInt by its value (a hash of its
  limbs), `includes` and `indexOf` compare values.
- **The builtins** (`builtins/bigint.rs`): `BigInt(x)` (a TypeError with `new`), `asIntN` /
  `asUintN` (the low bits of the two's complement form, a result past the limit a RangeError),
  `BigInt.prototype` (`toString(radix)`, `toLocaleString` with no locale data, `valueOf`,
  `@@toStringTag`), wrappers (`Object(1n)`), `Number(x)`, `JSON.stringify` (`toJSON` first, then
  the TypeError), `console.log` as node prints one (`5n`). The VM's side is `Cx::to_bigint`,
  `number_to_bigint`, `bigint_to_string`, `bigint_as_n`, `to_numeric` (and for the 64-bit
  views `bigint_of_word`, `bigint_word`, below); no other API does arithmetic on BigInts. Absent:
  `Atomics` (out of the scope, as shared memory is).
- **Typed code.** No typed instruction reads a BigInt; where one meets a place declared to hold
  numbers, the conversion throws the TypeError the untyped text throws: a gate (`f64(x)` is `+x`:
  ToNumber's; `i32(x)` is `x | 0`: the mixing one), a converting read (`GetNumF` is `+a[i]`,
  `GetNumW` `a[i] | 0`), a struct's number field and a dense array's element (as a
  `Float64Array`'s element converts: ToNumber's), in the interpreter and from compiled code alike
  (`tests/cases/bigint-typed.ts`). The accepted deviation stays the one of "Inference": a method's
  typed parameter is a gate at its entry, so it throws ToNumber's TypeError where the text throws
  the mixing one at the first arithmetic; making an array dense, which runs no code, turns a BigInt
  element into NaN (0 for `i32`), as a symbol (`bigint-typed-strict.ts`). Two rules changed: `~x`
  of a dynamic `x` is no longer an `i32` in a converting tree (`~1n` is a BigInt), and the verifier
  gives a bitwise operator's result the kind `I32` only when an operand is known to be a number
  (with a number on one side the other side's BigInt is the mixing TypeError, so a value that
  comes out is an int32). A bitwise operator with one dynamic operand in a converting tree is still
  an `i32` for that reason.
- **The JIT** generates no BigInt code: a BigInt is a heap value, which compiled code keeps in the
  frame with its count, and every operation on one is its handler's. What changed: a sum, a
  difference, a product, a quotient and a negation of operands it does not know to be numbers are
  the frame's (`Loaded`: they may be BigInts, as a sum may be a string), `typeof` tests the new tag
  inline, a strict equality with a BigInt constant compares values (`strict_eq`), `Incr` compiles
  as `SubI`. The inline paths that end in a VM function (truthiness, loose equality, `typeof` as a
  string) and the ones that leave for the handler on anything but a number (the gates, the typed
  stores, the `Math` intrinsics) needed nothing.
- **The bytecode file**: a BigInt constant is kind 3 with the payload 4 + the index of its decimal
  text (`-` first for a negative one), so the texts table dedupes it; the reader takes only digits
  there and makes one cell per text, as for strings. The layout's `VERSION` stays 8 (unreleased);
  the opcode table's fingerprint changes with `Incr` and `ToNumeric`, so an older file is refused.
- **Embedding**: `Type::BigInt`, `Value::is_bigint`, `Value::as_bigint_f64`, a walk's
  `Visit::BigInt` with the decimal text; the C API's `TSUN_T_BIGINT`, read through
  `tsun_to_utf8`. No arithmetic API.
- **What it cost the rest** (instructions, Linux x64, `perf stat` in user space, the programs of
  `bench/run.ts` as it runs them, the engine before and after): fib, classes, nbody, mandelbrot,
  array, regexp, strings and table within 0.1 %, the typed and the JIT columns within 0.02 % (a
  constant 25,000 instructions at start: the realm's `BigInt`); intloop 0.43 % fewer, concat 0.30 %,
  collections 0.36 %, parser 0.87 % (its collector's walk did 15 M fewer). Getting there took care
  where a BigInt is met on a path numbers and strings share: the first build had parser and table
  0.6 % up and concat 4 %. `Incr` must keep `SubI`'s exact shape (its slow path the same call with
  the same arguments, or the handler boxes the int32 in two more instructions); a bitwise operator
  on a double converts it out of line as before, without a second call; `strict_eq_slow`,
  `compare_slow`, `to_string`, `array_index` and `same_value_zero_hash` keep the frames and the
  inlining they had, the BigInt's work in a branch of its own or out of line (each had cost its
  callers 2 to 10 instructions a call); `Number(x)` converts a string as before. Measured with
  callgrind per function (exact instruction counts), not by sampling.
- **Size**: `tsun-dev` 3,973,632 to 4,025,344 bytes (+52 KB, 1.3 %), the C API's DLL 3,835,392
  to 3,895,808 (+60 KB, 1.6 %; Windows x64); Linux x64 `tsun-dev` 5,132,704 to 5,186,568 (+54 KB).
  About 2,000 lines of Rust with their doc comments (the magnitudes and the cell 1,000 of them).
- **Speed** (Windows x64, ns an operation, the best of five loops of a million in an untyped
  function, the loop's own cost included: an empty one is 4.7 ns here, 11.7 in QuickJS, the one
  of `bench/engines`; the operands 40-bit values unless the row says otherwise):

  | | tsun | QuickJS | node --jitless | node |
  |---|---|---|---|---|
  | `1n << BigInt(k)` | 20.3 | 27.9 | 28.4 | 8.1 |
  | `m \|= 1n << BigInt(k)` | 28.0 | 42.9 | 38.0 | 13.4 |
  | `a \| b` | 10.3 | 12.4 | 8.6 | 0.2 |
  | `a & ~b` | 15.0 | 19.9 | 20.9 | 14.9 |
  | `a + b` | 10.6 | 12.5 | 8.4 | 1.9 |
  | `a * b` | 10.1 | 15.4 | 21.8 | 0.2 |
  | `a < b` (a test) | 6.7 | 25.3 | 8.4 | 1.5 |
  | `x++` | 10.5 | 20.3 | 17.4 | 12.6 |
  | `a.toString()` | 24.5 | 51.9 | 30.2 | 20.9 |
  | `a.toString(16)` | 23.8 | 47.9 | 37.3 | 27.2 |
  | `BigInt("123456789012")` | 71.2 | 134.3 | 43.2 | 35.5 |
  | `(x * k + 11n) % m`, 64-bit | 51.6 | 70.1 | 53.5 | 42.8 |
  | 1,134 digits times 1,134 | 2,290 | 2,115 | 1,582 | 1,552 |
  | 2,267 digits by 1,134 | 4,066 | 3,580 | 4,802 | 4,569 |
  | `toString()` of 10,141 digits | 869,540 | 957,415 | 239,675 | 236,685 |
  | `BigInt(text)` of 10,141 digits | 105,790 | 112,340 | 79,245 | 79,015 |
  | `7n ** 12000n` | 73,860 | 62,415 | 38,950 | 38,940 |

  The small form is where an app is, and it is faster than QuickJS's: every operation is a cell of
  16 bytes from a free list, no buffer. The large form is the schoolbook's: decimal text of a
  large value is quadratic, a division of 128 bits by 64 per limb (`__udivti3`), 3.7x node's.

**Its typed arrays** (`BigInt64Array`, `BigUint64Array`, DataView's `getBigInt64`,
`getBigUint64`, `setBigInt64`, `setBigUint64`; deferred when BigInt came, built after):

- **Two element types after the nine** (`Elem::BigInt64`, `Elem::BigUint64`: `hdr.a` 9 and 10;
  `Elem::is_bigint` is the content type), 8 bytes an element, kept where any type keeps them: in
  the array's own cell with the buffer made when asked for, or in a buffer, which a view of
  another type may share (the bytes agree: `tests/cases/bigint-typed-arrays.js`). A read makes a
  BigInt in its small form (`bigint::of_word`: the 16-byte cell, or the header alone for 0n,
  written at once, out of line); a store converts with ToBigInt (`convert::to_bigint`, now the
  VM's, `Cx::to_bigint` its door) and keeps the low 64 bits (`bigint::low_word`: the low limb,
  negated for a negative value, of a value of any size), so the two types wrap alike at 2^63 and
  2^64 and differ only in how a read sees the word.
- **No number's path takes them.** `load_f64` and `load_i32` give `None` for them and
  `store_f64` / `store_i32` write nothing (`false`): the guarded reads and writes of typed regions
  miss (the code as written meets the BigInt), `SetNumF` / `SetNumW` and `SetElem`'s typed fast
  path go on to the generic write (ToBigInt's TypeError of a number), the gates `GetNumF` /
  `GetNumsF` take the generic read and ToNumber's TypeError. Each of these functions already
  matched on the element type: two more arms in a jump table, no instruction more for the
  numbers' types. Compiled code names the types it inlines and sends any other to the handler,
  so it needed nothing: its inline `new T(n)` makes these two as the others (zero bytes are 0n),
  its lean `from` / `set` / `Array.from` go through the same core functions, and a typed array
  known at a function's entry of one of these types is read and written through the handler.
- **The content type.** `typedarray::storable(elem, src)` replaces `all_numbers` as the
  condition of the one-pass fills (`from`, `new T(x)`, `set`, the lean forms): numbers into the
  numbers' types, BigInts (an array of them, or a typed array of either BigInts' type) into the
  BigInts'. Between the two BigInts' types an element's bits stay what they are, so those fills
  move the bytes as one block (`ptr::copy`, which reads an overlapping view first, as `set`
  must). A typed array of the other content type is V8's TypeError ("Cannot mix BigInt and
  other types, use explicit conversions") in `new T(typedArray)`, `set(typedArray)` and for the
  species' array of `slice`, `subarray`, `map` and `filter` (TypedArraySpeciesCreate's check,
  test262's; V8 makes it in `slice` only, so the net's cases keep to that one). The BigInts'
  side of a fill is out of line (`from_bigints`, `set_slow`): the first build tested the element
  type where the numbers' path had its registers full, 6 to 9 instructions a call.
- **The builtins**: `fill` and `with` convert with ToBigInt; `sort`'s default order is the
  values' (each element's word, `Cx::bigint_word`, an `i64`'s with its sign bit flipped); DataView
  has its four accessors (`Cx::bigint_of_word`, `Cx::bigint_word`; the index, then ToBigInt of the
  value, then the bounds, as SetViewValue orders them). The methods borrowed from
  `Array.prototype` needed nothing (`includes` and `indexOf` compare BigInts by value, `join`
  takes their text). Two fixes for every type on the way, each with test262's tests: `set` of an
  array-like reads an element and writes it before it reads the next (it read them all first),
  and a `[Symbol.iterator]` that is neither nullish nor callable is GetMethod's TypeError in
  `new T(x)` and `from` (it took the array-like path).
- **Typed code**: the compiler knows no hint by these names (a place declared `BigInt64Array` is
  dynamic). One given where a typed array of numbers was predicted computes what the text does
  (`bigint-typed-regions.ts`, interpreted and compiled, every guarded form), except where
  "Inference" makes the place a number: an inferred `f64` sum `s += a[i]`, an `f64` local or
  result read from the element, consecutive reads of a place declared `f64[]` (`GetNumsF`) are
  the gate `+a[i]`, ToNumber's TypeError where the text throws the mixing one or computes with
  the BigInt (`bigint-views-strict.ts`, the engine's own output). The element's bits are never
  read as a number.
- **Embedding**: `TypedArrayKind::BigInt64` / `BigUint64` (the C API's `TSUN_I64` = 9,
  `TSUN_U64` = 10): made from the host's bytes or over its memory, `with_bytes` / `raw_bytes`;
  `Value::elements` gives their BigInts and `read_numbers` ToNumber's TypeError
  (`crates/vm/tests/bigint_views.rs`; the C test makes one).
- **test262**: the 793 tests the `BIGINT_VIEWS` rule kept outside by their text are in (11 of
  them stay out as sloppy mode). Of the 782 that run, 670 pass. The 112 others fail for causes
  the numbers' types share (their twins fail alike): 95 detach a buffer
  (`$262.detachArrayBuffer`: the engine has no detached buffers), 10 make a typed array of a
  subclass's constructor with `from` or `of` (unsupported), 4 put an ordinary object with a
  setter or a `has` in the chain ("internals/Set", "internals/HasProperty"), 1 asks for an array
  past the memory limit, and `BigInt64Array/prop-desc.js`, `BigUint64Array/prop-desc.js` read the
  global object as `this`, as every global's `prop-desc.js` does. Of the 35,449 tests of the scope before, none passes
  less and 3 more pass (the two fixes above). Total: 34,141 of 36,231 (94.2 %).
- **What it cost the rest** (instructions, Linux x64, `perf stat` in user space; the engine
  before and after): the programs of `bench/run.ts`, plain, typed and with the JIT, within
  0.03 % (a constant 50,000 at start: the realm's two classes and DataView's four methods), some
  0.07 to 0.24 % fewer. The typed step's benchmark (its apps' bundled text, interpreted and with
  every function compiled; their bytecode files are of the opcode table before BigInt): the
  fills of 16 (`from`, `new T(array)`, `set`, `toFloat32Array`) 4 to 6 instructions a call more
  (0.2 to 0.7 %), the reads of a typed array's run (`Array.from`, a spread, `GetElems`) 60 fewer
  (3 to 5 %), the rest within 0.1 %.
- **Size**: `tsun-dev` 4,028,928 to 4,033,024 bytes (+4 KB, 0.10 %), the C API's DLL 3,899,392 to
  3,902,464 (+3 KB; Windows x64); Linux x64 `tsun-dev` 5,190,968 to 5,196,472 (+5.4 KB). About
  330 lines of Rust with their doc comments.
- **Speed** (Windows x64, ns an operation, the best of five loops of a million in an untyped
  function, the loop's own cost included; the minimum of three runs interleaved with the other
  engines; "compiled" is `TSUN_DERE_ALL=1`, every function compiled):

  | | tsun | compiled | QuickJS | node --jitless | node |
  |---|---|---|---|---|---|
  | the loop alone | 4.9 | 3.3 | 12.1 | 6.3 | 0.2 |
  | `f64[i]`, a `Float64Array`'s (for scale) | 8.1 | 5.9 | 16.2 | 12.3 | 0.4 |
  | `b64[i]` | 9.7 | 11.5 | 14.7 | 10.2 | 2.0 |
  | `b64[i] = x` | 10.0 | 11.6 | 22.0 | 9.7 | 0.3 |
  | `u64[i] = -x` (wraps) | 9.9 | 12.5 | 22.1 | 10.0 | 0.3 |
  | `b64[i] = b64[j] + 1n` | 30.3 | 34.5 | 30.7 | 20.2 | 0.6 |
  | `new BigInt64Array(16)` | 22.5 | 9.6 | 133.2 | 201.2 | 173.3 |
  | `BigInt64Array.from(bigint[16])` | 42.9 | 37.4 | 1,265 | 546.1 | 513.0 |
  | `BigUint64Array.from(BigInt64Array of 16)` | 33.1 | 27.0 | 1,160 | 226.7 | 205.6 |
  | `t.set(bigint[16])` | 26.2 | 19.7 | 206.2 | 297.3 | 277.8 |
  | `dv.getBigInt64(k)` | 25.1 | 24.6 | 30.5 | 14.8 | 1.0 |
  | `dv.setBigInt64(k, x)` | 21.6 | 21.7 | 31.2 | 14.6 | 0.4 |
  | `dv.getFloat64(k)` (for scale) | 25.0 | 23.9 | 30.5 | 15.2 | 0.4 |
  | `sort()` of 64 | 1,412 | 1,252 | 207.1 | 49.4 | 36.0 |

  An element is a BigInt cell made or read where it is; compiled code reaches it through the
  handler, a step slower than the interpreter's own. `sort` reads each element as a BigInt and
  writes it back through ToBigInt, as it reads and writes a `Float64Array`'s numbers (1,266 ns
  for 64 shuffled doubles): a sort of the words where they are is not built, for either.

## Benchmarks

| Program | Stresses | Decides |
|---|---|---|
| `fib(35)` recursive | calls, frames, int32, dispatch | dispatcher, call convention |
| Mandelbrot | doubles, no heap | value layout |
| N-body on `{x, y, z}` objects | allocation, property access, release | shapes, caches, refcount cost |
| Number array: push, index, sum through a callback | dense arrays, closures | array fast path, upvalues |

Baselines, same `.js` files, time measured inside the script: QuickJS (the bar),
JavaScriptCore `--useJIT=false` and Node `--jitless` (the ceiling for an interpreter).
Machines: desktop x64, then an arm64 Android phone (a CLI binary in `/data/local/tmp`).

## Results (x64, Windows, 2026-12-01)

Milliseconds, minimum of 5 runs, time measured inside the script. `qjs` is Bellard's QuickJS
2026-06-04 as the LeCodes desktop host links it (clang-cl 12, `/O2`), evaluating the file as a
module. All engines print the same checksum.

| | tsun | tsun, loop dispatch | tsun, no caches | qjs | V8 `--jitless` | JSC `useJIT=0` |
|---|---|---|---|---|---|---|
| fib | 268 | 257 | 265 | 538 | 379 | 363 |
| mandelbrot | 153 | 154 | 153 | 359 | 251 | 160 |
| nbody | 188 | 187 | 256 | 679 | 352 | 256 |
| array | 92 | 93 | 103 | 232 | 144 | 106 |
| intloop | 117 | | | 244 | | |
| **vs qjs** | **2.0–3.6x** | | 2.0–2.7x | 1x | 1.4–1.9x | 1.5–2.7x |

- Reference counts balance: with `--stats` every benchmark ends with nothing live (N-body
  allocates and frees 5.5 million objects).
- `fib` and `nbody` move by 4–8% between builds from where the opcode functions land in memory
  alone: with every function aligned to 64 bytes all programs stay within 1.5%. (`fib` went
  from 239 to 268 ms and back to 250 across unrelated changes for this reason.) Fixing the
  alignment of the handlers makes the numbers comparable across commits: `.cargo/config.toml`
  aligns every function to 64 bytes since the merge that showed 8% on `classes` from placement
  alone.

### On app-style code (x64, after the language slices)

The five programs above are loops over numbers and small literals: the favourable case. Three
more were written once classes, strings and the builtins existed (`bench/classes.js`,
`strings.js`, `parser.js`); milliseconds, minimum of 5:

| | tsun | qjs | V8 `--jitless` | JSC `useJIT=0` | JSC / V8 with JIT |
|---|---|---|---|---|---|
| classes | 193 | 524 | 232 | 324 | 14 / 15 |
| parser | 91 | 310 | 93 | 123 | 30 / 27 |
| strings | 40 | 93 | 53 | 58 | 39 / 35 |

`classes` took 329 ms before its paths were tuned, 1.6x QuickJS and behind both other
interpreters. What the profile showed, and what each change gave:

- 329 -> 310: the compiler copied `this` into a temporary before every `this.x`, and the result
  of `new` out of its window; now `this` is read where it is and `NewEnd` leaves the object in
  the register the expression wants.
- 310 -> 235: a method two levels up the chain was never cached (only the direct prototype was),
  and no add was cached for a class with any accessor on its chain, which sent every
  `this.x = x` of such a constructor through the generic path (the prototype epoch, above).
- 235 -> 207: getters ran as nested runs of the interpreter, each allocating its window.
- 207 -> 194: the sites in base-class methods saw two shapes and rewrote themselves on every
  call (the shared cache); `new` looked the constructor's `prototype` up by name each time.

What is left in that profile: the return (17%: releasing a frame is a loop over its registers,
windows and temporaries included, and its length differs per function, which the branch
predictor pays for), the reference counts of the short-lived vectors, and `new` (about 8%).

After the strings slice (the atom table's hash, static one-unit strings, equality by the cells,
append in place, builtins that give their receiver back: "14. Strings"), with `bench/concat.js`
(`+=` of short pieces into long strings) added; same conditions, the five numeric programs within
1%:

| | tsun before | tsun | qjs | V8 `--jitless` | JSC `useJIT=0` |
|---|---|---|---|---|---|
| parser | 121 | 91 | 306 | 93 | 126 |
| strings | 80 | 40 | 93 | 54 | 58 |
| concat | 64 | 11 | 33 | 11 | 17 |

`bench/table.js` (objects as tables: one with 40,000 keys filled, read, updated, partly deleted
and enumerated; 25,000 small ones under differing keys; a JSON round trip of a wide object) could
not be run before dictionary shapes: its memory grew with the square of the key count. With
them: tsun 96, qjs 130, V8 `--jitless` 164, JSC `useJIT=0` 156. The small tables are the slow
part (20 ms against QuickJS's 13 per round): a fresh key string is interned and a shape made
for each.

## Results (arm64, Android 14, Dimensity 1200, 2026-12-01)

A Xiaomi 11T, pinned to the prime core, minimum of 5 runs (`bench/phone/`). `qjs` is the same
QuickJS source built with the NDK's clang at `-O3`. All engines print the same checksum.

| | tsun | tsun, loop dispatch | qjs | tsun vs qjs |
|---|---|---|---|---|
| fib | 569 | 1044 | 950 | 1.7x |
| mandelbrot | 254 | 295 | 887 | 3.5x |
| nbody | 413 | 605 | 1507 | 3.7x |
| array | 204 | 339 | 514 | 2.5x |
| intloop | 226 | 307 | 641 | 2.8x |

With declared types: Mandelbrot 175 ms interpreted and 42 ms compiled (4.2x, against 6.5x on
x64; not looked into), intloop 211 and 130. The JIT runs on Android as it is: executable memory
from Cranelift's allocator, no change to the code.

## Roadmap

The measurements that decide the direction are done: the interpreter beats QuickJS 2–3.6x, typed
code doubles that on numeric loops, compiled typed code matches the JITs of V8 and JavaScriptCore
there. What follows builds the engine; the order is chosen so that no step has to be redone by a
later one.

Done: the foundation (the test net, the compiler in modules), the JIT's real entry with its
exit protocol, strings, exceptions, the native function contract with the builtins in a crate of
their own, and a review of all of it by readers who had not written it (four memory-safety bugs
and some thirty smaller findings, none of which the tests had caught; all fixed except the debts
listed below). What is left:

1. **The language, in parallel slices**, each in its own working copy and merged one at a time:
   classes and objects (`new`, `class`, prototypes, accessors, `this` in arrows, ToPrimitive);
   the remaining statements and expressions (`switch`, labels, destructuring, spread, `for..of`,
   `?.`, `??`, `==`); the builtins, object by object. Each comes with its test cases.
2. **Types on the heap.** Typed fields and arrays, nominal classes with field offsets known at
   compile time. In compiled code (built: calls, fields, arrays, the declared parameter types,
   `-x`): `new` of a struct class with its stores inline, inlining of small methods, lazy
   compilation for start-up, a dual-mapped code buffer for Android apps.
3. **Around the engine.** The cycle collector, the C API behind the LeCodes runtime adapter,
   ahead-of-time compilation of typed code, and the build pipeline below.

### What real bundles need (surveyed 2026-12-01)

The 605 example bundles of the LeCodes landing (`lecodes-landing/.examples-build/*/app.js`,
chisel's output, up to 466 KB) were put through the compiler with its refusals turned into
reports. Every one compiles to the end: nothing in the syntax they use is missing. What they
name that the engine did not have, by the number of bundles:

| | bundles |
|---|---|
| `Map`, `Set`, `Proxy`, `WeakRef` | 605 |
| `globalThis` | 595 |
| regular expression literals | 501 |
| `Float32Array` | 458 |
| `WeakMap` | 344 |
| `Uint16Array` | 218 |
| `arguments` | 217 |
| `Date` | 214 |
| `Uint32Array` | 80 |
| the host's: `_creator*` (the bridges), `setLoop`, `setInterval` / `setTimeout` and their `clear*` | up to 605 |

`arguments`, `globalThis` and regular expressions exist since (the bundles' 2177 literals are
8 distinct patterns, all the SDK's: each compiles and runs, `regexp-bundle-patterns`); the rest
is the order of work. `Proxy` is used for
reactive state and style objects (`get` / `set` traps), `WeakRef` with `deref`. What the
bundles call on the builtins that is missing shows only when they run, which needs the host's
globals first: `tests/bundles/run.ts` runs them with a stand-in host here and in node. With the
`Object` statics of attributes and prototypes, the rest of the typed arrays and arrays with
holes, all 605 end as in node (50 before those three).

### The host: a C API under `runtime/native`'s adapter

LeCodes' native runtime reaches its JS engine through one adapter, `jsb::`
(`lecodes-next/runtime/native/src/js`: `args.h` with an arm per engine, `quickjs.cpp`,
`jsc.cpp`, `wasm.cpp`; nothing outside that folder names an engine). A fourth arm is how this
engine gets a real host. The JavaScriptCore arm is the model: an engine behind a C API with
opaque values.

**The C API is `crates/capi`** (`include/tsundere.h`, a static library or a DLL with the builtins
and the compiler inside). A value crosses as its 64-bit word with QuickJS's ownership rules (a
returned value is owned, an argument is borrowed), a throw is the word `TSUN_EXCEPTION` with the
value pending in the VM. `bun tests/capi.ts` compiles a host written in C against the header,
links the library and runs it (`--stats`: also that a freed VM left no cell live).

What it stands on in the VM is `host.rs`:

- **`Vm::enter`** gives a `Cx` outside a native call. When no JS runs, the host's operations work
  at the bottom of the register stack and the native stack budget is measured from that call;
  inside one of the host's functions the `Cx` is that call's.
- **A function with data.** A builtin is a plain `fn`; a host function is a C function with a
  pointer, an integer and a finalizer, kept in a `HostFn` the function object owns
  (`Native::host`). All of them run one `NativeFn`, the trampoline, which finds its own object
  in the callee slot of the call window, three slots below `this`. Every call builds that window
  but one: the iteration protocol calls a native `next` in place, and leaves host functions to
  the general path.
- **An object with the host's pointer** is a host object (`object::HOST`) whose data is the
  pointer, the class the host numbered it with, and the finalizer.
- **Bytes of the host's**: an ArrayBuffer whose bytes are the host's memory, not copied, given
  back to the host's release when the buffer is freed (`external_buffer`; a buffer's data is a
  pointer, a length and who frees them).
- **A VM made only if none exists** (`Vm::try_new`), whether JS is running below the host's call
  (`Vm::is_running`), a host object's data by pointer (`data`), and a file read again without the
  verifier once it has accepted it (`bytecode::read_verified`).
- **The global bindings are made once** (`realm::globals`), so the global object exists before
  the first module (the host installs its bridges on it) and every module sees the same
  functions.
- **A module sees the globals as the host left them.** The compiler resolves a builtin's name
  to a module slot, which is filled when the module is loaded; it is filled from the global
  object as it is then, so a `console` the host put there is the one the bundle calls.
- **Source can be evaluated from inside a host function** (a launcher that starts a project):
  the new module's top level runs above that call, as any call back into JS.

What the adapter asks of an engine, and where this one stands:

| the adapter needs | here |
|---|---|
| a value in one word, `dup` / `free`, type tests, conversions, strings as UTF-8 | `tsundere.h` |
| objects, arrays, get / set by name, index and key, own keys, the global object | `tsundere.h` |
| calls and `new`, the pending exception taken, errors made and thrown | `tsundere.h`; an error's `stack` is the frames its throw unwound (below) |
| native functions with bound data and a "magic" number, read-only accessors | `tsun_function`, `tsun_define_getter` |
| a class with an opaque pointer and a finalizer | `tsun_class`, `tsun_host_object`, `tsun_opaque` |
| typed arrays made from host memory, a borrowed view of one's bytes | `tsun_typed_array` (a copy), `tsun_typed_array_external` / `tsun_array_buffer_external` (over the host's memory, released once), `tsun_typed_array_data` |
| evaluating a bundle's source | `tsun_eval`: the compiler is linked in until chisel emits bytecode |
| running the pending jobs one at a time | `tsun_run_job` |
| a hook for rejections nothing handles | `tsun_set_rejection_hook`: a promise rejected with no handler, and the same promise again when one is added (`Cx::promise_rejection`, called by the promise builtin) |
| several contexts in one runtime (a project swap makes a new context and frees the old one) | contexts: `tsun_context_new`, `tsun_context_free` (below) |
| a collection on demand, a heap census | `tsun_collect` (the cycle collector, below); `tsun_cell_counts` in a `stats` build |

**Contexts** (`context.rs`). A host that swaps projects gives each a context: the realm's objects
made once more (prototypes, global bindings, global object), over one heap, one set of atoms
and one register stack, so a value of one context can be handed to another. Every function of
the C API takes a context, and a host function is given the context it was made in.

- **One context is current.** The realm's state stays a static the interpreter reads with no
  indirection, with three pointers of the runtime beside it. Naming another context exchanges
  them with the VM's copy (some forty words), which only entries do (below): at the host's own
  level the context stays current, inside one of its functions the caller's is put back. A whole
  run of a game switches about two thousand times, all while the launcher starts it.
- **A function reads the globals of its own context, whoever calls it** (2026-12-04, for the
  runtime's late callbacks: its queue calls a callback of a project it swapped out through the
  active project's context, where a bare `setTimeout` reached the new project's bridges). A
  frame's constants carry its module's context in a fourth word in front of them, beside the
  module's slots; `GetGlobal` (a name the compiler found no binding for, and its `typeof`) reads
  that context's global object, the module's slots hold its realm bindings and top-level names,
  its literals' shapes were fixed when it was loaded. Calls pay nothing for it.
- **A function runs in its own context where a run enters it from outside JS**: the host calls
  or constructs it, or one of the host's operations runs it as a getter, a setter or a
  conversion (`Vm::enter` marks the host's operations; the nested run a call or a `new` of
  theirs starts switches, in `Vm::run_at`, out of line: a test in `call_at` or `Js::call`, which
  the property paths inline, cost `get_named` its inlined `read_slot` and 0.3 to 0.5% of the
  instructions of `strings`, `table`, `regexp`); a generator or an async function resumes; a job
  runs, in the context of the code that queued it. The context before is put back after it,
  returned or thrown. The two APIs take the context they are given as where the host is: a JS
  function runs in its own whichever context the host names, a native one as it is.
- **A call from JS keeps the caller's context**, directly or through a builtin (a callback of
  `map`, a reaction a job calls): what the builtins make while the function runs is the
  caller's. The difference from JS that is left, where a function always carries its realm. The
  realm's way, measured as a prototype (a context word compared with the current one on every
  call, a nested run with the switch on a mismatch; instruction counts, x64 Linux, the minimum of
  three interleaved runs): 5 instructions more per interpreted call (`fib` +1.9%, a method call
  in a loop +1.6%, `classes` +1.3%, `array` +0.7%) and 4 per call from compiled code (+0.95% on
  calls from typed loops), with cycles within the noise. Not built: the host this is for calls
  across contexts at its entries only, which the rule above covers at no cost to a call.
- **An error is one in every context.** What makes an object an error (`[[ErrorData]]`: its
  stack recorded when thrown, its `message` for the host, `Value::is_error`) was inheritance from
  the current context's `Error.prototype`; an error a callee made in its own context was none
  back in the caller's. Each context's `Error.prototype` carries a mark now (`hdr.c`), and a
  realm's prototype is known by its own (`hdr.a`). What else the state answers stays the current
  context's (the builtins' iterators and `hasInstance` the fast paths compare with): for a value
  of another context those take the general path.
- **Freeing a context** drops what the VM holds of it by count: the global bindings, the global
  object, the values of its modules' top-level declarations, and with them all that nothing
  else and no cycle holds. Its prototypes, its code and its shapes go at the next collection
  that finds nothing of it left ("The cycle collector"). A freed context is never made current
  again. A function of it is a late callback: the host's call of it is refused, not run (the
  Rust API's `Exception::context_freed`, the C API's pending Error; `Value::context_id` with
  `Context::is_live`, `tsun_function_context` with `tsun_context_live`, tell it beforehand); its
  jobs are dropped; called from JS it runs in the caller's context, its top-level names undefined
  and no global object (a bare name is not defined).

**An error's `stack`** (`trace.rs`). The compiler gives each function a table of positions, one
per statement (and per statement a minifier joined into an expression: below), each an
instruction, a source, a line and a column; a module has a list of sources, the files its
functions came from. Nothing is recorded when an error is made:
when an error object without a `stack` is thrown, the unwinder notes each frame it passes,
across native calls in between, and when the exception is taken (a `catch`, the host) the lines
become the error's own hidden `stack`, frames only, innermost first, as QuickJS and
JavaScriptCore have it. An error that reaches the host has its whole stack; one that is never
thrown has none (JS engines record it where the error is constructed). A frame shows the
function's real name when the compiler was told one, the name a bundler's minifier took from it
(`at Player.update (/src/player.ts:42:7)` for what runs as `t`), and its own otherwise; a
function of a file without debug information is shown by its place, `at t (#12+34)` (the
function's index in the module, the instruction), which a tool decodes with the file's debug
section ("The bytecode file").

**The cycle collector** (`gc.rs`). Counts free everything but objects that hold each other,
which a program makes all the time (an arrow that reads `this`, kept on that object). The
collector is trial deletion over the whole heap, QuickJS's way, because it needs no roots and
this engine has no list of them (the host and the builtins own values by count alone): every
cell's count loses what the heap's own cells hold on it; a cell with a count left is reached
from outside, and gets its counts back with all it reaches; what was not reached is garbage,
which is emptied and then freed by the ordinary path.

- *Finding the cells* costs a running program nothing: the heap's pages hold one size class
  each, so they are walked without asking a cell its size, and the large cells that can hold
  references are listed. No links in the objects, no flag on the count's hot path.
- *What a cell holds* is one function per kind that mirrors `free_one`, and for an object with
  native data the data's own `native::Trace` (a `Map`'s entries, a promise's reactions, a
  suspended generator's registers). The rule: name only what the cell holds a count on. A
  value left out is only kept alive; one named that is not counted would be freed under its
  owner.
- *When*: `Vm::collect`, by the host (`tsun_collect`), by `gc()` in a program, when the VM is
  dropped, and by itself when the heap has grown by half since the last collection (4 MB the
  first time), at the host's next call into the VM. Freed cells are reused before the heap
  grows, so its size in pages is the measure and a running program counts nothing; a program
  that is one long call (the command line's) is never collected by itself. A collection is safe
  wherever a native function runs: what is in use is held from outside the heap or reached from
  something that is.
- *Checked* by the test net run with a collection before every native call (`TSUN_GC_STRESS=1`
  on the `stats` build): the results stand and no cell is left. With it the engine stopped
  pinning every class to its prototype until the end of the run.
- *Cost*: 12 ms for a heap of 800,000 cells that all live, 15 ms with 100,000 dead cycles in
  it (x64). The benchmarks did not move.

- *A freed context goes whole.* Its prototypes are held by its state (a count each) and, with no
  count, by every object that inherits from them through its shape; a closure points into its
  module's code the same way. For a context the host has freed, the collector takes the state's
  counts off like any cell's and follows a live object's shape to its prototype: a context none
  of whose prototypes is reached is dead, and its prototypes are garbage like the rest; a
  module of a freed context with no closure left is dropped. With a context go the shapes of every
  prototype that is gone, and since a cache knows a shape by its address, every cached
  property instruction of the remaining code goes back to its first form and the shared cache
  is emptied: what a reload costs the code that stays, once.
- *Measured* (x64, a context made, a stand-in host and a bundle evaluated, the context freed, a
  collection, 200 to 400 times): the process stays where it is after the first tens of rounds,
  25 MB for a 455 KB bundle and 42 to 47 MB for a 1.6 MB one. Without the collection the first
  grows by 2.1 MB a round.

Not done: the shapes of a program's own prototype that dies while its context lives are kept (a
class made and dropped in a loop).

**The Rust API** (`tsundere-vm`, 2026-12-04). A Rust host embeds the engine through the library
itself: an `Engine` (the VM; one per process, a second is an `Err`), its `Context`s, `Value`s,
native functions as closures, host classes, buffers, the jobs and the rejection listener. Every
operation goes through the same doors as the C API (`Vm::enter_in`, `eval_in`, `host.rs`), and
what is more than a door (the VM made with the JIT, a program loaded or compiled, a typed array
of bytes, an accessor defined, a typed array's data) is one layer both call
(`tsundere_vm::shared`, hidden from the documentation; `crates/capi` depends on the library for
it). The C API keeps its own handles, words with counts by hand, class numbers and statics for
the listener: what a C host needs and a Rust one does not.

What Rust adds is that misuse does not compile, or panics, instead of corrupting the heap:

- a `Value` is a counted handle with the engine's lifetime: it cannot outlive the engine or leave
  its thread. It has a `Drop` of its own so that the drop checker counts its drop as a use of the
  engine (with only the handle's, a value could be dropped after the engine: a release into a
  freed heap; the API's own test found that).
- methods that can run JS live on `Value` and take the `&Context` the host is in (a JS function
  they run runs in its own: "Contexts"); those that cannot (what a value is, a host object's
  data) take none. Context methods take `&self`: a native
  function is re-entered when it calls JS that calls it, so closures are `Fn` and keep changing
  state in a `Cell` / `RefCell`.
- a host class's value is shared (`&T`, as through an `Rc`), behind a box of its own so that no
  reference the VM makes to the object's data covers it; dropped once, with the object.
- bytes are lent to a closure; meanwhile anything that can run JS panics (JS could write them).
- a closure's panic is caught at the trampoline, thrown into JS as an `Error` (the JS below
  unwinds), and resumed at the host's outermost call. A drop the engine runs while it frees
  (a host value, a closure's state, an external buffer's release) cannot enter the engine and
  aborts on a panic: nothing can unwind out of a free.

**One Rust static library per binary.** Each carries its own copy of Rust's `std`, and two
collide at the link; the runtime already links one (`engines/ui`). So the desktop trial links
this engine as a DLL (`cdylib`), as the JavaScriptCore arm on Windows links its engine. A
mobile host needs a static link: one umbrella crate that depends on both, built with one
toolchain, is the way there, and it ties the two projects' nightly versions together.

**The `tsun` arm exists** in `lecodes-next/runtime/native/src/js` (`tsun.cpp`, `tsun-support.h`,
an arm of `args.h` and `types.h`; `CREATOR_PKG_JS=tsundere`, `hosts/desktop/build.ps1 -Tsundere`). On the
windowless host (`lecodes-server`) the launcher bundle and the projects of `checks/` run on
this engine: `check-hosts --host sim` gives the same verdicts as the QuickJS build (6 of 7 pass
on both, 2026-12-01). The launcher and each project have a context of their own.

The first real host found two things the bundles of the survey had not:

- **A bundle wrapped in one function.** The launcher is `(() => { ... })()` with every name of
  the program as a local: more than the 250 registers a function has. The compiler takes the
  body of such a wrapper as the module's top level (`compile/wrapper.rs`), whose declarations
  are module slots; a wrapper with a `return` of its own is left alone. A function with more
  than 250 live locals anywhere else is still a compile error.
- **Evaluation while JS runs**, above.
- **A long array literal.** A game's generated tables are literals of thousands of numbers, and
  a literal took a register per element. One longer than 64 elements now makes the array from
  its first 32 and appends the rest one by one (`ArrPush`). A literal of constants only (numbers,
  booleans, null, undefined; no hole, no spread) of two elements or more is one instruction
  since (`NewArrK`): its values are an array template of the function (`Proto::arrays`, the
  third word in front of the frame's constants), copied into a new array each time it runs. A
  game bundle of 607 KB has 480 such literals of 79,637 values in all, 44 of them tables of 64
  numbers or more (77,688 of the values): they were 76,324 `ArrPush` and about as many loads of
  its 209,595 instructions, which are 53,678 with templates (271,876 words before, 115,959
  after). A literal of 32 numbers is made in 43 ns instead of 74.

The first game on it (Ermine, a 2D platformer with a physics rig, the windowed host,
2026-12-01): its flow test passes, 32 steps of 32. The host's profiler, three interleaved runs
of that flow per engine, the `2d` line (the game's JS, the 2D engine's step and its draws
together, per frame): 3.2 to 4.5 ms on QuickJS, 1.8 to 2.4 ms here, with 185 to 190 frames a
second against 125 to 155. The bundle (1.6 MB of source) is compiled and evaluated in 81 to
83 ms against QuickJS's 72 to 77.

A value's layout is part of `tsundere.h`, so the adapter reads a number argument and tests a type
without a call into the DLL (no difference on the first game: 1.84 and 2.24 ms either way).

**A regular expression's work is bounded.** The matcher (a backtracking one, "Regular
expressions") takes time exponential in the input for some patterns, and an engine inside an app
must end such a search. A search may resume 100 million choices (about 0.9 s) and hold 4 Mi
backtrack frames; past either it ends and the builtin throws an `Error` ("Regular expression too
complex"). JS has no such error; V8 would run on.

**test262** (`tests/test262.ts`, the suite checked out beside the repository): every test of
`language` and `built-ins` as a process of its own, on a build that ends when it has too much
memory allocated (`mem-limit`), the whole suite in two minutes. The tests of what the engine
does not mean to have for now are not run (`OUT_OF_SCOPE` in the runner: modules, `Temporal`,
shared memory, realms, proposals; BigInt was among them until "15. BigInt"), about 10,000 of them. Of the 37,661 that are, 18,987
passed on the first run (2026-12-02), and 22,698 (60%) after what that run showed first: the
global `Function`, the typed arrays' accessors on their shared prototype, wrapper objects
(`new Number(1)`), a function's `length` and `name` deleted, a call from a native with any
number of arguments (`f.apply(null, tenThousand)` was a RangeError past 255), tagged
templates and `String.raw`, declarations directly in a `case` clause, regular expression
literals checked when compiled, arrays frozen, sealed and made non-extensible. With private
class members, async generators, `for await` and `yield*` to the letter (the two largest
causes, each a branch of its own), and the parser's recoverable errors no longer dropped:
31,309 (83%); and with `Iterator` and its helpers, the missing error kinds, the URI
functions, `normalize`, species and a batch of builtin fixes (a third branch): 32,639 of
37,527 (87%, `language` and `built-ins` alike). With the scope fixed in the runner (sloppy
mode and code from text outside it too): 32,224 of 35,141 (91.7%); and with the class syntax
gaps closed (computed field names, `super(...)` and `new.target` in arrows, `super` in object
literals and writes through it, `__proto__:`), promises of any constructor (capabilities,
species, the combinators' protocol, `Promise.try`), a computed key converted once, the
`Array.prototype` methods on array-likes, primitives, holes and species, and a batch of small
builtins (`Reflect.set` with a receiver, Symbol wrappers, symbols as weak keys,
`Error.prototype.stack`, `eval` as a value): 33,104 (94.2%), none of the earlier passes lost
but four whose species makes an array with a non-writable element (a fourth branch). Known
to fail and left: `eval`, `Function()` from source and `with` (not planned); an array
element that is an accessor or has attributes of its own (about 500); the rest of a proxy's
traps; early errors the compiler does not report.

With BigInt in the scope (its typed arrays and DataView's accessors out: a test that names
`BigInt64Array`, `BigUint64Array` or `getBigInt64` and its siblings, 793 of them): 33,468 of
35,449 (94.4 %). Of the 35,141 tests of the scope before, none passes less, 55 more pass (BigInt
literals in tests of other builtins), and 5 that failed (they name `BigUint64Array`) left it; of
the 313 BigInt tests now in it, 309 pass (the BigInt folder 75 of 76) and 4 fail for causes of
their own: `BigInt/prop-desc.js` reads the global object as `this`, as every global's
`prop-desc.js` does; `Array.prototype.sort` called on primitives wants their wrappers (it fails at
the string's, before the BigInt's); `Array.prototype.toString` of a proxy of an array; and
`JSON.rawJSON`, which the engine lacks.

With BigInt's typed arrays and DataView's accessors in the scope too (the rule that kept those 793
outside by their text gone; `Atomics` stays out by its feature): 34,141 of 36,231 (94.2 %). The
35,449 tests of the scope before pass test for test and message for message as they did, and 3
that failed pass (`set` of an array-like reads and writes in order, a `[Symbol.iterator]` that is
no function is GetMethod's TypeError); 670 of the 782 that came in pass, the others for causes the
numbers' types share ("15. BigInt", "Its typed arrays").

Next: chisel (what it needs is built: "The bytecode verifier", "The bytecode file").

### Where the compiler runs (decided 2026-12-01)

The bytecode compiler becomes a back end of chisel, LeCodes's bundler (Rust, on SWC, like
`crates/compiler`). One build produces two things from one linked, optimised syntax tree: the JS
bundle for the web and for JavaScriptCore, and bytecode for the hosts that run this engine.
What follows from that:

- chisel's source-level passes (its scalar replacement of SDK vectors, UI flattening, dead code
  removal) run once, before both outputs. A general inlining / scalar-replacement pass in this
  compiler would repeat them for the main case and is not planned.
- The `f64` / `i32` annotations reach this compiler: chisel keeps them on the tree it hands over
  and strips them only for the JS output.
- `crates/compiler` has an entry point that takes a linked SWC module instead of source text
  (`compile_tree`, "Positions in the sources"), and the two projects must agree on the SWC
  version.
- The engine needs no module loader: chisel links everything into one scope. "Modules" leaves
  this roadmap.
- The engine on a device needs no parser: the bytecode is built on the developer's machine or
  the build service. That takes SWC out of the runtime binary.
- Bytecode must become a file: the debt "bytecode is tied to the process" (shape pointers, atom
  ids) turns into the definition of that format, with a version the engine checks.
- **Bytecode becomes input from outside the process.** Typed opcodes run without checks, and
  `Proto::new` is `unsafe` because it trusts its bytecode. A host that loads bytecode it did not
  build (a viewer running someone's project) needs either a verifier at load time that proves
  what the compiler promises (register and constant bounds, jump targets, the frame rules, the
  operand types of typed opcodes) or bytecode signed by the build service. The verifier exists
  ("The bytecode verifier"); what it still trusts (a string constant's pointer, atoms and literal
  shapes of this process) is what the file format must give as data the loader builds.
- Two executors of one program remain, the browser's JS engine and this one, with node as the
  oracle of the test net for both.

Debts the review left open, in the order they should be paid:

- **Shapes are never freed.** Small objects filled under computed keys (below the dictionary
  limit of 64) each leave their shapes in the tree for good.
- **`finally` by duplication is exponential in nesting** (2^depth copies; 3^depth with `catch`).
- **The allocator and the cycle collector.** No chunk list is kept and a free cell records no
  size, so the collector of "2. Memory" cannot walk the heap as it is.
- **Bytecode is tied to the process**: it embeds shape pointers and atom ids, so it cannot be
  saved or compiled ahead of time as it is.

Open measurements: a benchmark with classes and strings once they exist; why the JIT gains less
on arm64 than on x64; iOS (nothing has been built for it).

### How a step stays cheap

- A feature lands with its test cases, and every executor agrees with node on them, the JIT
  with forced exits included (`bun tests/run.ts`).
- The interpreter comes first and is the reference; the JIT is optional and learns a feature
  only when a measurement asks for it.
- A meaning lives in one place: a slow path is one function, called by every executor.
- Scaffolding is removed by the step after the one it served.
- A source file that outgrows about 600 lines is split before more goes into it.
- This file describes the engine as built; a plan lives only in this section.

## To verify before relying on it

- That mmap'd regions return pointers within 48 bits with no top-byte tag: true on the one
  phone measured (Android 14, MediaTek); the code assumes it everywhere.
- `explicit_tail_calls` is an incomplete feature: it works on x64 and compiles correctly for
  aarch64 in the pinned nightly (2026-11-18); a toolchain bump needs the same check.

## Exceptions

- **A pending exception, a reserved value.** The VM holds one thrown value while it propagates
  (`Vm::exception`, owned). A slow path that raises sets it and returns `Value::EXCEPTION`, a
  pattern of the special tag that no instruction makes and no register holds (a native function
  returns `Err(Throw)`, which has the same bits: 12). The opcode body tests the result of that slow path only (`check!`; the fast paths have
  no new test) and unwinds before it writes anything. `+` is split for it: `add_num` is the
  numeric path, `add_slow` (concatenation) can raise.
- **One unwinder** (`interp/throw.rs`, out of line, the state in and out by value): from the
  raising instruction, the first entry of the function's handler table whose range contains it
  gets the value in its register (`set`) and the frame continues at its target; otherwise the
  frame is popped as `Ret` pops it (window released, callee released, `undefined` in the callee
  slot) and the search goes on at the caller's call instruction. A host pseudo-frame (no
  `Proto`) stops it: the interpreter returns `EXCEPTION`; at the bottom `Vm::call` returns
  `Err(value)` and `tsun-dev` prints `Uncaught ` + ToString of it on stderr and exits with 1; above
  a native that called back into JS, `Cx::call` returns `Err(Throw)` with the value still pending
  (12).
- **The handler table** (`Proto::handlers`: start, end, target, register; innermost first) is
  all a `try` compiles to besides its blocks: entering one executes nothing. `finally` is
  compiled by duplication (`crates/compiler/src/compile/tries.rs`): inline after the block and after
  the catch clause, once more as the catch-all handler (store, run, rethrow), and inline before
  every `return` / `break` / `continue` that leaves the `try`, innermost first (a `return`'s
  value is computed into a temporary first). A copy is covered by the ranges of the tries around
  its own `try`, never by its own `try`'s or those inside it, so a copy splits a range: one `try`
  can make several entries. The register that receives the exception is allocated before the
  block and kept to the end of the handler code.
- **Errors are objects**: an own `message` and the prototype of the kind (`Error`, `TypeError`,
  `RangeError`, `ReferenceError`, `SyntaxError`, and the optional `EvalError` and `URIError`,
  which the VM never raises itself), which has `name` and `message` and inherits from
  `Error.prototype`; `AggregateError` is a class with no kind of the VM's. An options argument
  with a `cause` gives an error its own `cause`. A realm class whose prototype extends another
  class's has its constructor inherit from that one's (`TypeError`'s prototype is `Error`). The constructors and their prototypes are classes of the builtins crate
  (`tsundere_builtins::error`), the prototypes also the VM's intrinsics (it builds the errors it raises
  in `error.rs` with the same size and shapes). The prototypes are process-wide like the shapes
  that point at them, released when the VM is dropped (so the count balance sees nothing live).
  The constructors are natives with a `prototype` field, which
  `F.prototype`, `new` and `instanceof` use (`Cx::is_construct` tells a native it is being
  constructed); a class can extend them. ToString of an object that inherits from `Error.prototype` is
  `Error.prototype.toString`, in `string::convert` with the other conversions. The VM raises
  JS's kinds with V8's messages where the message does not name source text: a property of
  undefined / null, a property written on a primitive (strict), a call of a non-function, `new`
  of a non-constructor, `instanceof` on a non-callable, the stack (RangeError, "Maximum call
  stack size exceeded", also for a conversion nested past the native stack budget), a string past
  `MAX_LEN` (RangeError; the string module reports either as a `ConvError` and the caller
  raises).
- **`fatal` stays** for the engine's own failures (out of memory, an internal error such as a
  proved loop step that overflowed) and, through `error::unsupported`, for what is not supported
  yet (holes, `pop` on a non-array): the program ends rather than
  seeing an error JS would not raise.
- **The JIT needed no change.** Compiled code never raises: it leaves to the interpreter before
  an instruction that could (a call, a gate on a non-number, `Throw` and the new opcodes are
  exits), so every frame the unwinder sees is an interpreter frame. Handler code is reachable
  only through the table, never from pc 0, so it is not in the plan and runs interpreted; a
  typed function with a `try` compiles as before.
- **Cost**, interleaved against the previous commit (10 rounds, minimum): the default build is
  level (array +1.4%, fib -2.2%, the others within 0.6%), typed Mandelbrot interpreted +1.4%
  (its loop's opcode bodies did not change: placement), compiled code identical; the no-ic
  N-body +2.6%, since every generic property access now tests its result.
- `stack` is `Error.prototype`'s accessor (the error-stack-accessor proposal, as test262 has
  it; V8 gives each error an own one): the engine keeps no positions, so an error's stack is its
  `name: message`, and the setter gives the receiver an own `stack` (`exc-error-stack-accessor`).
- Known differences from JS, each a skip-marked case (`tests/cases/exc-*`): no frames in `stack`, no
  `Error.prototype.toString` / `constructor`, messages name the value instead of the callee expression, an error whose
  message leads back to itself converts as empty instead of overflowing, a function that reads a
  binding of an enclosing scope before its declaration has run gets undefined instead of a
  ReferenceError (its own function throws), an undeclared name is a compile error, assigning a
  `const` is a compile error.

## The rest of the language

Statements and expressions beyond the prototype subset, as built (`crates/compiler/src/compile/`:
`switch`, `labels`, `loops`, `vars`, `params`, `patterns`, `spread`, `chain`, `operators`,
`unsupported`; in the VM `interp/iter.rs`, `spread.rs`, `ops.rs`). Each module header has the
details.

- **`switch`**: the case tests in source order (strict compare-and-jump), then a jump to
  `default` wherever it stands; the clauses follow in order, so control falls through. A `break`
  target of its own; `continue` reaches the loop around it. The dead-zone rule rests on textual
  order (`scope`), which a `case` jumping past a declaration would break: a `let` / `const` /
  class / function declaration directly in a clause is a compile error (in a block `{ }` it is
  fine).
- **Labels** are names on the jump targets (`breaks` / `continues`); a labelled loop's targets
  carry them, any other labelled statement gets a break target that a plain `break` passes over.
  A copy of a `finally` cuts the targets back to its `try`'s, which hides the labels with them.
  `do..while` runs its body before the first test, so it gets no loop-counter proof.
- **Symbols.** A symbol is a property key that is no string: a number of its own in the half
  of the atom space where no name is interned (`rt::SYMBOL_BIT`), so shapes, the property paths
  and the caches take it as any key, and one test tells it apart where that matters
  (`Object.keys`, `for..in` and JSON skip symbols; a copy, spread, rest or `Object.assign`,
  takes the enumerable ones after the names, as `Object.getOwnPropertySymbols` lists them; a
  symbol is no array index). The value is that key under its own tag: an immediate, compared by
  its bits, not refcounted, and never freed (a program that makes symbols without end grows the
  table, as one that makes names does the atoms; so does `Symbol.for`, whose registry is in
  `rt.rs`). ToString and ToNumber of one are TypeErrors, `String(sym)` is `Symbol(description)`;
  a message shows the same. A builtin's table names a property under a well-known symbol
  `@@iterator` (`realm::table_key`; the function is named `[Symbol.iterator]`). A few symbols made
  with the table are no program's value and no listing's key (`Name::internal`): the builtins
  keep the state of the objects they make under them (an iterator's position). More such keys
  are made at run time (`Cx::new_internal_name`, one per `WeakMap`); `rt::is_internal_key`
  knows both kinds, so no listing, copy, spread or JSON shows them.
  `Object.prototype.toString` reads `[Symbol.toStringTag]`; `instanceof` calls the right-hand
  side's `[Symbol.hasInstance]` and ToPrimitive an object's `[Symbol.toPrimitive]`, but each looks
  for its method only once a program has given some object one (`Runtime::hooks`, set where a
  property is added, `property::add`): until then the lookup could find only the realm's, which
  are read-only (`Function.prototype[Symbol.hasInstance]` is the ordinary check), so the two
  operations cost what they did. A known difference follows: converting `Symbol.prototype`
  itself skips its `[Symbol.toPrimitive]` (`coercion-symbol-prototype`). The string methods look
  up `[Symbol.match]`, `matchAll`, `replace`, `search` and `split` on an argument that is an
  object only, as the spec has it since ES2025 (V8 asks a primitive's prototype too). The
  species (the constructors' `get [Symbol.species]` give `this`) is consulted by the typed
  arrays' `slice`, `map`, `filter` and `subarray`, `ArrayBuffer.prototype.slice`, RegExp's
  `[Symbol.split]` and `[Symbol.matchAll]` (about 30 ns more on a `subarray`: the `constructor`
  read and the getter's call), `then` and `finally` of a promise, and the `Array.prototype`
  methods that make an array (`map`, `filter`, `slice`, `splice`, `concat`, `flat`,
  `flatMap`: ArraySpeciesCreate). These would pay the same reads on every call, so an array of
  the realm's shape whose `constructor` is still `Array` asks nothing while no program has
  given any object a `[Symbol.species]` (`Runtime::hooks`, as for `toPrimitive`; the realm's
  own statics do not count): a few loads, the constructor's slot cached
  (`Cx::plain_array_species`). `concat` reads `[Symbol.isConcatSpreadable]` the same way, only
  once a program has given one. `unscopables` is consulted by nothing (there is no `with`).
- **Iteration** is the protocol (`interp/iter.rs`). An iterator is two registers: an array or a
  string with a position (the VM's own walk, taken when the value's `[Symbol.iterator]` is the
  one the realm made: no iterator object, no call), or an iterator object with its `next`
  method, called at each step as a nested run. `for..of` tests at the bottom (`IterNext`); `let`
  / `const` heads get a fresh cell per iteration. A `for..of` left early closes its iterator:
  the loop is compiled as a `try` whose finalizer is `IterClose` (`tries::iter_range`), so
  `break`, `return`, an outer `continue` and an exception all pass through it, and an array
  pattern closes after its last element. The iterator objects are the builtins' (`values()`,
  which is `[Symbol.iterator]`, `keys()`, `entries()`, a string's `[Symbol.iterator]()`, a map's
  and a set's): objects of %ArrayIteratorPrototype%, %StringIteratorPrototype%,
  %MapIteratorPrototype% and %SetIteratorPrototype%, which inherit from %IteratorPrototype%,
  their state under internal names or as native data; iterating one is the protocol (a `next`
  call and a result object per step, whose shape the realm makes once: `Cx::iter_result`). A
  builtin that consumes an iterable drives it through `Cx::iterate`, the same steps and the same
  walk. Known differences: an element of an array pattern that throws does not close the
  iterator; a replaced `next` on the array iterator's prototype is not seen by `for..of` over an
  array (`iter-array-next-replaced`). `for..in` takes a snapshot of the enumerable keys
  (integer keys ascending, then insertion order, then the prototypes' that nothing before them
  on the chain has; `own.rs`) and skips one the object no longer has.
- **The iterator helpers** (`builtins/iterator.rs`, `iterator_helpers.rs`). `Iterator` is a class
  whose prototype is %IteratorPrototype% itself (a `prototypes` entry, so that the builtin
  iterators' prototypes inherit from it; a class whose `intrinsic` is made already takes it),
  abstract (its constructor compares the new target with itself: `Cx::new_target`), with
  `constructor` and `[Symbol.toStringTag]` as the accessors the spec gives it (a `Table`'s
  `accessors`: getter and setter). A lazy helper (`map`, `filter`, `take`, `drop`, `flatMap`) is
  the spec's generator over an abstract closure, written as a state machine in native data: its
  phase (not started, at a yield, running, completed), the underlying iterator and its `next`
  (read once), the callback, `flatMap`'s inner iterator, all shown to the collector. `next` runs
  it to its next value; `return` closes the inner iterator, then the underlying one, as the
  return completion arriving at the yield does; a callback that reaches its own helper gets
  "Generator is already running". A builtin steps such an iterator with `Cx::step_iterator` (the
  protocol's step, `for..of`'s) and closes it with `Cx::close_iterator` or, with an exception on
  its way out, `Cx::close_iterator_on_throw`. `Iterator.from` returns an iterator that inherits
  from `Iterator.prototype` as it is and wraps any other (%WrapForValidIteratorPrototype%).
  Not built: the proposals beyond ES2025 (`concat`, `zip`, `chunks`, `windows`, `includes`,
  `join`).
- **Objects with native data.** A builtin whose objects have state of their own (`Map`'s table,
  a generator's frame) makes them with `Cx::new_instance_with(&CLASS, data)`: an ordinary
  object with one more word after its inline slots that points to the data (`object::HOST`,
  `alloc_host`), so its properties are read, written and cached as any object's and a subclass
  works as for any class. The data is any Rust value; it is dropped with the object, and what
  it owns with it (a `Handle` field releases its value). A builtin reaches it through
  `Cx::with_data::<T, _>(&obj, |data| ...)`, whose closure gets no `Cx`: nothing can run JS, or
  reach the same data again, while it is borrowed.
- **Map and Set** (`builtins/collection.rs`, `map.rs`, `set.rs`, `set_ops.rs`). The native data
  is a table: the entries in a `Vec` in insertion order, found through an open-addressing index
  (linear probing, at most half full, deletion by backward shift) on the VM's SameValueZero hash
  (`Handle::same_value_zero_hash`: a string by its units whatever its cell's width, a number by
  its double with -0 as +0, anything else by its bits). A delete leaves a hole in the `Vec`, so
  a walk in progress (an iterator, a `forEach`, a `Set` method's loop) keeps its position: it
  sees what is added after it started and not what is deleted before it got there. The holes
  are squeezed out once they are half the entries; each live walk holds its position as an
  `Rc<Cell<usize>>` the table keeps a `Weak` of, and compaction moves it to where the next entry
  it would visit lands (`clear` moves it to 0). `size` is a getter (a `Table`'s `getters`); the
  constructors add through the new object's own `set` / `add`, which a subclass can override; the
  ES2025 `Set` methods are built. `for..of` over a map is the protocol: 10,000 keys 100 times
  take 32 ms, QuickJS 16 (its builtin iterators make no result object); the entries 83 ms,
  QuickJS 133; `forEach` 22, QuickJS 14. `bench/collections.js`: 107 ms, QuickJS 218, V8
  `--jitless` 128, JSC `useJIT=0` 103.
- **WeakMap and WeakSet** (`builtins/weak.rs`) need no weak references: each instance has an
  internal name of its own, and an entry is a hidden property under it on the key object, so it
  dies with its key. What that costs: an entry outlives a WeakMap that is gone for as long as its
  key lives, and the name (a symbol) is never freed. A symbol no registry made is a key too: its
  entries are a list in the collection's data (no symbol is ever freed, so holding it changes
  nothing a program sees). Not supported (`unsupported`): an array as a key.
- **Date** (`builtins/date.rs`, `date_time.rs`, `date_parse.rs`): the time value as native data,
  the spec's arithmetic, the texts, and a parser for the ISO format and the forms `toString` and
  `toUTCString` write (anything else is NaN). Local time is UTC: one function
  (`date_time::zone_offset`) is where a host's zone goes. `Date.prototype[Symbol.toPrimitive]`
  makes the default hint a string's; ToPrimitive looks for it once a date exists (the realm
  marks the classes whose table has one, and `Cx::new_instance_with` notes their instances in
  `Runtime::hooks`), so a program without dates converts objects as fast as before.
- **Generators** (`interp/generator.rs`, `compile/generators.rs`). A generator function's call
  runs its parameter prologue, then `GenStart` moves the frame's registers into a new generator
  object (a host object) and returns it. `next` / `throw` / `return` build the frame again above
  a pseudo-frame, as a nested run, and it comes back by a `Yield` (the registers move out
  again), a `Ret` or an exception. A `yield` is `Yield` + `Resume`: `Resume` continues with the
  sent value, raises the thrown one in place, or falls into a `return` of the sent value
  compiled right there (the finalizers around the `yield`, then `Ret`). Only the registers below
  the compiler's temporary mark are kept, so a suspended generator does not hold what dead
  temporaries last held. `for..of`, spread and patterns over a generator whose `next` is the
  realm's resume it directly: no call of `next`, no result object (37 ms for a million steps,
  QuickJS 41, V8 `--jitless` 39). A generator function inherits from %GeneratorFunction.prototype%
  (whose `prototype` is %GeneratorPrototype%, whose `constructor` points back; its own
  `constructor`, %GeneratorFunction%, no global names and, like `Function`, it would compile
  source text), and its own `prototype` is made with it: the one it inherits would be found
  first. Async generator functions have the same three of their own
  (%AsyncGeneratorFunction.prototype%, %AsyncGeneratorPrototype%, %AsyncGeneratorFunction%);
  async functions inherit from %AsyncFunction.prototype% and have no `prototype`.
  `yield*` (`interp/delegate.rs`) is a loop that hands what the generator is resumed with to
  the inner iterator. `ResumeRaw` stores the value sent and how it was sent (next, throw,
  return) in two registers; `Delegate` calls the inner `next(v)`, `throw(e)` (an iterator
  without one is closed, then a TypeError) or `return(v)` (without one, the generator returns
  `v`), and gives back the inner result object, which the generator's `next` returns as it is
  (the `Yield` says so: `GenStep::Result`), or, once the inner iterator is done, its value as
  the expression's (or as what the generator returns, after a `return`). The loop is no `try`:
  the language closes the inner iterator on no exception. An array or a string is walked and a
  generator with the realm's `next` resumed directly, as `for..of` does, which gives values
  rather than result objects. Against the plain loop `yield*` was before: a million steps over
  arrays 42 -> 44 ms, over a generator 77 -> 79, over a hand-written iterator 69 -> 82 (its
  result object reaches the consumer as it is, which reads its `done` again, as the language
  does); `next()` called a million times 116 -> 51 (the result object is made with the realm's
  shape, not by two property writes). A generator dropped while suspended runs no `finally` (as
  in JS).
- **Promises and async functions** (`builtins/promise.rs`). A promise is a host object: its
  state, its value, the reactions waiting for it. Settling one, or reacting to one already
  settled, adds a job per reaction to the VM's queue (`Cx::enqueue_job`: a native function and
  its arguments), and the host runs the queue after each of its calls into the VM
  (`Vm::run_jobs`; `tsun-dev` does after the module's top-level code). An async function is a
  generator frame with another start: `AsyncStart` makes the generator object and hands it to
  the realm's `async_start`, which returns the call's promise and drives the frame; `await e`
  is a `Yield` of `e` that says it awaits (its C, a `GenStep`), answered from a job with the
  value (`next`) or the reason (`throw`). `await` and `Promise.resolve` are PromiseResolve: a promise
  is taken as it is only when its `constructor` is the realm's `Promise` (a getter there runs,
  and what it throws is thrown at the `await`). Any other constructor gets a PromiseCapability
  (NewPromiseCapability: `new C(executor)`): `then` and `finally` make their promise with the
  receiver's species, the statics (`resolve`, `reject`, `try`, `withResolvers`, the combinators)
  with `this`; a capability of the realm's `Promise` that only the builtins settle makes no
  functions (`then`'s result). `all`, `allSettled`, `race` and `any` read `this.resolve` once,
  call it for each element and the element's `then`, walking their argument with
  `Cx::iterate`, which closes the iterator when either throws. The functions the spec makes at
  run time (resolving functions, executors, element functions) are natives that carry values
  (`Cx::function_with`): anonymous, of the spec's `length`. The order of reactions matches
  node's on the test net. Not yet: top-level `await`, a report of rejections nothing handles,
  timers (the host's to provide).
- **Async generators** (`builtins/async_generator.rs`). The call's frame is a generator object
  as an async function's is (`AsyncStart` with C = 1), which the realm's `async_generator_start`
  wraps in the object the program gets: native data holding the frame and a queue of requests,
  inheriting from the function's `prototype` (which inherits from %AsyncGeneratorPrototype%,
  then %AsyncIteratorPrototype%; the function from %AsyncGeneratorFunction.prototype%). `next`,
  `throw` and `return` each queue a request with a promise of its own and return it; the
  request at the front is the one served, the others wait, whatever the generator is doing. The
  driver runs the frame (nested, from the method's call or from a job) until it stops: at a
  `yield` the request is settled with `{ value, done: false }` and the next one, if any,
  continues the frame at once; at an `await` the value is awaited and a job continues the frame;
  at its end the request is settled with `{ value, done: true }` (rejected with what it threw)
  and every request left is answered as by a finished generator, a `return(v)` once `v`
  settles. `yield e` and `return e` await `e` (compiled as an await before them); a `return(v)`
  that reaches a `yield` has `v` awaited by the driver, then the frame returns it, or has its
  reason thrown at the `yield`. The states are the language's (start, stopped at a yield,
  executing, draining the queue, completed); a request made while executing or draining waits
  its turn. `yield*` in one is the loop above over an async iterator, each step's result
  awaited (`AsyncDelegate`, an await, `AsyncDelegateStep`); the cases an inner iterator has no
  method for (a `throw`, which closes it awaiting its `return()`, a `return`, whose value is
  awaited) are compiled code with awaits of their own.
- **`for await`** (`interp/iter_async.rs`, `compile/loops.rs`), in an async function or
  generator only. `AsyncIterInit` is GetIterator with the async kind: `[Symbol.asyncIterator]()`,
  or, without one, the sync iterator wrapped by the realm's `async_from_sync`
  (`builtins/async_iterator.rs`, %AsyncFromSyncIteratorPrototype%: each step's value awaited, a
  rejected value closing the sync iterator). It is always the protocol, with no walk. A step is
  `AsyncIterNext` (`next()`; the iterator waits aside, so an exception before the step is over
  closes nothing), an await, and `AsyncIterStep` (`done`, `value`). The loop's finalizer
  (`Finalizer::AsyncIterClose`) awaits the iterator's `return()` and checks its result; on the
  way out with an exception, whatever that does is ignored.
- **Proxies** (`proxy.rs`). A proxy is a cell of its own kind with the one shape all proxies
  have (no keys, no cache is proved by it), so every property operation on one falls to a
  generic path, and each generic path asks the proxy first: `get`, `set`, `has`,
  `deleteProperty` and `apply` are the handler's traps, called as nested runs; a missing trap
  goes to the target. Listing keys (`Object.keys`, `for..in`, a spread, JSON,
  `getOwnPropertyNames`), the prototype, the attributes and closing are the target's, with no trap
  (`ownKeys`, `getPrototypeOf`, `setPrototypeOf`, the descriptor traps, `preventExtensions`,
  `isExtensible` and `construct` are never called); a proxy on a prototype chain is not consulted; the
  invariants on what a trap returns are not checked. A revoked proxy (`Proxy.revocable`) lets go
  of its handler and raises at every trap; the paths without a trap still reach its target,
  which it keeps. A `get` and a `set` through traps take 35 ns each pair (QuickJS 70).
- **Weak references** (`weak.rs`, `WeakRef`). A `Weak` owns a slot with its target's address;
  the runtime keeps the slots by address, and freeing a cell empties the slots that point to
  it. The free path pays one byte test (a filter indexed by address bits) unless some watched
  object shares the bits. A target is gone the moment its last strong reference is (a register
  that still holds it counts), not at the end of the job as in JS: the cases that show it carry
  `// @engine:` and are not blessed by node.
- **Typed arrays** (`typedarray.rs`). An `ArrayBuffer` is a host object holding a fixed block
  of bytes; a typed array is a cell of its own kind that points into its bytes (in its own cell
  when it made them and they fit the size classes, its buffer then made when first asked for;
  else in its buffer, which it counts), so the element paths read and write the bytes directly,
  with the element type's conversion
  (a loop that fills and sums a `Float32Array` runs at 3.7x QuickJS). A key that is a number,
  or a number's text (`-1`, `1.5`, `"-0"`: `typedarray::numeric_key`), is an element or
  nothing, never an ordinary property: read it is undefined, written it is ignored (the value
  still converted), `in` and `hasOwnProperty` say false, and an element cannot be deleted.
  `length`, `byteLength`, `byteOffset` and `buffer` are answered by the cell; the eleven prototypes inherit from
  %TypedArray%.prototype, which borrows the `Array.prototype` methods that work on any
  array-like and has the typed arrays' own (`set`, `subarray`, `slice`, `fill`, `map`, `filter`,
  `sort`, `toSorted`, `toReversed`, `with`, `copyWithin`; `builtins/typedarray*.rs`), the
  borrowed ones behind ValidateTypedArray. %TypedArray%, the constructors' parent (a realm
  class whose prototype extends another's has its constructor inherit from that one), has `of`
  and `from` and cannot be called; no global binding names it (`Global::Hidden`). A `DataView`
  (`builtins/buffer.rs`) is an object with native data (its buffer, offset, length) whose
  accessors reach the bytes through `Cx::with_buffer`. The eleven types include the BigInts'
  two, `BigInt64Array` and `BigUint64Array`, and DataView their four accessors ("15. BigInt",
  "Its typed arrays"). Not yet: subclasses (`T.from` and `T.of` of one), resizable buffers,
  detached buffers. Not as JS has it: a typed array given to the constructor of its own type is
  copied by its values, so a NaN's payload becomes the canonical NaN's, where JS copies the
  bytes.
- **Regular expressions** (`builtins/regexp*.rs`, `string_regexp.rs`). The matcher is the
  engine's own (`crates/regexp`, "Regular expressions") behind `regexp_engine.rs` (compile,
  exec, the group names), a dependency of the builtins and of the compiler only: the VM knows no
  regular expression. A literal `/p/f` compiles to `new RegExp("p", "f")` through the global's
  slot, a new object each time it is evaluated; the compiler checks the pattern with the
  matcher's parser, so a pattern it rejects is an early error, as in JS. Programs are shared by
  pattern and flags (the last 256), so a literal in a function compiles once. A RegExp is a host
  object (source, flags, program) with `lastIndex` an own hidden data property; the flags and
  `source` are getters of its prototype (`Table::getters`). Positions are UTF-16 units: the
  matcher reads a string as it is stored (a Latin-1 one's bytes, a wide one's units). The string
  methods hand an argument with a `[Symbol.split]` & co. to it; RegExpExec with the realm's
  `exec` makes no array where positions do (`test`, `replace`, `split`, `search`), and `split`
  searches with the RegExp's program instead of making the spec's sticky splitter. A match is an
  array with `index`, `input`, `groups` (arrays carry names). Known differences: no legacy
  statics (`RegExp.$1`), `lastIndex` can be deleted, a program that assigns the global `RegExp`
  changes what literals make; `[Symbol.replace]` reads `flags` as the spec says (V8 reads
  `global` and `unicode`); the matcher's bounds ("Regular expressions").
- **Arrays with holes.** An element that is not there is `Value::HOLE` in its place in the
  array's block, a value no register ever holds; the array counts its holes and keeps a byte of
  its header set while it has any. The element fast paths test the kind and that byte as one
  16-bit compare, so an array without holes pays nothing, and one with holes takes the generic
  paths, which read and test a hole on the prototype chain as any missing property (OrdinaryGet,
  HasProperty: `interp::elems::index_get`, `index_has`, which also read the elements of an array
  that is another object's prototype), skip it in listings, and count it down when
  it is written (a preallocated `new Array(n)` filled in a loop is an ordinary array again).
  `Cx`'s direct access to an array's elements answers only for one without holes. There is no
  sparse representation: one operation adds at most 16 million holes.
- **Destructuring** compiles a pattern against a register: per element the target's reference,
  the value (`IterStep` / `IterRest` for arrays, a property read for objects), the default only
  when undefined, the store. Object patterns check their source (`ReqObj`) and build the rest
  with `ObjRest` (CopyDataProperties without the listed keys). Declared names become ready one by
  one, so defaults see earlier names and throw on later ones.
- **Parameters**: a list with defaults, patterns or a rest keeps one register per position; the
  defaults run at the call, left to right, in the parameters' dead zone. A rest parameter's
  function has 255 as its header's parameter count, so every call of it takes the cold
  `fill_missing` path, which gathers the arguments (`pack_rest`); the hot path of a call is
  unchanged. A function's `length` is kept in its `Proto`. `arguments` is a compile error.
- **Spread**: the arguments of a call with a spread are built as one array in the window's first
  argument slot (`NewArr`, then `ArrPush` / `ArrSpread` in source order); `CallSpread` /
  `NewSpread` move them into the window. A JS callee gets exactly its parameters (and its rest
  array); a native gets all of them, and the slots are cleared after the call, since they may lie
  past the caller's frame.
- **Operators**: `??` and `?.` test with `JmpNil` / `JmpNotNil` (a chain jumps to one end that
  yields undefined, so nothing after a nullish link runs); `&&=` / `||=` / `??=` read the target
  once and store only when the test lets them; `a[k] op= v`, `a[k]++` and the logical
  assignments convert `k` once, as the reference keeps it (`GetElemKey` leaves the converted
  key beside the value for the write; V8 converts it twice: `obj-key-once` is `@engine`), and an
  object pattern's computed key converts before its target is evaluated (`ToKey` C = 1); `**` is `Pow` (`number::exponentiate`); `==` is
  `JLooseEq` (IsLooselyEqual; `x == null` compiles to the nullish test); the comma operator and
  `void` need no instruction of their own.
- **`var`** is declared for the whole function when its body starts (registers set to
  undefined), reuses a parameter of its name in a plain list, and is rejected inside the scope of
  a `let` / `const` / `catch` binding of its name.
- **Typed code**: every new form is dynamic. Nothing new writes an `f64` / `i32` variable: it is
  a compile error as a pattern target, a loop head, a logical assignment's target or a `var`; a
  typed parameter has no default and is no pattern, and a typed function takes no spread. The
  loop-counter proof counts pattern assignments, non-`let` loop heads and `var` initialisers as
  writes. Typed loops next to the new forms compile as before and run compiled up to the first
  new instruction (`typed-new-forms.ts`).
- **Not built**, each a compile error: tagged templates, `with`, `await` and `for await` outside
  an async function (no top-level `await`).
- **Cost**: every benchmark compiles to the same bytecode as before. Interleaved against the
  previous commit with every function aligned to 64 bytes, the five benchmarks are within 1.1%
  (unaligned, `fib` -4.6% and `nbody` +4%: placement).
- Compile errors where JS runs:
  a declaration directly in a `case` clause, `arguments`, a `var` that names a `catch` binding of
  its block or a parameter of a list with defaults, patterns or a rest (JS gives it a binding of
  its own there), a logical assignment to a `const` (JS raises only if it assigns).


## Regular expressions

`crates/regexp` (`tsundere-regexp`) is the engine behind `RegExp`: ECMAScript's pattern syntax
and semantics (ECMA-262 22.2, with Annex B's syntax without `u` / `v`), and nothing of the VM. It
takes a pattern's UTF-16 units and the flags `i m s u v` (`g y d` are `RegExp`'s: where a search
starts, what a match reports) and searches a subject given as Latin-1 bytes or UTF-16 units;
positions are code unit indices. `builtins/regexp_engine.rs` is the only code that runs it, and
the compiler (`crates/compiler`) validates a literal with its parser (`tsundere_regexp::validate`), so a
bad literal is an early error. `#![forbid(unsafe_code)]`; its one dependency is `memchr`.

**Pipeline.** `parse.rs` reads the pattern (code points with `u` / `v`, code units without) into
a tree whose nodes have the flags resolved: a character with `i` is already the set of the
characters Canonicalize makes equal to it, a class the set it matches (closed over case, then
inverted), `.` knows whether it takes line terminators, `^` / `$` whether they are the line's.
Resolving them while parsing is what makes the modifiers (`(?i:...)`, `(?-ms:...)`) work. A scan
before the parse counts the groups and collects the names: a decimal escape is a back reference
only when it names a group of the whole pattern (an octal or identity escape otherwise, Annex B),
and `\k<name>` may name a later group. Every early error is the parser's. `compile.rs` merges
adjacent one-character alternatives into a class (`(?:a|b)*` is `[ab]*`), emits the
instructions and decides how a search skips (below); `exec.rs` runs them.

**Instructions**: a backtracking machine with one position, the capture slots (two per group)
and registers after them, and an explicit backtrack stack, so no pattern or subject grows the
native stack while matching.

| instruction | |
|---|---|
| `One(o)`, `OneBack(o)` | one character, forward or backward (a lookbehind's body reads right to left). `o`: a unit, one of two units (a letter with `i`), a class (a 256-bit map for the Latin-1 units, sorted ranges above), any, any but a line terminator |
| `Str` | a run of literal units, forward |
| `Assert` | `^` and `$` of the input or of a line, `\b` and `\B` (with `u` / `v` and `i`, U+017F and U+212A are word characters) |
| `Jump`, `Split(a, b)` | `Split` goes on at `a` and, when that fails, at `b` from the same position |
| `SplitIf(a, b, g)` | a `Split` whose first branch can only start with a unit of a known set: elsewhere it goes straight to `b` and pushes nothing, so an alternation tries only the alternatives that can start where it is |
| `Save(k)`, `Reset(a, b)` | a capture's start or end; the captures of a loop's body, unset at each iteration (RepeatMatcher) |
| `Star`, `StarBack` | a loop over one character (`a*`, `[^"]*`, `.*?`, `\d{2,4}`): it consumes in a tight loop and, greedy, pushes one frame for all it took, giving back a position at a time, or straight to the last place of the unit the next instruction needs (`memrchr` on Latin-1) |
| `LoopInit`, `Loop`, `LoopEnd` | any other counted loop, with a counter register |
| `Mark`, `EmptyCheck` | an optional iteration that matched the empty string fails (RepeatMatcher) |
| `BackRef` | the text of the first of its groups that took part (several for a name of groups in different alternatives), forward or backward, compared by Canonicalize with `i` |
| `Look`, `LookEnd` | around a lookaround's body: a positive one keeps what the body captured and drops its choices (it is atomic); a negative one undoes the body and fails when the body matches |
| `Match` | |

Every write of a slot or register pushes the old value, so backtracking restores captures and
counters, and a failed attempt unwinds to a state with every capture unset: nothing is cleared
per position. The stack's frame is three words: a choice to resume, a value to restore, a `Star`'s
range or count, a negative lookaround's bottom.

**The three readings.** The interpreter is generic over how the subject is read and compiled
three times: `Latin1` reads a Latin-1 string's bytes in place (it is never widened); `Ucs2` reads
UTF-16 without `u` / `v`, every unit a character; `Utf16` reads it with `u` / `v`, a surrogate
pair one character, backward too, and a search never starts inside a pair. A literal astral
character compiles to its two units and a lone surrogate to a class, so a unit comparison is
right in every reading; a back reference with `u` / `v` compares characters (a capture of a lone
lead surrogate does not match half of a pair).

**Where a search tries.** A pattern that starts with `^` (not `m`) and a sticky search try one
position: a sticky attempt that fails reads no further. A pattern that starts with literal units
is searched for them (`memmem` on Latin-1), one whose first unit is of a known set for that unit
(`memchr` for up to three bytes, a bitmap otherwise); one that can match the empty string tries
every position.

**Bounds**, the deliberate departures from V8. `Regex::exec` takes the steps a search may make (a
step is a resumed choice) and reports their exhaustion as its result; the builtins give 100
million, about 0.9 s on the desktop (`(a+)+$` against 30 or 40 `a` and a `b`: 0.86 s), and raise
an `Error` ("Regular expression too complex"); V8 runs on. The backtrack stack holds at most 4 Mi
frames (48 MB): a search that needs more is exhausted too (`/^(?:(a)|b)*x/` on a million `a`;
`regexp-too-complex`). A pattern nests groups and classes at most 256 deep ("Regular expression
too large"; test262 nests 200): the parser and the compiler recurse, keeping their frames small
(the work on one node out of line), and the deepest pattern needs about 150 KB of native stack in
a release build (a test runs it on 192 KB), inside what the VM leaves a native.

**No allocation per search.** The capture slots and the backtrack stack live in a `Scratch` the
caller keeps; `regexp_engine.rs` keeps one in each compiled program (programs are shared by
pattern and flags, and a search runs no JS, so one is never used twice at once). The group
names are known when the pattern is compiled. The stack is emptied when a search ends, and one
that grew past 16 Ki frames is given back: a program is kept for as long as its pattern is in
the cache, and one search near the bounds must not leave 48 MB behind it. A match of up to seven groups is copied into the
builtins' `Match` without an allocation.

**Case.** Canonicalize without `u` / `v` is toUppercase, kept only when it is one unit and never
from a non-ASCII character to an ASCII one (`ß`, `ſ`, U+212A keep to themselves); with `u` / `v`
it is simple case folding. The tables hold each class of characters that Canonicalize makes
equal as a cycle (each member maps to the next), in runs of a common delta. A class with `i` is
closed over case when it is compiled, a character with `i` becomes its class, and only a back
reference compares at run time, walking a class of at most four. With `v` and `i` the operands of
a complement or a set operation are folded first (MaybeSimpleCaseFolding) and a complement is
taken among the characters folding leaves alone, as the spec has it. One departure from its
letter: a lone General_Category value (`\p{Lu}`) is folded like every other property; the step
of 22.2.2.9 for it returns the set unfolded, which shows only under `v` and `i` through a
complement or a set operation (`/\P{Lu}/vi` would match `a`). V8 folds it, as the spec does
`\p{gc=Lu}`; test262 has no test of it.

**Unicode data.** `gen/tables.ts` reads the Unicode Character Database 17.0.0 (test262's
version) and writes `src/tables.rs`: the General_Category values (groups too), the scripts
(Script and Script_Extensions), the 53 binary properties of ECMA-262's table, the properties of
strings of `v`, simple case folding and the case classes with and without `u`. Sets are
LEB128-coded ranges, case is runs; about 108 KB of data. Names and aliases are exactly the
spec's, with no loose matching.

**Not supported**: no part of the spec's syntax is left out (duplicate names in different
alternatives, lookbehind, modifiers, `v`'s set operations, `\q{}` and properties of strings are
in); the semantics depart in the bounds and in the folding of a lone General_Category value
above. The builtins have no legacy statics (`RegExp.$1`) and no `RegExp.escape`.

**Tested**: `tests/matching.rs` (rows of node's answers, each on a Latin-1 and a wide subject),
the test net's `regexp-*` cases, test262 (the one change against regress: a group name with a
literal astral character, now accepted), and `tests/differential.rs` against regress (the
published crate, a dev-dependency only) on seeded random patterns and subjects, under a memory
cap. Over 1,060,008 pairs (seeds 1 to 5) every divergence was a known departure of regress from
the spec, attributed by taking the feature away (`fold`: U+017F, U+212A and U+1E9E with `i`;
the empty string of `\q{a|}`; a back reference across half a pair; a back reference inside its
own group; `\uD83D\u{...}` refused; an escaped pair without `u` joined), and node gave this
engine's answer on all but four, where V8 is the one off the spec (a `u` / `v` search started
inside a surrogate pair; `\p{ASCII}` under `/vi` not matching U+212A). The generator leaves out
`v` with `i` on set operations and the nested nullable loops regress never ends on.

**Measured** (x64): `bench/regexp.js` 162 ms with regress, 102 ms with this engine (QuickJS
168 ms). The engine's part of the sticky tokenizer's `exec` is 16 ns a token (31 before
`SplitIf`); the rest of the 220 ns a call is the builtins' result array and its substrings, so
`exec` loops are still behind QuickJS (`tokenizeSticky` 55 against 42 ms) while `test`,
`replace`, `split` and `match` are well ahead. The binary is 3.48 MB with regress, 3.12 MB with
this engine.

## Classes and objects

- **`Object.prototype` is the root.** Plain objects (an object literal's shape is rebased onto
  the realm's when its module is linked, `Proto::literals_in_realm`), arrays, functions (through
  `Function.prototype`), a class's prototype without `extends`, an ordinary function's
  `prototype` and the realm's other prototypes inherit from it, so its methods and the
  conversions' defaults are found as in JS (a realm without it, an embedder's, leaves them
  without). Enumerability is one mechanism, the shape's `HIDDEN` flag: what a builtin's table
  defines (a builtin class's statics are own properties of its constructor), a class's methods
  and accessors, a prototype's `constructor`, a constructor's `prototype` and an error's
  `message` are hidden; `own.rs` gives the keys in JS's order to `Object.keys` & co.,
  `JSON.stringify`, spread, rest patterns and `for..in` (where a hidden key still shadows).
- **Functions are objects.** Every kind (closure, native, bound) has its own properties in an
  overflow array right after its shape, where a plain object has its own (`object::Closure`), and
  shapes from roots of its own whose prototype is `Function.prototype` (`call`, `apply`, `bind`) or
  a parent class. `length` and `name` are read from the function, read-only; `name` is the declared
  name or the binding / property the function was defined into. A constructor's `prototype` (a
  plain object whose `constructor` is the function, both hidden) is made the first time something
  needs it (`func.rs`). A named function expression sees its own name (`LoadCallee`).
- **Arrays carry names the same way** (a match result's `index`, `input`, `groups`):
  `object::Array` has the overflow array at the offset every kind has it, its shapes are children
  of the array shape with no inline slots, and `length` and the elements stay outside the shape.
  The cell grew from 32 to 48 bytes; `array`, `nbody`, `table`, `parser` and a loop making a
  million arrays stayed within 1%.
- **Accessors live in the shapes.** A slot's flags (`shape::ACCESSOR`, `HIDDEN`, `READONLY`,
  `FIXED`) are part of its shape, so a cache that proves a shape proves the slot is data; the slot
  of an accessor holds a getter / setter pair (`object::Accessor`, tagged like a closure cell so
  no generic path takes it for a value). A write that adds a property looks up the prototype chain
  for a setter or a read-only property it must not shadow only once some shape has ever had
  either (`Runtime::accessors`). Defining (a literal's properties after its plain prefix, class
  members, fields) never runs a setter (`DefProp`), and is refused as JS refuses it over a
  property that is not configurable or on an object that is not extensible. `delete` moves an
  object to the shape without the property (`Shape::without`); one that is not configurable is a
  TypeError.
- **Attributes, closed objects, prototypes set** (`descriptor.rs`, `closing.rs`; the statics are
  `builtins/object_define.rs` and `reflect.rs`). `defineProperty` follows
  ValidateAndApplyPropertyDescriptor on the slot's flags. What has no slot is described as JS
  describes it: a string's units and `length`, an array's elements and `length`, a typed array's
  elements, a function's `length` and `name` (made slots when they are defined, or the function is
  closed) and a native constructor's `prototype`. `preventExtensions` / `seal` / `freeze` move a
  tree shape to a transition of its own (not extensible, the slots `FIXED`, frozen ones also
  `READONLY`); `setPrototypeOf` to the same layout over the new prototype's root, the count on the
  old prototype moved to the new one. Both change the shape, so every cache keyed by the old one
  stops matching, and for a prototype the epoch moves (`shape.rs`, "Closed objects", "Prototypes
  changed"). A proxy is its target for all of it, with no trap. An array cannot be closed, nor its
  `length` made read-only, nor an element given other attributes (`unsupported`, the skip-marked
  `obj-freeze-array`): `SetElem`'s fast path writes without asking.
- **Conversions run JS.** ToPrimitive is `string/primitive.rs`; each conversion that can meet an
  object takes a `Js` (`js.rs`): the VM and the first free register-stack slot, found from the
  frame (`base + nregs`) in an opcode's slow path and from the native record in `Cx`. The fast
  paths never build one: each numeric fast path returns `None` for a non-number and only that
  branch calls the slow path and tests for an exception (`numbers.rs`); a swapped comparison
  (`a > b` as `b < a`) carries C = 1 so that the conversions keep the source's order.
- **`new` is a call.** `New` makes the object (its prototype the new target's `prototype`, its
  inline slots what the constructor's `Proto` expects, the root shape cached there) and enters
  the constructor's frame; the constructor returns to `NewEnd`, which keeps the object unless an
  object was returned. The new target travels in the window's `this` slot, then in the VM to the
  constructor's first instruction (`NewTarget`). A derived constructor gets no object: `super(...)`
  is a `New` of the parent (`LoadCallee` of its prototype) with the frame's new target, binding
  `this` (undefined until then, checked by `CheckThis` and `DerivedRet`). Fields run after the
  object exists (a base class's at the start of its constructor, a derived one's right after
  `super(...)` returns), in the constructor's own code where that means the same: no initialiser
  names anything the constructor declares, reads `new.target` or `arguments` or calls `super(...)`,
  and a derived constructor calls `super(...)` in its own code, not in an arrow. Otherwise they run
  in a function of the class's (`%init`) called there (`class.rs`, `inline_fields`). A public
  field under a name is defined by `DefField`, whose cache (the shape an add leads to, proved by
  the receiver's shape alone: a definition looks nothing up the chain) makes the definition of
  every `new` after the first a compare and a store. A derived class's implicit constructor
  is skipped by `New` when it has no fields (`FORWARD`), and is `constructor(...args) {
  super(...args); }` when it has (a rest parameter, a spread `super`: `NewSpread`, which keeps
  `New`'s protocol). Measured on `new` of small classes (5 million, x64): fields `x; y; z;` written
  by the constructor 60 ns before (a call of `%init`, three uncached definitions) and 33 after, the
  same class without field declarations 29; four fields with literal initialisers 66 and 30; a
  derived class with fields whose parent has one, 88 and 59. Bound functions (`object::Bound`) are called and constructed nested
  (`func::call_bound`, `construct_at`).
- **Private names** (`compile/private.rs`, `interp/private.rs`). A private name is a symbol no
  program can spell, made each time its class is evaluated (`NewPriv`), so two evaluations of
  one class body have different names; its description (`#x`) shows only in messages. The class
  keeps it in a hidden binding of its scope, which its functions capture as they capture
  `%home`; a class that runs once (module code outside any loop) keeps it in a module slot,
  which its functions read directly and which no register limit bounds (a class of 300 names).
  - *A field* is an own hidden property under its name, added by `DefPriv` (in `%init`, or in
    the statics' function) and then read and written in place, so shapes and caches serve it as
    any property. The rest follows from the key being internal (`rt::is_internal_key`), the rule
    `WeakMap` entries already had: no listing, copy, spread or JSON shows it, closing leaves its
    flags alone and `isFrozen` does not count it, and a closed object still takes one. What is
    the private opcodes' own: the name is looked up on the object itself and nowhere else (a
    proxy's own too, with no trap: a proxy keeps it in the overflow array every kind has), a
    name the object lacks is a TypeError for a read and for a write (which never adds it), a
    second add is a TypeError (a base constructor that returns one object twice), and a field
    is always writable.
  - *Methods and accessors* are not stored per object: the class keeps the functions in hidden
    bindings, and its instances get one more private name, the class's brand, first thing in
    `%init` (so a class with private methods has an `%init`, and a derived one is never
    `FORWARD`). `o.#m` is `CheckPriv` of the brand, then the binding; `o.#a` the check, then a
    call of the getter; a write to a method, or to an accessor without a setter, throws after
    the check. A static member is the same on the constructor, with a brand of its own added
    before the static fields run. `#x in o` is `HasPriv` with the name or the brand.
  - *Scope*: the compiler keeps the class bodies being compiled as a stack
    (`Compiler::privates`); `#x` is the innermost one's that declares it, the heritage is
    compiled before its class's names exist, and a binding is named after its class's number so
    that an inner class cannot shadow it by accident. A pass over the module before anything is
    compiled finds the early errors, which SWC's parser leaves: a name no class declares, one
    declared twice (but a getter and its setter), `#constructor`, one that is no identifier
    (`#\u0000`), the `#` itself written as an escape, `delete o.#x`, and `#x` anywhere but
    before `in` or after `.`.
  - *Cost*: `GetPriv`, `SetPriv` and `CheckPriv` cache the receiver's shape and the key in the
    words after them (one instruction runs for every evaluation of its class, each with names of
    its own); a site that meets a second shape asks the shared cache (`poly.rs`) as an own slot
    of (shape, key). `this.#x` is two instructions where `this.x` is one (the name's binding,
    then `GetPriv`, which compares the key as well as the shape): a loop that reads and writes
    `this.x` 10 million times takes 47 ms, `this.#x` 66 ms (x64); a call of a method that
    increments a field 104 ms public, 140 private; a read at a site that meets four shapes 174
    and 193; making an instance with one field costs the same either way. Every evaluation of a
    class with private names makes symbols that are never freed and new shapes for its
    instances, as a `WeakMap` does. Code without private names: the benchmarks within noise
    (interleaved against the branch point, two rounds of five), but the loop dispatcher's
    `intloop`, 12% slower: six more bodies in its one function ("7. Dispatch"); without the
    three fast paths half of that comes back.
- **The cycles the engine makes are released at exit.** A shape counts nothing; an object of a
  `counted` root holds a count on its prototype. A function and its `prototype` point at each
  other, and a class's methods and constructor capture the cells that hold it: each pair is
  registered with a count (`func::register`) and taken apart when the VM is dropped (their
  properties and the constructor's captured variables cleared). Cycles the program makes (an
  object that holds itself, a closure stored on the object its `this` is) are still leaks.
- **Cost**: the five benchmarks moved by -4% to +2.5% against the previous commit (interleaved, 10
  to 20 rounds, also with every function aligned to 64 bytes; `array` +0.6% at 20 rounds, the rest
  faster or level). A loop that makes a 3-field class instance and calls two methods on it takes
  1.6x the time of the same loop on object literals and functions (a frame, `New` /
  `NewEnd` / `NewTarget`, three cached adds, where a literal is one `NewObj`). Merged with the
  rest of the language and the builtins, against that side alone (interleaved, 10 rounds, every
  function aligned to 64 bytes): the five benchmarks within 1% but `fib` (-5%, +6% unaligned:
  placement); loops of `Array.isArray`, `Math.sqrt`, `push` and property reads within 1%; the
  typed programs, interpreted and compiled, within 2%. What costs more: `indexOf(x)` in a loop
  +2.6% (an omitted argument's ToNumber), `"ab".charCodeAt(1)` +2% (a primitive's method read
  sees accessors), `{}` +8% (its spare inline slot, which makes its first add cached: `{}` then
  one add is 3x faster).
- **Typed code** is untouched: every new expression form is dynamic in the checker, and a method,
  accessor or constructor cannot declare typed parameters, a class field no typed annotation.
- Computed field names are converted where the class is evaluated, in order with the computed
  method keys, each kept in a hidden binding of the class scope (`%key<pos>`) that the field's
  function reads. `super(...)` in an arrow of a derived constructor constructs the prototype of
  the constructor (`SuperBase` of `%shome`) with the constructor's new target, which an arrow
  that needs it (`super(...)`, `new.target`) finds in a cell (`Captures` names it `%nt`);
  `new.target` in a method is undefined. An object literal whose methods read `super` is their
  home object, in a hidden binding (`%home<pos>`) stored once the literal is made. A write
  through `super` (`=`, `op=`, `++`, the logical assignments, a pattern's target) takes its
  base when the reference is made (`SuperBase`), reads with `GetRecv` (which converts a key
  register once, in place) and writes with `SetRecv`: OrdinarySet with `this` as the receiver
  (`descriptor::set_with_receiver`, also `Reflect.set`'s). `__proto__: v` in a literal sets the
  prototype (`DefProp` mode 16). A derived constructor's check of what it returns
  (`DerivedRet`) lies outside the ranges of its own tries: it is [[Construct]]'s, after the body.
- Not supported (a compile error): decorators, parameter properties, generator / async
  methods; `delete` of an array's element or `length`, of a function's `length` /
  `name`, an inherited `__proto__` (Object.prototype's accessor, which the realm leaves out:
  `Object.setPrototypeOf` is the way), closing an array, each `unsupported`.
- Known differences from JS, each a skip-marked case: an own accessor, a conversion's method, a
  bound function and `call` / `apply` run nested on the native stack, so a recursion through
  them stops at about 350 levels (an inherited getter or setter is a frame like a call's)
  (`class-nested-depth`); an arrow stored on the object its `this` is leaks (`this-arrows-stored`,
  stats only).

## The bytecode verifier

Bytecode becomes input from outside the process ("Where the compiler runs"), and the interpreter
trusts it completely: registers indexed by operands without a bound, constants read as numbers,
typed opcodes reading raw doubles, a cell's pointer taken from a register. `verify::verify(&module)`
proves, before a module runs, everything the handlers assume, so that no module it accepts makes
the interpreter read or write memory it should not. It is a safe function; `TSUN_VERIFY=1` makes
every module the VM loads go through it (a rejected one ends the process with the reason), `tsun-dev
verify <file>` compiles and verifies, and the test net runs every case with it (the `verify`
executor), so the net proves on every run that it accepts what the compiler emits. Where a
property is hard to prove exactly it rejects.

The contract, every assumption a handler makes and how it is established, is the module comment
of `crates/core/src/verify.rs`. In short:

- **Structure** (`verify/structure.rs`, every instruction, reachable or not, since the VM walks a
  function's code from word 0 when it loads it): real opcodes, whole instructions, operand fields
  by the opcode's form (`opcode::Form`, a column of `for_each_op!` the disassembler decodes by
  too), registers below `nregs`, constants, slots, functions and captured variables in range,
  atoms the runtime has, `NewObj`'s shape one of the compiler's literal shapes with a value for
  each key, inline caches empty and property instructions in their generic form (the cached forms
  trust their words), no `Halt` / `GetterEnd` / `SetterEnd` (the VM's own code), jumps and
  handlers on instructions, a header whose numbers the call and frame rules can use, constants a
  literal could be (a NaN only a canonical one: a positive NaN with a payload is a double that
  `-x` turns into an object pointer), array templates of numbers and primitives only (`NewArrK`
  copies them without a count).
- **Registers** (`verify/flow.rs`, `flow/rules.rs`, `flow/values.rs`): a forward dataflow over the
  reachable code, along fall-through, jumps, the exception edge into the first handler that
  covers an instruction (with the state it can raise in) and a generator's resumption. Each
  register has a kind (`verify/kind.rs`): a value a program may see, an `f64`, an `i32`, a cell
  of one of those, an iterator's two registers, a `for..in`'s keys and position, a new array or
  object, a typed function, a class constructor just made, or nothing. Every read is checked
  against the kind its handler assumes: a register is written before it is read; a cell is read
  as a cell and a value never is one; the typed opcodes' operands are doubles / int32s on every
  path (re-derived from the bytecode alone: typed opcodes, typed constants, the gates, typed
  cells, slots, parameters and results); an iterator's pair is the one `IterInit` made; a spread
  call's argument list is an array the code made. Calls clobber everything above their window
  (§8's frame rule, as a property of the caller), a suspension keeps only its live registers,
  `Yield` / `Resume` run only in a frame a generator resumed. The rules are one exhaustive match:
  an opcode added without its rules does not compile.
- **Module**: `main` captures nothing and is no generator; a closure's captured cells are learned
  from the instructions that make it (all must agree), so functions are verified from `main`
  outwards; a function no reachable instruction makes a closure of never runs (structure only).

A guarded instruction (`GetFieldF` ... `SetFieldW`, `GetFieldV`, and the element instructions of
"Dense arrays": `GetElemF` ... `SetTypedW`, `GetLenW`) has the kind of its register by its
opcode, its miss is a jump (an index is any value: the guard tests it); the slot it reads is proved at run time by its guard's fill, as a
property cache's is, and a struct class's field list (`Proto::struct_fields`) is checked with the
function's header: a base class's constructor, at most 32 fields of distinct names, each `F64` or
`I32`.

What the bytecode did not say, and the verifier needs (the compiler knew it): the type a captured
variable's cell holds (`NewCell`'s B: a typed cell is made holding a zero of its type, which the
VM now does itself); a typed function's signature (`Proto::sig`: what its parameters hold on
entry, what it returns; its closure is no value, so every call of it is a direct one the verifier
checks against the signature); what a module slot holds (`Module::slot_types`: a typed slot starts,
and after its context is freed ends, as a zero of its type; a typed function's slot holds only its
closure). What the bytecode cannot say is tested where it is used, on cold paths: `new`'s new target
is a constructor (`new F()`'s `NewSelf` copies the callee there; one compare when it is the callee),
`DefProp`'s receiver is an object (fields are defined on `this`), `GetSuper`'s home object is one, and a
private opcode's name is a private symbol whose member is a data property (names live in cells
and slots, whose content the verifier does not follow that far).

What it trusts, the residual risk: a string constant's pointer (`Proto::new`'s contract; a file
format gives constants as data and the loader makes the cells), and atoms and literal shapes
being this process's (checked against the runtime's tables; a file names them through tables of
the module that the loader interns and builds). A loop counter's proved step (`AddIW`) that
overflows ends the program (`int_overflow`), as before: no memory is at stake.

**Checked to accept what the compiler emits**: the net (the `verify` executor), test262 (31,309
tests pass with verification and without, every outcome the same; its first run found the one
false rejection, an async function that reads `new.target`), the 605 example bundles (all end as
in node with it), the desktop host's launcher bundle and three game and project bundles of 1.6
to 5.9 MB.

**Cost.** Verification is linear in the code but for the dataflow's few passes over a function's
blocks (x64, minimum of 5; compile is parse and compile together):

| program | source | words | compile | verify |
|---|---|---|---|---|
| the desktop host's `initial.js` | 450 KB | 69,316 | 32.7 ms | 2.5 ms |
| the largest of the 605 example bundles | 466 KB | 73,591 | 27.0 ms | 2.6 ms |
| a project's bundle | 1.6 MB | 221,067 | 127 ms | 8.1 ms |
| NinjaLab | 3.3 MB | 452,286 | 168 ms | 13.2 ms |
| fps-demo | 5.9 MB | 608,226 | 430 ms | 17.7 ms |

So 4–10% of compiling, about 30 ns a word; on a device that loads bytecode the parse and compile
are not paid at all, and verification is what loading costs on top of reading the file. With
verification off nothing runs that did not: the interpreter's changes are `NewCell` reading its
type (a table load), one compare in `new` and tests on the cold paths above. The benchmarks,
interleaved against the branch point (minimum of 15 runs): every program within 3%, `classes`
+0.5%, the typed programs within 1%.

**The fuzzer** (`tests/verify-fuzz.ts`, the `fuzz` build): every case of the net compiled, one
random change at a time applied to its bytecode (an operand, an opcode, an AUX word, a jump, two
instructions swapped, the code cut, the header's numbers, a handler, a captured variable's
descriptor, a constant's kind, an array template's value, a slot's type, a signature), verified, and every change the
verifier accepts run in a process of its own under a time limit and `TSUN_MAX_MB`. A run that
crashes is a hole. The first run, 341,000 changes of 341 cases: 237,624 rejected, 103,376 run,
75 crashes, all one hole: the new target of `new` (the callee, copied into the window's `this`
slot) made a number, which a native constructor read as an object. Bytecode cannot say that a
register is a copy of another, so `construct` tests it (a TypeError; one compare when it is the
callee). The same 341,000 changes after it: no crash (75,903 runs end normally, 19,507 with an
uncaught exception, 4,931 at the engine's own fatal exit, 2,834 at the time limit, 201 at the
memory limit). The fuzzer was checked against itself: with one rule of the verifier turned off
in a throwaway build, the same changes on a few related cases crash the engine 10 times (typed
operands), 43 (cells), 3 (canonical NaNs), 29 (registers above a call window); with "a value is
never a cell or a pair's state" off, none on the iterator cases (those reads end at the engine's
orderly fatal): a fuzzer finds what a rule's absence lets through, not every such thing.

## The bytecode file

A compiled module as bytes (`crates/core/src/bytecode.rs`: `write`, `read`; the layout is its
module comment). `tsun-dev compile app.js -o app.tsb` writes one; `tsun-dev run`, `dis` and `verify` take
one in place of a script; the C API's `tsun_eval` loads bytes that are one (they start with a 0
byte, as no source does) and `tsun_compile` makes one without a VM, for a host that keeps a
cache next to the source.

**The preamble.** The `//` comment lines a script starts with (and the empty lines after them)
are not compiled: they are kept in the file as text, right after its three leading words, and the
rest of the script is the module. A bundler's header is such lines, and a host reads a program's
header before it runs anything of it: with the preamble it reads it off the bytecode file
(`tsundere_vm::file::preamble`, `tsun_bytecode_preamble`) and never needs the script, even when the file is of
another version of the engine and will be refused. A tool that rewrites the header (a deploy
that stamps its date) replaces the preamble (`tsundere_vm::file::with_preamble`) and compiles nothing. A
position's line counts the preamble's lines, so a stack names the lines of the whole script
whatever the preamble is; compiling the rest alone and putting the header in afterwards gives
the same bytes as compiling the whole script (`crates/vm/tests/bytecode.rs`), which is what
lets a bundler make the file before its caller has written the header.

What a module holds that is one process's is data in the file, made again by the reader:

- A property name is an index into the file's texts, interned when read; a string constant an
  index too, a string cell made when read (once for the file, each function counting it). A
  text is its UTF-16 code units, one byte each when none is above 255, so any bytes are a text
  and a lone surrogate survives. Names, string constants, keys and the names of functions and
  slots with the same units are one text.
- An object literal's shape is an index into the file's key lists (inline slots, keys); the
  reader builds the shape, within the compiler's bounds (60 keys and slots, no key twice).
- A module slot is known by its name. The file says how many of its first slots are globals;
  the reader finds each in the realm's list and moves the slot operands when the lists differ.
  A file compiled before a global was added to the engine loads; one that names a global the
  engine lacks is refused by that name.
- The words of an inline cache are empty in every file and left out of it. Only a module that
  has not run can be written (`write` verifies it first; the verifier refuses a filled cache).
- The debug information goes along, as the file's last part (the debug section, below): an
  error's `stack` reads the same from a file.

The header carries the layout's version and a fingerprint of the opcode table (every opcode's
name, length and form, hashed): a file of another table is refused as another version, with an
error of its own, so a host falls back to the source and writes the file again. Nobody has to
remember to bump a number when an opcode is added.

`read` trusts nothing: a number is read within its bound (a varint in more bytes than it
needs is refused, so each number has one form), a count is checked against what is left of the
file before memory is reserved for it, an index against its table, and the module goes through
the verifier before the caller sees it. With names, strings and shapes made by the reader, the
verifier's "trusted" list is empty for a file: what a damaged or hostile file can do is be
refused, or be another valid program. No part of a file is named twice where that would make
values it does not hold: an array template is one function's (a template named by many would
make a file of a megabyte ask for gigabytes).

**The layout (version 4).** In memory the code is 32-bit words; in the file everything after the
preamble is varints (LEB128, zigzag for signed numbers), and an instruction is its opcode's byte
and only the fields its form uses (`opcode::form`): a register, a count or a mode one byte, Bx
and the AUX words varints (a name as its text index, a literal's shape as its index, the function
of a closure as its distance back from the function it is made in), an inline cache nothing. A
field the form does not use must be 0 in memory (the writer refuses a module where it is not),
so a module read back writes the same bytes; a return's register count, which the verifier
requires to be the frame's, is not written either. The instructions of the whole file are three
streams, the opcodes, the operands that are a byte and the varints, after the functions'
records: kinds of bytes apart compress better (below). The constants are one table for the file,
deduplicated (a string by its text), and each function lists its own by index, each from the
one before; an int32 is a varint, another number its 8 bytes. The 128 texts, constants and
shapes a file names most come first in their tables, so that their indices are a byte; the rest
keep the order the file first names them in. The array templates are one table of numbers in
the functions' order: an int32 a varint, a decimal of a few digits `m / 10^e` (its mantissa and
exponent) when that division gives exactly the double's bits, which it does for the decimal a
double was parsed from (both are doubles exactly: the division is correctly rounded, as the
parse is); a template whose numbers all have at most `E` digits is its mantissas at one
exponent, or their differences, whichever is shorter. -0, NaN and the infinities keep their 8
bytes. (Layout 5 moved the positions to the debug section: "Positions in the sources", below;
layout 6 gives a function's record a struct class's fields, and the struct field instructions their
name and miss: "Struct classes"; layout 7 has the instructions of "Dense arrays" and `DefField`.)

Checked: the net's `bytecode` executor (`TSUN_BYTECODE=1`: every script written to a file and
read back before it runs), test262 the same way (layout 3: 32,683 pass from the source, 32,682
through a file, every other outcome the same; the one is a test whose `//` line before a `#!` is
a SyntaxError, a line the preamble takes out of the script, and was so at layout 2 too; layout 4:
33,104 and 33,103, the same one), the
605 bundles (layout 2; at layout 3 the game bundle below, with a stand-in host, ends the same
from its file as from its source), `bun tests/capi.ts` (contexts loading the file and the source
in turn, counts balanced), and `crates/compiler/tests/bytecode.rs`: a module read back is the module
written and writes the same bytes, a program of tables (decimals, integers past int32, random
doubles as the shortest text of each, -0, the infinities) bit for bit; slots move for another
list of globals; every prefix of a file, 30,000 damaged copies of a program and 10,000 of a file
of tables are refused or verified, none panics (4,933 and 4,799 of them verify). The template
codec on its own (`bytecode.rs`'s tests): 100,000 random doubles, the denormals, the extremes,
the two NaNs a constant may be and decimals of 1 to 17 digits at every exponent come back bit
for bit in each form.

**Sizes.** A game bundle (607 KB of minified JS, 1,262 functions; `gzip -9` 225 KB, `brotli -q 11`
184 KB), its file:

| | raw | gzip -9 | brotli -q 11 | load (and verify) | words |
|---|---|---|---|---|---|
| layout 2 | 1,309,537 | 432,034 | 321,761 | 10.6 ms (8.0) | 271,876 |
| with `NewArrK` | 1,064,013 | 383,390 | 289,817 | 6.1 ms (3.9) | 115,959 |
| layout 3 | 426,484 | 266,459 | 231,011 | 6.5 ms (3.8) | 115,959 |
| layout 4 | 396,388 | 253,791 | 220,571 | 5.9 ms (3.4) | 107,825 |

Compiling the source takes 70 ms. Of the file, 160 KB are the 79,147 numbers of its templates
(127 KB under gzip, where the 392 KB of the same tables' text are 146 KB), 194 KB the code
(53,678 instructions: 54 KB of opcodes, 98 KB of byte operands, 41 KB of varints) and 34 KB the
functions' records. The code is what stays larger than the source under a compressor: the JS
without its tables is 214 KB and 77 KB under gzip, and the code and tables of the same program
are 148 KB under gzip. Written in each function's record instead of as three streams the file is
the same size and 276 KB under gzip (237 KB brotli); a fourth stream for the names would gain
0.5 % more, a stream per operand field loses 1 %.

Layout 4 is as much smaller code as a smaller file. The compiler: a return of undefined is one
instruction (`RetUndef`), and a function whose end cannot be reached has no implicit one; a
minifier's `!0`, `!1`, `void 0` are constants (a load, a jump or none, a compare against the
constant); `a && b()`, `a ? b() : c()`, `a?.b()` and a comma as statements are control flow with
no value made; a comparison as a value is written false first, and decides `&&` / `||` with its
own jumps; an element at a constant index is one instruction (`GetElemI`); `return a ? b : c`
returns from each branch; `new F()` copies its callee to the new target itself (`NewSelf`); a
statement whose instructions can neither raise nor call has no position (a stack never names
them). The file: the 128 texts, constants and shapes a file names most have one-byte indices; a
closure's function is its distance back, a return's register count is not written, a function's
constants and its first position are differences. On a smaller game, 142 KB of minified JS
(1,271 functions; `gzip -9` 47 KB, `brotli -q 11` 41 KB), the file went from 191,510 bytes
(91,740 under gzip, 82,618 under brotli) to 167,371 (82,281, 74,546), its 35,788 instructions to
29,616 (the most of them `LoadPrim`: 3,537 to 1,056); loading it takes 3.5 ms (2.1 of them
verifying) where it took 3.9 (2.4). Writing a file takes the time it did (the writer counts in
a first pass), and the benchmarks run as fast as before (interleaved, minimum of 15: from 4.8 %
faster to 0.8 % slower, which two copies of one binary measure apart as well).

**Positions in the sources (layout 5).** A bundler hands its final tree over, the one it prints
(chisel: after linking and minifying; for a bundle with declared types a minification of its own,
"Types from a bundler"), with the source map its spans belong to and the real
names of its functions, and `compile_tree` compiles it (`tsundere_vm::bundler::bytecode_tree`); the text is not
parsed again. Compiling a script (`compile`) parses it and runs the same compiler, its one source
the script. What a stack needs is then the program's own files:

- **A position is a source, a line and a column** (`trace::Pos`; the column in bytes, from 1),
  found through the source map when a function is finished, for the statements a stack can name
  (a file's line starts, the file of the position before tried first). A module has a list of
  sources, the files in the order its positions first name them; a script's is marked as the
  script, and only its lines count a file's preamble. A node the bundler or its minifier made has
  a dummy span and takes the position before it.
- **What a minifier joined keeps its places.** `a(); b();` becomes `a(), b()`, `if (x) { a(); b(); }`
  becomes `x && (a(), b())`, `if (x) return a(); return b();` becomes `return x ? a() : b()`: each
  part of a comma expression, the branch of `&&`, `||`, `??` or `?:` whose value is dropped or
  returned, and an arrow's expression body has a position of its own, so a frame names the
  statement it is in, not the first of those joined. The text path does the same (the same
  stacks for one file); on the drift bundle it is 3,719 positions where the statements alone are
  2,200, the text path's debug section 15,648 bytes for 11,137 (7,018 and 4,721 under brotli).
- **A function shows its real name**: `at Player.update (/src/player.ts:42:7)` for what runs as
  `t`. chisel collects the names from the modules as they were written (a declaration's name,
  `Class.method`, `get Class.x`, `Class.constructor`, a variable's name for a function it is
  given, an object's key) by where each function's node starts, which the minifier keeps: in both
  bundles below every function of the minified tree has the span it was parsed with, and 89 % and
  88 % of them a real name (1,080 of 1,204, 1,031 of 1,169; the rest are callbacks with no name).
  The `name` property stays the tree's.
- **The debug section** holds the sources, the positions and the real names, the file's last
  part with texts of its own (`bytecode.rs`, its layout and the measurements behind it): cut off,
  or never written (`write`'s `debug`), the file loads the same and a stack names each frame by
  its function's index and the instruction, `at t (#12+34)`, which the section decodes.

The tree and its text are one program. The two bundles compiled from the tree and from the text
chisel prints of it have the same functions, instruction for instruction, but where the
minifier's tree holds a number its text spells as a division (`1/0`, `0/0`, `-1/0`: a constant
in the tree, so an array of them is a template) and where it nests `a || (b || c)`, which the text
reads back as `(a || b) || c` (the same values; a jump lands one `JmpIf` further). The net's `tree`
executor compiles every case through `tsundere_vm::bundler::bytecode_tree` from its parsed tree, with the same
output, stacks included (`exc-stack-positions.js` prints every frame's line and column); the
real names and several sources are `crates/vm/tests/bytecode.rs` and
`crates/compiler/tests/bytecode.rs`.

Sizes, layout 4 from the text (chisel's `main`, class names mangled) against layout 5 from the
tree (class names kept, below), raw / `gzip -9 -n` / `brotli -q 11`:

| | drift (1,271 functions) | Ermine (1,262 functions) |
|---|---|---|
| layout 4, from the text | 169,745 / 82,893 / 75,341 | 396,390 / 253,793 / 220,701 |
| layout 5, from the tree | 184,547 / 89,995 / 80,506 | 414,193 / 263,455 / 227,332 |
| the same without the debug section | 163,618 / 78,381 / 70,609 | 388,240 / 248,139 / 213,830 |
| the debug section | 20,929 / 11,237 / 10,175 | 25,953 / 14,832 / 13,555 |

The module without its positions is 6 and 8 KB smaller than layout 4's whole file (5 and 7 KB
under brotli); the debug section is 13 % of the file under brotli (drift) and 6 % (Ermine).
Keeping class names makes the bundles' code 1,209 and 1,060 bytes longer (143,051 to 144,260 and
606,760 to 607,820; 293 and 384 bytes under gzip, 268 and 453 under brotli).

Against layout 4 from the same text (the bundles with their class names), the text path's file
is 5.4 % and 3.0 % larger (3.8 % and 1.9 % under brotli: the positions of what a minifier joined,
and a byte more per position), the tree's without its debug section 3.8 % and 2.2 % smaller (6.3 %
and 3.2 % under brotli).

A stack from the drift game (a throw added to a copy of its `lang.ts`, caught at the top of its
`entry.ts`), from layout 4's text, then from the tree, then from the tree's file without the
section:

```text
    at sG (app.js:6:138249)            at $ (/lang.ts:18:28)            at sK (#1256+6)
    at app.js:6:138334                 at /entry.ts:30:7                at #1270+4463
```

Checked: the net with the `tree` executor (454 cases, every executor), `cargo test` (a tree of
two files with real names, a statement of another file inlined, a file read back the same, the
section cut off, every prefix of a file refused but the module without its section), test262 the
same 33,104 passes as before, test for test; `tsun-dev verify` takes both bundles' files. The
benchmarks run as before (interleaved against the branch point, minimum of 15: from 3.2 % faster
to 2.9 % slower, 0.8 % and 1.8 % for the two slowest at 25 runs). A function's positions take 16
bytes each in memory where they took 8 (a source, a line and a column for an offset): 57 KB for
drift's 3,585.

Open: a build of the C API without the compiler (`tsundere-compiler` and SWC out of the runtime
binary), which is what a device that only loads files links.

Found on the way, by reading the handlers: `new` of a native or bound constructor left the
register its result goes to unwritten when the constructor returned no object (every builtin
returns one today; the next might not), so the program would have read whatever the register
held before, a dead temporary or a call window's return address; a positive NaN with a payload
is a valid double that `-x` turns into an object pointer, so a constant may be no such NaN; the
private-name opcodes took their name register for a private symbol and what they found for a data
property, which a public key (undefined's bits are `length`'s atom) breaks: an accessor's pair
overwritten by a value.
