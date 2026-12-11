# Values

How a JS value is represented, who owns it, and how memory is given back: the value word,
numbers, strings, atoms, symbols, BigInt, reference counting, the allocator, the cycle collector
and closure cells. Objects, shapes and arrays are [objects.md](objects.md).

## The value word

A value is 8 bytes, NaN-boxed (`crates/core/src/value.rs`). A double is stored as it is;
everything else lives in the quiet-NaN space above the hardware's default NaN, as a 16-bit tag and
a 48-bit payload:

| Top 16 bits | Meaning |
|---|---|
| up to `FFF8`, and `FFF8_0000_0000_0000` itself | a double (the default NaN stays a double) |
| `FFF8` (payload not 0) | an object pointer |
| `FFF9` | a string pointer |
| `FFFA` | a closure cell (never a value a program sees) |
| `FFFB` | a BigInt pointer |
| `FFFC` | `undefined`, `null`, `false`, `true`; the reserved `EXCEPTION` and `HOLE` |
| `FFFD` | a symbol: the payload is its key, no pointer |
| `FFFF` | an int32 in the low 32 bits |

- **Heap tags are contiguous** (`FFF8`..`FFFB`), so "is it reference counted" is one unsigned
  compare.
- **NaNs are canonical.** Arithmetic on canonical NaNs only produces the default NaN or its
  positive twin, both doubles, so results of `+ - * /` are stored with no check. A double from
  anywhere else (libm, raw bytes, a typed array) goes through `Value::number`. A positive NaN with
  a payload would be a pointer once negated, which is why the verifier refuses such a constant.
- **`EXCEPTION`** is what a slow path returns to say "an exception is pending in the VM"; no
  instruction makes it and no register holds it. **`HOLE`** is an array element that is not
  there; only an array's element storage holds it.
- **48-bit pointers.** Android's allocator tags the top byte of `malloc`'s pointers, so on Unix
  the heap's chunks come from `mmap`.

The C header exposes this layout (`tsundere.h`), so a C host tests a type or reads a number
without a call.

**Three Rust faces of a value.** In `tsundere-core`, `Value` is the raw `Copy` word the
interpreter keeps in registers, with no ownership: counts are moved by hand, and every public
function that reads the cell a value points to is `unsafe` with its contract written down.
`native::Handle` is the owning form the builtins use (`Clone` takes a count, `Drop` gives it back).
`tsundere_vm::Value` is the host's: a counted handle tied to its engine by a lifetime, `!Send`
([embedding.md](embedding.md)).

## Numbers

