# Objects

How objects, shapes, inline caches, arrays, typed arrays and classes are laid out and kept fast,
and what each fast path assumes. Values and the heap underneath are [values.md](values.md); the
instructions that use all of this are [bytecode.md](bytecode.md) and
[interpreter.md](interpreter.md).

## The cell of an object

Every heap cell starts with an 8-byte `Header` (`crates/core/src/object.rs`): the reference count,
the kind, and three bytes each kind uses for its own purposes (`a`, `b`, `c`). Everything a value
tags as an object starts with `Obj`, the header and a shape pointer, so an inline cache compares
the shape without looking at the kind first.

| Kind | Struct | What follows |
|---|---|---|
| plain object | `Object` | the inline slots; `hdr.b = HOST`: two more words, the box of its native data |
| array | `Array` | `len`, `cap`, `elems`, `holes`; elements possibly in the same cell |
| JS function | `Closure` | code, constants, `Proto`, compiled entry; the captured cells |
| native function | `Native` | the Rust function, its name, its `prototype`, a host's `HostFn` |
| bound function | `Bound` | target, `this`, the bound arguments |
| proxy | `Proxy` | target, handler |
| typed array | `Typed` (`typedarray.rs`) | data pointer, length, offset, buffer; possibly its bytes |

Every kind has its overflow array of named properties (`extra`) at offset 16, asserted at compile
time, so the generic property code and the overflow-slot caches read a function's, an array's or
a proxy's properties exactly as an object's. A plain object's first properties are inline slots
after `Object`; how many is its shape's `inline_cap`: an object literal gets room for its
properties (at least one, at most 60), an instance what its constructor's `Proto::inst_slots`
says the class defines. Past them, properties go to `extra`.

## Shapes

A shape (`crates/core/src/shape.rs`) is a node in a transition tree: the root is "no properties"
for a given prototype, inline capacity and kind, and each child adds one key. A shape carries:

- the **keys** in slot order, and each slot's **flags**: `ACCESSOR` (the slot holds a getter /
  setter pair, `object::Accessor`), `HIDDEN` (not enumerable), `READONLY`, `FIXED` (not
  configurable). The flags are part of the shape, so a cache that proves a shape proves the slot
  is a data property;
- the **prototype**, so one pointer compare proves both where a property lives and where the
  chain goes;
- whether properties can be added (`extensible`).

A key is found by a linear scan up to 8 keys, through a hash table above. A tree shape never
changes, its prototype included (an object that changes moves to another shape), and tree shapes
are freed only when a context the host freed is collected and its prototypes are gone
(`shape::free_dead_roots`). So a program that makes many small objects under keys of its own
invention grows the tree for its context's life.

**Counted prototypes.** A root is `counted` when its prototype is the program's own (a class's,
a function's `prototype`): every object of its shapes holds a count on that prototype. The
realm's prototypes are held by the context's state and not counted.

**Closed objects.** `preventExtensions`, `seal` and `freeze` move a tree shape to a transition of
its own (not extensible, slots `FIXED`, frozen data slots `READONLY`); `setPrototypeOf` moves the
object to the same layout over the new prototype's root. Either way the object has another
shape, so every cache keyed by the old one stops matching by construction. A write is never
cached for a shape with a read-only slot.

**Dictionary shapes** (`shape/dict.rs`). Past 64 properties (`DICT_LIMIT`) an object gets a shape
of its own, outside the tree, changed in place on every add, delete or redefinition and freed
with the object; a delete leaves a hole, squeezed out when holes are half the slots. *No cache is
ever proved by a dictionary shape*: it changes under its address, and the address is reused once
it is freed. Every place that records a shape refuses one. A dictionary carries a `stamp`, a
number no other state of any shape ever had, which changes with it.

## The prototype epoch

A shape proves what its object has, not what its prototypes have. A cache that reads past the
receiver (a method up the chain, an add that met no setter there, a property absent everywhere)
is also proved under `proto_epoch`, one counter for the runtime, which moves whenever such a
proof could break:

- an object that is some shape's prototype has a shape of the `is_proto` lineage, and every
  change of such an object's shape moves the epoch (`property::reshape`);
- becoming a prototype moves it: roots are found by the prototype's address, and a new prototype
  at a dead one's address would inherit its shapes.

A cached add is never proved for a prototype, so the one fast path that changes a shape
(`SetPropAdd`) never needs to move the epoch. The price: a program that keeps changing prototypes
loses every chain cache each time.

## Inline caches

A property instruction carries its cache in the words after it (`interp/props.rs`):

```text
GetProp*, SetProp*   [op A B C] [atom] [shape: 2 words] [slot address: 2 words] [epoch]
```

The generic `GetProp` / `SetProp` looks the property up and, when a shape compare can prove the
answer, rewrites itself: the opcode byte becomes the cached form, C the slot, the shape words the
guard. The forms:

| Form | Proved by | What it does |
|---|---|---|
| `GetPropOwn` / `SetPropOwn` | shape | an own inline slot |
| `GetPropExtra` / `SetPropExtra` | shape | an own slot of the overflow array |
| `GetPropProto` | shape + epoch | a data slot up the chain, read through its address; also a property absent everywhere (the address of a static that holds `undefined`) |
| `SetPropAdd` | shape (the child's parent) + epoch | a new property into a free inline slot, no setter or read-only property of that name up the chain |
| `GetPropGetter` / `SetPropSetter` | shape + epoch | an inherited accessor, entered as a frame ([interpreter.md](interpreter.md)) |
| `GetArrLen` | the receiver's kind | an array's `length`; anything else takes the generic read |
| `SetPropNum` | shape | a struct field's converting store |
| `GetPropPoly` / `SetPropPoly` | the shared table | a site that met a second shape |

A site's own cache holds one shape. A cached form that misses on another becomes the `Poly` form
for good and asks a table the runtime shares (`interp/poly.rs`): 2048 entries, direct-mapped by
(shape, key), each one of the answers above with the same proof. What no shape proves (an own
accessor, a name some receivers answer without their shape: `length`, `name`, `prototype`,
`__proto__`, a typed array's `byteLength`) is looked up every time. Adding a property past the
inline capacity, to a prototype or to a dictionary is not cached. The `no-ic` feature of
`tsundere-core` keeps every site generic, for measuring what the caches give.

An object literal is one instruction, `NewObj`, whose final shape the compiler computed; a class's
public field is defined by `DefField`, which caches the shape the add leads to. The private-name
instructions cache (shape, key) the same way (`interp/private.rs`).

Shape pointers and atoms in a cache are this process's: the bytecode file writes every property
instruction in its generic form with its cache words left out ([bytecode.md](bytecode.md)).

## The global-read cache

`GetGlobal` (a name the compiler found no binding for) has no cache words. The global object a
host fills is usually a dictionary, which no site cache may prove, so the VM keeps a direct-mapped
table of 128 entries by atom (`Vm::global_hits`, `interp/base.rs`): the slot, proved by the
dictionary's `stamp` or by a tree shape's address. A function reads the global object of its own
context, whoever calls it; the table is emptied when shapes are freed (`Vm::forget_shapes`).

## Functions

A function's properties grow from roots of their own (prototype `Function.prototype` or a parent
class, no inline slots), so no cache proved on a plain object matches a function. `length` and
`name` are read from the function (header, `Proto`, or the native's table entry); a constructor's
`prototype` is made the first time something reads it (`func.rs`).

## Arrays

An `Array` cell is 48 bytes: its shape, the named properties, `len`, `cap`, `elems`, `holes`.
Every reader goes through `elems`, wherever the elements are:

- **in the array's own cell**, after the struct, when it is made with its length known (a
  literal, `new Array(n)`, what a builtin returns), up to `INLINE_MAX` (58) elements: one
  allocation and one free make and drop it;
- **in a block of the size classes** (`KIND_ELEMS`, up to 63 elements) once it grows past that;
- **in a block of the system allocator** past that, grown by `realloc`.

`free_elems` tells the three apart by `elems` and `cap`. `length` and the indices are never in the
shape; an array's named properties (a match's `index`) are in `extra`.

`hdr.a` holds the array's state bits: `HOLEY`, the closing bits (`NO_ADD`, `SEALED`,
`READ_ONLY`) and the dense kinds (`DENSE_F64`, `DENSE_I32`). The element fast paths read the kind
and that byte as one 16-bit compare (`is_packed_array` for writes, `is_holeless_array` for
reads), so an array with no holes pays nothing for holes existing.

- **Holes** are `Value::HOLE` in place, a pattern no register ever holds; the array counts them.
  An array with holes takes the generic paths, which read a hole as a missing property (the
  prototype chain included). There is no sparse representation: one operation adds at most 2^24
  holes (`MAX_GAP`); past it, a RangeError.
- **Limits.** `MAX_LENGTH` is 2^31 - 2^16 elements; growing past it, or past the memory the system
  grants, is a RangeError with the array as it was (`object::Grow`).
- **Closing** an array sets its bits; an accessor element, an element with non-default attributes
  or a `length` made read-only alone throw instead (`error::unsupported`), because `SetElem`'s fast
  path writes without asking.
- **Dense arrays** (`dense.rs`) are ordinary arrays whose kind bit says every element is a double
  (or an int32), with no hole; every store converts, closing drops the kind
  ([language.md](language.md), "Dense arrays").
- `Array.prototype` is a plain object (`Array.isArray(Array.prototype)` is false).

## Typed arrays and buffers

`crates/core/src/typedarray.rs`. An `ArrayBuffer` is a host object whose data is a `Buffer`: a
fixed block of bytes, or the host's memory. A typed array is a `Typed` cell holding a pointer to
its bytes, so the element paths read and write them with no conversion but the element type's.

