# Calls of host functions

A host function declared with Rust types (`tsundere-vm`'s typed functions) whose parameters are
all numbers, booleans, views of typed arrays (`&[T]`, `&mut [T]`), `Option`s of these and
`&Context` is called without the protocol of a native call: no window read by a trampoline, no
`Rc` count, no argument decoding the host writes. The interpreter calls it from a quickened call
site (`CallH`), compiled code from the call site itself; both go through one entry per function,
the **fast entry**, of one shape for every signature.

## The fast entry

`host::FastCall` is `extern "C" fn(data, argv: *const u64, argc: usize) -> u64`: the function's
`HostFn::data`, the arguments as the VM holds them (borrowed words, `argv` never null), no `this`.
It answers the result as an owned word, or `EXCEPTION`'s with the exception pending, exactly what
`HostFn::call` answers for the same call. A `HostFn` has one in `fast` or `None`.

`tsundere-vm` makes it (`typed.rs`, `fast_entry::<F, M>`: a jump to the function's one copy of the
call, `quick_entry::<F, M>`) for a `TypedFn` every parameter of which
is `Param::QUICK`: the numbers, `bool`, `&Context`, `&[T]` and `&mut [T]` of every element type
(`Elem`: `i8` to `u64`, `f32`, `f64`), and `Option` of any of these but `&Context`. It leaves
`fast` `None` for any other (strings, values, structs, host types, callbacks, lists, copies of
typed arrays, `This`, `Rest`, methods of a `Class`, untyped functions, the C API's functions).
The entry:

1. makes the VM enterable (`Vm::native_call_at`: `Vm::native`'s top past the arguments), as
   `call_native` does before any native, so its caller never touches the VM;
2. runs `TypedFn::quick`, which is `invoke` with each parameter's `hold` replaced by
   `Param::quick`: a conversion that runs nothing and refuses nothing, by `hold`'s own rule, or
   `None`. A number parameter takes an int32 and a double (an integer parameter a double below
   2^63, `to_int32`'s first case: `f as i64 as i32`); `bool` takes anything (ToBoolean);
   `&Context` takes no argument; a view takes a typed array of its element type (`u8`'s also a
   `Uint8ClampedArray` and an `ArrayBuffer`) whose elements are aligned for it; an `Option` takes
   null and undefined as `None` and anything else by its parameter's rule. Fewer arguments than
   required is `None` too;
3. lends the views as the ordinary call lends them ("Views", below): `None` again, with nothing
   lent, where that call would refuse one;
4. on `None` calls the ordinary path itself (`slow_call` → the function's `HostFn::call`, with
   `this` undefined), which converts every argument again with its order, its `valueOf` calls,
   its messages and its `Missing` rule. Nothing was done before, so nothing can be seen twice;
5. else calls the closure under its `leaf` bar, gives the views back (after the result is made
   when the result may borrow them, `IntoJs::BORROWS`), makes the result in the function's
   context (any `IntoJs`: a number, a string, a `Struct`, a typed array) and returns `finish`'s
   word. A panic is caught as in `entered`.

A function of numbers and booleans alone (each maybe an `Option`, `&Context` among them) has no
ordinary call of its own: its `HostFn::call` is `call_plain`, one body for all of them, and its
`invoke` is never compiled. `call_plain` holds the function's state for the call, converts the
arguments in order by the signature's types (`plain_args`: each parameter's `hold`, so the same
`valueOf` calls, refusals and `Missing` rule) into numbers and booleans of its own, and makes the
function's quick call on those, which takes them all. The converted arguments are not on the VM's
register stack, so the quick call is told where the VM's arguments end (`quick_entry`'s `top`,
`Vm::native_call_top` read before anything runs) and makes the VM enterable there. In an embedder
with some 350 signatures this is about 190 KB of code less (arm64, optimised for size); a call
whose argument needs converting costs about 10 ns more, one that needs none the same.

The fast entry takes no count on the function's state: its caller holds the function object (the
window's callee slot R[A] does, and nothing the call runs writes the caller's registers), and the arguments
the same way, so a lent view's array lives through the call.

## Views

The ordinary call's rules for views (`invoke`, `View::push`, `Lending`, `value.rs` `VIEWS`), which
the fast entry keeps:

- a view borrows the bytes of its whole buffer (two typed arrays over one `ArrayBuffer` are one
  borrow, told apart by the bytes, not the objects), shared or mutable as a `RefCell` is; two
  views of one call that alias, one of them mutable, refuse the later one (a TypeError naming it,
  the function not called); an empty buffer shares no byte with any;
- while a view is lent, the engine is barred (`engine::BARRED`, `LENT` per view): an entry that
  could run JS panics, so a re-entrant call cannot happen, and no JS can write, detach or resize
  the buffer; a leaf bars every entry (`LEAF`); a lending inside the call (`with_bytes`, a walk)
  that aliases a lent view panics;
- the views are given back after the closure, before the result is made unless it may borrow
  them (a `make` may then run JS), and on a panic;
- no buffer is ever detached or resized (no `transfer`, no resizable buffers:
  `crates/vm/src/limits.rs`; a buffer made with `maxByteLength` is one of fixed length), so a
  view's pointer and length read at the call stay true through it, and a non-leaf function that
  runs JS (an optional view given null, or its result after the views are given back) finds its
  arrays unchanged at the next call.

The fast entry's view (`view_quick`) is the typed array's data pointer and length, after one
compare of the cell's kind and element type as a half-word (`typedarray::data_of`) and the
alignment test; its buffer's bytes are not read. Then (`QuickLent`):

- with two view parameters or more, their buffers' bytes (`typedarray::extent`: the array's own
  cell, or its buffer's, read with no test of its type) are compared pair by pair
  (`views_clash`); an aliasing pair is the ordinary call's to refuse;
- anything barring the engine already sends the call to the ordinary path: a view lent then is
  in `VIEWS`, which only that path compares against. (From JS this does not happen: a view out
  bars JS. Only the C API, run through `interop` while a view of this API is lent, could.)
- the bars go up in one write (`LENT` for each view lent, `LEAF` for a leaf), and when a view is
  lent the call's arguments, their count and the function's signature go to `value::QUICK`
  (three words; an optional view given null lends none, and JS may then run): what
  says which arguments are lent, and how, to a lending inside the call, which `View::push`
  compares with them (their buffers' bytes found then) before `VIEWS`. One record is enough: while
  it is set no JS runs, so no other fast entry's call begins;
- after the closure both are taken back in one write each (the leaf's bar alone first when the
  result may borrow the views), and by the guard's drop on a panic.

So a call of one view costs the type test, the length and pointer, the alignment, a read and four
writes of thread-local words before the closure and two after; two views, also the comparison of
their buffers' bytes.

## The interpreter: `CallH`

A `Call` or `CallM` whose callee is a native (any: a builtin, a typed host function, an untyped
one) becomes `CallH A B C` on that call (`calls.rs`, `call_at::<true>`, `quicken_native`); C says
which it was (`CALLH_M`: `CallM`, whose `this` the window has). Its handler (`op_callh`):

- a callee that is no native: the site goes back to its form with C = `CALL_POLY` (`unquicken`)
  and runs again as that; a site so marked is never quickened again;
- a host function with a fast entry: the entry, on `fp + 4` and B; `this` is neither read nor
  written;
- any other native: `callh_native`, the call `Call` / `CallM` makes (`this` undefined for a
  `Call`), through `call_native` and the trampoline; one the realm marked (`Native`'s `hdr.c`:
  `Map.prototype.get` and `has`, `Set.prototype.has`) out of line in `collections::call`, which
  reads the receiver's table when the receiver is a map or a set (its header's mark) and makes
  the call otherwise. The answer is the builtin's own lookup (`native::collection`), with no `Cx`,
  no handles, no test of the data's type; `vmj::call` (compiled code's call of a native) takes
  the same path. What `map.get(k)` adds to a loop of 6 ns (`bench/micro/collections.js`, the
  release build, x64): an int key 11.2 ns before, 7.3 now; a string literal of 20 units 19.5 /
  9.7, the same content in another cell 21.9 / 12.2 (the string's hash kept in it, its compare
  inline);
