# The interpreter

How bytecode runs: dispatch, frames on the register stack, calls (JS, native, accessors),
exceptions, generators and async functions, and the limits on stacks. The instruction set is
[bytecode.md](bytecode.md); compiled code, which fast-forwards this interpreter, is
[jit.md](jit.md). Everything here is in `crates/core/src/interp/` unless another path is given.

## Dispatch

Every opcode is one `#[inline(always)]` body over the state `St` (`pc`, `base`, `k` the constants,
`vm`), in the submodule of its topic (`numbers.rs`, `props.rs`, `calls.rs`, ...). `for_each_op!`
wraps the bodies twice ([bytecode.md](bytecode.md), "The opcode table"):

- **Tail calls** (x86-64 and AArch64, `tail.rs`): one function per opcode, each ending in a
  guaranteed tail call (`become`) to the next instruction's handler, with the state in argument
  registers under a preserve-none calling convention. This is why the engine needs nightly Rust
  (`explicit_tail_calls`).
- **`loop { match }`** (every other target, and the `loop-dispatch` feature of `tsundere-core` on
  any): the same bodies as the arms of one function. One function holding every opcode is at the
  mercy of the register allocator: `bun bench/run.ts` times it beside the tail calls (on arm64 it
  was slower on every program, by up to 1.8 times on `fib`). On 32-bit ARM and x86 the tail calls
  compile, but without the preserve-none convention (LLVM has it for x86-64 and AArch64 only):
  the fifth argument goes through the stack and every handler saves and restores the
  callee-saved registers, so there the loop is the one built, untimed against them.

`crates/core/build.rs` makes the choice: the `tail_dispatch` cfg on the two targets, unless the
feature asks for the loop.

The rules every body follows (the module comment of `interp/mod.rs`):

- `St` never escapes by reference into a call that is not inlined: it must stay in registers. A
  slow path is an out-of-line function that takes values and returns a value.
- A register always holds a valid value, and a write releases what was there (`set`).
- A slow path that can raise returns `Value::EXCEPTION`; the body tests that result only
  (`check!`), never a fast path's, and unwinds before it writes anything or moves `pc`.
