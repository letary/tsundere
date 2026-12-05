# The JIT

`crates/jit` (`tsundere-jit`) compiles functions with typed code to machine code with Cranelift.
It is linked only by the `dere` feature of `tsundere-vm`, `tsundere-capi` and `tsun-dev`, which
install `tsundere_jit::compile` as `tsundere_core::vm::JIT_COMPILE` once, unless `TSUN_DERE=0`.
The crate's header (`src/lib.rs`), `src/plan.rs` and `src/codegen.rs` have the details; the VM's
side is `crates/core/src/interp/jit.rs`.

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

`JIT_COMPILE` is asked once per function (`Proto`), when its first closure is made. `plan::analyze`
takes the code reachable from pc 0 and compiles the function when:

- at least a tenth of its instructions are typed (`..F` / `..W`, the guarded accesses, the gates;
  a `NewStruct`, a `GetNumsF` / `GetElems` run count as the reads they stand for), or
- it is a struct class's constructor, whatever its instructions, or
- it is a typed function (`Proto::sig`) of at most 24 instructions: its callers are typed code,
  which calls it directly once both are compiled;
- it makes a struct (`NewStruct`) in at most 24 instructions, whatever its parameters say (a
  vector's `sub(a: Vec3, b: Vec3)`): for the same reason.

Untyped code runs about as fast compiled as interpreted (its instructions become calls of the
handlers) and costs compile time and code memory; `TSUN_DERE_ALL=1` compiles every function
anyway, which the test net uses. A typed function that a compiled function calls and that has no
closure yet (declared further on) is compiled first, up to four levels deep (`EAGER_DEPTH`), so
the call enters code at an address known when the caller is compiled. There is no lazy
compilation and no entry into compiled code in the middle of a function.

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
that handler, a *step* (`STEPS[op](pc, base, vm)`, `interp/jit.rs`). It leaves only:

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
instruction (`plan.rs`, "Representations"): `Frame` (the frame holds it), `Loaded` (also read into
a variable), or a compiled `Int`, `Float` or `Boxed` (the bits of a number or a primitive) whose
frame slot is stale.

**A heap value is never only in a variable.** Every value that may be a heap value is written to
the frame at once with its count, as the interpreter's `set` would. So a call into the VM may run
anything (JS, the cycle collector) while compiled code waits, an exit's stores take no counts,
and an instruction the VM runs needs only its registers stored. Paths that disagree meet in the
frame or boxed; a register no instruction reads before writing it is dead and not stored
(`plan::liveness`, over the whole function, handlers included).

## Typed code and guards

- **Typed operands have no tag test.** Under the verifier's proof an `..F` operand is a double and
  a `..W` one an int32; a typed read converts exactly as the interpreter does.
- **Guarded field reads** compare the receiver's shape with the instruction's cache word, read
  from the code at run time (the cache is empty when the function is compiled); a miss calls the
  handler, which proves the new shape and caches it, or takes the miss jump.
- **Dense and typed array elements** test the array's kind, element type and the index inline. A
  register that holds the same value throughout (`this` or a parameter no executed instruction
  writes) and is a typed array at the entry has its kind, element type, data pointer and length
  read once there (`Plan::invariant`): typed arrays never move, shrink or detach, so each access
  then tests the index alone.
- **Generic arithmetic and comparisons** on numbers are inline; `typeof x === "..."` (`JTypeOf`)
  is a tag test.
- **`Math` intrinsics** (`plan::intrinsics`): `sqrt`, `abs`, `floor`, `ceil`, `trunc`, `round`,
  `sign`, `min` / `max` of two, and `sin` / `cos` through the builtins' own `libm`, computed inline
  when the callee is that builtin (its `Native::f`, so what a program does to `Math` cannot fool
  it) and the arguments are numbers: the builtin's result to the bit. Anything else makes the call.
- **Allocation** (`codegen.rs`, "Allocation"): array and object literals, `new` of a class whose
  constructor caches its instance shape, `NewStruct`, and `new T(n)` of a typed array take a cell
  off the heap's free list in machine code, and call the VM only when the list is empty. A literal
  that the next instruction makes dense is made dense at once.
- **Typed arrays' builtins** (`plan::natives`): `T.from(x)`, `t.set(x)`, `Array.from(t)` call the
  VM's lean forms, guarded the same way as the intrinsics.

## Calls

**Through the VM** (`vmj::call`, `vmj::construct`): the callee runs on the window the caller
built, but returns to `JIT_RET`, a `Halt` that ends the nested run; compiled code finds the result
in the callee slot. A callee that raises with no handler of its own unwinds up to `JIT_RET` and the
call reports `CALL_THREW`. The interpreter's calls use no native stack, compiled code's do, so
when the native stack is within 64 KB of the budget (`NATIVE_RESERVE`) a call does nothing
(`CALL_LEAVE`) and compiled code exits to the interpreter at it: a deep recursion through compiled
functions continues interpreted.

**Direct calls** (`codegen.rs`, `call_up` and `direct`): a `Call`, `CallM` or `CallT` whose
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
  stands for one function.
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

**Returns** (`ret_done`): every return of a function jumps to one block that writes the result over
the callee and releases the registers compiled code may have left a heap value in (`Plan::heap`),
instead of the interpreter's loop over the whole frame. The caller releases what else the
frame's slots hold (`calls::release_window`).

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
structs, host types or callbacks.

## Cranelift's own stack

Cranelift's rewriting recurses, and a build of it without LTO needs up to about 2 MB for one
function, more than a 1 MB main thread has. So the compile runs on a stack of its own
(`COMPILE_STACK`, 4 MB, through `stacker`) when the caller's has less than 2.5 MB left
(`COMPILE_RED_ZONE`, `src/lib.rs`). The generated code probes frames larger than a page inline
and starts every function on a 64-byte boundary.

## Platforms

Nothing in the generated code is x64's: the VM's functions are called as symbols of the module
with the platform's C calling convention, loads of the code's cache words assume no alignment
(a pointer in the code is at a 4-byte boundary), and executable memory is Cranelift's (`cranelift-jit` maps it writable, then read-execute, and keeps the
instruction cache coherent).