- the result replaces R[A], whose count on the callee goes with no test (an object); an exception
  unwinds from the `CallH`, so stacks and handlers are `Call`'s.

The handler has no closure path, so its registers are its own: a site that calls natives skips
what `Call`'s handler keeps for entering a frame. `stats` builds run `gc::stress` before the
entry, as `call_native` does; `no-ic` never quickens. The host's pseudo-frame (`Vm::call`) writes
its `CallM` with `CALL_POLY` each time.

## Bytecode and the verifier

`CallH` is opcode 232, `abc(Reg, Count, Mode)`, one word, appended to the table: no number moved,
`VERSION` stays 8, the opcode fingerprint changes, so a bytecode file of the previous table is
refused as another version and the compiler, the bundler and every host are rebuilt together.
The compiler never emits `CallH`; the verifier refuses it at load (`structure.rs`, `not_at_load`)
and its flow rules list it with the VM's own opcodes. C of `Call` / `CallM` is a `No` field, 0 at
load; `CALL_POLY` is written only by the interpreter. `CallH` trusts nothing about its site: its
handler tests the callee on every call, so a quickened word proves nothing the verifier must check.
A reader that plans from code the interpreter may have rewritten decodes `opcode::generic(w)`
(a `CallH` as its `Call` / `CallM`, C cleared): the JIT's `plan` does; `vmj::call` reads the
`CallH` byte itself.