- A rare opcode's body may be out of line in the loop dispatcher (`cfg_attr(not(tail_dispatch),
  inline(never))`), whose one function grows with every inlined body.

## Frames

One contiguous register stack, owned by the VM: `STACK_SLOTS` values (2^20, `vm.rs`). A frame is a
window on it:

```text
base[-3]  the callee (the caller's R[A]; the result lands here)
base[-2]  return pc        } raw pointers; they read as doubles, so no count is touched
base[-1]  the caller's base
base[0]   `this`
base[1..] parameters, then locals and temporaries
```

**The frame rules**, which the compiler keeps and the verifier proves:

- Slots above a frame's live registers hold either a value that needs no release or a dead
  reference the frame still owns; both are safe to overwrite through `set`. So nothing
  initialises a new frame.
- Everything above a call window is dead in the caller: a call clobbers it (the callee's frame,
  a native's nested runs). The verifier proves the caller reads nothing there before writing it.
- A return releases what is left in the callee's window (`op_ret`): its registers from R0 up to
  the function's bound (`Proto::release_end`, its returns' B). The bound is `nregs`, or, in a
  module with typed code, one past the last register the verifier's dataflow finds may hold a
  heap value the frame wrote (`verify::release_ends`, computed when the module is loaded): the
  registers past it hold numbers, or what an earlier frame left there, which is that frame's to
  release (its own register, below its own bound). A call with more arguments than parameters
  raises the bound over them (`calls::extra_args`). Typed locals cost a return nothing then (a
  frame of 32 registers whose `this` is the only reference: 11.3 ns a call and return before,
  6.8 now, x64); the return of any other function is the loop it was.

A dead temporary keeps its reference until its register is overwritten or the frame returns.

## Calls

- **JS to JS** (`calls.rs`): the caller builds the window `callee, link, link, this, args...` in
  consecutive registers (`Call A B`: callee in R[A], `this` R[A+3], B arguments from R[A+4]); the
  callee's base is the `this` slot. `enter` checks the register stack, fills missing parameters
  with `undefined`, writes the links and jumps to the callee's first instruction: **no native
  recursion, no copy, no allocation**. A frame past the stack's end is the RangeError "Maximum
  call stack size exceeded".
- `CallM` keeps the `this` the compiler put in the window; `Call` passes `undefined`.
- `CallT A Bx` calls the typed function module slot Bx holds, with exactly its parameters: a
  `GetMod` and a `Call` in one instruction, which the verifier proves ([bytecode.md](bytecode.md)).
- `CallI A Bx` calls the host function an import's slot holds, with its declared arguments in
  typed registers, its result in its own representation: its fast entry on the window as it is
  ([host-imports.md](host-imports.md)).
- A function with a rest parameter has `REST` (255) as its parameter count, so every call of it
  takes the cold path that gathers the arguments (`spread.rs`, `pack_rest`); the hot path is
  unchanged. A call with a spread builds its arguments as one array and `CallSpread` moves them
  into the window.
- **`new`** is a call too: `New` (or `NewSelf`, which copies the callee as the new target) makes
  the object and enters the constructor, which returns to `NewEnd`. The new target travels in the
  window's `this` slot, then in the VM to the constructor's `NewTarget`.
- A bound function, a proxy and `call` / `apply` run nested.
- When the callee's closure has compiled code (`Closure::entry`), `enter` calls it on the frame it
  just built and continues at the instruction it returns ([jit.md](jit.md)).

**Native functions** (`natives.rs`, the contract in `crates/core/src/native.rs`; how to write one
is `crates/builtins/README.md`). A builtin is safe Rust:

```rust
fn(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw>
```

`Handle` is a value that owns one count; `this` and the arguments are the frame's registers lent
as handles. `Throw` means "an exception is pending in the VM", and only `Cx` makes one. A `Handle`
excludes the bits of `EXCEPTION`, so `Result<Handle, Throw>` is 8 bytes whose `Err` is that
sentinel: `call_native`, the one place a native is called, converts nothing. `call_native`
records where the call's arguments end (`Vm::native`); by the frame rules everything above is
free, and `Cx::call` builds a pseudo-frame there and runs the interpreter on it, nested
(`Vm::call_at`). An exception the callee does not catch stops at the pseudo-frame (it has no
`Proto`) and comes back as `Err(Throw)`, still pending, so `?` hands it to the unwinder of the
frame that called the native. The builtins crate forbids `unsafe`: it reaches the VM only
through this contract. The realm is data (`tsundere_builtins::REALM`): global bindings, classes
and tables the VM instantiates per context.

**Accessors** (`accessors.rs`). An inherited getter or setter that is a JS function, cached at the
property instruction (`GetPropGetter`, `SetPropSetter`), runs as a frame, not a nested run: the
frame is built above the caller's registers with the property instruction's address below it,
and returns to one of two instructions that belong to no function (`GetterEnd`, `SetterEnd`),
which finish the property instruction in the caller. So does an own getter or setter at a site
that has seen one shape (`GetPropGetter` / `SetPropSetter` with the receiver's slot). A recursion
through such accessors is bounded by the register stack like any call. An own accessor at a site
of several shapes, and an accessor that is not a JS function, run nested through the generic path.
A getter whose code is `return this.name`, where that read's own cache answers for the receiver,
is not entered at all: the property instruction reads the slot the getter would read
(`accessors::plain_getter`); nor is a setter whose code is `this.name = v` (its one parameter),
where that store's own cache answers for the receiver with a writable data slot (an own slot, a
typed field given a number, the shared cache's own slot): the property instruction stores where
the setter would store (`accessors::plain_setter`; `set x(v) { this._x = v }`, x64: 12.1 ns a write
before, 7.7 now; an own setter of `Object.defineProperty`, 23.4 before, 8.4 now).

**Inlined calls** (`guards.rs`; what is inlined: [language.md](language.md), "Inlined calls"). A
small method's or getter's body the compiler put in its caller runs in the caller's frame, behind
a guard, with the call or the read as written after it as the slow path:

```text
GuardFn A      + F, body     to the body when R[A], the method the call read, is a closure of
                             the module's function F; else on (the call as written)
GuardGetter A  + atom, cache (shape: 2, slot address: 2, epoch), F, body
                             to the body when R[A] is an ordinary object whose property is an
                             accessor (its own, or up its chain) whose getter is a closure of F
```

F is a function of the module, named as `Closure` names one, so a guard is one pointer compare of
the closure's `Proto`. Neither raises, runs code of the program or writes a register. The call or
the read as written follows the guard and jumps over the body, which ends where the site does: the
path a guard proves takes no jump but the guard's. A method's body runs on the window its call
built (`this` and the arguments where the call put them, its locals above), a getter's at its
receiver's register or above the caller's; a return is its value written into the call's result
register (by the instruction that computes it, or a move) and, but at the body's end, a jump past
the site. `GuardGetter` finds the accessor as the read would (an ordinary
object, `KIND_OBJECT`, has no property its kind answers without its shape), through its own cache
of one shape whose accessor is up the chain (proved as `GetPropGetter`'s, by the receiver's shape
and the prototype epoch; the pair read at the cached address each time, so a getter replaced in
place is seen), then the shared cache (`poly.rs`, whose read answers it fills with what it proves,
as a read of the property would), then the lookup; an own accessor is looked up each time.

## Exceptions

- **One pending exception.** A raise stores the thrown value in `Vm::exception` and returns
  `EXCEPTION`; the body that sees it calls the unwinder (`throw.rs`), out of line.
- **The unwinder** looks, from the raising instruction, for the first entry of the function's
  handler table (`Proto::handlers`: start, end, target, register; innermost first) whose range
  holds it. Found: the value goes to the entry's register and the frame continues at its target.
  Not found: the frame is popped as a return pops it, and the search goes on at the caller's
  call instruction (or the property instruction that entered an accessor frame). A pseudo-frame
  stops it: the nested run returns `EXCEPTION` to the native that made it, or to the host.
- **`try` costs nothing on entry.** It compiles to handler entries
  (`crates/compiler/src/compile/tries.rs`). `finally` is compiled by duplication, with no
  subroutine opcodes: a copy after the block, one after the catch clause, one as the catch-all
  handler that rethrows, and one inline before every `return`, `break` or `continue` that leaves
  the `try`. Nesting multiplies the copies.
- **Errors are objects** of the realm's error classes; the VM raises JS's kinds with V8's messages
  (`error.rs`). What the engine cannot represent raises "... is not supported by this engine"
  (`error::unsupported`), a TypeError or, for a size, a RangeError ([language.md](language.md)).
- **`stack`** (`crates/core/src/trace.rs`): nothing is recorded when an error is made. When an
  error with no `stack` of its own is thrown, the unwinder notes each frame it passes, across
  native calls, and when the exception is taken the lines become the error's own hidden `stack`:
  frames only, innermost first (`    at f (app.js:2:3)`). An error never thrown reads
  `Error.prototype`'s accessor (`name: message`). `TSUN_TRACE_THROW=1` prints each frame an
  exception passes. An inlined body is no frame: an error it raises lists its caller's frame at
  the statement of the call, and no frame of the inlined function.
- **Compiled code never unwinds.** An instruction it runs that raises makes it leave with that
  instruction's index and `JIT_THROW`, and the search starts there, so every frame the unwinder
  sees is an interpreter frame.

## Generators and async functions

`generator.rs`, `delegate.rs`, `iter_async.rs`; the drivers are the builtins'
(`builtins/promise.rs`, `async_generator.rs`).

- **A generator's frame lives on the heap.** A call of a generator function enters its frame,
  runs its parameters' prologue, and `GenStart` moves the frame's registers into a generator
  object (a host object) and returns it. `next` / `throw` / `return` rebuild the frame above a
  pseudo-frame and run it nested; it comes back by `Yield` (registers moved out again), `Ret` or
  an exception. Counts move with the registers; only the live ones are kept.
- **A `yield`** is `Yield A` + `Resume B`: `next(v)` puts `v` in R[B]; `throw(e)` raises `e` there,
  inside whatever `try` covers the `yield`; `return(v)` falls into a `return` compiled at that
  place. `ResumeRaw` hands the mode to the code where it must decide itself (`yield*`, `Delegate`).
- **An async function** is the same frame with `AsyncStart`: the realm's `async_start` returns
  the call's promise and drives the frame; `await e` is a `Yield` that says it awaits, resumed from
  a job with the value or the reason. An async generator's frame is wrapped by
  `async_generator_start`, which keeps its queue of requests.
- **Jobs.** Settling a promise queues a job per reaction (`Cx::enqueue_job`); the host runs them
  (`Context::run_jobs`, `tsun_run_job`; `tsun-dev` after the top-level code). A job runs in the
  context of the code that queued it.
- **Iteration** (`iter.rs`): an iterator is two registers. An array or a string whose
  `[Symbol.iterator]` is the realm's is walked by the VM (no iterator object, no call), and a
  generator whose `next` is the realm's is resumed directly; anything else is the protocol. A
  map's or a set's iterator (what `map.values()` gives, or `[Symbol.iterator]` of either) whose
  `next` is the realm's is stepped by the VM (`collections.rs`): its own step, with no call of
  `next` and no result object; the iterator object is there as JS has it, so one the program
  holds goes on where the loop left it, and closing it is the protocol's (`for (const v of
  map.values())` over 1000 entries: 17.5 ns an entry before, 7.0 now; over 10, 330 ns a loop,
  137 now; an array's walk is 3.5). A builtin `[Symbol.iterator]` (a map's, a set's) and a builtin
  iterator's `next` are called in place, not through a nested run. `for (const [k, v] of x)` of
  two names in registers is one step (`IterNextPair`, [bytecode.md](bytecode.md), "Pair loops"):
  an entries walk's key and value with no array made, an array the VM walks read in place, any
  other value taken apart by the pattern's own paths. A `for..of` left early closes its iterator
  through a finalizer (`IterClose`).

## Stacks and limits

- **The register stack** bounds plain recursion: past its end, a RangeError. A plain call uses no
  native stack, so recursion runs deep (a function of a few registers recurses more than 200,000
  levels).
- **The native stack** is used by nested runs: a native function calling JS (`Cx::call`), an own
  accessor, a conversion's `valueOf` / `toString`, `call` / `apply` / `bind`, a builtin's
  callback, a generator's resumption, and the conversions of nested values. The host's entry
  records the stack position, and past `DEFAULT_STACK_BUDGET` (256 KB below it; about 350 levels
  of a recursion through `map`) the nested run raises JS's stack-overflow RangeError. A host on a
  thread with more stack raises it (`Engine::set_stack_budget`, `tsun_set_stack_budget`).
- **Compiled code** uses the native stack for its calls; it hands a call to the interpreter when
  the native stack is low, so deep recursion continues interpreted ([jit.md](jit.md)).
- **No fuel and no time limit.** The interpreter does not count instructions: a loop that never
  ends runs until the process is stopped (programs nobody vetted belong in a child process). The
  only fuel is the JIT's test mode, `TSUN_DERE_FUEL` ([jit.md](jit.md)).
