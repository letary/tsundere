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
| a function that reads or writes a `let` / `const` of the module or of an enclosing function before its declaration ran | reads `undefined` (a binding of type `f64` / `i32`, declared or inferred: 0) and writes the binding, no ReferenceError (a use in the binding's own function throws; `compile/scope.rs`) |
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

- **Where.** On a `let` / `const`, a parameter, a function's result, a class's instance field
  and a property of an object type ("Typed fields", below). A `.ts` source needs no declaration of the names; a project that
  type-checks with `tsc` declares them (`type f64 = number`, `declare function f64(x: unknown):
  f64`), which the engine accepts and ignores.
- **A typed place converts.** A typed variable, parameter or result holds that representation on
  every path: a raw double, or an int32. A value of the type, one that widens (`i32` to `f64`), a
  literal that fits and arithmetic on typed values flow in as they are. Any other value is
  converted where it flows in, with nothing written: a value of no number type (a property, an
  element, an `any`, `a || b`) as `+x` into an `f64` place and `x | 0` into an `i32` one; an `f64`
  into an `i32` place as `x | 0`; int32 arithmetic into an `i32` place wrapped (`a * b` is
  `(a * b) | 0`); `x op= e` on an `i32` whose result is no int32 is `x = (x op e) | 0`. So an
  author writes `f64` / `i32` where a number's kind matters and no conversion anywhere. What
  differs from the untyped text is what the declaration asks for: a string is a number from
  there on, `undefined` is NaN or 0, an int32 that overflows wraps. Two things stay errors,
  because nobody means them: a literal that is no number (`const x: f64 = "a"`, `f({})`) and a
  literal that is no int32 in an `i32` place (`const k: i32 = 1.5`).
- **The gates** `f64(x)` and `i32(x)` are those conversions written out: `+x` and `x | 0`, with
  JS's ToNumber (a string parsed, an object's `valueOf` run), so they never fail. A program needs
  none; one that has them computes the same.
- **Arithmetic.** `+ - * / %` on typed operands is an `f64`, as JS computes in doubles. It is an
  `i32` where it flows into an `i32` place (wrapped, above), under a gate, or where the compiler
  bounds it in the int32 range: the counter proof below, or `a + b` / `a - b` / `a * b` of int32s
  whose ranges it knows. A bitwise operator converts an `f64` operand as JS does (ToInt32), so
  `x | 0` of an `f64` is an `i32`. `&&` and `||` give their test's value, which the place they
  flow into converts; `c ? a : b` is typed when both branches are.
- **A step.** `i++` / `i--` on an `i32` is a checked instruction: a loop counter's the proof
  below reaches never overflows, and any other step that would leave the int32 range is a
  RangeError at the step.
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

## Typed fields