## Compiled code

A `Call` / `CallM` in `Plan::direct` (`codegen`, `call_up`) whose result is untyped tries the
fast entry where it would call through the VM (`host_call`). The direct-call site word
(`vmj::Site::seen`) has these states: `SITE_EMPTY` (9, no call yet), an entry's address,
`SITE_POLY` (11, entries of several functions: [jit.md](jit.md), "Calls"), `SITE_NEVER` (3, no
direct call) and `SITE_VM` (7). The direct guard compares `seen < SITE_OFF`
(8) as it compared `SITE_NEVER` before; below it, `SITE_VM` goes to the VM's call and `SITE_NEVER`
to `host_call`:

- the guard: R[A] an object of kind `NATIVE`, its `HostFn` not null, `fast` not null (the
  callee's own descriptor: no site learns a callee, so a callee reassigned between calls simply
  fails or passes the same test); in the fuel mode every third pass takes the VM's call;
- the arguments are lent, not moved: their bits are stored with plain stores above the
  function's registers, once those slots hold nothing to release (a dead register of an
  interpreted frame further out may lie there: `codegen::clear_above`), and the
  window is not stored at all (nothing above R[A] is read after the call before it is written);
  a slot given a value the frame holds (possibly a heap value without a count there) gets
  undefined back after the call;
- the entry is called indirectly with the platform's C convention; `EXCEPTION` leaves with
  `JIT_THROW` at the call, R[A] still the callee's, as after `vmj::call`; else the result is
  stored to R[A] and the callee's count goes;
- any guard failure but the fuel's makes the site `SITE_VM`: a builtin, a host function of no
  fast entry, a JS function without compiled code (one that a site enters directly keeps its
  entry); such a site costs one compare more than `SITE_NEVER` did;
- room on the native and the register stack is the function's entry's test for direct calls.

The code keeps no `vm` value live (the entry makes the VM enterable), which kept the frame's base
in a register in loops that make direct calls. `vmj::call` calls a native the ordinary way (only a
`SITE_VM` site or a non-direct site reaches it); `vmj::native_hook` gives `stats` / `profile`
builds the stress and the count before the entry.