A number is an int32 or a double; both are numbers to JS, and every path accepts either. An
arithmetic handler tests "both int32" (an add with an overflow check), then "both double", then
calls its out-of-line slow path (`interp/coerce.rs`), which runs ToNumeric (ToPrimitive may call
the program's `valueOf`) and handles strings and BigInts. A fast path returns `None` for a
non-number and only that branch tests for an exception, so numbers pay nothing for the rest.

The typed instructions (`AddF`, `JLtW`, ...) skip the tag tests: their operands are proved
doubles or int32s ([language.md](language.md), "Declared types"). The numeric meanings several
parts share (ToInt32, ToLength, `exponentiate`, the decimal texts) are written once, in
`crates/core/src/number.rs`.

## Strings

A string is an immutable, reference-counted cell (`crates/core/src/string/mod.rs`):

```text
Header   kind = KIND_STRING, a = flags (WIDE), b = log2 of the block when sized to grow,
         c = HASHED
len      u32: the length in UTF-16 code units
atom     u32: its atom once it was used as a property key; until then (HASHED) its hash as a
         key of a map or a set, once one was asked for
units    a byte each (Latin-1), or a u16 each when one unit is above 255 (WIDE)
```

- **Static strings.** The empty string and the 256 one-unit Latin-1 strings are cells in the
  binary, never allocated or freed (their count starts too high to reach 0), and every
  constructor returns them for that content: `s[i]`, `charAt`, `split("")` and iterating a
  string allocate nothing.
- **No ropes.** `a + b` makes a flat string. `s += x` appends in place when the register holds the
  only count of the string and its block has room; otherwise the copy goes into a block of a
  power of two, so a loop of appends copies O(log n) times. A string held anywhere else (a
  module slot, a captured variable, a property) has a count above 1 and is copied.
- **Equality** compares the cells first (the same cell, different lengths, two atoms, two kept
  hashes that differ), then the units inline (up to 32 bytes, `memcmp` past that).
- **A key's hash is kept.** The hash a `Map` or a `Set` looks a string up by
  (`Handle::same_value_zero_hash`: its units, 32 bits) goes into the atom word of a string that
  has no atom, `HASHED` in its header: a key used again (a literal, a name held in a variable or
  a table) is not hashed again. Nothing a program sees changes: an atom given to the string later
  replaces the hash, an append in place drops it with the old units, and the atom word is read
  only through the string module (`atom_word`, `kept_hash`).
- **Length limit:** `MAX_LEN`, 2^29 - 24 units; past it, the RangeError "Invalid string length".
- **One module knows the layout.** `string/convert.rs` is the only definition of ToString,
  ToNumber, ToPropertyKey, the canonical array index of a key and `typeof`; ToPrimitive is
  `string/primitive.rs`. Everything else calls them.
- String literals are constants of their function, one cell per distinct content, owned by its
  `Proto`.

## Atoms

Property names are interned to a `u32`, keyed by their WTF-8 bytes (a JS string may hold lone
surrogates). The compiler interns the names it sees; a string used as a key at run time is
interned once and remembers its atom. **Only a write interns**: a read looks a name up without
inserting it (`rt::find_wtf8`), since a name never interned is on no shape, so a loop over
missing keys does not grow the table. Atoms are never freed. A number key on a plain object is
the atom of its decimal text (`o[1]` is `o["1"]`); on an array, a string or a typed array a
canonical index is an element.

## Symbols

A symbol is a property key that is no name: a number in the half of the atom space with
`rt::SYMBOL_BIT` set, so shapes, property paths and caches take it as any key, and one test
tells it apart where listing rules differ. The value is that key under the symbol tag: an
immediate, compared by bits, not counted, never freed (a program that makes symbols without end
grows the table, up to 2^31 of them). The well-known symbols have fixed keys. **Internal keys**
are symbols no program can spell (private names, each `WeakMap`'s name, a builtin's state on its
objects): `rt::is_internal_key` keeps them out of every listing, copy, spread and JSON.

## BigInt

`crates/core/src/bigint.rs`, the magnitudes' arithmetic `bigint/mag.rs`.

- A BigInt is an immutable cell tagged `FFFB`: the sign, then the magnitude in 64-bit limbs,
  least significant first, with no zero limb on top. It holds no reference, so the collector
  never looks at one.
- **Two forms, one cell.** A value of at most one limb (|x| < 2^64) is a 16-byte cell, and an
  operation on two such values computes in 128-bit integers, which none of them overflows.
  Anything larger uses schoolbook algorithms (Knuth's division); a result is always made
  without zero limbs on top, so it returns to the small form when it fits.
- **The limit** is `MAX_BITS`, 2^20 bits: past it, the RangeError "Maximum BigInt size
  exceeded", raised before the work when the size is known first (a shift, a power, a product).
- **Where the engine meets one** is the slow paths every non-number takes: no numeric fast path
  tests for BigInts. Mixing with a number is a TypeError, as in JS. No typed instruction reads a
  BigInt: a gate, a converting read or a store into a typed slot throws the TypeError the untyped
  text would.

## Reference counting

Every heap cell carries a non-atomic count in its header; the engine is single-threaded.

- **Registers own their values.** Reading a register as an operand is a borrow (no count
  traffic); a write releases what the register held (`set`). Numbers and primitives never touch
  a count.
- A dead temporary keeps its reference until its register is overwritten or the frame returns.
- **Freeing** is `object::free_one`, per kind: an object releases its slots, its overflow array,
  its native data and, for a counted shape, its prototype ([objects.md](objects.md), "Shapes").
  A free cell keeps a header marked `KIND_FREE`.
- **An object of numbers** (an instance or a literal of a typed layout whose every field is
  `f64` / `i32`: a `Vec3`) holds no reference but the count its shape may hold on its prototype,
  so its free is its cell given back. Its shape keeps the free list of its size class
  (`Shape::free_list`, set when the layout is made), and `free_object` tests the header (a plain
  object, no native data), that list, the weak references' filter and that the prototype keeps
  a count after this one's, then pushes the cell, with no loop over the slots and no queue
  (`free_numbers`); a test that fails is the whole free, as before. x64, a vector made and
  dropped in a loop: 6.3 ns an iteration compiled before, 4.5 now (2.7 for the same work on one
  vector kept), 21.1 and 18.4 interpreted; one freed from an array, 4.0 ns compiled before, 1.0
  now. bench/typed/vecmath.ts: 106 ms compiled before, 96 now (interpreted 155 and 145);
  mat4struct.ts 62 and 57 (167 and 162).
- Counts balance: the `stats` build (`tsun-dev run --stats`) prints what is still live at exit,
  and the test net requires nothing to be.

## The allocator

`crates/core/src/rt.rs`, "Allocator". Size-class free lists, 16-byte steps up to 512 bytes
(`MAX_SMALL`), over 1 MB chunks cut into 64 KB pages, each page of one size class. A larger cell
(a long string, a large object or closure) is a block of its own from the system; those that can
hold references are listed (`Heap::large`). Freed cells are reused before the heap grows.

The heap can be walked without the cells' help (`rt::cells`): pages of one class are stepped
through by its size, free cells are marked, cells past a class's bump pointer were never handed
out. That is what the cycle collector needs, at no cost to a running program.

The runtime state (heap, atoms, shape roots) is process-wide and guarded by a reentrant lock of
its own that the engine holds for its whole life (`rt::lock`). That is why there is one engine
per process, and why it moves between threads only by an explicit hand-over
([embedding.md](embedding.md)).

## The cycle collector

`crates/core/src/gc.rs`: trial deletion over the whole heap, which needs no roots (the host and
the builtins own values by count alone, so there is no list of roots).

1. *Subtract*: for every cell that can hold references, each value it holds loses one count. What
   is left on a cell is held from outside the heap.
2. *Restore*: a cell with a count left is alive, and so is everything it reaches; they get their
   counts back. The mark is the count's top bit.
3. *Free*: what was not reached is held only by itself. Each such cell is pinned, emptied of what
   it holds, unpinned, and freed by the ordinary path.

**What a cell holds** is `gc::children`, which must mirror `free_one`: every value the free
releases, named once per count. An object with native data shows its values through
`native::Trace`. The rule that keeps it sound: naming a value the cell holds no count on would
free it under its owner; leaving one out only keeps it alive.

**When.** `Vm::collect` runs when the host asks (`Engine::collect`, `tsun_collect`), when a program
calls `gc()`, when the engine is dropped, and by itself when the heap has grown by half since the
last collection, checked when the host enters the engine with no JS running. The host sets the
headroom or turns it off (`set_auto_collect`). A program that runs as one long call is never
collected by itself. A collection is safe wherever a native function runs.

**Contexts.** A freed context's prototypes are held by its state and, with no count, by objects
through their shapes. The collector takes the state's counts off too and follows a live object's
shape to its prototype: a freed context none of whose prototypes is reached is dead whole, its
modules with no live closure are dropped, its shapes freed, and every cache that knew a shape is
reset ([objects.md](objects.md)).

`TSUN_GC_STRESS=n` (the `stats` build) collects at every n-th native call, which the test net
runs to prove the rule above.

## Closure cells

A local that an inner function uses lives in a heap cell (`object::Cell`, tagged `FFFA`) once a
closure captures it: the declaring function's register holds the cell, and each closure holds the
cells it captured (they follow the `Closure` struct). Both reach the variable through the cell,
so a return has nothing to close. The variable starts at the start of its block (`NewCell`), so a
loop body gets a fresh one per iteration: the per-iteration binding of `let`. Which locals are
captured is decided before a function is compiled (`Captures`, `compile/scope.rs`); the rest are
plain registers. An arrow that reads `this` makes the enclosing function box register 0 the same
way.

The interpreter makes the cell when the first closure that captures the variable is made, not at
`NewCell`: until then nothing but the frame can reach the variable, so its register holds the
value itself (`NewCell` writes the start value; `GetCell` / `SetCell` read and write the register
or its cell, whichever it holds), and `Closure` moves the value into a new cell in the register
(`vm::new_closure`), which every later closure and the frame then share. A function whose variable
is captured by a closure made in a rare branch makes no cell in the calls that do not take it.
Compiled code makes the cell at `NewCell`, as before: it runs only frames it entered at their
start ([jit.md](jit.md)), so it never meets a variable the interpreter left in a register.

A cell is never a value: only the cell instructions (`GetCell`, `SetCell`, `GetUp`, `SetUp`) and
closure creation handle one, and the verifier proves no other instruction reads one. A typed
cell (`NewCell`'s B) is made holding a zero of its type and keeps that type for life.

## Weak references

`crates/core/src/weak.rs`. A `Weak` owns a slot holding its target's address; the runtime keeps
the slots by address, and freeing a cell empties the slots that point to it. The free path pays
one byte test of a filter indexed by address bits. A target is gone the moment its last strong
reference is (a register not yet overwritten counts), not at the end of the job as in JS.