`f64` / `i32` on an instance field of any class (`x: f64 = 0`; one that extends another, one
that others extend) is a contract the engine keeps: from the instance's `new`, for as long as the
instance keeps its class's layout ([objects.md](objects.md), "Class layouts"), the field's slot
holds a number of that kind, and a typed read of it has no test but its guard ("How typed code is
compiled"). The same on a property of an object type, for the object literals made for places of
the type ("Object literals", below). `number` stays a hint ("Number hints").

- **Every store converts** (`o.x = "2.5"` stores 2.5; an `i32` field takes 1.9 as 1), from any
  code: the field's initialiser, the constructor's assignment, a generic write, `Reflect.set`,
  `Object.assign`, `defineProperty` of a value.
- **The rules** (compile errors in a module as written, `compile/structs/rules.rs`; a bundler's
  tree leaves a field that breaks one a hint, with no error): a typed field has an initialiser
  (`x: f64;` and the constructor's `this.x = x` is an error: `x: f64 = 0`) and is not optional
  (`x?: f64`). A static or a private field is not typed (an error).
- **Nothing is closed.** An instance may get a property, lose one (a typed field too), have a
  field redefined as an accessor or made read-only, get another prototype, be frozen or become a
  prototype: each does what JS does, and the instance is from then on an ordinary object, whose
  stores convert nothing and whose typed reads take their generic paths, which are slow (compiled
  code leaves the function there: [jit.md](jit.md), "Typed code and guards").
- **A name something up the prototype chain has** (an accessor of the class or of one it
  extends, a default its prototype holds, a property of `Object.prototype`) is not given at
  `new`. A constructor's `this.x = v` that reaches a setter leaves the instance its typed layout,
  the other fields their contracts. A field declared over such a name is defined when JS defines
  it, an add: the instance is an ordinary object from there on.
- **Where no field keeps its contract** (every one is an ordinary property, every read a generic
  one): a class with a field under a computed name, an instance with a proxy on its chain. A name
  more than one class of a chain declares has the kind the furthest one gives it.
- **Slots.** Where a field is in an instance depends on what the classes it extends declare,
  which the compiler may not see (a class made by a function from the class it is given, a
  heritage that is a call): each typed instruction proves its slot at run time, from the
  receiver's shape, and keeps it with the shape it caches.
- **`new` without its call** ("How typed code is compiled"): a class that
  extends nothing, whose field initialisers are constants (a number; `true`, `false`, `null`,
  `void 0`, `undefined` where no binding of that name is in scope, a string literal, for a field
  of no number kind), with no private member, whose constructor on the path the call's
  constant arguments choose only stores its parameters into its fields (`this.x = x`), is made at
  `new C(...)` (by its name, the module's binding or its own inside it) with no frame: each field
  its argument or its initialiser's value (`Proto::layout_values`; a string, which is no such
  value, loaded at the `new` as one more argument). It is made so only while the
  instance's shape is the layout of exactly the class's fields, proved with the shape `new` caches
  under the prototype epoch ([objects.md](objects.md), "Class layouts"): a name left out for a
  property up the chain (a setter the constructor's assignment calls), a number field given no
  number, a class extended or given another prototype since change nothing it computes, the
  first two take the `new` as written. A host makes instances of such a class from numbers
  ([native-calls.md](native-calls.md), "Results").
- **Its fields defined at once:** such a class's constructor (one that extends nothing, its
  initialisers constants, none a string), when it is called, defines its fields with one instruction
  (`InitFields`) where the instance is the layout of exactly its fields, which writes each field's
  value into its slot; else (a name left out for a property up the chain) the definitions run one
  by one. The same as the definitions: each field is a data property of the instance already.
- **What differs from JS** (`tests/cases/class-typed-stores.ts` prints each): a store converts
  where JS keeps the value; a typed field read before its initialiser ran (a parent's constructor
  calling a method the class overrides) is 0 where JS reads undefined.
- **What it costs:** x64, ns a call of a method that reads six fields of `this` and computes with
  them, and of one that adds to three of them (`bench/micro/fields.ts`): compiled, a class with
  `f64` fields 5.4 and 9.9, the fields split between a class and the class that extends it 5.4
  and 9.8, the same fields declared `number` 9.6 and 18.0; interpreted 25.7 and 23.1, 25.7 and
  22.8, 27.3 and 24.6 (the struct classes that were, 5.4 and 9.8 compiled, 25.4 and 22.9
  interpreted). An instance that left its layout: 54 and 33 compiled (each call leaves compiled
  code at its first typed read), 51 and 31 interpreted. Making one, ns a `new` of a 3-vector whose
  constructor stores its arguments (the same file): compiled, a class with `f64` fields 9.3, the
  fields declared `number` 9.3 (26.5); interpreted 21.0, 21.3 (34.2). Through a binding the
  compiler cannot prove, the constructor is called: 21.1 compiled and 32.0 interpreted since its
  fields are defined at once (`InitFields`; 29.3 and 37.0 before, a `check-fast` build).

**Object literals.** `f64` / `i32` on a property of an object type (a `type` alias of an object
type literal, generic or not, an `interface` without type parameters) is the same contract for an object literal that is the value of a
place declared with the type: a `const` / `let`, a function's result (`return { ... }`, an arrow's
expression body), an instance field (`at: Vec2 = { x: 0, y: 0 }`), a parameter of the module's
function the literal is passed to (`dist({ x: 1, y: 2 })`: a function declared once and never
assigned, called by its name), a property of such a literal whose own type is one, an element of an
array literal (without a spread) that is the value of such a place declared an array of the type
(`const fingers: Finger[] = [{ id: 1, x: 0, y: 0 }]`, a result `P[]`, a field, a property), and
a literal given to such an array: `a.push({ ... })` (each literal argument, no spread) and `a[i] = {
... }` where `a` is predicted `T[]`. The array's declared element type makes the literal a value
of a place declared `T`, as `f64[]`'s `push` converts what it is given; a receiver that is no
array at run time gets from its `push` an object of that layout. The literal is
made in its type's layout ([objects.md](objects.md), "Literal layouts"), its keys in its own
order; two literals of one type in two orders are two layouts, which the typed reads tell apart by
name.

- **Every store converts**, as into a class's field, the literal's own values included: each
  right after it is made, before the next property's (a `valueOf` runs there; a BigInt is the
  TypeError ToNumber raises).