## Host imports

A host function a program imports (`import { set4 } from "host:gl"`) is called through its
module slot with no lookup: the interpreter's `CallI` calls the fast entry on the window as it is,
and compiled code calls it with the function's data and entry as constants, its only guard the
slot's presence ([host-imports.md](host-imports.md), with the costs).

## Results

A result is made after the closure returns (`IntoJs`), in the function's context. Two kinds are
made with no entry into the VM when the call is a native call of that context and nothing bars
an entry (`Context::made`, where `enter` would only switch to the context and back):

- **a small typed array** (`[T; N]`, `Vec<T>`, `Box<[T]>` of at most `typedarray::OWN_MAX`
  bytes): one cell with its bytes in it, as `new T(n)` makes one, the bytes copied in where
  `new_own` wrote zeros first (`typedarray::new_own_copy`), its shape read where compiled code
  reads it (`realm::typed_shapes`: the element type's own, so `typed_shape`'s comparison of the
  class's name is not made). A larger one, or one made outside such a call, goes through
  `Context::typed_array` as before;
- **a class's instance** (`Struct`, the class named in the context: a class that extends
  nothing whose fields are exactly those numbers, `x: f64 = 0`): the instance's
  shape is found once, by making one instance the way `new` does (`host::struct_maker`), and
  kept with the class's constructor (`Inner::structs`; naming the class anew forgets it); each
  result then is a cell of that shape, its fields written as their slots hold numbers, its
  prototype counted when the shape says so (`host::new_struct_in`). The shape stays good while
  the constructor is held (a class's `prototype` cannot be replaced, and a context's shapes go
  only when it is freed) and while the constructor's own instance cache holds it under its epoch (a property of a field's name put up the chain leaves the name out of the
  layout: the result is then an object of the fields until the layout holds again). Interpreted,
  ns a result (`native_calls`, x64): a class's instance 20.0, an object of the fields 21.8;
  compiled 18.0, 19.6 (a struct class's, when there were struct classes, 20.0 and 17.8). The fields are read into a buffer of 16 numbers (32 past that), and the names of the
  fields (`structs::names`, the last ones found kept in a thread-local) only for the object of
  the fields made when no class is named (`host::object_in`).

What a result costs past that is its free when the program drops it (`object::free_object`,
the generic path of every cell) and the interpreter's window.

## Costs

Instructions per iteration of `crates/capi/examples/native_calls.rs` (x64, user space, `perf stat`
under WSL, (1,000,000 iterations − none) / 1,000,000, best of 3; a loop that calls nothing is 70
interpreted and 8 compiled), at b4cb8e2 (a fast entry for numbers and booleans only, results
made through an entry) → now:

| the call | interpreted | compiled |
|---|---|---|
| `set4(id: u32, x: f32, y: f32, z: f32)`, through a local | 250 → 249 | 134 → 133 |
| the same, a leaf | 254 → 253 | 138 → 137 |
| the same, by its global name each time / as `api4.set4` | 309 → 308 / 355 → 354 | 243 → 242 / 288 → 287 |
| no argument (`-> u32`) / one `u32` / two `f64` (`-> f64`) | 134 → 133 / 161 → 160 / 198 → 197 | 79 → 78 / 96 → 95 / 118 → 117 |
| `u32` and `bool` | 192 → 191 | 115 → 114 |
| `getMatrix(id: u32, out: &mut [f32])`: 16 floats copied into the script's `Float32Array(16)` | 432 → 232 | 392 → 169 |
| the same, `out: Option<&mut [f32]>` | 455 → 240 | 415 → 177 |
| two views, `(id: u32, a: &[f32], out: &mut [f32])` | 598 → 327 | 552 → 268 |
| `&[f32]` (a sum of 4) / `(u32, &mut [f32])` (3 written) | 422 → 222 / 440 → 251 | 391 → 174 / 400 → 189 |
| an object built while a `&[f32]` is lent: `define` × 3 / `object_of` | 2833 → 2665 / 1565 → 1399 | 2804 → 2619 / 1536 → 1353 |
| a `Vec3` result: its class's instance / an object of its fields | 634 → 477 / 554 → 533 | 572 → 415 / 492 → 471 |
| a `[f32; 3]` result / a tuple of 3 | 524 → 305 / 612 | 462 → 243 / 550 |
| an untyped function's `ctx.typed_array` of 3 floats | 621 → 467 | 588 → 434 |
| no fast entry: a copy (`Vec<f32>`) / untyped | 475 / 363 | 444 / 288 |
| an interpreted JS function of 4 numbers | 296 | 260 |

Where an interpreted `getMatrix` call goes (callgrind): the window's three `Move`s 81, `CallH` 40,
the fast entry 48 (the view's test, its lending and its giving back about 25 of them), the
closure (a copy of 64 bytes) 17, the loop 46. Compiled: the loop and the site 98 (26 more than
for one number: the array's count taken and given back as the window is built, its lent slot
written and cleared), the entry 48, the closure 17. Two views: the entry 113 (the second view's
test, both buffers' bytes and their comparison). An interpreted `set4` call: the window's `Move`
× 2 and `LoadK` × 3 120, `CallH` 40, the fast entry 37, the closure 6, the loop 46.

Results, interpreted: a `[f32; 3]` is made in 50 (it was about 260: an entry, the context
switched twice, the shape found by the class's name, zeros written and then the bytes) and freed
in 78 (`free_object`), the call and the loop 177. A `Vec3` instance is made in 182 (the maker's
lookup in the context's classes, the fields read, the cell and its three slots written; it was
about 340 with `new_struct`'s tests and `new_this`), freed in 108. What is left of a result is
the generic free and, for a class's instance, the lookup of its class in the context's list.

## Source

- `crates/core/src/host.rs`: `FastCall`, `HostFn::fast`, `Vm::native_call_at`, `Vm::native_call_top`.
- `crates/vm/src/typed.rs`: `Param::QUICK` / `quick` / `quick_lend` / `quick_views` /
  `quick_span`, `int32_quick`, `view_quick`, `view_span`, `views_clash`, `QuickLent`,
  `TypedFn::quick`, `fast_entry`, `quick_entry`, `slow_call`, `plain`, `call_plain`, `plain_args`; `value.rs` `Quick`, `View::push`, `refuses`;
  `structs.rs` `names`; `engine.rs` `Context::made`, `barred`.
- `crates/core/src/typedarray.rs` `data_of`, `extent`; `host.rs` `typed_array_of`,
  `buffer_extent`; `object.rs` `host_data_as`.
- `crates/core/src/interp/calls.rs`: `site_call`, `call_at`, `quicken_native`, `op_callh`,
  `callh_native`, `call_builtin`, `unquicken`, `CALLH_M`, `CALL_POLY`; `interp/mod.rs` the table;
  `interp/collections.rs` `call`, `realm.rs` `mark_quick`, `native/collection.rs` `get`, `has`.
- `crates/core/src/opcode.rs` `generic`; `verify/structure.rs` `not_at_load`;
  `verify/flow/rules.rs`.
- `crates/core/src/interp/jit`: `layout::NATIVE_HOST` / `HOSTFN_FAST` / `HOSTFN_DATA`,
  `SITE_*`, `native_hook`, `call`; `crates/jit/src/codegen/` `host_call`, `direct`, `call_up`;
  `plan` (`opcode::generic` where it reads code).
- Tests: `tests/cases/host-*` (tsun-dev's `TSUN_HOST=1` functions, `crates/dev/src/main.rs`,
  checked against a JS model of them under node; `host-view-detach` is this engine's own output);
  `crates/vm/tests/typed.rs` (`views_by_the_fast_entry`: the lending rules, panics included).
