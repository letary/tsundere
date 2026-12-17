# Bytecode

The instruction format, the opcode table, the bytecode file and its version rule, the verifier
every module passes, and the fuzzer that tests the verifier. How instructions run is
[interpreter.md](interpreter.md).

## Instructions

Register-based, in fixed 32-bit words (`crates/core/src/opcode.rs`):

```text
op:8 A:8 B:8 C:8      most instructions
op:8 A:8 Bx:16        a constant, a module slot, a function, an immediate
op:8 sJ:24            Jmp
```

An instruction may be followed by AUX words: a conditional jump's offset (counted in words from
the instruction after the jump and its AUX word), a property name's atom, a literal's shape, a
typed field's name and miss, and the words of an inline cache ([objects.md](objects.md), "Inline
caches"). Registers are 8 bits: a function has at most 250 (the compiler refuses one that needs
more: there is no wide form), and at most 255 captured variables.

Conventions of the names, which the table keeps:

| Pattern | Meaning |
|---|---|
| `AddK`, `JLtK` | the last operand is an index into the function's constants |
| `AddI`, `SubI`, `GetElemI` | a small immediate in the instruction |
| `J...` / `JN...` | compare and jump / its negation, one instruction plus the offset; loops test at the bottom |
| `...F` / `...W` | a typed instruction: its operands are doubles / int32s, no tag tested |
| `...KF` / `...KW` | the same with a constant operand |
| `AddIW`, `SubIW` | a proved int32 step, a loop counter's (a RangeError if it overflows anyway) |
| `AddWrap`, `SubWrap`, `MulWrap` | `i32(a op b)`: wraps as `| 0` does |
| `ToF64`, `ToI32` | the gates `f64(x)`, `i32(x)` |
| `GetFieldNF`, `GetFieldNW`, `GetPropN` | a read and `+x` of it in one instruction: a typed field (a class's, an object type's), a property declared `number` ([language.md](language.md), "Number hints") |
| `GetElemFN`, `GetElemFNI` | `+a[i].x`: an element's read and its field's in one instruction, the element in no register; the field's kind (`f64`, `i32`, a property declared `number`) and the slot its cache proved in the last AUX word |
| `GetProp*`, `SetProp*` | a property access with its 7-word cache; the generic form rewrites itself |
| `GetFieldD`, `SetFieldD` | a declared field's read or write, of any kind, off a receiver predicted its class's instance: the cached read or write of one shape, the generic one its slow path ([language.md](language.md), "Declared fields") |
| `MathF` | `Math.f(x)` computed in place, with the offset of the code after the call as written ("Math calls", below) |
| `MathNF` | the same where the result flows into typed code: the double, with no conversion after ("Math calls") |
| `StrCodeAt` | `s.charCodeAt(i)` taken in place, with the offset of the code after the call as written ("String calls", below) |
| `IterNextPair` | a `for..of` step and the `[a, b]` of its value in one instruction ("Pair loops", below) |
| `GuardFn`, `GuardGetter` | the guard of an inlined method's or getter's body, with the function it proves and the offset of the call or the read as written ("Inlined calls", below) |
| `Get...F` / `Set...F` (`GetFieldF`, `GetElemF`, ...) | a guarded typed access with a miss jump ([language.md](language.md)) |

A function is a `Proto` (`crates/core/src/vm.rs`): its code, constants, register and parameter
counts, exception handlers, captured-variable descriptors, array templates (`NewArrK`), its
typed signature (`Proto::sig`) or a class's layout (`Proto::layout_fields`, each field with its
kind: [objects.md](objects.md), "Class layouts", and the values of the fields for a `new` made
without its call and for their definitions at once, `Proto::layout_values`),
and its positions for
stacks. A `Module` is its functions, the index of `main`, its module slots by name with their
types (`SlotTy`: any value, `F64`, `I32`, `Fn(f)`, the slot of typed function `f`, or `Host(i)`,
the slot of the host function it imports as import `i`), and its import table
([host-imports.md](host-imports.md)). The first slots are the realm's globals, in the order the
realm lists them.

`Proto::new` and `Module::new` are `unsafe`: the interpreter trusts its bytecode completely.
What makes a module safe to run is the verifier, below.

### Math calls

`Math.abs(x)` as written is four instructions: `Math` read, the property read off it, the argument
put in the window, the call. Game code makes such calls by the hundred (2 to 3 % of the
instructions of two game bundles are the first two alone), so a call of one of 23 functions
(`interp::MATH_FNS`: `abs`, `sqrt`, `floor`, `ceil`, `round`, `trunc`, `sign`, the trigonometric
ones, `exp`, `log`, `log2`, `cbrt`, `fround`, and `min`, `max`, `atan2`, `hypot`, `pow` of two)
with exactly its arguments is compiled as the arguments, then `MathF`, then the call as written:

```text
<the arguments into the window>
MathF   w, n, f  -> done
GetMod  w+3, Math
GetProp w, w+3, .f
CallM   w, n
done:
```

`MathF` computes the result and jumps to `done` when the module's `Math` is the realm's object
with the layout the realm gave it, its property `f` still the realm's function, and every argument
a number; else it does nothing, and the call is made. Each condition is read from the heap when
the instruction runs (`interp/math.rs`), so a program that replaces `Math.max` or `Math` gets its
own. The result is the builtin's to the bit: the instruction calls the builtin's arithmetic
(`Realm::math`). One thing differs from the text: `Math.f` is looked at after the arguments are
evaluated, where the text reads it before them.

x64, interpreted, ns a call (the loop around it taken off): `Math.abs(x)` 5.6 as written and 3.7,
`Math.max(a, b)` 7.6 and 4.4, `Math.sqrt(x)` 5.6 and 3.3. Compiled code takes the call as written
every time (it knows the callee by its function and computes it inline: [jit.md](jit.md)), so it
runs what it ran.

**Where the result flows into typed code** (a typed variable, typed arithmetic:
[language.md](language.md), "Inference") the call as written is followed by `ToF64`, and the
instruction before them is `MathNF`:

```text
MathNF  dst, x, f  -> done
<the arguments into the window, where they are not there>
GetMod  w+3, Math
GetProp w, w+3, .f
CallM   w, n
ToF64   dst, w
done:
```

The proof and the arithmetic are `MathF`'s; the result is the kernel's double written to `dst`
as it is, where `MathF` makes an int32 of an integer for `ToF64` to make a double of again. The
arguments are the registers from `x`: the window's, or, for a lone argument that is a variable in
a register, the variable's own (it is moved into the window after the instruction, for the call
alone). The verifier holds `dst` a double on the jump's edge, and untouched on the other.

x64, ns an iteration of a typed loop, `s += Math.sqrt(x)` and `s += Math.abs(x)` (the loop with
a multiplication there: 3.8 interpreted, 0.44 compiled): interpreted 6.7 and 6.7 with `MathF`,
5.4 and 4.9 with `MathNF`; compiled 2.0 and 1.9, now 1.7 and 1.0 ([jit.md](jit.md)).

The compiler also knows the numbers of `Math` (`Math.PI`, `Math.E`, ...: read-only by the
specification) in a module that never binds or assigns a `Math`, and folds arithmetic of
constants: `Math.PI * 2 * x` multiplies by one constant, `x * (Math.PI / 180)` is typed code with
no read (`x * Math.PI * 2` stays two multiplications: the text multiplies `x` first). `Math.PI *
x` took 3.3 ns over the same with a literal; it takes what the literal takes.

### String calls

`s.charCodeAt(i)` is the same shape for a method of a value: the receiver and the argument, then
`StrCodeAt`, then the method's read and its call as written:

```text
<the receiver into w+3, the argument into w+4>
StrCodeAt w  -> done
GetProp   w, w+3, .charCodeAt
CallM     w, 1
done:
```

`StrCodeAt` puts the unit in R[w] (an int32) and jumps to `done` when the receiver is a string,
`String.prototype.charCodeAt` is still the function the realm put there, and the argument is a
number that names a unit; else it does nothing, and the call is made: another receiver, a method
replaced or deleted, an index past the end (NaN), an argument to convert. A string has no
property of its own but its units and `length`, so the prototype's slot is the whole proof, read
when the instruction runs (`interp/strcode.rs`). Compiled code calls the same test with the two
values (it reads no frame). One thing differs from the text, as with `MathF`: the method is
looked at after the argument is evaluated.

x64, ns a turn of a hash loop (`h = (h * 31 + s.charCodeAt(i)) | 0`), as written and with the
instruction: interpreted 19.4 and 11.2, compiled 15.3 and 6.5 (the loop without the call: 10.6
and 3.6).

### Pair loops