- **What it takes** (`compile/structs/rules.rs`; no compile error): the literal has each
  property its type declares `f64` / `i32`, as a value or a shorthand. One without (`{ x: 1 } as
  P` of `{ x: f64; y: f64 }`, which TypeScript lets through) is an ordinary object. A property
  declared optional (`r?: i32`) is a hint, as `r?: number` is: no contract, and the literal is
  typed by its other properties.
- **Which literals:** plain ones. A literal with a spread, a computed key, a getter or a setter,
  `__proto__: v`, a key given twice, a method named like a typed property or more than 32
  properties is an ordinary object, with no error (a spread or a computed key may give the
  property).
- **Nothing is closed**, as for an instance: the object may get a property, lose one, be frozen,
  get another prototype or become one; it is then an ordinary object, whose stores convert
  nothing.
- **No name is left out.** A literal defines its properties: a name `Object.prototype` has (its
  `constructor`, a setter the program put there) is the literal's own from the start, in JS as
  here, so its layout is the same whatever the chain holds.
- **Reads and writes:** a place declared with the type (a parameter, a binding, a result, an
  element of an array declared `T[]`: `a[i].x`, `const p = a[i]`, `a[i].x += d`) reads and writes
  its typed properties as a class's typed fields, through guards. An object of the type
  made any other way (an ordinary literal, `JSON.parse`, a spread's copy, a literal passed to a
  method or a constructor, one that left its layout) misses every guard and takes the generic
  paths, which are slower than a `number` hint's (below).
- **Not yet:** a literal passed to a method (but `push` of an array of the type), to a constructor
  or to a function the module does not declare, an assignment `p = { ... }`, a static field, the
  literals given to an array's `splice`, `unshift`, `concat` or made by a `map` callback: each is
  an ordinary literal.
- **Ordinary objects where the type is declared** (`xs.map(x => ({ x, y }))`, JSON, a spread's
  copy in a `P[]`): a converting read (`GetFieldNF` / `NW`) that meets one whose property is a
  number in a plain slot becomes the converting read of a property declared `number` in place
  (`GetPropN`, which caches any object's shape and tests the slot's value), so such an array is
  read as a `number` hint's would be; a guarded read with a miss (`GetFieldF` / `W` in a region)
  takes its miss without a call in compiled code, and is compiled with its miss once the
  interpreter saw it taken.
- **What differs from JS** (`tests/cases/literal-typed-stores.ts` prints each): a store converts
  where JS keeps the value.
- **What it costs:** a typed literal runs the code a class's typed fields run. x64, ns a call of a
  function that reads six properties of the object it is given and computes with them, and of one
  that adds to three of them (`bench/micro/literals.ts`): compiled, a typed literal 3.8 and 9.9, an
  instance of a class with the same `f64` fields 3.8 and 9.9, a literal of the same properties
  declared `number` 9.9 and 18.6; interpreted 25.6 and 22.6, 25.6 and 22.7, 28.3 and 25.5. An
  ordinary literal given to the same functions: 56.3 and 33.2 compiled, 54.2 and 30.7 interpreted.
  Making one: 11.0 compiled (the `number` literal 11.1), 23.9 interpreted (22.0: the conversions).

## Struct classes (removed)

There is no struct class any more: a class with `f64` / `i32` fields is an ordinary class whose
typed fields keep their contract ("Typed fields"), with the same code and the same speed. A class
that says `implements Struct` is such a class (`Struct` is an interface's name, which TypeScript
erases); what a struct class was, and what replaces each part:

- **Its fields** `x: f64;` were 0 until written: a typed field has an initialiser, `x: f64 = 0`
  (`x: f64;` is a compile error in a module as written; a bundler's tree leaves it a hint).
- **Its closed layout** (an added property, a deleted field, an accessor, a new prototype each a
  TypeError) is an open one: each does what JS does, and the instance is an ordinary object from
  then on, whose stores convert nothing. Its prototype is no longer frozen (`ClassClose` is gone).
- **Its rules** (no `extends` either way, every field a number or a hint, no `delete` of a field,
  no assignment to `C.prototype.m`) are gone with it: a class with typed fields extends and is
  extended, and has fields of any type.
- **Its reference fields** (`pos: Vec3`, `m: f64[]`) are fields declared with hints, which predict
  what they hold as before; `Vec3[]` predicts its elements a `Vec3`'s instances (and `P[]` of an
  object type its elements objects of the type: "Object literals").
