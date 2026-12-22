# The JIT

`crates/jit` (`tsundere-jit`) compiles functions with typed code to machine code with Cranelift.
It is linked only by the `dere` feature of `tsundere-vm`, `tsundere-capi` and `tsun-dev`, which
install `tsundere_jit::compile` as `tsundere_core::vm::JIT_COMPILE` once, unless `TSUN_DERE=0`.
The crate's header (`src/lib.rs`), `src/plan/` and `src/codegen/` have the details; the VM's
side is `crates/core/src/interp/jit`.

The rules it is built by:

- **Its only input is bytecode**, after the verifier accepted it. It never sees the source.
- **It is optional.** With it, without it, and with `TSUN_DERE=0`, programs give the same output.
  A function it cannot compile stays interpreted: the plan refuses it, or Cranelift cannot be set
  up, rejects the IR, or cannot make memory executable. None of these ends the program.
- **Slow paths are the interpreter's own.** Only fast paths are generated; everything else runs
  the handlers or the functions they call, so a meaning is never written twice.
- **It relies on what the verifier proves** (the kinds of typed registers, a typed function's
  contract: [bytecode.md](bytecode.md), "The verifier") and on its own guards at run time,
  nothing else.

## What is compiled, and when

**At a call, never before.** When a function's (`Proto`'s) first closure is made, the VM asks the
JIT how many calls to wait for (`JIT_WAIT`, `lib.rs` `wait`); while it waits, its closures' code
is `vmj::lazy_entry`, which counts the call and does nothing (`JIT_LEAVE`: the interpreter runs
the frame). At the count it asks `JIT_COMPILE`, and the call that compiles the function runs its
compiled code; closures made before take the code at their next call.

- A function with a loop (a cycle of its instructions: a jump back that the code after its target
  leads to again; a guard's miss stub, which jumps back to the instruction after its guard, is
  none) is compiled at its first call. Compiled
  code is entered only at a function's start (there is no entry into compiled code in the middle
  of a function), so the loop of a function compiled later would run interpreted to its end.
- Any other function at its 50th call (`TSUN_DERE_WAIT=n`: its nth). A function called a few
  times, as start-up code is, is not compiled at all, and one that is compiled ran often enough
  for the sites of its usual paths to tell what they see.
- **Code made at a function's first call is made again at its 50th** (the same `n`): nothing of
  the function had run, so every site was compiled for whatever may come. That code counts its
  entries down in a word, and at the last calls the JIT (`tier`), which compiles the function
  from what its sites saw by now; the call that counted the last goes on to the new code, and so
  does the old code from then on (the word at its entry: "Guesses and exits"). Not without the
  count of exits (`TSUN_DERE_RECOMPILE=0`, `TSUN_DERE_GUESS=0`).
- **Unless nothing it was compiled from changed** (`unchanged`): the JIT keeps the bytecode that
  code was made from (the forms of its sites, their caches' slots and shapes, the marks of misses:
  what the plan and the code generator read of it, but the prototype epoch a `GetPropProto` was
  filled under, which compiled code reads where it runs) and the typed functions its direct calls
  call that had no code then. When the bytecode is the same and none of those has code now,
  compiling again would make the same code but for the sites that still have not run (the
  handler's call alone, below), and the code stays: it counts twice as many entries (up to 64
  times `n`) and asks again. Typed code that runs compiled changes nothing of its bytecode, so a
  typed loop is compiled once (bench/typed/nbody.ts's `advance`, mat4.ts's `transformPoints`), and
  a function compiled for its callers ran before, so its sites have their forms already
  (events.ts's `untrack`). The call of `tier` does not join the code after it: when the code stays,
  it enters itself again. A block that a call of the VM may reach first is one where Cranelift's
  alias analysis knows no load of the frame, and every read of a parameter in the body was made
  again (`advance` ran 2 % slower than its code made again). `TSUN_DERE_UNCHANGED=1` compiles
  again all the same. Events.ts's first run: 17 compiles, 50.2 KB and 11.0 ms of compiling, now
  14, 41.6 KB and 9.5. Ms, best of 12 runs, cold (bench/driver.js) and steady (the best of runs 3
  to 12 of 12 in one process), the switch on and off:

  | | aspects | events | mat4 | nbody |
  |---|---|---|---|---|
  | cold, compiled again | 139.0 | 60.0 | 29.2 | 93.8 |
  | cold, kept | 140.0 | 58.4 | 27.0 | 91.5 |
  | steady, compiled again | 136.4 | 49.0 | 20.0 | 83.6 |
  | steady, kept | 135.2 | 49.2 | 19.7 | 83.8 |

  (aspects.ts keeps one arrow of 0.4 ms: within the noise.) The other programs of bench/typed
  compile nothing again either way. A generated program of 200 typed loops, each calling a typed
  function of its own that calls two small untyped helpers (compiled for it), 100 rounds of 20
  elements: 1002 compiles and 567 ms, now 601 and 419 (the interpreter: 25 ms, since each loop is
  compiled at its first call); with the helpers meeting objects of another class from the 50th
  round on, their sites change and they are compiled again: 801 and 466.
- **A function compiled after it ran** (at its 50th call, or made again then: `plan::warm`) takes
  a site that still has not run as one on a path seldom taken: a property read there is its
  handler's call alone, no inline form of a cache the site does not have. On a game's run the
  functions made again came to 9 % less code (16.1 MB for 17.8), for half as much compiling again
  (7.4 s for 5.0 in all): the reads are a seventh of the code, its calls and exits half.
  Such a read is counted once its site has run and holds a form of its cache
  (`vmj::get_prop_unrun`), as an exit at a guess is ("Guesses and exits": the same limit, the
  same bound on compiling again), and the function is compiled again with that form inline: a
  path the first calls never took is not the VM's for good. bench/typed/events.ts with every
  function compiled: `emit`, compiled again in its cards phase, read its listeners in the drag
  through the VM at every move; it is compiled again twice more (the drag's reads, the board's),
  `trackAnswer` once. Best of 12 runs, ms a phase: drag 13.1 to 11.7, pinch 8.8 to 8.1, board
  30.1 to 26.3; but cards, which runs after them from the second round on, 10.1 to 10.7: its
  calls of the two enter their first code, which goes on to the newest ("Guesses and exits").
  The site's code is the same call as before, to another function.
- **Code with a call site whose callees may yet be compiled into it** (no record yet, too few
  calls: "Inlined callees") counts its entries too, and at the count asks `retier`, which compiles
  the function again when a site is ready, and else counts again, four times as far.
- A function with no instruction the plan counts as typed (`plan::may_compile`: below) is never
  asked about, and its closures have no code.
- **A small function the JIT left interpreted, when compiled code calls it**
  (`JIT_COMPILE_CALLEE`, `vmj::callee_compile`): at its 10 000th call from compiled code (a call, a
  method, an inherited getter or setter; `TSUN_DERE_WAIT=n`: its nth), a function of at most 32 instructions
  (`plan::SMALL_CALLEE`) is compiled whatever its instructions are, for those callers only. See
  "Functions compiled for their callers" below.
- `TSUN_DERE_ALL=1`: every function at its first call.

Compiled where the closure was made, as before, every typed function of a program was compiled
before `main` ran, those never called too; `bun bench/compare.ts` prints what each run spends
outside `main`, which is where that cost was. A compiled caller's call site that meets a closure
the JIT still waits for calls it through the VM, which counts the call, and enters its code
directly once it has some (`vmj::fill_site` leaves the site unfilled; a polymorphic site does not
enter `lazy_entry`, whose `JIT_LEAVE` would make the caller leave its compiled code).

**What `plan::analyze` compiles**: the code reachable from pc 0, when

- at least half of its instructions are typed (`TSUN_DERE_SHARE=n`: n %). It was a tenth, and a
  game ran slower compiled than interpreted for it: an untyped instruction is some 300 bytes of
  machine code, which a long function run once a frame runs slower than the interpreter runs
  its handler. The frame's script phase by the share, one run each (the interpreter's 1051 to
  1118 us): every function compiled 2647, a tenth 1293 to 1391, a fifth 1181, 40 % 1119, a half
  1108, 60 % 1087, 80 % 1091. Typed are `..F` / `..W`, the guarded accesses, the gates,
  an inlined body's guard (`GuardFn`: a load, a compare and a branch into the body);
  a `NewStruct`, a `GetNumsF` / `GetElems` run count as the reads they stand for; in the
  constructor of a class with typed fields, `Proto::layout_fields`, its stores and its fields'
  definitions, `DefField` / `InitFields`, which are converting stores into a typed layout's
  slots, inline in compiled code), and its typed
  work is worth more than its calls of functions that stay interpreted cost: a typed instruction
  counts 1, a host import's typed call (`CallI`) 24, each such call 8 (a `Call` whose callee it
  read from a module slot that holds, when it is compiled, a closure of a function the JIT does
  not compile; only those before its first branch, which every call makes, and none in a function
  with a loop, whose compiled loop saves more than its typed instructions say: `interpreted_calls`);
  or
- it is a typed function (`Proto::sig`) of at most 24 instructions: its callers are typed code,
  which calls it directly once both are compiled;