| Platform | |
|---|---|
| Windows x64, Linux x64 | works |
| macOS arm64 | works |
| Android arm64 | not done for apps: a command-line binary runs it (`bench/phone`), but an app's process may be refused executable anonymous memory, and then every function stays interpreted; the way around it (one region mapped twice, written through one view and executed through the other) is not built |
| iOS | never: the platform does not allow it |

## Switches and test modes

| Variable | Effect |
|---|---|
| `TSUN_DERE=0` | the JIT is not installed: the plain interpreter, same binary |
| `TSUN_DERE_ALL=1` | compile every function, typed or not |
| `TSUN_DERE_LOG=1` | list what was compiled (where it can leave, what it steps through) or refused, with the compile time |
| `TSUN_DERE_CLIF=1` | also print the optimised IR and the machine code |
| `TSUN_DERE_COUNT=1` | count, at each site, the steps, calls, slow paths and exits, and print the busiest at exit |
| `TSUN_DERE_SKIP=a,b` | leave the functions of those names interpreted |
| `TSUN_DERE_RAW=0` | call an imported host function's fast entry where its raw entry would be called (a comparison) |
| `TSUN_DERE_PERFMAP=1` | name compiled code in `perf-<pid>.map` in the temporary directory (Linux `perf`) |
| `TSUN_DERE_FUEL=n` | test mode: compiled code counts instruction boundaries process-wide and exits at every nth; every third guard takes its slow path, and every third direct call goes through the VM |

`tsun-dev verify <file> --jit` compiles every function of a module without running it and reports
what compiled, its time and its size. The test net runs every case compiled, with the JIT off,
with fuel 1, 7 and 100, with every function compiled (also with fuel 7), and with the count
balance checked: what a fast path computes, its slow path must compute too.