- **A bundler's struct entries** (`TypeTable::structs`, `predictions`, `result_predictions`,
  `Hint::Struct`, `Hint::StructArray`) are gone: a bundler hands such a class over as any class
  with typed fields ("Types from a bundler"), with its initialisers in its tree.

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
function) is predicted one too, as one that starts with `new C(...)` of a class with typed fields
is predicted its instance: the name must be the realm's (no binding of the program's). As with a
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
  type the variable as they are. A method or a getter declared `f64` / `i32` is such a number
  where it is called or read, with no gate around it: `const a = wheel.slip * 2` of `get slip():
  f64` is typed arithmetic and `a` an `f64`, and so is `wheel.grip() * a`. The read or the call
  is made as written (a bundler's target puts the body in place) and converted, so an object
  that passes for the instance with something else there gives `+x` of it, as a property
  declared `f64` does.
- **A converted flow** is a lone read of a field or an element (`const x = a[i]`): the variable
  holds `+x` where the text holds `x`. That differs only for `undefined`, so such a variable is
  typed only when no use of it can tell (`infer.rs`, `Use`, has the table: arithmetic and
  comparisons cannot; `??`, `typeof`, `=== undefined`, a call's argument can).
- **Converting reads** (`compile/convert.rs`): a guarded read whose value flows into a typed
  local converts on a miss, as a gate would, and goes on in typed code, so typed code spans
  statements. An element is one instruction, `GetNumF` (`+a[i]` whatever `a` is), a field alone
  `GetFieldNF` / `GetFieldNW`, a field of an element (`a[i].x`, `a[0].x`; one declared `number`
  too) `GetElemFN` / `GetElemFNI`; a field with a default and a `length` take a *stub*, the read as written placed
  after the statement.
- **An int32 read** (`typed::int_read`): a field declared `i32` off a predicted instance, or an
  element of a predicted typed array of integers that fit an int32 (`Int8Array` to `Int32Array`,
  not `Uint32Array`), read alone into a local that declares nothing, makes the local an `i32`:
  `const n = this.n` bounds a proved counter, `const j = order[p]` is an int32 index. The read is
  `x | 0` of the read as written (an element: `GetNumW`). What does not bear the declaration out
  (an object that is not the instance, an index past the end, another kind of array) is 0 or a
  truncated number where the text has `undefined` or the number; a use that asks the question
  (`=== undefined`, `??`, `typeof`, a call's argument) keeps the local the read as written, a
  key written (`a[j] = v`) and `===` with a number do not.
- Integer arithmetic that no range keeps in int32 stays dynamic (the generic instructions keep
  an int32 while it fits), so an index computed from int32s stays an int32 key.

The accepted deviations: a non-number in a place declared to hold numbers is converted when
it is read into an inferred local, earlier than the text converts it
(`tests/cases/infer-strict.ts`); and an int32 read's `x | 0` above
(`tests/cases/struct-field-convert.ts`).

**A module's constant read once** (`compile/hoist.rs`). A module-level binding lives in a slot
of the module, and each read of it in a function is an instruction (`GetMod`). A function that
reads a module's constant twice or in a loop reads it into a register of its own at its start:
a `const`, or a `let` no code of the module writes, predicted a typed array, a dense array, an
array or an instance. Three element reads of a module's `Float32Array` in a loop: 6.4 ns compiled
and 12.6 interpreted before, 2.3 and 9.0 now (a local array: 2.3). A generator and an async
function read the slot each time (the module's code runs between their parts); `TSUN_HOIST=0`
turns it off.

**A module's constant of a number is the number** (`compile/scope.rs`, "The temporal dead
zone"). A read of a module-level `const` whose initialiser is a number literal (signed or in
parentheses too) compiles as the literal where the declaration is known to have run: in the
module's own code after it, and in every function when no statement before it can run code (a
function, a type, a class that evaluates nothing when defined, a `let` / `const` of literals,
names and functions). `case START:` is then one `JEqK`, `i < N` of an `i32` a `JLtKW`, `x * S` of an
`f64` a `MulKF`, a plain read a `LoadI` / `LoadK`, where each was a `GetMod` and the instruction
on two registers. A constant of an int32 is typed as its literal is; one declared or inferred
`f64` stays an `f64` (`const S: f64 = 2` is the double 2), and a dynamic one of another number
stays dynamic, its value folded only where the value alone counts (a comparison, a constant
operand). The slot is written as before, and a function that may run before the declaration
reads it as before (`tests/cases/const-fold-early.ts`). A `let`, a `var` and a constant of
anything else are read from their slots. x64, interpreted, a 35-case `switch` over module
constants called a million times: 48.4 ms to reach its 18th case and 76.6 its last before, 22.9
and 33.7 now; bench/typed/events.ts 63.5 ms before, 61.4 with the typed `case` below (medians of
12 runs).

## Number hints

`number` says what TypeScript checked and the engine cannot prove, so it types nothing, but it is
read: a variable, a parameter or a result declared `number`, a property of an object type or an
interface, a field of an ordinary class (`hp: number`, `hp = 100`; also one declared `f64` /
`i32` where it keeps no contract: "Typed fields"), `number | undefined` and an optional property
alike. A hint never fails a compile.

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
  it is asked to (chisel's `number_hints`). A class with `f64` fields runs the same code as fast
  (13 compiled, 26 interpreted); what it adds is the proof: its fields are doubles with no test,
  in every instruction that reads them, while the instance keeps its layout.

## Declared fields

A field a class declares, of any kind (an object, a string, a boolean, a number hinted or typed:
`body: Body`, `name: string`, `hp: number`, `x: f64`), read or written off a receiver predicted an
instance of the class ("How typed code is compiled", "Predictions") is a declared field's read or
write: `GetFieldD` / `SetFieldD` (`interp/fields.rs`, `compile/structs`, `decl_field`) where it
was `GetProp` / `SetProp`. A declared field is a name of the class's layout as the compile sees it
([objects.md](objects.md), "Class layouts": its fields and the properties its constructor
assigns, those of the classes it extends that the module declares first), with the slot it
guesses; an object type's property (an interface's) is not one, since its literals have their
keys in their own orders.

- **Everywhere a member is read or written**: alone (a variable's or a property's value, an
  argument, a return, a test, a literal's element, a template's part), a call's receiver
  (`this.body.update(dt)`), a further member's (`this.body.pos.x`: three reads), generic
  arithmetic and comparison, an optional chain's member, a compound assignment, `++`, a logical
  assignment. What the typed forms take stays theirs (a region's guarded read, a converting
  read of a number hint, `GetPropN`). A typed field's write of an untyped value stays the
  property's write (`SetPropNum` converts it in place).
- **Any receiver expression**: the instruction has no miss, so the receiver is evaluated once, as
  the read as written evaluates it (`f().x`, `new C().x`, `a[i].x`, `o.m().x`).
- **The chain's predictions**: a field declared with a class (or its array: `items: Body[]`),
  its own or one a class it extends declares (a subclass's instances have their base's field
  hints, methods and getters); a getter's result declared with a class, the class's own or the
  one a bundler names as the read's target (`TypeTable::targets`); an inlined body's `this`.
- **What it does**: to the interpreter, the cached read or write of one shape (`GetPropOwn` /
  `SetPropOwn` on a hit, an own data property in an inline slot, a write's also writable and of no
  number kind), the generic one as its slow path, which caches the first shape the site meets;
  a site of several shapes finds the others in the shared cache (`poly.rs`). To compiled code, an
  access of a field group ([jit.md](jit.md), "Typed code and guards"): a load or a store at a
  slot its group proved, the miss never compiled.
- **What differs from JS**: nothing. A receiver that is not what the declaration says (a plain
  object, another class, a subclass whose layout differs, null, a primitive, a proxy, an instance
  that left its layout, a field made an accessor) is read and written as the text reads and
  writes it (`tests/cases/decl-fields.ts`, `decl-fields-jit.ts`). `TSUN_GUARDED=0` compiles the
  generic instructions (a comparison).
- **What it costs and gives** (x64, ns an iteration, `bench/micro/fields.ts`, before and after,
  compiled; the interpreter's within its noise unless said): `s = s + p.x * p.y + p.z` of fields
  of no declared type 8.8 and 4.7 (of `f64` fields 0.9 either way); two fields passed to a call
  12.1 and 8.9; `this.items[i].v` 8.0 and 6.2; `this.body.update(dt)` 8.0 and 7.6; an SDK-like
  function of three objects' fields and two calls 40 and 37 (interpreted 85 and 59). A site that
  sees three subclasses in turn: 11.4 and 16.0 compiled (a field group proves one shape: each
  change of class is a call of the VM's proof), 11.4 and 12.0 interpreted (the shared cache's
  probe where `GetPropPoly` has two entries of its own). The code-size test (docs/jit.md, "Code
  size": functions of 24 instructions, declared receivers, each called once a round): compiled
  52, 302, 792 ns a call at 10, 500, 5000 functions before, 47, 213, 373 after, its code 7.6 KB a
  function before and 4.7 KB after; interpreted 38, 36, 41 either way. Compiled code that size
  still loses to the interpreter past a few functions.

## The counter proof

A loop counter `i` of type `i32` (declared or inferred), tested `i < E`, `i <= E`, `i > E` or
`i >= E` and stepped by `i++` / `i += k` (or down), `k` a positive literal, keeps its step in int32
when the bound's range allows it (`compile/counter.rs` has the table). A `length` is below
`MAX_LENGTH` (2^31 - 2^16) for an array, a typed array and a string; an array-like's `length` is
whatever the program says, and a proved step that overflows anyway is a RangeError at the step.
Inside the loop the counter has a range, so `i * 4 + 1` under `i < 16` is an `i32` too.

## How typed code is compiled

- **Predictions** (`compile/structs`): a variable, parameter or result declared with a dense
  array, a typed array, an object type, a class whose fields carry hints or types or an array of
  its instances (`Vec3[]`; a field declared with such a class too), an array of an object type's
  objects (`Finger[]`) (a number's among them: "Number hints"; the typed fields of the classes it
  extends that the module declares, or a variable it never assigns holds, too, and an object type's properties
  declared `f64` / `i32`: "Typed fields"); `new
  C(...)`; `this` in the class's methods. A prediction is a hint, never a type. A class named with
  type arguments is that class, one layout whatever they are (`TouchStartEvent<Button>` is a
  `TouchStartEvent`); a generic `type` alias is what it is for any arguments, its parameters
  anything (`type Maybe<T> = Ev<T> | null` is an `Ev`); a type parameter is never the module's type
  of its name, and a field declared with one (`target!: T`) is an ordinary one.
- **Guarded reads:** `p.x` of a predicted instance's typed field is
  `GetFieldF` / `GetFieldW`: the receiver's shape compared with the one the instruction caches,
  the slot it was proved for read raw, a jump on a miss.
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
  exactly what its untyped text computes. A call of the realm's `Math` function that `MathF` has
  (every one but `random`: each a pure function of numbers) on such trees is an operation of one
  (`p.total += Math.sqrt(dx * dx + dy * dy) * 0.001`): `MathNF`, whose miss (the function or
  `Math` replaced) is a guard's, so what the program put there is called once, by the copy as
  written.
- **Arithmetic on typed fields is no region.** `+ - * / %` and unary `-` whose value goes
  to no typed place (`new Mat4(b.m0 * a.m0 + b.m1 * a.m4, ...)`) is a converting tree, as
  arithmetic on hinted properties is ("Number hints"): each field is read by `GetFieldNF` /
  `GetFieldNW`, whose miss is the instruction's own slow path (the read as written, then `+x`),
  so there is no second copy. `Mat4.mul` as regions was 1781 words of bytecode, 629 as a tree;
  compiled, 189 KB of machine code and 61. The deviation is the hints': an object that passes for
  the instance with a string in a number field adds where the text joins, and a BigInt there is a
  TypeError. What stays a region: a tree in a generator or an async function, a field with a
  default or read through a helper alone (`p.x ?? d`), a bitwise tree of `i32` fields, a gate's.
- **Guarded writes:** `SetFieldF` / `SetFieldW`, `SetElemF` / `SetElemW`, `SetTypedF` /
  `SetTypedW`; with nothing guarded in the value, `SetNumF` / `SetNumW` (no miss, the generic
  write as the slow path).
- **Element gates:** `f64(a[i])` is one instruction, `GetNumF` (`GetNumFI` with a small index), and
  consecutive gates of one array into consecutive registers grow into `GetNumsF` (a `Mat4`'s
  sixteen reads).
- **`new` without its call** (`NewStruct`, `compile/fresh.rs`): a class that extends nothing
  whose field initialisers are constants ("Typed fields"), whose constructor only stores its
  arguments into fields (up to 16 of them, of 16 arguments), is made at the `new` with no frame,
  missing to the `new` as written when the callee is not that class, a number field's argument is
  no number or its instances do not get the layout of exactly its fields.
- **Dense where made** (`compile/fresh.rs`): an array literal passed to a known function or class
  that stores it into a dense place is made dense right after it is made.
- **`switch` on a typed discriminant** (`compile/switch.rs`): an `i32` against an int32 case (a
  literal, a module's constant, an `i32`) is `JEqKW` / `JEqW`, an `f64` against a number `JEqKF` /
  `JEqF`, as the typed `===` is; any other case (0.5, -0 or 2^31 against an `i32`, a string) the
  generic `JEqK` / `JEq`. The discriminant is a local's own register unless a case expression can
  assign the local. The 35-case `switch` above with an `i32` discriminant, interpreted: 22.3 ms to
  its 18th case and 33.0 its last with the generic tests, 16.7 and 22.7 typed.

## Types from a bundler

A bundler strips TypeScript's syntax before it links and minifies, so it hands the types over
beside its tree, as a table keyed by where each node starts (`compile/table.rs`,
`TypeTable`); `tsundere_vm::bundler::bytecode_tree` compiles the tree with it. Each entry is held
to every rule an annotation is. The compile is *lenient*: an entry the minified tree breaks is
dropped (compiled untyped) and the tree compiled again, so types never fail a build. Gates under
the minifier's names are recognised by their declaration (`return +x` / `return x | 0`). The
author's errors come from `bundler::check`, which compiles each module as written and reports
every error at its place. With them it reports the conversions the module's types imply where it
wrote no gate (`Implied`: a value's place and the type, or a compound assignment's): the bundler
writes each gate's call into the module before it links, so the tree it hands over has an
explicit gate wherever the source converted, the text other engines run converts at the same
places, and the lenient compile is left with one reading of a flow of another kind: the minifier
made it, and the type is dropped.

**A class's typed fields.** A bundler hands an ordinary class's fields declared `f64` / `i32`
(not optional) over by the class's place (`TypeTable::field_types`); each keeps its contract
where the tree defines it with an initialiser, and is a hint where it does not ("Typed fields":
the rules), with no error and nothing dropped. The check reports such a field at its place.

A binding or a result declared with such a class is its `Hint::Class` (`TypeTable::hints`,
`result_hints`), an array of its instances its `Hint::ClassArray`: the class's instances are
predicted there, whether or not its fields have hints of their own.

**An object type's typed properties.** A bundler hands a property of an object type declared
`f64` / `i32` and not optional over as `Hint::Typed` in the type's `Hint::Object` (a `number` one,
or an optional one, as `Hint::Number`), wherever the type is a place's hint (`TypeTable::hints`,
`result_hints`, `field_hints`, a property's in another), and an array of such objects as
`Hint::ObjectArray`. A literal of such a place is made in the
type's layout where the tree's literal holds the rules ("Typed fields", "Object literals"), and is
an ordinary one where it does not, with no error and nothing dropped. The check reports a literal
that lacks such a property at its place.

**The function a member call or read reaches.** A bundler that knows which method `x.m(...)`
calls or which getter `x.p` runs names it (`TypeTable::targets`, by where the member's name
starts: the function by where its `Function` node starts, the key `results` uses, and whether it
is a method or a getter). It is a hint, never trusted: the compiler may put that function's body
there, behind a guard ("Inlined calls", below), and a wrong or stale entry costs the guard only.
Nothing is dropped or reported for it.

**A field written out as a local.** A bundler that removes an object which does not escape writes
its fields out as locals: `new Vec3(a, b, c)` becomes `const v_x = a, v_y = b, v_z = c`. With
the object went the conversion its `f64` field's write made, and what the compiler knew of the
field. The table hands both back (`TypeTable::field_locals`, by the place the bundler gives the
local's name: chisel names it by its class): such a local is typed as the field was, and a value
written to it is converted as the field's write converted it (`ToF64`; a typed value as it is, an
integer literal a double). Nothing is proved of its flows and no entry is dropped. Without it an
integer literal (`new Vec3(0, 0, 1)`) made a local an integer and every operation after it
generic: a ray tracer's main function had 108 generic operations, 3 with it.

## Inlined calls

A small method's or getter's body can be put where it is called (`compile/inline.rs`), behind a
guard that proves at run time that the call or the read as written would run exactly that
function; the call or the read as written stays, the slow path a guard that fails goes on to. The
compiler does not guess what a call reaches: a bundler names it (`TypeTable::targets`, "Types from
a bundler" above). As test scaffolding and a measuring aid, off by default, `TSUN_INLINE_OWN=1`
makes the compiler name it itself where exactly one class of the module declares a member of the
name (a method, or a getter beside which only a setter of the name is declared), and
`TSUN_INLINE_OWN=2` names the first class's method or getter of each name whatever the other
classes declare (a stress of the guards: the sites that meet the others miss).

- **What is inlined:** a method or a getter, static or not, of a class the module declares at its
  top level (`class A {}`, `var A = class {}`); not a generator or an async function; its
  parameters plain names (no default, pattern or rest); its body with no function, arrow, class,
  object literal getter or setter, `super`, `new.target`, private name, `arguments`, `eval`,
  `try`, nor the class's own name (bound inside the class, where the module's binding of it may
  be assigned); compiled to at most 80 instructions (`TSUN_INLINE_MAX=n`) in a frame of at most
  48 registers, with no captured variable and no handler. So every name it reads that it does not
  declare is a binding of the module or a global, which the caller reaches the same way. The site:
  a call `x.m(...)` with at most as many arguments as parameters (the missing ones undefined), no
  spread, not optional; a read `x.p` that is a value (not an assignment's target or a `?.`).
  Bodies nest two deep (a body inlined into one inlined); a method is never inlined into itself,
  so a recursion stays a call; a function grows by at most 1024 words of inlined code.
- **The same code as the call.** The body is compiled as its method is (its declared types and
  gates, the class's prediction of `this`, its number hints, the module's statement its class is
  made at), into a template that is no function, and moved into the caller: its registers are the
  frame the call would have built (a method's at the call's own window, where `this` and the
  arguments already are; a getter's at its receiver's register when that is a temporary, else
  above the caller's ones, its `this` the receiver's own register where the body only reads
  `this`, a copy of it otherwise), a return its value into the call's result and a jump past the site. The
  guard jumps to the body; the call or the read as written comes first and jumps over it. A
  method's `f64` /
  `i32` parameters are gates at the body's entry and its result is held to its type, as in the
  call; the receiver, the method's read and the arguments are evaluated once, in the call's
  order, before the guard.
- **The guards** ([interpreter.md](interpreter.md), "Inlined calls"): a method's proves that the
  method the call read is a closure of the inlined function; a getter's, that the receiver is an
  ordinary object whose property is an accessor (its own, or up its chain, found as the read
  finds it) whose getter is a closure of that function. Any closure of the function will do: the
  body reads no captured variable. A subclass's override, a method or a getter replaced (on the
  prototype, on the instance, by `defineProperty`), a receiver of another class, a prototype
  swapped, a proxy as a getter's receiver, a bound function, a primitive receiver of a getter: the
  guard misses and the call or the read runs as written. `null` and `undefined` raise the read's
  TypeError before the guard. A primitive whose prototype has the inlined method
  (`Number.prototype.m = A.prototype.m`) passes, and the body gets it as `this` as it is, as strict
  code does.
- **What differs from the call:** there is no frame. A recursion through inlined bodies reaches
  the stack-overflow RangeError at another depth. An error raised in an inlined body has no frame
  of its own in its `stack`: the caller's frame names the statement of the call (the line table
  carries no name for inlined code). The body's registers keep what they last held until the
  caller overwrites them or returns, where the call's return released them: a value only they
  hold lives that much longer (a `WeakRef`'s target, which `gc()` would clear).
- **What it costs and gives:** x64, the interpreter (`TSUN_DERE=0`), ns an operation in a loop
  over eight receivers (`bench/micro/inline.js`), the call as written and inlined: a method `return
  this.x + o.x` 15.1 and 12.5; a getter `return this._x` 10.7 and 10.4 (a property read that
  reads the slot the getter would, `accessors::plain_getter`, where no target is named); a getter
  `Math.sqrt(this.x * this.x + this.y * this.y)` 32.8 and 27.4; a method that calls another small
  one 23.8 and 17.9; a site of two classes whose target names one 19.5 and 17.6; a site whose guard
  always fails 15.2 and 16.3 (the guard before the call as written: 1 ns). The loop alone: 9.1.