- it makes an instance without its constructor's call (`NewStruct`) in at most 24
  instructions, whatever its parameters say (a vector's `sub(a:
  Vec3, b: Vec3)`): for the same reason.

The rules are the costs measured (x64, `perf stat`, instructions): untyped code runs about as fast
compiled as interpreted (its instructions become inline paths that do what the handlers do, or
calls of the handlers) and costs compile time and code memory; a typed instruction saves about 8
of the interpreter's, a host import's typed call by its raw entry about 190; a call of an
interpreted function from compiled code is a nested run of the interpreter, about 60 more than
the interpreter's own call (`helper(v) { const x: f64 = f64(cx(v)) }` of an untyped `cx`, called
from an interpreted loop: 689 instructions an iteration compiled, 629 interpreted; a setter with
three such calls, four typed instructions and an import's typed call: 1509 compiled, 1549
interpreted). Called from compiled code, such a function runs faster compiled (521 against 595):
the rule gives that up so that no caller finds it slower than the interpreter. A call of a small
function is not counted: it is compiled for its callers once this one calls it. `TSUN_DERE_ALL=1` compiles every
function anyway, which the test net uses.

A typed function that a compiled function calls directly and that is not compiled yet (declared
further on, or waiting for its calls) is compiled first, up to four levels deep (`EAGER_DEPTH`),
so the call enters code at an address known when the caller is compiled.

The plan refuses bytecode that breaks the typed instructions' contract (a typed register read on a
path where nothing wrote it, an int read by a `..F` instruction), and a function with no typed
instruction reachable.

## The protocol

A compiled function stays a closure; its code is the closure's `entry`
(`object::JitEntry = unsafe extern "C" fn(base, vm) -> u32`). The call opcode builds the frame
exactly as for an interpreted call and calls the entry, which returns the index of the
instruction where the interpreter continues that frame, possibly with a flag:

| Result | Meaning |
|---|---|
| an index | compiled code stopped before that instruction; the frame holds every register it and the ones after it can read |
| index + `JIT_THROW` | that instruction raised; the exception is pending and the interpreter unwinds from there |
| `JIT_DONE` | compiled code made the return itself: the result is in the callee slot, the registers it may have left a heap value in are released (`Plan::heap`) |
| `JIT_LEAVE` | it did nothing at all (no room for its direct calls, below); the interpreter runs the frame from pc 0 |

**Compiled code is a fast-forward of the interpreter.** It starts at pc 0 and executes every
instruction: typed arithmetic, moves, constants, module slots, captured variables, jumps and
comparisons inline; property and element accesses with an inline fast path and the VM's slow
path; calls and allocations; and any other instruction whose handler stays on its frame through
that handler, a *step* (`STEPS[op](pc, base, vm)`, `interp/jit`). It leaves only:

- at a return;
- with an exception an instruction, a step, a slow path or a callee raised;
- before an instruction no step may run (a generator's or async iteration's instruction,
  `Throw`, a spread call, `DerivedRet`);
- at a proved loop step that overflows (the interpreter raises the RangeError);
- at a call or an inherited accessor when the native stack is low.

After an exit the interpreter finishes the activation. A `catch` block is reached only through
the handler table, so it runs interpreted.

**Why steps.** A step keeps compiled code in its loop with its values in machine registers, costs
nothing to code that is not compiled, covers every opcode whose handler stays on its frame with
one mechanism built from the handlers themselves, and makes an exception an exit at the
instruction that raised it. Before a step compiled code stores the registers the instruction
reads or writes (`plan::Effects`, from the verifier's rules; an unlisted opcode: every register),
and treats what it writes as the frame's after. An exception in a step is not unwound: the
unwinder sees `Vm::jit_step_base` and leaves the state as it is.

## Representations

Each register is an SSA variable, and a forward dataflow knows its representation at every
instruction (`plan`, "Representations"): `Frame` (the frame holds it), `Loaded` (also read into
a variable), or a compiled `Int`, `Float` or `Boxed` (the bits of a number or a primitive) whose
frame slot is stale.

**A heap value a variable holds alone is counted before anything can free it.** A value that
compiled code makes or gets with a count (a call's result, an allocation, the VM's slow path) is
written to the frame at once, as the interpreter's `set` would. A value it reads from a place
that already holds it (a declared field, a property found by its cache, a module's slot, a
captured variable, a constant, another register) is **uncounted** (`Borrowed`): the bits in a
variable, no count, the frame untouched. It is alive while nothing is released and no code of the
program runs, so compiled code *keeps* every uncounted register (its count, its store) before
each call of the VM that may release a value or run code, before each release of its own, and
where it leaves; a register that dies before that is never counted. One place does it for every
instruction: the function that emits a call of the VM (`codegen`, `call_fn`), which knows the few
functions that release nothing; so what is not listed there costs speed, never soundness. At a
join an uncounted register stays one (every other representation is one for free), so a loop's
back edge counts nothing; keeping a register whose frame slot already holds its value is a
compare. So a call into the VM may still run anything while compiled code waits, and an exit's
stores are the interpreter's frame. Paths that disagree meet uncounted, in the frame or boxed; a
register no instruction reads before writing it is dead and not stored (`plan::liveness`, over
the whole function, handlers included).

What it gives, on the developer's machine (x64, ns an iteration, each loop's own cost included):

| | counted | uncounted |
|---|---|---|
| three fields that hold objects, compared | 7.7 | 4.6 |
| `p.o.w.w.v` | 4.3 | 2.3 |
| two objects read, a number field of each | 3.7 | 2.2 |
| a getter and the method it calls, both inlined: fields, a module's object, a typed array's element | 17.9 | 11.0 |

**Keeping them** (`vmj::keep_regs`) took 11 to 14 % of each phase of bench/typed/events.ts with
every function compiled, mostly at the calls of its `emit` (its call of `eventTime` keeps nine
registers: the method and the object it calls next, a class, four copies of its arguments for the
event it makes, the callee and its argument; none is dead after the call, none known to be a
number). Tried and dropped, each slower in the profile than the list of pairs, ms of a drag's
phase in the same runs: the registers as bytes after the values, shorter at the site (`emit`
14.8 KB of machine code for 15.9), 1.8 to 2.1; the values at their registers' indices and a mask
of the registers in the call, 1.7–2.0 to 2.2–2.4; the values in order and the mask, 1.7 to 2.5;
the stores' releases left to a second pass, which most calls needed (a keep mostly replaces a heap
value, what the register held before), 1.8 to 2.1; the counts taken with no branch, every count
not taken added to one word (a chain through memory), the board's 3.7 to 5.2.

**A property read whose site has not run**, in code made at the function's first call (a function
with a loop's), is compiled for what it may become: `length` an array's or a typed array's, read from the cell;
anything else every form one shape's cache proves (an own inline slot, an own slot past them, a
slot up the prototype chain), each behind a test of the site's opcode as it is then. An own
inline slot alone was the guess before, and a method's read in such a function was the VM's every
time (the same function: 26.8 ns before, 17.9 with the guess and the other inline
paths its code asked for: an object's truth, `===` of two numbers, a double that is an integer as
an index, an inlined getter's guard).

## Typed code and guards

- **Typed operands have no tag test.** Under the verifier's proof an `..F` operand is a double and
  a `..W` one an int32; a typed read converts exactly as the interpreter does.
- **Guarded field reads** compare the receiver's shape with the instruction's cache word, read
  from the code at run time (the cache is empty when the function is compiled); a miss calls the
  handler, which proves the new shape and caches it, or takes the miss jump.
- **The miss of a guard on a declared typed field is not compiled.** A `GetField*` or a `NewStruct`
  tests what the source declares (and, a `NewStruct`, that nothing up the class's prototype chain
  has a property of a field's name), and its miss is the expression as written: generic code, a copy
  of every guarded expression, which a program that keeps its declarations never runs. Compiled
  code leaves there (one block per miss, where the registers are stored once) and the interpreter
  finishes that call. `Mat4.mul`, sixteen sums of four products: 189 KB of machine code and 26 ms
  of compiling with its misses, 79 KB and 14.5 ms without. The misses of element reads (a hole, an
  index past the end) are what a correct program does, and stay compiled. An instance that left
  its layout ([language.md](language.md), "Typed fields") misses every typed
  field guard: each call that reads it so leaves compiled code there, the price of that change.
- **Field groups** (`plan/fields.rs`): the typed field accesses of one value with no code of
  the program run between them are one group. Its first access proves the value an object whose
  shape holds every field the group reads or writes, each at the slot the group fixed for it
  (`vmj::prove_fields`, the shape kept in the group: one compare), and the others read or write
  their slot with no test; a value that fails the proof is not what the source declared, and
  compiled code leaves there, as at a typed field guard's miss. Before, each access tested the value
  against its own cache: `a.x * b.x + a.y * b.y + a.z * b.z` twelve loads, six compares and six
  branches for two values; `len2()` of a vector 1568 bytes of machine code, now 336; twelve field
  reads of two instances in a loop 4.8 ns, now 1.2 (the arithmetic alone on locals: 0.5). A group
  ends at any instruction that may run code (a call, a generic read, a conversion, `GetPropN`'s
  read of a number hint): only code can move an object off its shape (`Object.freeze`, an internal
  key, a property added). `===`, `typeof`, a module slot's, a cell's or a captured variable's read
  or write run none.
- **Declared fields of any kind** (`GetFieldD`, `SetFieldD`: [language.md](language.md),
  "Declared fields") are accesses of a group as typed fields are: the group proves such a field
  an own data property in its slot (a write's also writable and of no number kind:
  `structs::data_slot`, `store_slot`), and each access is a load or a store at a constant offset,
  the value counted and written through to the frame as any heap value is. A lone one is a group
  of one, so it is a lead: one compare with the group's shape word (an address known when the
  function is compiled) and a load at a constant offset, where the read through the instruction's
  cache loads the cached shape and C from the code at run time. Their handlers' slow paths (a
  getter, a proxy, a primitive, the TypeError of undefined) are never compiled: a value that fails
  the proof leaves compiled code at the lead, and the interpreter's handler reads or writes as
  written. They count as typed for the compile policy. Outside a group (`TSUN_DERE_GROUPS=0`)
  each tests the instruction's cache inline and calls the handler's slow path (`vmj::decl_get`,
  `decl_set`).
- **An element's field read** (`GetElemFN`, `GetElemFNI`: `+a[i].x` in one instruction) of a
  typed field is a lead of a group of its own: its receiver, the element, is in no register for
  another access to share. Inline: the array's kind word and length (`GetElem`'s test), the
  element's load, the group's compare and a load at a constant offset; an array, an index or an
  element that fails leaves compiled code there, and the interpreter's handler reads the element
  and its field as written. A field declared `number` (no layout to prove) tests the site's
  cached shape and the slot's value, the handler a step; so does a typed field's read whose site
  met an ordinary object (a `map`'s, JSON's: the site becomes a `number` property's read in place,
  as `GetFieldNF` becomes `GetPropN`). The element is never counted, released
  or stored in the frame, and the access counts as typed for the compile policy (`GetElem` did
  not). A site of `s += a[k].x`, with its exit, was 913 bytes of machine code as two instructions
  and is 523 (a `number` field's: 1212 and 725).
- **A typed value written to a typed field** with nothing guarded in the value (`p.x = v`) is a
  property's write in the bytecode (`SetProp`: to the interpreter its cache, `SetPropNum`, is as
  fast as a guarded write, and one instruction where that is two). Compiled, it tested the
  site's cache, its form and the value at every store. A site in that form when the function is
  compiled is a typed field's store of its group now (`plan::num_store`), as a site in the form
  of an own slot is a declared field's: a number compiled code holds as one is stored with no
  test (a double into an `i32` field through ToInt32, as the write converts it), a value in the
  frame after a test that it is a number, and anything the write would have to convert is the
  guess failed. Only a site that ran tells: a function with a loop is compiled at its first
  call, and has such stores from its second compile. `vecmath`'s step with its vectors written
  in place (six such stores of two instances): 18.7 ms, now 13.5.
- **Slots.** A typed field instruction proves its slot at run time with the shape and keeps it
  in its C ([objects.md](objects.md), "Class layouts"). A group fixes each field's slot when it
  is compiled (the C of an access of it the interpreter proved, else the compiler's guess), so
  its loads have constant offsets and its proof is of those slots; a lone access reads C from the
  instruction with the shape it compares, at run time. A group's proved shape is forgotten when
  shapes are freed (`interp::jit::forget_groups`), as every cache is.
- **Dense and typed array elements** test the array's kind, element type and the index inline. A
  register that holds the same value throughout (`this` or a parameter no executed instruction
  writes) and is a typed array at the entry has its kind, element type, data pointer and length
  read once there (`Plan::invariant`): typed arrays never move, shrink or detach, so each access
  then tests the index alone.
- **Generic arithmetic and comparisons** on numbers are inline; `typeof x === "..."` (`JTypeOf`)
  is a tag test. `===` against a number of the constant table (`JEqK`, a `case 5:`) on a dynamic
  value is inline as `===` of two values is, the VM's function only for a value that is neither a
  number nor an object: a 35-case `switch` on a dynamic discriminant, every function compiled
  (`TSUN_DERE_ALL=1`), 1 million calls reaching the 18th case took 21 ms with a call per case, 12.7
  inline.
- **Named properties** (`get_prop`, `set_prop`): the forms a site caches that a shape proves are
  inline (an own slot, a slot up the chain under the prototype epoch, a typed field's store, a
  property added to a free inline slot: `SetPropAdd`); anything else calls `vmj::get_prop` /
  `set_prop`, which read the site's other forms and the shared cache before the generic path. An
  inherited getter or setter that the site or the shared cache holds is entered as a call is
  (`vmj::accessor`): a frame above the caller's registers, its compiled code called at once or the
  interpreter run nested on it, the result taken from the callee slot. Through the generic path
  (the lookup again, then a native's nested call) a setter called from a compiled loop cost 865
  instructions an iteration, now 372 (the interpreter: 355); a typed setter that calls a host
  import 1067, now 532 (753).
- **A site that sees several shapes** (`GetPropPoly` as the site is when the read runs, which
  such a site stays): the probe of the cache those sites share (`poly.rs`) is inline, the entry of the
  receiver's shape and the name, and what it proves when that is an own inline slot or a slot up
  the chain under the prototype epoch: a field read off any of several classes, a method of any
  of several prototypes. A getter and a miss go through `vmj::get_prop`. x64, ns a read off four
  subclasses in turn: a base class's field 5.0 through the VM, 3.6 with the probe (interpreted
  7.8); a base class's method read and called 10.4 and 8.2 (17.5).
- **Globals** (`GetGlobal`): a call of the handler's own lookup (`vmj::get_global`), not a step:
  `api.set4(...)` from a typed loop 297 instructions an iteration as a step, 261 now (376
  interpreted).
- **`Math` intrinsics** (`plan::intrinsics`): `sqrt`, `abs`, `floor`, `ceil`, `trunc`, `round`,
  `sign`, `min` / `max` of two, and `sin` / `cos` through the builtins' own `libm`, computed inline
  when the callee is that builtin (its `Native::f`, so what a program does to `Math` cannot fool
  it) and the arguments are numbers: the builtin's result to the bit. Anything else makes the call.
  The interpreter's `MathF` before such a call ([bytecode.md](bytecode.md), "Math calls") is passed
  over: compiled code goes on to the call as written, which is this. A `MathF` of any other
  function (`atan2`, `hypot`, `pow`, `tan`, `acos`, `exp`, `log`...) is the VM's own computation
  of it (`vmj::math_f`, what the interpreter's instruction does) called with the arguments as
  values, with no window stored: `Math.hypot(i, 3)` in a loop 41 ns an iteration as the call as
  written, 6 now (14 interpreted).
- **`MathNF`** (the same call where its result is a double of typed code: [bytecode.md](bytecode.md),
  "Math calls") is computed where it stands, and the call as written after it is its miss. A
  function of the intrinsics above is computed inline under the interpreter's own proof, each
  word read from the realm's table when the code runs (`vmj::math_proof`: the module's `Math`
  the realm's object, with its shape, its function's slot holding what the realm put there),
  then every argument a number; any other is `vmj::math_f`, whose number is the double. The
  result is a double in a machine register: the call as written stores its result boxed in the
  frame, releases what the slot held, and `ToF64` tests it again. The instruction runs with
  uncounted registers as they are (its calls release nothing and run no code). `s +=
  Math.sqrt(x)` in a typed loop: 2.0 ns an iteration before, 1.7 now; `Math.abs(x)` 1.9 and 1.0.
- **Inlined calls** ([language.md](language.md), "Inlined calls"): an inlined method's guard
  (`GuardFn`) is a load of the callee's `Proto`, a compare with the function's address (known
  when the caller is compiled) and a branch; an inlined getter's (`GuardGetter`) runs through its
  handler as a step (its lookup and caches are the interpreter's). The body is the caller's code
  like any other: its typed instructions are typed in the caller's compiled code. `GuardFn` goes
  on to the call as written every third pass in the fuel mode.
- **Allocation** (`codegen`, "Allocation"): array and object literals, `new` of a class whose
  constructor caches its instance shape, `NewStruct` (under the cache's epoch and
  `Proto::inst_whole`), and `new T(n)` of a typed array take a cell
  off the heap's free list in machine code, and call the VM only when the list is empty. A literal
  that the next instruction makes dense is made dense at once. A cell goes back through the VM
  (`vmj::release` where a store releases, `vmj::free` where compiled code gave the last count back
  itself), whose free of an object of numbers is a few tests and a push ([values.md](values.md),
  "Reference counting"). The same tests and push in machine code were measured and left out: a
  vector made and dropped in a loop, 4.5 ns an iteration through the VM, 4.2 inline; one that dies
  at a typed callee's return, 20.1 to 20.6 and 19.6; vecmath.ts the same, mat4struct.ts 1 % less;
  for 13 to 22 % more machine code with the free inline where compiled code gives a count back
  itself, 21 to 41 % with every release inline (vecmath.ts: 30.2 KB, 35.2, 41.1).
- **Field definitions** (`codegen/props.rs`): a class's `DefField` writes its cached forms
  inline (the field there from `new`, its slot given the value as its kind holds it; an add into
  a free inline slot), anything else through the VM (`vmj::def_field`, which converts and caches);
  `InitFields` tests the instance's shape against its constructor's cached one and writes its
  fields' constants inline. A `Mat4`'s constructor, sixteen fields defined and assigned: 70 ns a
  `new` with each definition a step through the VM, 59 with them inline, 57 with `InitFields`
  (the struct class it was: 56; x64, a `check-fast` build).
- **Typed arrays' builtins** (`plan::natives`): `T.from(x)`, `t.set(x)`, `Array.from(t)` call the
  VM's lean forms, guarded the same way as the intrinsics.

## Guesses and exits

Where compiled code is made for what is expected (a value is the instance its declaration says:
a field group's proof), a value that is not that makes it leave before the instruction, and the
interpreter runs the rest of the call: the code holds no slow path for it. A guess that fails
again and again would make the function slower than interpreted, so the JIT counts
(`tsundere_core::vm::JIT_LEFT`, called where the interpreter takes over a call compiled code left;
the JIT's `left`): when code has left at one guess as often as compiling the function again is
worth (256 exits and 32 more for every word of its bytecode: a compile costs about 100 us an
instruction, an exit a few ns an instruction, so a guess that fails on every pass of a loop is
given up within milliseconds and one that fails once a frame in a long function is not, for
hours; `TSUN_DERE_LEFT=n` gives it up at the `n`th exit), the instruction (and what shares its
guess: the accesses of its field group) is compiled generic from then on, with its own cache and
slow path, and the function is compiled again, eight times at most. Nothing that holds the old
code is touched: a closure's entry, a call site's, an address in a caller's code all enter the old
code, whose first instructions read a word (0, or the newest code's entry) and go on to the new
code on the same frame. `TSUN_DERE_RECOMPILE=0`: nothing is counted or compiled again.

**A typed field's miss.** The guard of a `GetField*` tests what the source declares, and its
miss is the access as written, which compiled code does not hold: it leaves there (`plan::cold`).
So does a typed store's miss (`SetField*`), the call as written past an inlined body's guard
(`GuardFn`: it runs for a callee that is not the one the site names) and `Math.f(...)` as written
past a `MathNF` (a `Math` whose `f` the program replaced): `plan::cold_call`. Each is generic code
at every such site, some hundreds of bytes, that a program which keeps its declarations never
runs; with it compiled, a function made of inlined bodies was not worth compiling. The exits
that stand for them are no instructions of the function's: the typed share is of the others.
The same for a test of an optional import's presence (`if (getLayer) ... else ...`: a `GetMod` of
the import's slot and the jump on it): the import is there or not from the link on, so the branch
this host never takes is left to the interpreter, and a method written for both kinds of host is,
inlined, only the one this host runs. And a host import's typed call (`CallI`) weighs in the share
what it saves, 24 typed instructions (the weight it already had against the calls of interpreted
functions): a loop that writes a node each turn is compiled for that call. A LeCodes host, 10 000
nodes each moved by its aspect every frame, the late phase per node: 67 ns, and 47 with both
(the write itself 40 to 20; the engine's own work under it is 9).
Tried and dropped: leaving the copies, constants and jumps out of the share. It compiled functions
that lost by it (bench/typed: mat4struct.ts 57.7 to 66.1 ms, particles.ts 19.7 to 22.4,
raysphere.ts with its calls inlined 42.3 to 57.3).
bench/typed, compiled, before and after: particles.ts 27.5 and 20.0 ms, nbody.ts 106.7 and 101.7,
the others within 2 %; aspects.ts with its methods inlined, 163 and 67.
A declaration of several kinds of value (`Vec3 | number[]`: the compiler's guess is its one
class) makes that miss a path of the program, so what comes decides. The interpreter marks the
instruction the first time it takes its miss (`opcode::MISSED`, a bit of the miss word), and a
function compiled after that holds the miss compiled from the start, outside any field group (a
group's lead would leave at each such value), its test inline: a shape that is no typed layout
(`Shape::typed`) misses with no call of the handler, which could prove nothing of it (an array of
an interface's objects that holds ordinary literals). A miss compiled code meets later is an exit
the JIT counts like any guess, and the function is compiled again with it. A function compiled
again (at its 50th call, or after its exits) is compiled whatever its typed share has become: the
code it had, made for what had not happened, stays in use otherwise, and leaves at every such
guess. A lone `GetFieldNF` / `GetFieldNW` is compiled as `GetPropN` (the slot's value tested), since
its site turns into one when it meets ordinary objects (`interp/fields.rs`, `quicken`). A
method storing three fields of a parameter declared a class or an array, called with arrays:
59.1 ns when it left at every call, 43.6 compiled with the miss, the interpreter's 51.4.

What is a guess: a field group's proof; arithmetic, `-x` and the relational compares on any
values, compiled for numbers (two int32s, two doubles), anything else an exit where the handler's
call was (a sum that joins strings gives up every sum of its function with it); so their result
is a number, held in a register with no store to the frame. A sum or a compare the source gave a
string operand is none (below): it is compiled with every case, and leaves for none. A function
compiled again more than eight times is compiled once more with no guess at all.
`TSUN_DERE_GUESS=0`: the slow paths in the code, as before.

**Declared kinds.** What the source declared of a value that the instruction working on it does
not say reaches compiled code in a table of the function (`Proto::hints`: an instruction's index
and a code; in a bytecode file with the function; `declared:` in a disassembly). The compiler
fills it for an element's read and write: the kind of array its receiver was declared (a typed
array by its element type, a dense array of doubles or int32s, any other array), from the
register the receiver was read into. Nothing in the interpreter reads it, and compiled code
tests the value, so a wrong entry costs speed alone. With it, an element of a declared typed
array is one compare (the kind and the element type, next to each other in the cell's header),
the index against the length, and one load or store as the type converts; any other receiver, an
index past the end, a stored value that is no number are the guess's exit. Without it an
element's read holds every case (an array without holes, each element type of a typed array,
the handler): 1,176 bytes of machine code. A loop that copies one `Uint16Array` into another
with an offset: 4.9 ns an element before, 2.7 now.

The receiver of a `length` (`GetLenW`, a `GetProp` of `length`) takes its kind too, a string's
among them (13): compiled code tests that one kind (an object of the array kind, of the typed
array kind, a string's tag) and loads its length, an int32; anything else leaves. Without it the
read holds the three: `GetLenW` 157 bytes of machine code, 106 with it; a `GetProp` 320, 102. A
loop that sums the lengths of a declared string, array and `Float32Array`: 2.2 ns an iteration
with no guess, 1.3 with them; one that stores them into an array 9.3 and 3.5. A sum's or a
relational compare's operand declared a string (a variable, a field, a literal, a template, a sum
with a string operand) marks the instruction (13): it joins or compares strings as a matter of
course, so it is no guess, and an exit of another sum does not give it up. A loop of two sums of
numbers and, every 64th time, a declared string joined: 2.65 ns an iteration; 2.95 with the
string undeclared (its sum a guess, whose exits gave up the other sums), 3.95 with no guess.

A function that reads three declared fields in a loop of four, called with the declared instance
and, every second time, with an object that has the fields elsewhere: 52.6 ns a call when it
left each time, 38.2 compiled again (62 interpreted; 22 for the declared instance alone, and 38
for it after: the accesses test their own caches now).

## Calls

**Through the VM** (`vmj::call`, `vmj::construct`): the callee runs on the window the caller
built, but returns to `JIT_RET`, a `Halt` that ends the nested run; compiled code finds the result
in the callee slot. A callee that raises with no handler of its own unwinds up to `JIT_RET` and the
call reports `CALL_THREW`. The interpreter's calls use no native stack, compiled code's do, so
when the native stack is within 64 KB of the budget (`NATIVE_RESERVE`) a call does nothing
(`CALL_LEAVE`) and compiled code exits to the interpreter at it: a deep recursion through compiled
functions continues interpreted.

A closure with compiled code is entered by that call itself (`vmj::enter`: its code runs on the
window, and its return is the call's), and a host function with a fast entry by its fast entry
on the window's arguments (as the interpreter's `CallH`).

**The usual call is short.** `vmj::call` tells a `Call` or `CallM` of a closure whose compiled
code takes the call's arguments, and of a native, from everything else, which is out of line
(`call_rest`, `enter_slow`, `left`): with the interpreter's nested run inline, the call saved every
register it may at each call, ten of them vector registers, and now it saves five. The window's
links are not written for such a callee (nothing reads them while compiled code runs, as for a
direct call); they are written before the interpreter takes the frame. The release of the
window after the return is a loop that calls nothing (`done`; a cell to free goes to
`done_free`), and a `Map`'s `get` or `has` reads the table there as the interpreter's `CallH`
does (`quick`, with `collections::call` inline; a site known to call one reads it without the
VM's call: "Reads of a map"). `done` and `quick` are called, not jumped to: a
jump made compiled code slower after the return (the board phase below: `emit`'s own time 7.0 to
7.3 ms against 5.6 to 5.7). bench/typed/events.ts with every function compiled (`TSUN_DERE_ALL=1`),
ms a phase, best of 16 runs, builds with functions aligned to 64 bytes:

| | cards | drag | pinch | board |
|---|---|---|---|---|
| before | 10.2 | 13.7 | 9.3 | 30.2 |
| after | 10.1 | 13.1 | 8.9 | 30.1 |

In the profile of a drag, `call`, `enter` and the `Map`'s read took 4.1 ms of a phase, now 3.5.

**Which calls are made how.** A call whose callee is known only where it runs (a method, a value
called) is the VM's call, unless the callees the site met are compiled into the caller ("Inlined
callees", below). It used to be a direct call made at the site (below)
with a host function's fast entry and the VM's call beside it: the guards, the frame, the
returns and three exits, a kilobyte at every site, for a fifth of the call's time.

| a method that adds two numbers, called from compiled code | ns a call | bytes a site |
|---|---|---|
| the interpreter | 13.0 | |
| the VM's call | 13.6 | 141 |
| the direct call at the site (`TSUN_DERE_INLINE_CALLS=1`) | 10.6 | 1161 |

A game's run: `CallM` 1150 bytes a site to 367, `Call` 1210 to 249, all live code 24.7 MB to
20.0, compiling 7.4 s to 5.8. A call of a function known when the caller is compiled (a `CallT`,
a typed function's slot, an import) is made at the site as before.

**Direct calls** (`codegen`, `call_up` and `direct`): a `Call`, `CallM` or `CallT` whose
callee has compiled code the site can enter enters it from compiled code, with no call of the VM.

- **The frame is built above the caller's registers**, at `base + nregs`, not on the window the
  bytecode has. A slot there may still hold a dead register of an interpreted frame further out
  (the frame rules let an outer frame's dead registers lie above the frames inside it), so the
  slots the call writes are tested first, all in one test, and a heap value found there is
  released from a cold block (`codegen::clear_above`, `vmj::clear_slots`); then the callee,
  `this` and the arguments take plain stores, and a host function's lent arguments likewise. An argument the caller's frame holds moves
  there (its slot left `undefined`; the callee releases its parameters at its return). The callee
  slot holds the callee without a count of its own: R[A] holds one for the whole call (for
  `CallT` the module slot does, and R[A] is not written). **The links are not written**: nothing
  reads them while compiled code runs, because every call compiled code makes through the VM
  returns to `JIT_RET`, where unwinding stops.
- **The guard.** A `CallT`, or a `Call` whose callee was read from a typed function's slot, calls
  a function known when the caller is compiled: the slot holds a closure of it once it holds an
  object (the verifier's proof), so the guard is one test and the entry a constant address (its
  own code for a recursion). Any other call compares its callee's compiled entry with **the
  site's word** (`vmj::Site::seen`, memory that lives with the code). A miss calls `vmj::fill_site`
  from a cold block, which records the callee's entry when a direct call may enter it (a closure
  whose code takes exactly the call's arguments and makes its returns itself:
  `vmj::direct_entry`), or marks the site as never (its callee a native, an interpreted function),
  after which the site tests one word and goes to the VM. Code is never freed, so an entry address
  stands for one function. A site that recorded one entry and meets a closure of another function
  it may enter becomes **polymorphic** (`SITE_POLY`): each callee is then tested as
  `direct_entry` tests it (a closure with compiled code, its parameters the call's arguments, no
  generator or async function, not `lazy_entry`) and entered when it passes; before, a method of
  several classes called through such a site went through the VM at every change of class. A
  callee the JIT still waits for (`lazy_entry`) leaves the site unfilled: it goes to the VM, which
  counts the call, until the callee has code.
- **Room** is tested once, at the entry of a function that makes direct calls: the native stack
  above the VM's reserve, and the register stack for a frame of any size above this one at each
  of its calls. Without it the function returns `JIT_LEAVE` and the interpreter runs it; a direct
  caller that sees `JIT_LEAVE` puts the window back where the bytecode has it and exits to the
  interpreter at the call. Near the register stack's end the interpreter so decides where the
  stack-overflow RangeError comes. Frames above the caller's registers take more of the register
  stack than windows, so such a recursion ends in fewer levels than without compiled code.
- **The return.** The callee's code makes its return (`JIT_DONE`); the result moves from its
  callee slot to R[A] (a typed function's result stays in a machine register). Any other result
  goes to `vmj::finish_up`, which hands the frame to the interpreter (the links, a count on the
  callee) and finishes the call as `vmj::call` would. On an exception the frame is already gone,
  R[A] gives back its count, and compiled code leaves with `JIT_THROW` at the call.
- **What stays the VM's**: `new` (a constructor's compiled code is entered on the bytecode's
  window, `direct_call`), a spread call, a callee that is no closure with compiled code, a
  generator or async function, a function with a rest parameter or a parameter count other than
  the call's arguments, and the `Math` functions and typed-array builtins compiled code computes
  itself.

**Functions compiled for their callers.** An untyped helper (`const cx = (v) => v.x ?? v[0]`), a
getter (`get id() { return this._h.id }`) or a small method has no typed instruction, so the JIT
never compiles it by itself, and a call of it from compiled code was a nested run of the
interpreter. Now the VM's call from compiled code (`vmj::enter`, which a call site, a method call
and an accessor all pass through) counts the calls of a closure that has no code; at the 10 000th
(`JIT_CALLEE_CALLS`, the JIT's `callee_calls`) it asks `JIT_COMPILE_CALLEE`, which compiles the
function when it has at most 32 instructions, no rest parameter, and is no generator or async
function. The code goes to `Proto::jit_callee` and to **`Closure::direct`**, the word a compiled
call site's guard reads (`direct` is `entry` for a function compiled the ordinary way). `Closure::entry`, which the
interpreter's call reads, stays empty: interpreted callers go on interpreting the function, which
for untyped code is as fast and has no entry and return to pay for (`cx` from an interpreted loop:
18.2 ns interpreted, 19.8 ns through its compiled code). A site that met such a callee while it
was counted stays unfilled and records the code at the next call; other closures of the function
take the code when a site or the VM's call meets them.

Measured (Windows x64, ns): a typed function that reads three components through three untyped
helpers, called from a typed loop, 47 before and 34 now (the interpreter: 44); from an untyped
loop 51 and 45; a typed loop that reads two untyped getters, calls an untyped method and writes
an untyped setter, 49 and 36 (the interpreter: 40). The interpreter's own calls of the same
helpers: unchanged.

**When.** It was the second call. But such a function saves its compiled callers about 5 ns a
call (a getter read by a typed loop: 16.2 ns through the VM, 11.3 entered directly; while it is
counted the call costs what it did, 16.5) and costs 0.2 to 0.6 ms to compile (a getter of 3
instructions 0.29 ms, `untrack` of 13 instructions 0.62): it pays after some 50 000 calls. At the
10 000th, a callee that is hot has lost at most a fifth of its compile to the calls before, and
one called fewer times, whose code could not have paid for its compile, is never compiled. A
generated program of 200 typed loops, each calling a typed function of its own that calls two
small untyped helpers, 20 elements a round: compiles and ms of the whole run, best of 3 (the
interpreter: 0.4 ms for 1 round, 25 for 100):

| rounds | at the 2nd call | at the 10 000th | not compiled (`TSUN_DERE_CALLEES=0`) |
|---|---|---|---|
| 1 | 601, 382.6 | 400, 322.1 | 400, 323.1 |
| 30 | 601, 391.8 | 401, 329.1 | 400, 333.3 |
| 100 | 601, 407.5 | 401, 351.2 | 400, 352.0 |

bench/typed/events.ts, whose two such callees (`untrack` and an arrow) are called more than
10 000 times a run, best of 10, cold and steady: 59.3 and 50.3 ms at the 2nd call, 59.8 and 50.4 at
the 10 000th (the noise); no other program of bench/typed compiles a function for its callers.

**Returns** (`ret_done`): every return of a function jumps to one block that writes the result over
the callee and releases the registers compiled code may have left a heap value in (`Plan::heap`),
instead of the interpreter's loop over the whole frame. The caller releases what else the
frame's slots hold (`calls::release_window`).

## Inlined callees

A `Call` or `CallM` whose callee is known only where it runs (a method read off an object, a
handler called as a value) can have its callees' bodies compiled into its caller, each behind a
test of the closure's function; any other callee is the call as written (`src/inline.rs`,
`plan/inline.rs`, `codegen/inline.rs`). The compiler's inliner ([language.md](language.md),
"Inlined calls") does it for the methods a bundler names; these are only known at run time.

- **What the site saw.** On the VM's call compiled code records the function of the closure it
  calls (`inline::Seen`, a site's record, shared by every version of its code and every copy of
  it inlined elsewhere): a count and one compare inline, a call for a function not seen yet, up to
  four functions (`WIDTH`). A site that met more, or anything that is no closure (a native, a
  bound function, a proxy), is the VM's call for good, and its record costs one test from then on
  (`push` in a loop of a million: 0.7 ns a call before that test); the first such callee is noted
  when it is a builtin compiled code reads itself ("Reads of a map"). Only a site whose record may
  still change what is compiled records (`Plan::record`).
- **When.** The function is compiled again (`tier` at its 50th call, `left`, or `retier`, which
  code with an undecided site calls at its 50th entry and then four times as far apart, up to 2^20)
  once a site called its functions as often as compiling them in is worth: 7000 calls an
  instruction of theirs (`inline::hot`). A body made in its caller is compiled again there, about
  25 us an instruction, and a call made in a body instead of the VM's call of compiled code saves 3
  to 4 ns (a loop of `f(new P(i, 1))`: 10.7 ns a call to 8.9; a method that reads and writes its
  object's field: 19.3 to 15.4), and as many calls again are to come, at a guess. Compiling them in
  at a site's 50th call made events.ts's first `main` 7 ms slower (10 ms more compiling, for sites
  that run 22 000 times a run). `TSUN_DERE_LEFT=n` (the tests') makes it `n` calls.
- **What is inlined:** a plain function (no rest parameter, generator, async function, class
  constructor, `new.target`), of no typed signature, with no handler, exactly the call's
  arguments as its parameters, at most 40 instructions (`MOST`), none of the functions it is
  inlined into (a recursion stays a call); bodies two levels deep, 160 instructions in all a
  function. More or fewer arguments, `arguments`: the call as written.
- **The frame.** A body runs on the frame a direct call would build above its caller's registers,
  its registers SSA variables of their own: `this` and the arguments come as the caller holds
  them (a number in a machine register stays one, so the callee's gates on it fold; a value the
  caller's frame holds moves to the body's slot, and the body's return releases it as the
  callee's return releases its parameters). The callee slot holds the closure, with no count of
  its own, for the VM's functions that read a frame's closure; a captured variable is read
  through the closure the test proved. A return is the caller's way on: the result in R[A], the
  count on the closure given back.
- **Exits.** Wherever a body's code would leave (an exit at a guess, an exception, the fuel, a call
  when the native stack is low), it stores its registers as any exit does and the caller hands
  the frame to the interpreter (`vmj::finish_inline`: the links written, the callee finished as a
  direct call's is), then goes on after the call in its own code, or leaves with what the callee
  raised. A stack lists the callee's frame at the instruction that raised and the caller's at the
  call, as without inlining. A guess that failed inside a body is the caller's to count: its name
  is the site's path and the callee's pc (`codegen::INLINE_PC`, `Watch::vpcs`, the same in every
  version), and the caller is compiled again without it, within its eight; the callee's own code
  is not told. A test that meets a closure of a function the site had not seen counts down from
  the caller's limit of exits (`left_limit`), and the caller is compiled again with the bodies of
  what the site saw by then (`inline_missed`).
- **Lifetimes.** The body releases its registers where the callee's return would. What differs is
  where its frame is: above the caller's registers, not on the call's window, so a dead register
  of the caller above the window is not overwritten by the callee and lives until the caller
  writes it or returns, as with a direct call.
- **The share.** A function's typed share is of its own instructions: bodies are planned only in
  code compiled anyway, and a function the share refuses records nothing. bench/typed/aspects.ts,
  whose `Phase.run` (19 typed of 45) calls the batches' loops: at `TSUN_DERE_SHARE=40` it is
  compiled and inlines them, 103.5 ms steady without inlining, 94.1 with (136 at the 50 %
  default).

Measured (Windows x64, a machine shared with other work: best of runs 3 to 12 of `main` in one
process, best of 3 processes; cold: bench/driver.js, best of 5), before and after:

| | cold | steady |
|---|---|---|
| events.ts | 60.8 / 63.6 | 50.1 / 49.1 |
| nbody.ts | 94.1 / 93.6 | 82.4 / 77.5 |
| aspects.ts | 140.9 / 141.4 | 136.5 / 133.8 |
| raysphere.ts | 48.8 / 49.0 | 44.3 / 43.7 |
| the other seven | within 3 % | within 2 % |

In twelve runs of events.ts's `main` compiled code passes through the VM 6.6 million times
instead of 9.3 (`TSUN_DERE_COUNT=1`): `touchMove` has two of its three `onMove`s inlined (the
third, 43 instructions, is past `MOST`) and `_emitClick` its handlers; `touchEnd`'s sites, 22 000
calls a run, do not reach their count. It compiles 19 times instead of 17, 69 KB of machine code
instead of 50, in 15.8 ms instead of 11.6. Compiled with every site's callees at its 50th call it
passed 374 000 times a run instead of 776 000 and its steady state was 48 ms, its first run 68.
What is left of its 49 ms is not calls of compiled code: its board and cards phases (22 and 9 ms, as fast interpreted) are functions the
share leaves interpreted, objects made and dropped (an event a move: "Objects made for a body",
below), closures made per stroke,
and the builtins (`Map`'s `get`, `set`, `delete`, `slice`, `includes`, `indexOf`, `splice`).
`TSUN_DERE_INLINE=0` compiles as before.

**A freed context.** The code knows a callee by its function's address, and the functions of a
freed context's module are freed with it once no closure of them is left, their addresses given
to whatever is loaded next. So the module of a function whose body some code holds stays loaded
as long as the VM (as the code does), and when any other module is freed the records of its
sites go, and a site elsewhere that saw one of its functions inlines nothing from then on
(`tsundere_core::vm::JIT_FORGET`, `inline::forget`; crates/vm/tests/contexts.rs). A dropped VM
empties every record: the next one on the thread starts with none.

## Reads of a map

A `CallM` whose site called the realm's `Map.prototype.get`, `Map.prototype.has` or
`Set.prototype.has` (the natives the realm marks, `hdr.c`: interp/collections.rs) reads the
receiver's table in compiled code, with no call through the VM (`plan::quick_calls`,
`codegen::quick_call`).

- **What the site saw.** The first callee of a site that records (`inline::Seen`, "Inlined
  callees") that is no closure ends its record (`over`), which notes its mark when it is one of
  those three (`record_other`, `vmj::quick_mark`). A site with no record yet records, and the code
  asks `retier` (`Plan::quick_open`) until the record names one or names something else; a site
  compiled before it called anything (code made at a function's first call) is the call as
  written until then. A callee's site compiled into its caller is its function's site, record and
  all: the caller reads the map there too.
- **What the interpreter saw.** A site the interpreter ran before its function was compiled is a
  `CallH` whose C holds the mark of the builtin it called (`interp::callh_mark`: written by
  `callh_native` when it changes, `CALLH_MIXED` once it called natives of different marks): the
  plan takes the mark from the word, with no record and no second compile (events.ts:
  `touchMove` is compiled twice where it was three times, `untrack` once where twice). A record
  is for the sites of code made before they ran.
- **The guard.** R[A] an object, a native, of that mark, with no host function: the function
  object itself, as `vmj::call` tells it (`Map.prototype.get` replaced, a subclass's own `get`, a
  map's own property, `get` bound or proxied are other callees). Then `vmj::quick_get` (or
  `quick_map_has`, `quick_set_has`) on `this` and the key as values (undefined with no
  argument): the interpreter's own read (`collection::get`), which runs no code of the program,
  raises nothing and makes or releases nothing, or `QUICK_NONE` for a receiver that is no map of
  that kind (an object that borrowed the method, a proxy of a map, a set, a primitive). Either miss
  is the call as written, the VM's call with nothing done; the fuel mode sends every third pass
  there. A miss costs the guard's few compares before the call it would have made anyway, so no
  guess is given up and nothing is compiled again for it.
- **Uncounted registers.** The call runs with them as they are (`Ins::keeps`): the read is in
  `releases_nothing`, and the call as written keeps them first, as any call of the VM does. The
  answer (owned) goes to R[A], whose old value's count is given back inline unless it is the last,
  which goes through `vmj::release` with the registers kept first (`drop_count`: a count given back
  that frees nothing frees nothing an uncounted register reads). The window is dead after it, as
  after any call; its slots keep the counted values they held, for the next write or the return
  (`Plan::heap`). Such a site inlines nothing, and makes no direct call and no host function's
  fast call: those move or lend the window's values, which they take to be counted.

bench/typed/events.ts's `touchMove` (`trackers.get(pointer)`, 297 000 calls a run) and `untrack`
(21 000) are compiled once more each (`retier`, 0.9 and 0.7 ms), 56 and 112 bytes more of machine
code; compiled code passes through the VM 195 000 times a run instead of 536 000
(`TSUN_DERE_COUNT=1`). Its steady state (best of runs 3 to 12 of 12, best of 8 processes): 49.7
ms, now 47.6; its first run 62 either way. What is left of the passes is calls of closures
(`touchMove`'s third `onMove`, `touchEnd`'s), `delete` and the handlers; what is left of the 47 ms
is not calls (the end of "Inlined callees"). `map.get(k)` in a typed loop of a function called 400
times, ns a call (x64, Zen 5): number keys 15.9 interpreted, 9.5 through the VM's call, 6.8
read here; string keys 21.5, 16.2 and 10.1. The other programs of bench/typed compile and run as
before. `TSUN_DERE_QUICK=0` compiles every such site as the VM's call.

## Objects made for a body

A callee compiled into its caller is given what the call gives it: `touchMove`'s
`onMove?.(new TouchMoveEvent(x, y, dx, dy, time))` made an event a move, the body proved its
layout again at its first read, and the body's return freed it (`plan/scalar.rs`,
`codegen/scalar.rs`).

- **What the caller knows.** A register holds a *fresh* instance where every path to here passed
  the `NewStruct` that made it (its fall-through) and no instruction since read or wrote the
  register. Nothing else holds such an instance, so no code of the program can reach it, whatever
  code runs, and its shape is still the one `NewStruct` gave it: the layout of exactly its class's
  fields (`Proto::inst_whole`), field `j` of `Proto::layout_fields` in inline slot `j`, a value of
  its kind. An argument fresh at an inlined call is a parameter whose class each body knows at its
  entry (`scalar::Fact`): the body's field accesses of it (`fields::site`: a typed field's read or
  store, a declared field's read, a property read or a number's store at a site that found the
  slot) of a field of that layout, of the kind the access needs, read or write the slot with no
  proof, in a group of their own with no lead, for as long as the parameter holds the value and
  nothing but such an access read it. `TSUN_DERE_KNOWN=0` tells no body (nor removes anything).
- **What is not made.** An instance the `NewStruct` right before the call makes (no instruction
  between), of a class whose fields are all numbers (`f64`, `i32`: no reference to count, no
  array to make dense), given to bodies none of which lets it go: in each, the parameter is never
  written (nor inside a call's window), and every instruction that reads it is an access of a
  field of its layout of the access's kind, or an exit. The `NewStruct` makes its tests (its
  callee, its numbers, the class's cached layout under the prototype epoch, the prototype) and no
  cell: what the slots would hold, the layout and the prototype go to variables, and the instance
  holds the count on its prototype that an instance holds from its making to its free. One the
  VM's `new_struct` made (the class's cache to fill, and every third pass in the fuel mode) is
  taken apart into them and freed: nothing saw it. In a body a read of a field is its variable as
  the slot gives it (a double, an int32, the value), a typed store (`SetFieldF` / `W`) its new
  value. `TSUN_DERE_SCALAR=0` makes every instance.
- **Where it is made.** Where something else would find it: the body's way out to the interpreter
  (a guess that failed, the fuel, a miss left to the interpreter, a call when the native stack is
  low) makes it into the parameter's slot, with what its fields hold there, before the frame is
  handed over (`handover`); the call as written (a closure of another function, one the site saw
  and does not compile in, the fuel's) makes it into the argument's register first; so does an
  exit between the `NewStruct` and the call (the fuel). Made, it is what `NewStruct` would have
  made: the same layout and slots, a count of 1, the prototype's count its own (a cell off the
  class's free list while its cached layout is the one the instance has, else the VM's
  `struct_alloc`). Where the body returns, or leaves with an exception the interpreter unwinds (a
  body has no handler: no slot of its frame is read then), the instance goes, and its count on
  the prototype with it.
- **What keeps it made.** A `new` that calls its constructor (one that does more than store its
  parameters, a subclass, a field some prototype has a property of: no `NewStruct`, or one that
  misses); a field of any other kind; an argument after the instance, or the instance in a
  variable (`const e = new E(); h(e)`: the `Move` reads it); `this` (the method's read reads the
  receiver first). A body that stores it, returns it, passes it on (to a body compiled in too),
  captures it, compares it (`===`, `Object.is`), watches it (`new WeakRef(p)`), tests it (`?.`,
  `typeof`), calls a method of it, reads a property its class does not declare or a field as
  another kind (an `i32` read as `f64`), writes it with anything but a typed store (a property's
  write, a declared field's), or runs a step that may read any register; any body of the site
  that does so (the site's others then take it made, as before).

What decides it is the caller's bytecode and the bodies' (as the inlining reads them) and the
class's `Proto::layout_fields`, fixed when its module is loaded: nothing the compile-cost skip
(`unchanged`) does not compare already, and nothing a site's record (`has_inline_candidates`)
says. `TSUN_DERE_LOG` marks such a body `onMove@39 (no new@33)`.

Measured (Windows x64, a machine shared with other work; ns an iteration of a typed loop that
calls a stored handler with `new P(i * 0.5, 2)`, the handler adding `p.x * p.y` to a module's
`f64`; best of 10 runs of 2 million, best of 5 processes):

| | ns |
|---|---|
| the interpreter | 24.2 |
| the body compiled in, the instance made | 11.7 |
| told what its caller made | 11.5 |
| the instance not made | 9.7 |

bench/typed/events.ts, the same binary, best of runs 3 to 12 of `main` in one process, best of
10 processes, ms: steady 48.9 telling nothing, 48.9 told, 48.4 with nothing made (49.3 with no
callee compiled in); the drag phase (144 000 moves, the body of each compiled into `touchMove`)
10.2, 10.1 and 9.8. A run makes 520 000 cells instead of 729 000 (the `stats` build, the average
of the twelve): the drag's and the board's events, 224 000 once compiled. The pinch's (96 000) are
made for the call as written: its `onMove` is past `MOST`. Its 16 compiles are 60.6 KB of machine
code and 13.7 ms (60.1 KB and 14.8 ms before).
The other ten programs of bench/typed make no instance for a body: within the noise.

An event was cheap to make and free, a cell off a free list and back: what is left of a move is
elsewhere. Of the drag phase's 9.8 ms, 4.2 are `gesture`'s loop and its calls of `touchMove`,
about 29 ns each from the interpreter (`gesture` is 4 typed instructions of 41: the share leaves
it interpreted), 2.0 its `Map`'s `get` (13.5 ns a call from compiled code, 9.3 from the
interpreter), 0.5 the starts and ends of the gestures, and 3.2 `touchMove`'s own code with the
body compiled into it. The cards and board phases (9 and 22 ms) run interpreted.

## Typed native functions

A `Call` or `CallM` that enters no JS function directly tests its callee for a host function with a
fast entry (`host::FastCall`: a typed function whose parameters are all numbers, booleans, views of
typed arrays, `Option`s of these and `&Context`) and calls the entry from the site, with the arguments stored above the frame and no
call through the VM. The callee's own descriptor is the guard, so the site learns nothing; a callee
that fails it makes the site call through the VM from then on. [native-calls.md](native-calls.md)
has the entry, the interpreter's `CallH` and the costs.

A host function a module imports (`CallI`, or a `Call` whose callee the block read from an
import's slot) is known when the caller is compiled: the import's slot holds it or undefined, so
the guard is one test of the slot, and its entries and data are constants. A typed call
(`CallI`) of a function that has a raw entry (`Signature::raw`, the `extern "C" fn(data, status,
a1, ..., an) -> r` of an all-number signature) calls that, the numbers unboxed in machine
registers ([host-imports.md](host-imports.md), "The unboxed call"); `TSUN_DERE_RAW=0` calls the
fast entry instead.

Not built: the raw call of a function reached as a value (`api.set4(...)`: its signature is not
known when the caller is compiled), and a fast entry for parameters that are strings, values,
`Struct` values, host types or callbacks.

## Code size

Machine code that does not fit the processor's cache runs slower than the interpreter, whose
handlers and bytecode always fit. Measured with `TSUN_DERE_ALL=1` on generated programs of N small
untyped functions (32 instructions each, 14.6 KiB of machine code each), every function called once
a round, nanoseconds a call:

| functions | interpreted | compiled |
|---|---|---|
| 10 | 70 | 95 |
| 50 | 68 | 99 |
| 500 | 70 | 685 |
| 5000 | 74 | 2574 |

The same instructions in one hot loop are faster compiled (a property read 0.6 ns against 1.1, a
store 0.2 against 0.9, an array literal 5.5 against 9.9): the loss is the volume alone. An untyped
instruction is given every one of its cached forms inline, each with its counts and its release of
the register's old value: bytes of machine code for one instruction, measured on functions of ten
of a kind (`TSUN_DERE_LOG=1`):

| instruction | bytes |
|---|---|
| `GetProp` | 645 (338 with one form, below) |
| `SetProp` | 590 |
| `GetElem` | 600 |
| `SetElem` | 1340 |
| `Add` on untyped values | 290 |
| `JLt` on untyped values | 536 |
| a call with its callee's read and arguments | 1700 to 2080 |
| a function's entry and return | 280 to 456 |

Compiling takes time in proportion (4.5 ms for the 32 instructions). So an untyped function is
compiled only under `TSUN_DERE_ALL`, and a typed function's untyped instructions are what its code
is mostly made of. What is done about it so far: a property read is compiled as the one cached
form its site has when the function is compiled, tested where it is used (a site that became
another form takes the VM's read), not as every form one after another.

**Where the code is** was half of that loss. `cranelift-jit`'s own memory provider closes its
mapping each time the module's definitions are finalised, which is after every function here (a
function runs as soon as it is compiled): each function had a mapping of its own, at the system's
allocation boundary (64 KB on Windows). Functions that all start at the same offset of such a
boundary share the sets of every cache level, and each takes a TLB entry. Now a function starts at
the next 64-byte boundary after the last one, in chunks of 2 MB (`crates/jit/src/mem.rs`; x86
only: elsewhere the library's provider, which clears the instruction cache;
`TSUN_DERE_SPREAD=1` is the mappings as they were). Functions of 24 instructions with declared
receivers (`bench/micro/many.ts`, 4.7 KB of machine code each), ns a call, x64 (Zen 5: 32 KB of
first-level cache, 1 MB of second-level):

| functions | interpreted | a mapping each | packed |
|---|---|---|---|
| 10 | 40 | 48 | 36 |
| 50 | 41 | 52 | 46 |
| 100 | 39 | 73 | 47 |
| 200 | 39 | 167 | 58 |
| 500 | 38 | 216 | 92 |
| 1000 | 38 | 222 | 235 |
| 2000 | 41 | 225 | 266 |

**Where the bytes are** (`TSUN_DERE_SIZES=1`, its second table: the machine code added up by the
instruction it was made for and the part of that instruction's code, which the generator marks
as source locations, `Gen::mark`; and the IR instructions made, the same way). Of the eleven
programs of bench/typed, 57 functions: a third of the code is of no instruction (what
Cranelift's passes made or moved), and of the rest the instructions' own paths are half, their
exits a quarter, the returns' block an eighth; of the IR made, own paths 52 %, exits 28 %,
uncounted registers kept 7 %, the return 5 %.

Every way out of a function but its return jumps to one block that leaves (`Gen::out`). A
`return` takes the frame down where it stands, the saved registers restored: 70 bytes in a
function that uses five of them and two of the floating-point ones, at each of its exits, where
the jump with its answer is 10. The eleven programs' code is 198 KB where it was 254 (events.ts
46.2 for 58.5, nbody.ts 46.3 for 64.2, mat4.ts 30.7 for 39.1), at the same speed, and compiles
in the same time: what Cranelift takes time by is the IR, not the bytes it ends as. Two more of
the kind did not pay: the returns' block leaving through that block too (2 % less code, fib.ts
1 % slower), and the exits that store the same registers held the same way storing them in one
block (few do: 0 to 2 % less code but for mat4.ts's 16 %, the compile time within the noise).

Compiling costs about 0.2 ms a function and 0.2 ms a KB of its machine code, nearly all of it
Cranelift's (events.ts: 16 functions, 58.5 KB, 14.2 ms, of which 12.1 in Cranelift). Its two
cheaper settings do not pay. `opt_level=none` compiles a quarter faster for code 4 to 20 % slower
on the numeric programs. `regalloc_algorithm=single_pass` compiles 20 to 28 % faster (events.ts
10.9 ms, nbody.ts 10.1 for 13.8, mat4.ts 5.3 for 7.3) for code 40 to 90 % larger (events.ts 101 KB)
and slower in every program of bench/typed, steady state, ms: events 45.4 to 51.3, raysphere 43.2
to 53.0, aspects 135 to 167, nbody 78 to 111, fib 84 to 147, mat4 19.6 to 34.5, particles 16.2 to
32.2, mandelbrot 13.6 to 48.8. Neither is set.

What is left is the volume: compiled code is faster than the interpreter while it fits the
first-level cache, close to it while it fits the second-level one (200 functions of 4.7 KB: 0.9
MB), and several times slower past that, where the interpreter's bytecode (0.3 KB a function) and
handlers still fit. Shorter code for the same work did not help by itself near that edge: a return
that releases its registers through the VM (`TSUN_DERE_RET_INLINE=0`: a function that returns 1 is
62 bytes, 352 with them inline) and a shorter test for an object left 500 functions slower, not
faster, for reasons not found; the default keeps both as they were. A function of this kind needs
several times less code (its counts and its frame stores for every value read are most of it)
before a large program gains from being compiled.

## Cranelift's own stack

Cranelift's rewriting recurses, and a build of it without LTO needs up to about 2 MB for one
function, more than a 1 MB main thread has. So the compile runs on a stack of its own
(`COMPILE_STACK`, 4 MB, through `stacker`) when the caller's has less than 2.5 MB left
(`COMPILE_RED_ZONE`, `src/lib.rs`). The generated code probes frames larger than a page inline
and starts every function on a 64-byte boundary.

## Platforms

Nothing in the generated code is x64's: the VM's functions are called as symbols of the module
with the platform's C calling convention, loads of the code's cache words assume no alignment
(a pointer in the code is at a 4-byte boundary), and executable memory is `src/mem.rs`'s on x86 and on
macOS, Cranelift's elsewhere (`cranelift-jit` maps it writable, then read-execute, and keeps the
instruction cache coherent).

**macOS.** A release is signed with the hardened runtime, and the `allow-jit` entitlement covers only
pages mapped with `MAP_JIT`: on Apple silicon code on any other page kills the process at its first
call; on Intel such a page cannot be made executable at all, so every compile failed and the program
ran slower than with no JIT (`bench/typed/mandelbrot.ts` under Rosetta: 176–221 ms, against 147
interpreted). So the process has one `MAP_JIT` mapping of 128 MB of addresses, which the threads'
JITs take 1 MB chunks of. On Apple silicon `pthread_jit_write_protect_np` makes it writable for the
compiling thread only, from the moment Cranelift asks for a function's memory until the function is
finalised; on Intel it is writable and executable at once. Without the entitlement the mapping is
refused, the JIT says so once on stderr and everything runs interpreted. The functions lie one after
another there too: 600 small functions called in turn take 57 ms, against 225 in a mapping each
(`TSUN_DERE_SPREAD=1`) and 70 interpreted (M4). Signed as a release, `mandelbrot` takes 15 ms on an
M4 (84 interpreted) and 22 under Rosetta (150).

| Platform | |
|---|---|
| Windows x64, Linux x64 | works |
| macOS arm64 | works, under the hardened runtime with `com.apple.security.cs.allow-jit` |
| macOS x64 | works, under the hardened runtime with `com.apple.security.cs.allow-jit` (verified under Rosetta on an M4, not on an Intel Mac) |
| Android arm64 | not done for apps: a command-line binary runs it (`bench/phone`), but an app's process may be refused executable anonymous memory, and then every function stays interpreted; the way around it (one region mapped twice, written through one view and executed through the other) is not built |
| iOS | never: the platform does not allow it |

## Switches and test modes

| Variable | Effect |
|---|---|
| `TSUN_DERE=0` | the JIT is not installed: the plain interpreter, same binary |
| `TSUN_DERE_SHARE=n` | a function is compiled when at least n % of its instructions are typed (50 without it; the tests' executors that force nothing: 10) |
| `TSUN_DERE_ALL=1` | compile every function, typed or not, at its first call |
| `TSUN_DERE_LOG=1` | list what was compiled (where it can leave, what it steps through) or refused, with the compile time |
| `TSUN_DERE_CLIF=1` | also print the optimised IR and the machine code |
| `TSUN_DERE_COUNT=1` | count, at each site, the steps, calls, slow paths and exits, and print the busiest sites and functions at exit; `TSUN_DERE_COUNT=<file>` also writes the report there every 5 s (a host a time limit stops prints nothing) |
| `TSUN_DERE_SKIP=a,b` | leave the functions of those names interpreted |
| `TSUN_DERE_COLD=0` | compile the misses of the guards on declared typed fields too (a comparison) |
| `TSUN_DERE_COLD_CALLS=0` | compile the call past an inlined body's guard, a replaced `Math` function's call, a typed store's miss and the branch of an import's presence test this host does not take, and count as before (a comparison) |
| `TSUN_DERE_WAIT=n` | compile a function with no loop at its nth call, one compiled at its first call again at its nth (50 when not set), and a small function for its compiled callers at its nth call from them (10 000 when not set); the tests' executors: 2 |
| `TSUN_DERE_VERIFY=1` | run Cranelift's verifier on every function (on in the test modes `TSUN_DERE_ALL` and `TSUN_DERE_FUEL` and in debug builds, off otherwise: it takes a quarter of the compile time) |
| `TSUN_DERE_POLY=0` | a property read at a site that sees several shapes goes through the VM, not the compiled probe of the shared cache (a comparison) |
| `TSUN_DERE_SPREAD=1` | each compiled function in a memory mapping of its own, as `cranelift-jit` gives them (a comparison: "Code size") |
| `TSUN_DERE_RET_INLINE=n` | a compiled return releases up to n registers inline (4 without it), more through the VM (a measurement's switch) |
| `TSUN_DERE_LEFT=n` | a guess is given up at its `n`th exit, whatever the function's size, and a site's callees are inlined after its `n`th call (the tests' executors: 2) |
| `TSUN_DERE_RECOMPILE=0` | a guess that keeps failing is not given up: no count of the exits, no second compile (a comparison: "Guesses and exits") |
| `TSUN_DERE_UNCHANGED=1` | code made at a function's first call is made again at its 50th call even when nothing it was compiled from changed (a comparison: "What is compiled, and when") |
| `TSUN_DERE_BORROW=0` | no uncounted values: every value that may be a heap value is counted and stored where it is read (a comparison: "Representations") |
| `TSUN_DERE_BORROW=check` | every read of an uncounted register tests that its value is alive, and the process ends where one is not (the `jit-kept` executors) |
| `TSUN_DERE_GROUPS=0` | every typed field access tests its receiver itself, no field groups (a comparison) |
| `TSUN_DERE_INLINE_CALLS=1` | a call of a callee known only where it runs is a direct call made at the site, as it was (a comparison: "Calls") |
| `TSUN_DERE_CALLEES=0` | do not compile small untyped functions for their compiled callers (a comparison) |
| `TSUN_DERE_INLINE=0` | no callee is compiled into its caller, no site records its callees but to find a builtin compiled code reads itself (a comparison: "Inlined callees") |
| `TSUN_DERE_QUICK=0` | a call of `Map.prototype.get`, `has` or `Set.prototype.has` is the VM's call, no site records for it (a comparison: "Reads of a map") |
| `TSUN_DERE_SCALAR=0` | an instance made for a callee compiled into its caller is made, as before (a comparison: "Objects made for a body") |
| `TSUN_DERE_KNOWN=0` | and no callee compiled into its caller is told what its caller made (a comparison) |
| `TSUN_DERE_INLINE_MOST=n`, `TSUN_DERE_INLINE_WIDTH=n` | inline functions of at most n instructions (40 without it), at sites of at most n functions (4) (a measurement's switches) |
| `TSUN_DERE_RAW=0` | call an imported host function's fast entry where its raw entry would be called (a comparison) |
| `TSUN_DERE_PERFMAP=1` | name compiled code in `perf-<pid>.map` in the temporary directory (Linux `perf`) |
| `TSUN_DERE_FUEL=n` | test mode: compiled code counts instruction boundaries process-wide and exits at every nth; every third guard takes its slow path, and every third direct call goes through the VM |

`tsun-dev verify <file> --jit` compiles every function of a module without running it and reports
what compiled, its time and its size. The test net runs every case compiled, with the JIT off,
with fuel 1, 7 and 100, with every function compiled (also with fuel 7), and with the count
balance checked: what a fast path computes, its slow path must compute too.