- **Own bytes.** A typed array made with bytes of its own (`new Float32Array(16)`, `from`,
  `slice`, ...) keeps them in its own cell when they fit the size classes (`OWN_MAX`, 464 bytes),
  with no buffer object (`hdr.b` `OWN_BYTES`). Its `ArrayBuffer` is made the first time the program
  asks (`buffer`, `subarray`, a `DataView`), over the same bytes, and kept.
- **Bytes never move**, for as long as what they came from lives: hosts and compiled code keep
  raw pointers to them. Once a buffer is made over an array's own bytes, the two share the cell
  (`LENT`) with no count from the buffer to the array; whichever is freed last frees the cell
  (the array's free turns it into `KIND_BYTES`, which the heap walk passes over).
- A numeric key (`-1`, `1.5`, `"-0"`) is an element or nothing, never an ordinary property.
  `length`, `byteLength`, `byteOffset` and `buffer` are answered by the cell. No buffer is ever
  detached or resized.
- `BigInt64Array` / `BigUint64Array` keep 64-bit words; a read makes a BigInt, a store takes
  ToBigInt. No number's fast path takes them, so typed code meets them on its miss paths.

## Classes

`crates/compiler/src/compile/class.rs`, `crates/core/src/interp/classes.rs`, `calls.rs`.

- **`new` is a call.** `New` makes the object (its prototype the new target's `prototype`, its
  inline capacity the constructor's `inst_slots`, the root shape cached on the `Proto`) and enters
  the constructor's frame; the constructor returns to `NewEnd`, which keeps the object unless one
  was returned. A derived constructor gets no object: `super(...)` constructs the parent and binds
  `this`.
- **Fields** run in a hidden function, `%init`, called with the new object, or inline in the
  constructor where that means the same (`inline_fields`). A derived class without fields and
  without a constructor is skipped by `new` (`FORWARD`).
- **Methods, accessors** and a prototype's `constructor` are `HIDDEN` slots, so they are not
  enumerated.
- **Private names** are symbols no program can spell, made each time the class is evaluated. A
  `#x` field is an own hidden property under that key, so shapes and caches serve it; private
  methods are checked by a brand, one more private name every instance gets. An internal key is
  left out of every listing, copy, spread and JSON, and of closing.

## Struct instances

The runtime side of struct classes ([language.md](language.md), "Struct classes"):
`crates/core/src/structs.rs` and `shape.rs`, "Struct shapes".

- A struct class's constructor lists its fields (`Proto::struct_fields`). `new` gives the instance
  the struct shape: the fields its first keys, in inline slots, each `FIXED`, not extensible, and
  `kinds` saying each slot holds an `F64` or an `I32`, every slot a zero of its kind. Reference
  fields are slots of any value.
- **The invariant** the typed field instructions read by: a slot of a struct shape holds a raw
  number of its kind, always. So every store converts first: the generic write (ToNumber, then the
  write again), the cached `SetPropNum`, `defineProperty` of a value. The shared cache is never
  filled for such a slot.
- What cannot keep it is refused (`delete`, an accessor, a new property, a new prototype: shape
  rules) or moves the object to an ordinary shape of the same layout (`freeze`, a field made
  read-only, the object made a prototype). An internal key (a private name, a `WeakMap` entry)
  keeps the kinds.

## Objects with native data

A builtin whose objects carry state (`Map`'s table, a generator's frame, a promise) makes an
ordinary object with two more words after its inline slots (`object::HOST`, `alloc_host`): the
box of its data (`Box<dyn Host>`: the data's pointer and its type's table), so the data is one
load from the object and one allocation of its own. Its properties are cached as any object's,
and the data is dropped with it. The collector sees the data's values through `native::Trace`
([values.md](values.md)).

- **`Map` / `Set`**: entries in a `Vec` in insertion order with an open-addressing index on
  SameValueZero; a delete leaves a hole, so an iteration in progress keeps its place
  (`native::collection`, the VM's: the builtins and the interpreter share it). A string key's
  hash is kept in the string ([values.md](values.md), "Strings").
- **Marks.** An object whose data is a map's, a set's or one of their iterators' says so in its
  header (`hdr.c`, `HOST_MAP` ... `HOST_SET_ITERATOR`, set when it is made from the data's type,
  cleared when the collector empties it), and the realm marks the natives it made for
  `Map.prototype.get` / `has`, `Set.prototype.has` and the two iterators' `next` (`Native`'s
  `hdr.c`, `QUICK_*`). A `CallH` site whose callee is such a native and whose receiver is such an
  object reads the table where the call would ([native-calls.md](native-calls.md)); a `for..of`
  over such an iterator whose `next` is the realm's steps it itself
  ([interpreter.md](interpreter.md), "Iteration"). A method replaced, a subclass's own, a receiver
  of another kind: the call, as written. A map of another context is a map all the same.
- **`WeakMap` / `WeakSet`** need no weak references: each instance has an internal name, and an
  entry is a hidden property under it on the key, so it dies with the key (`builtins/weak.rs`).
- **Proxies** have one shape that no cache is proved by, so every operation on one reaches a
  generic path, which asks the handler first (`crates/core/src/proxy.rs`).