`for (const [k, v] of map)` as written steps the loop's iterator into a register, then takes the
value apart with an iterator of its own: `Move`, `IterInit`, `IterStep` twice, `IterClose`, and
an array for each entry of a map to be taken apart. When the head is `let` or `const` with an array
pattern of exactly two names, each with no default and no annotation, each in a register (one a
closure captures is a cell made at each iteration, which the pattern's code stores), the loop's
step is one instruction:

```text
IterNextPair a, b, it  -> body      R[a], R[b] = what [a, b] binds from the next value
```

The pattern's code stays for every other head: a hole, a default, a rest, a nested pattern, one
name or three, `var`, an assignment target, a captured name, `for await`, `for..in`.

The instruction writes the two values, or nothing when the iterator is done or anything raises
(the names are the loop's: nothing reads them after an exception). Its value is taken apart as
`[a, b]` takes it ([interpreter.md](interpreter.md), "Iteration"): a map's or a set's entries walk
gives its key and value with no array made, an array the VM walks (no hole, two elements or more,
`Array.prototype[Symbol.iterator]` still the realm's: `realm::plain_array_walk`) its first two,
read where they are; anything else goes through the instructions' own paths (`init`, `step` twice,
`close`), so a replaced `[Symbol.iterator]` runs and a value that is no iterable throws. A throw
there is inside the loop's range, whose finalizer closes the outer iterator, as JS does when a
binding fails; its position is the loop's step, where the pattern's code put it at the pattern.

x64, interpreted, ns per entry over 1000: `for (const [k, v] of map)` 23.0 and 9.4 (`values()`:
7.0), over an array of pairs 15.3 and 7.2. Compiled code runs the instruction as a step.

### Inlined calls

A small method's or getter's body the compiler inlined ([language.md](language.md), "Inlined
calls") sits between its guard and the call or the read as written:

```text
<the receiver into w+3>                      <the receiver into rX>
GetProp   w, w+3, .m                         GuardGetter rX, .p, fn#F  -> body
<the arguments into w+4..>                   GetProp   rD, rX, .p
GuardFn   w, fn#F  -> body                   Jmp       end
CallM     w, n                               body: (Move b, rX)
Jmp       end                                <the body on b.., its result into rD>
body: <the body on w+3.., its result into w> end:
end:
```

The guard's function is the module's function whose closures the body is the code of (the word
before its jump, as `NewStruct`'s constructor is named); `GuardGetter` has a property
instruction's name and cache words before it. Each jumps to the body when the call or the read
would run that function, else goes on to the call or the read as written, having done nothing
([interpreter.md](interpreter.md), "Inlined calls"). The body is the method's own code with its
registers moved to the frame's place, its constants and templates the caller's, a return its value
written into the result (by the instruction that computes it where nothing jumps between the two,
else by a move) and a jump to `end` (none at the body's last instruction): the verifier proves it
as any other code of the caller, and compiled code runs `GuardFn` inline (a load, a compare, a
branch) and `GuardGetter` as a step ([jit.md](jit.md)).

## The opcode table

Every opcode is declared once, in `for_each_op!` (`crates/core/src/interp/mod.rs`): its name, the
number of words it occupies, its operand form (`opcode::Form`: what each of A, B, C, Bx means,
and its AUX word) and the path of its handler. The table generates:

- the `Op` enum and `opcode::len`, the one place an instruction's length is read;
- both dispatchers from the same handler bodies ([interpreter.md](interpreter.md), "Dispatch");
- the disassembler's decoding (`dis.rs`, `tsun-dev dis`, `tsundere_vm::file::disassemble`);
- the file's encoding of each instruction, field by field;
- the fingerprint the file carries (below).

There are 245 opcodes of the 256 a byte names. **Adding one** is its body in the submodule of its topic, one line
in `for_each_op!`, and its rules in the verifier (`verify/flow/rules.rs`), an exhaustive match: a
new opcode without rules does not compile. An opcode the JIT does not know runs through its
handler or is an exit ([jit.md](jit.md)), so the JIT never blocks one. Any change of the table
changes the file's fingerprint (below).

## The bytecode file

A compiled module as bytes: `crates/core/src/bytecode/` (`write`, `read`; the exact layout is
its module comment). `tsundere_vm::compile` and `tsun-dev compile app.js -o app.tsb` write one;
`Program::from_bytes` and the C API's `tsun_eval` (on bytes that start with a 0 byte) load one.

```text
magic "\0tsu"  version u32  opcodes u32 (the opcode table's fingerprint)
preamble       u32 length, then the text
host           u32 length, then the bridges and the imports (host-imports.md), readable alone
module         u32 length, then: texts, shapes, slots, constants, array templates, main,
               the functions' records, and the code as three streams
debug          the rest of the file, optional: sources, positions, real names
```

- **Nothing of the process is in it.** A property name is an index into the file's texts,
  interned when read; a string constant an index too, its cell made when read; an object
  literal's shape an index into the file's key lists (with its slots' kinds, for a literal made
  in a typed layout: [objects.md](objects.md), "Literal layouts"), built when read; a module slot
  is known by its name, so a file loads into a realm that has more globals than the one it was
  compiled for (one that names a global the engine lacks is refused by that name). Inline caches
  are empty in every file and their words are left out: `write` verifies the module first, and
  the verifier refuses a filled cache.
- **Compact.** After the fixed words everything is LEB128 varints (zigzag for signed numbers). An
  instruction is its opcode byte and only the fields its form uses, split into three streams
  (opcodes, byte operands, varints), which compress better apart. Texts, constants and shapes
  are shared and the most named come first (one-byte indices). Array templates of decimals are
  stored as mantissa and exponent when that division gives the double's exact bits.
- **Canonical.** A varint in more bytes than it needs is refused, and a field the form does not
  use must be 0 in memory, so a module read back writes the same bytes.
- **Trusts nothing.** Every number is read within its bound, every count checked against what is
  left before memory is reserved, every index against its table, and the module goes through the
  verifier before the caller sees it. A damaged or hostile file is refused or is another valid
  program; no part of a file is named twice where that would multiply what it makes.
- **The preamble** is the `//` comment lines the script started with (a bundler's header), kept
  as text right after the fixed words in every version of the layout: a host reads it
  (`file::preamble`, `tsun_bytecode_preamble`) or replaces it (`file::with_preamble`) without
  an engine of the file's version and without compiling. Positions count its lines, so a stack
  names lines of the whole script.
- **The debug section** holds the sources, each function's positions (an instruction, a source, a
  line and a column) and real names (`at Player.update (/src/player.ts:42:7)` for what runs as
  `t`). Cut off, the file loads the same, and a stack names a frame by function index and
  instruction (`at t (#12+34)`), which the section decodes.

### Versions

A file belongs to the engine that wrote it. Its header carries:

- **`VERSION`** (`bytecode`, 14 at this commit): changed by hand when the layout changes, or
  when an opcode keeps its name and form but not its meaning, and with each format the engine
  releases (11: `StrCodeAt`; 12: `IterNextPair`, a function's layout fields with their kinds
  and its layout values, an object literal's shape with its slots' kinds, `NewStruct` of six
  words, of any class with its layout's values, a field given no argument by its two bits of
  the dense word, and `InitFields`, and the guards of inlined bodies, `GuardFn` and `GuardGetter`;
  no struct class's fields any more, nor `ClassClose`; 14: `MathNF`);
- **the opcode table's fingerprint** (`bytecode::opcodes`): an FNV-1a hash of every opcode's name,
  length and form, in order. Adding, removing, reordering or reshaping an opcode changes it with
  nobody having to remember a number.

`file::fits` compares both before anything else, and `read` refuses a mismatch as
`LoadError::Version`, an error of its own, so a host falls back to the source and writes the file
again. A file of another table is another language. The workspace's rule
(`Cargo.toml`): a change of the file's format is a new minor version of every crate, and a patch
version reads the files of its minor version. `TSUN_ATTITUDE=1` makes the refusal say what the
engine thinks of the file first.

## The verifier

`crates/core/src/verify.rs` and `verify/`: proves, before a module runs, every assumption a
handler makes of its bytecode, so that no module it accepts makes the interpreter read or write
memory it should not. **Its module comment is the contract**: each assumption, the handler that
makes it, and whether it is proved, tested at run time, or trusted. Where a property is hard to
prove exactly, it rejects.

**When it runs.** On every file (`Program::from_bytes`, `tsun_eval` of bytes), on what
`tsundere_vm::compile` makes, and on every module when `TSUN_VERIFY=1`. `Context::eval` of source
trusts the compiler and does not verify. A rejected module is not run: the host gets the reason.

What it proves, in short:

- **Structure** (`verify/structure.rs`, every instruction, reachable or not): real opcodes, whole
  instructions, operands within bounds (registers below the frame's count, constants, slots,
  functions, captured variables, templates, atoms that exist), jumps and handlers on instruction
  boundaries, caches empty, no VM-only opcode (`Halt`, `GetterEnd`, `SetterEnd`), constants a
  literal could be (a NaN only the canonical one), a header the call rules can use; a class's
  layout values constants of their fields' kinds, no heap value (a string field's a placeholder,
  which the compiler's `NewStruct`s give the string as an argument), which `NewStruct` names only for
  a base class of at most 16 fields that has them and `InitFields` appears only in such a
  class's constructor; an inlined body's guard names a function of the module and its miss an
  instruction.
- **Registers** (`verify/flow.rs`, a forward dataflow over every edge: fall-through, jumps, the
  exception edge into the first handler that covers an instruction, a generator's resumption).
  Each register has a kind (`verify/kind.rs`): a program value, an `f64`, an `i32`, a cell of one
  of those, an iterator's pair, a `for..in`'s state, a fresh array or object, a typed function,
  or nothing. Every read is checked against what its handler assumes: written before read; a
  cell read only as a cell; typed operands doubles / int32s on every path, re-derived from the
  bytecode alone; an iterator's pair the one `IterInit` made; each value `NewObj` moves into a
  number's slot of a typed literal's shape a double or an int32, as the slot's kind says.
- **Frames:** a call clobbers everything above its window ("everything above a call window is
  dead", [interpreter.md](interpreter.md), "Frames", as a property of the caller); `Yield` and
  `Resume` run only in a frame a generator resumed; a return releases exactly the frame. What
  the dataflow finds of the registers that may hold a heap value is also what a loaded function's
  returns release (`verify::release_ends`: [interpreter.md](interpreter.md), "Frames").
- **The module:** `main` captures nothing; a closure's captured cells are learned from the
  instructions that make it, so functions are verified from `main` outwards.

**What compiled code relies on.** The JIT generates no check for what the verifier proved
([jit.md](jit.md)): the kind of every typed register, and the typed functions' contract. A typed
function's closure is no value: it is only stored into the slot of its type (`SetMod` into
`SlotTy::Fn(f)`), moved, or called with exactly its parameters, each of its type, and every path
of it returns its type. `CallT A Bx` is accepted only when slot Bx has type `SlotTy::Fn(f)`, and is
checked as that slot's `GetMod` and a `Call` of `f`. So the slot holds `undefined` or a closure of
`f`, nothing else, and a direct call from compiled code guards it with one test (is it an object).
An import's slot (`SlotTy::Host`) is never written by the program: it holds what the link put
there, so `CallI` (its typed call) is checked against the import's declared signature, each
argument and the result in the representation its type says, and compiled code calls the function
it finds there when it is compiled, guarded by the same one test.

**Tested at run time** (the bytecode cannot say it): `new`'s new target is a constructor,
`NewStruct`'s callee is the closure it names and each number field's argument a number (and the
instance shape the layout of exactly the class's fields, `Proto::inst_whole`, which `InitFields`
tests too),
`DefProp`'s receiver is an object, a private name is a private symbol, an inlined body's guard's
callee (`GuardFn`) or receiver's accessor (`GuardGetter`) a closure of the function it names (its
`Proto` compared; any other value misses), a typed field
instruction's slot (its C, any byte in a file: a cache, which only the proof of the receiver's
shape writes, with the shape).

**Trusted:** for a file, nothing. In the process that compiled a module: that a string constant's
pointer is a live string the `Proto` owns, and that atoms and literal shapes are this process's
(checked against the runtime's tables). A proved loop step that overflows is a RangeError at the
step, not a memory error.

The test net runs every case with `TSUN_VERIFY=1` (its `verify` executor), so every run proves the
verifier accepts what the compiler emits; the `bytecode` executor sends every case through a file,
the `tree` executor through a bundler's tree.

## The fuzzer

`tests/verify-fuzz.ts` with the fuzz build (`--features mem-limit,fuzz`, `target/fuzz`). For each
case of the net, `tsun-dev fuzz-scan` compiles it once and applies seeded changes to its bytecode
one at a time (`crates/core/src/fuzz.rs`: an operand, an opcode, an AUX word, a jump, two
instructions swapped, the code cut, the header's numbers, a handler, a captured variable's
descriptor, a constant, an array template's value, a slot's type, a signature, a class's field's
kind or value, an object literal's slots' kinds, the import table), verifying each.
Every change the verifier accepts runs in a process of its own (`tsun-dev fuzz-run`) under a time
limit and `TSUN_MAX_MB`. A run may end any way a program can (normally, with an uncaught
exception, at the memory or time limit); a crash (an access violation, an abort, a panic) is a
hole in the verifier, listed with its case and seed (`tsun-dev fuzz-show <case> <seed>` prints the
changed bytecode). The same seed gives the same change in any process. `--sample N` runs every Nth
accepted change of each case (the verifier still sees them all): `tests/check.sh accept --fuzz`
runs a sample, the release level all of them.

The fuzzer found one hole: a `new` whose new target had been changed to a number, which a native
constructor read as an object. Bytecode cannot say that a register is a copy of another, so
`construct` tests the new target (one compare when it is the callee). It found a second when
internal errors became panics: a global's slot made typed, which loading refused with an
assertion. The verifier proves the globals' slots untyped against the realm of the VM that
exists (the fuzzer verifies with one), and loading refuses such a module with the reason. A fuzzer finds what a rule's
absence lets through, not everything: the contract above is the argument, the fuzzer a check of
it.
