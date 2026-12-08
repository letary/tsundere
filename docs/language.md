# The language

What of TypeScript and JavaScript the engine runs, where it differs from the standard, and the
typed subset it compiles to unboxed numbers.

The authoritative list of what is left out, what throws and why is
[`crates/vm/src/limits.rs`](../crates/vm/src/limits.rs) (in the crate's documentation:
[`tsundere_vm::limits`](https://docs.rs/tsundere-vm/latest/tsundere_vm/limits/)). This page
summarises it; where the two disagree, `limits.rs` is right and this page is a bug.

## A program

- **One script.** A source whose name ends in `.ts` is parsed as TypeScript, any other as
  JavaScript (SWC; `crates/compiler/src/compile/mod.rs`). There are no modules: `import`,
  `export`, `import()`, `import.meta` and top-level `await` are compile errors. A bundler links
  the program first (an IIFE bundle, or its SWC tree through the `bundler` feature: "Types from a
  bundler" below). The one import is of a host's functions, `import { f } from "host:gl"`: no
  file, a constant module slot the engine links to the host's function when the program is
  loaded, typed calls where the program declares the function's signature
  ([host-imports.md](host-imports.md)). A bundle that is one function called on the spot, `(() => { ... })()`, is
  compiled as the top level (`compile/wrapper.rs`), so its names are module slots and not
  registers.
- **Always strict.** `with`, legacy octal literals and duplicate parameter names are compile
  errors; `this` of a plain call is `undefined`; `arguments` is a strict function's (unmapped).
- **Names are resolved when compiled.** Top-level declarations are module slots (`GetMod` /
  `SetMod`). A name nothing declares is read from the global object when it runs (`GetGlobal`,
  a ReferenceError if absent), so a host's functions are found; *assigning* such a name is a
  compile error: write `globalThis.x = v`.
- **No code from text at run time.** `eval(text)`, `Function(text)` and `new Function(...)` throw
  an `Error`. The host compiles text (`Context::eval`), and may offer that to JS as a function.
- **Errors ahead of time.** A parse error, a form the compiler does not have, a broken type rule,
  an assignment to a `const`, a name declared twice in one scope: `Error::Compile` with
  `<file>:<line>:<column>: <what>`, and nothing runs. The compiler also refuses a function that
  needs more than 250 registers or captures more than 255 variables.

Globals the engine adds to JavaScript's: `print` (writes its arguments to stdout), `now`
(milliseconds since its first call) and `gc` (runs the cycle collector, returns the cells it
freed). Everything a browser or Node adds (`setTimeout`, `queueMicrotask`, `TextEncoder`,
`fetch`, `URL`, `process`, ...) is absent; the host defines what its programs need as native
functions ([embedding.md](embedding.md)). `console` has `log`, `error`, `warn`, `info` and
`debug`, which print objects as Node's inspector does (`crates/builtins/src/inspect.rs`).

## What runs

The language as ES2025 defines it in strict mode, with its builtins: classes (fields, private
names and methods, static blocks, accessors, `super`), generators, async functions and async
generators, `for await`, destructuring, spread and rest, optional chaining, `??` and the logical
assignments, labels, tagged templates and `String.raw`, BigInt, symbols, `Proxy` and `Reflect`,
`Map` / `Set` (with the ES2025 set methods), `WeakMap` / `WeakSet`, `WeakRef`, promises,
iterators and the iterator helpers, the typed arrays (the BigInt ones included), `DataView`,
`Date`, `JSON`, `Math`, the URI functions and regular expressions with the whole ES2025 syntax
(lookbehind, named groups, modifiers, the `v` flag; `crates/regexp`). The test262 pass rate of
that scope is in the [README](../README.md#conformance).

TypeScript: type annotations, interfaces, type aliases, generics, overloads, abstract classes,
`as`, `satisfies`, `!` and every `declare` form are erased. An `enum` is the object `tsc` makes
of it (`compile/enums.rs`: numeric members with their reverse mapping, string members, constant
initialisers folded, computed ones run where the enum is); a `const enum` is the same object, not
inlined at its uses. Compile errors: `namespace` (unless `declare`d), decorators, parameter
properties, `accessor` fields; `using` does not parse.

## Where it differs

Each of these is in `limits.rs` with what to do instead, except where a source file is named.

| What | What the program meets |
|---|---|
| `Intl`, `SharedArrayBuffer`, `Atomics`, Temporal, `ShadowRealm`, `Float16Array`, `Array.fromAsync`, resizable buffers and `transfer`, `structuredClone`, `RegExp.escape`, `RegExp.$1` & co., `FinalizationRegistry`, `__defineGetter__` & co. | absent (`typeof` is `"undefined"`); locale methods give the plain texts |
| `debugger` | a compile error |
| a function's source text | `String(f)` is `function () { [native code] }` |
| `Object.prototype.__proto__` | reads and sets the prototype, but is no own property (no descriptor, not listed) |
| `Date` | local time is UTC; `Date.parse` takes the ISO format and what `toString` / `toUTCString` write |
| `Math.random` | a fixed seed (replace it from the host or JS) |
| a recursion through native frames (an own accessor, a conversion's `valueOf`, `call` / `apply` / `bind`, a builtin's callback) | a RangeError after about 350 levels with the default native stack budget; plain calls recurse past 100,000 |
| an accessor or non-default attributes on an array element, a `length` made read-only alone | a TypeError, "... is not supported by this engine" |
| more than 2^24 holes added at once, an array of 2^31 - 2^16 elements, an `i32` counter stepped past 2^31 - 1, more than 2^31 symbols | a RangeError, "... is not supported by this engine" |
| a function that reads or writes a `let` / `const` of the module or of an enclosing function before its declaration ran | reads `undefined` and writes the binding, no ReferenceError (a use in the binding's own function throws; `compile/scope.rs`) |
| a `let` / `const` declared directly in a `case` clause that a jump skipped | `undefined` when read, not a ReferenceError (`compile/switch.rs`) |
| `this` at a script's top level | `undefined` (use `globalThis`) |
| `new String("ab")[0]` | `undefined`: a `String` wrapper has no index properties |
| a proxy | only the `get`, `set`, `has`, `deleteProperty`, `apply` and `construct` traps are called; listing keys, prototypes, attributes and closing are the target's (`crates/core/src/proxy.rs`); the invariants on trap results are not checked |
| a `WeakRef`'s target | gone as soon as its last strong reference is, not at the end of the job (`crates/core/src/weak.rs`) |
| an error's message | names the value (`5 is not a function`) where V8 names the expression |

A size the system refuses (a buffer, an array's elements, a string) is the RangeError other
engines raise; nothing a program does ends the process ([embedding.md](embedding.md), "When
things go wrong").

## Declared types

Two types the engine understands, `f64` and `i32`, which to TypeScript are aliases of `number`
(`type f64 = number`), so the same source type-checks with `tsc` and runs in a browser. `number`
is no type: a place declared so holds any value, and code that declares neither is not checked.
It is a hint ("Number hints", below).

- **Where.** On a `let` / `const`, a parameter, a function's result; a class's fields only in a
  struct class (below). A `.ts` source needs no declaration of the names; a project that
  type-checks with `tsc` declares them (`type f64 = number`, `declare function f64(x: unknown):
  f64`, `interface Struct {}`), which the engine accepts and ignores.
- **Proved, never guarded.** A typed variable, parameter or result holds that representation on
  every path: a raw double, or an int32. The compiler accepts a flow into a typed place only from
  a literal that fits, another typed place, arithmetic on typed values, a typed function's result
  or a gate; anything else is a compile error that names the fix (`` `n` is f64, but this value
  is dynamic: convert it with f64(x) ``). `i32` widens to `f64` implicitly; nothing narrows.
- **The gates** `f64(x)` and `i32(x)` are the only run-time conversions: `+x` and `x | 0`, with
  JS's ToNumber (a string parsed, an object's `valueOf` run), so they never fail.
- **Arithmetic.** `+ - * / %` on typed operands is an `f64`, as JS computes in doubles. An `i32`
  result needs a wrap, `i32(a + b)`, or a proof that it stays in the int32 range: the counter
  proof below, or `a + b` / `a - b` / `a * b` of int32s whose ranges the compiler bounds. Never a
  silent wrap. A bitwise operator converts an `f64` operand as JS does (ToInt32), so `x | 0` of an
  `f64` is an `i32`. `&&` and `||` are dynamic; `c ? a : b` is typed when both branches are.
- **Typed functions.** A function with typed parameters or result is a module-level declaration,
  called directly by name with exactly its parameters (`CallT`), never used as a value, and every
  path of it returns. Its signature is `Proto::sig`.
- **Soundness needs two more rules**, enforced where they are kept: a typed binding is never read
  before its declaration ran (`compile/scope.rs`), and a typed cell or module slot starts as a
  zero of its type (an inner function may read it first).
- **Not typed:** generators and async functions declare no typed parameters or result; a typed
  variable is no pattern target, loop head, logical assignment's target or `var`; a typed
  function takes plain parameters only (no defaults, patterns or rest) and no spread.

The rules live in `crates/compiler/src/compile/typed.rs` (its header lists them);
`crates/compiler/tests/typed.rs` guards the rejections. The bytecode verifier re-derives every
typed operand from the bytecode alone ([bytecode.md](bytecode.md)), so a module from anywhere
cannot break the representation the typed instructions read.

## Functions called as values

A method, an arrow, a function expression or a nested function may also declare `f64` / `i32`
parameters and results, and a class constructor parameters (`compile/objects.rs`, `gated`). No
call of one can be checked, so each typed parameter is a gate at its entry (`ToF64` / `ToI32`;
a constructor's right after it takes its new target, before its fields are defined), and the
result is held to its type. The deviation this accepts: a value that is no number is converted at
the entry, earlier than the untyped text would (`tests/cases/typed-methods-gates.ts` and
`typed-ctor-gates.ts` print each case). A `new` made without its call (`NewStruct`, below) is
made so only where the gates would change nothing (`compile/fresh.rs`).

## Struct classes

A class that `implements Struct` (an empty interface) and declares its fields `f64` / `i32` has
one layout for life ([objects.md](objects.md), "Struct instances"): each field an inline slot
that always holds a number of its kind, a field without an initialiser 0 until written.

- **Every store converts**, from any code (`v.x = "2.5"` stores 2.5; an `i32` field takes 1.9 as
  1), as a `Float64Array` element's does.
- **The layout is closed:** adding a property, deleting a field, redefining one as an accessor
  or setting the prototype is a TypeError. `freeze` and the like move the instance to an
  ordinary shape (its slots still numbers), which no typed read matches any more.
- **Reference fields:** a field declared with a hint (`pos: Vec3`, `m: f64[]`, a typed array)
  is a slot of any value, never converted, `undefined` until written; it predicts what it holds.
- **The rules** (compile errors in a module as written): every field `f64`, `i32` or a hint,
  under a plain name; the class extends nothing and nothing extends it; no `delete` of a field
  and no assignment to `C.prototype.m` where the compiler sees them. The prototype is closed
  once its members are defined (`ClassClose`), so a method found on it stays the one found.

## Dense arrays

`f64[]` / `i32[]` (also `Array<f64>`, `readonly f64[]`) on a variable, a field or a result says
the place holds a dense array: numbers of one kind, stored as that kind, no holes. To a program
it is an ordinary array (`Array.isArray`, iteration, JSON, every method).

- **Stores into such a place make the array dense in place** (`ToDense`), with no copy: a
  literal, `new Array(n)` (n zeros, not n holes), what `slice` or `map` returned. A parameter so
  declared is a prediction only: the caller's array stays the caller's.
- **Every store converts** (`+x`, `x | 0`), from any code: an element write, `push`,
  `Reflect.set`, `defineProperty` of a value.
- **No holes:** a write past the end that would leave a gap, `length` made longer and `delete`
  of an element are TypeErrors (`Cannot write index 5 of an f64[] array of length 3: a dense
  array has no holes`); `delete a[i]` and a few other visible cases are compile errors. `pop`,
  `shift`, `splice` and a shorter `length` work.
- `freeze`, `seal` and `preventExtensions` turn it into an ordinary closed array for good.

The accepted deviations are only these: a non-number stored becomes a number, a hole is a
TypeError, `new Array(n)` reads 0 where JS reads `undefined` (`tests/cases/dense-strict.ts`).
The runtime side is `crates/core/src/dense.rs`.

**Typed arrays** declared by their class (`Float32Array`, `Uint8ClampedArray`, ...) are
predicted the same way and read and written by the guarded element instructions below; the
BigInt arrays are not hints. A variable with no declared type that starts with one made by its class's
name (`const scratch = new Float32Array(4)`, a `let` alike, at the module's level or in a
function) is predicted one too, as one that starts with `new C(...)` of a struct class is
predicted its instance: the name must be the realm's (no binding of the program's). As with a
declaration, an element then read into typed code is converted where it is read: a variable later
given an object whose elements are no numbers adds numbers where the text joins strings.

## Inference

An author writes types at declarations only. A `let` / `const` that declares none, in a
function, with no closure capturing it, is typed by what flows into it; so is a module-level
`const` (or a `let` nothing writes) that a typed value initialises (`compile/infer.rs`). It is on
for TypeScript and a bundler's tree, off for JavaScript text, and never makes an error: what it
cannot type stays dynamic.

- **Exact flows** (a typed value, a tree of guarded reads, `Math.f(...)`, a method of a
  predicted instance declared to return a number, a branch narrowed by `typeof v === "number"`)
  type the variable as they are.
- **A converted flow** is a lone read of a field or an element (`const x = a[i]`): the variable
  holds `+x` where the text holds `x`. That differs only for `undefined`, so such a variable is
  typed only when no use of it can tell (`infer.rs`, `Use`, has the table: arithmetic and
  comparisons cannot; `??`, `typeof`, `=== undefined`, a call's argument can).
- **Converting reads** (`compile/convert.rs`): a guarded read whose value flows into a typed
  local converts on a miss, as a gate would, and goes on in typed code, so typed code spans
  statements. An element is one instruction, `GetNumF` (`+a[i]` whatever `a` is), a field alone
  `GetFieldNF` / `GetFieldNW`; a field with a default and a `length` take a *stub*, the read as
  written placed after the statement.
- Integer arithmetic that no range keeps in int32 stays dynamic (the generic instructions keep
  an int32 while it fits), so an index computed from int32s stays an int32 key.

The one accepted deviation: a non-number in a place declared to hold numbers is converted when
it is read into an inferred local, earlier than the text converts it
(`tests/cases/infer-strict.ts`).

**A module's constant read once** (`compile/hoist.rs`). A module-level binding lives in a slot
of the module, and each read of it in a function is an instruction (`GetMod`). A function that
reads a module's constant twice or in a loop reads it into a register of its own at its start:
a `const`, or a `let` no code of the module writes, predicted a typed array, a dense array, an
array or an instance. Three element reads of a module's `Float32Array` in a loop: 6.4 ns compiled
and 12.6 interpreted before, 2.3 and 9.0 now (a local array: 2.3). A generator and an async
function read the slot each time (the module's code runs between their parts); `TSUN_HOIST=0`
turns it off.

## Number hints

`number` says what TypeScript checked and the engine cannot prove, so it types nothing, but it is
read: a variable, a parameter or a result declared `number`, a property of an object type or an
interface, a field of an ordinary class (`hp: number`, `hp = 100`; `f64` / `i32` there too, which
are types only in a struct class), `number | undefined` and an optional property alike. A hint
never fails a compile.

- **What it does.** Arithmetic (`+ - * / %`, unary `-`) that reads a property hinted so off an
  object predicted to have it (`this.hp`, `hit.amount`, `cfg.gravity`: "How typed code is
  compiled") is a converting tree: each such read is `+x` of the read as written, in one
  instruction (`GetPropN`: the receiver's shape cached, the slot's number taken as a double;
  anything else read and converted as the two instructions would), the operations typed. A
  hinted variable (`ToF64` from its register) or a call of a function declared to return a number
  (the call, then `ToF64`) is read converted in such a tree, and flows into a typed place without
  a gate (`const g: f64 =
  cfg.gravity`). A variable such a read starts is typed by the inference's rule: only where no
  use can tell `x` from `+x`.
  A hinted parameter that lives in a register and that such a tree reads is a candidate of the
  inference like a local, what a call passes a converted flow: where every use of it is one that
  cannot tell `x` from `+x`, it is converted once, where the body starts, and is an `f64` from
  there; a use that can (`k === undefined`, the value passed on, a string made of it) leaves it
  as the caller gave it. A parameter read in generic arithmetic only is not converted: its gate
  would be an instruction the generic code does not have.
  A relational comparison (`<`, `<=`, `>`, `>=`) that reads such a property is typed the same
  way (`if (this.x < box.min)`): it converts its operands itself, and `undefined` compares false
  as NaN does. An equality is left as written: `===` converts nothing, and two missing numbers
  are equal where two NaN are not.
- **What it costs a program whose declarations hold:** nothing it can see. `-`, `*`, `/`, `%`
  convert their operands themselves, so the tree computes what the text computes whatever the
  place holds (`undefined` is NaN either way).
- **The deviation.** A place declared a number that holds a string, added with `+`: the text
  joins strings, the tree adds numbers (`"4" + 1` is `"41"`, `+"4" + 1` is 5). Two such strings compared with
  `<` compare as numbers (`"10" < "9"` is false). An object there is
  converted where it is read, before the operands after it are. TypeScript's declaration is
  trusted, as a prediction is; a program that goes around it (`as any`, data nobody validated)
  goes around it here (`tests/cases/number-hints.ts` prints each case, checked against node's
  output for the program whose declarations hold).
- **Why, and for whom.** Game code keeps its numbers in ordinary objects (`this.x + this.vx *
  dt`): without the hint every operation there was generic. x64, ns a call, without and with the
  hints: a method that moves a body along three axes, compiled 19 and 13, interpreted 26 and 26;
  the squared distance of two bodies, compiled 21 and 11, interpreted 29 and 25; a function over
  a configuration object, compiled 17 and 10, interpreted 25 and 24. Compiled code gains because
  a conversion is a tag test and the operations run in machine registers. The interpreter gains
  little, and loses nothing: a property's read and its conversion are one instruction, as many as
  the generic read (when they were two, the same three ran in 33, 29 and 29), and a hinted
  variable's conversion is the one instruction a tree adds. A bundler hands the hints over where
  it is asked to (chisel's `number_hints`). A struct class with `f64` fields runs the same code
  as fast (13 compiled, 26 interpreted); what it adds is the proof: its fields are doubles with
  no test, in every instruction that reads them.

## The counter proof

A loop counter `i` of type `i32` (declared or inferred), tested `i < E`, `i <= E`, `i > E` or
`i >= E` and stepped by `i++` / `i += k` (or down), `k` a positive literal, keeps its step in int32
when the bound's range allows it (`compile/counter.rs` has the table). A `length` is below
`MAX_LENGTH` (2^31 - 2^16) for an array, a typed array and a string; an array-like's `length` is
whatever the program says, and a proved step that overflows anyway is a RangeError at the step.
Inside the loop the counter has a range, so `i * 4 + 1` under `i < 16` is an `i32` too.

## How typed code is compiled

- **Predictions** (`compile/structs`): a variable, parameter or result declared with a struct
  class, a dense array, a typed array, `Vec3[]`, an object type or an ordinary class whose fields
  carry hints (a number's among them: "Number hints"); `new C(...)`; `this` in the class's
  methods. A prediction is a hint, never a type.
- **Guarded reads:** `p.x` of a predicted struct is `GetFieldF` / `GetFieldW`: the receiver's
  shape compared with the one the instruction caches, the slot read raw, a jump on a miss.
  Elements are `GetElemF` / `GetElemW`, `GetTypedF` / `GetTypedW`, a length `GetLenW`; the outer
  read of `this.vel.x` is `GetFieldV` / `GetElemV`, which misses wherever program code could run.
- **An array's `length`:** a place declared any array or a tuple (`Enemy[]`, `unknown[]`,
  `readonly [number, string]`, `Array<T>`; not `ArrayLike<T>`, not a string) predicts only that:
  `a.length` there is an int32 (`GetLenW`: any array's and a typed array's length; its miss the
  read as written and `| 0`), so `for (let i = 0; i < a.length; i++)` compares int32s with no
  other declaration, and `const n = a.length` is an `i32`. x64, a loop over an `any[]`, 20
  million turns: compiled 106 ms as `any`, 70 as `any[]`; interpreted 115 and 113. What differs
  from the text: an object passed for the array whose `length` is no int32 (2.5 is read as 2).
- **A string:** a place declared `string` predicts its `length` the same way (a string's length
  in units is `GetLenW`'s third hit) and that `s.charCodeAt(i)` is a number: the call
  (`StrCodeAt`: [bytecode.md](bytecode.md), "String calls"), then `ToF64`, so `h = (h * 31 +
  s.charCodeAt(i)) | 0` is typed arithmetic. x64, ns a turn, as `any` and as `string`: `i <
  s.length` compiled 3.8 and 0.9, interpreted 4.9 and 3.4; the hash loop compiled 4.1.
- **Regions:** a tree of typed operations whose leaves are guarded reads, literals and typed
  variables is compiled twice, typed and as written; every miss jumps to the start of the second
  copy. Nothing before the last guard has an effect, so a program whose annotations lied computes
  exactly what its untyped text computes.
- **Arithmetic on a struct's fields is no region.** `+ - * / %` and unary `-` whose value goes
  to no typed place (`new Mat4(b.m0 * a.m0 + b.m1 * a.m4, ...)`) is a converting tree, as
  arithmetic on hinted properties is ("Number hints"): each field is read by `GetFieldNF` /
  `GetFieldNW`, whose miss is the instruction's own slow path (the read as written, then `+x`),
  so there is no second copy. `Mat4.mul` as regions was 1781 words of bytecode, 629 as a tree;
  compiled, 189 KB of machine code and 61. The deviation is the hints': an object that passes for
  the struct with a string in a number field adds where the text joins, and a BigInt there is a
  TypeError. What stays a region: a tree in a generator or an async function, a field with a
  default or read through a helper alone (`p.x ?? d`), a bitwise tree of `i32` fields, a gate's.
- **Guarded writes:** `SetFieldF` / `SetFieldW`, `SetElemF` / `SetElemW`, `SetTypedF` /
  `SetTypedW`; with nothing guarded in the value, `SetNumF` / `SetNumW` (no miss, the generic
  write as the slow path).
- **Element gates:** `f64(a[i])` is one instruction, `GetNumF` (`GetNumFI` with a small index), and
  consecutive gates of one array into consecutive registers grow into `GetNumsF` (a `Mat4`'s
  sixteen reads).
- **`new` without its call** (`NewStruct`, `compile/fresh.rs`): a struct class whose constructor
  only stores its arguments into fields is made at the `new` with no frame, missing to the `new`
  as written when the callee is not that class.
- **Dense where made** (`compile/fresh.rs`): an array literal passed to a known function or class
  that stores it into a dense place is made dense right after it is made.

## Types from a bundler

A bundler strips TypeScript's syntax before it links and minifies, so it hands the types over
beside its tree, as a table keyed by where each node starts (`compile/table.rs`,
`TypeTable`); `tsundere_vm::bundler::bytecode_tree` compiles the tree with it. Each entry is held
to every rule an annotation is. The compile is *lenient*: an entry the minified tree breaks is
dropped (compiled untyped) and the tree compiled again, so types never fail a build. Gates under
the minifier's names are recognised by their declaration (`return +x` / `return x | 0`). The
author's errors come from `bundler::check`, which compiles each module as written, strictly, and
reports every error at its place.

**A field written out as a local.** A bundler that removes an object which does not escape writes
its fields out as locals: `new Vec3(a, b, c)` becomes `const v_x = a, v_y = b, v_z = c`. With
the object went the conversion its `f64` field's write made, and what the compiler knew of the
field. The table hands both back (`TypeTable::field_locals`, by the place the bundler gives the
local's name: chisel names it by its class): such a local is typed as the field was, and a value
written to it is converted as the field's write converted it (`ToF64`; a typed value as it is, an
integer literal a double). Nothing is proved of its flows and no entry is dropped. Without it an
integer literal (`new Vec3(0, 0, 1)`) made a local an integer and every operation after it
generic: a ray tracer's main function had 108 generic operations, 3 with it.
