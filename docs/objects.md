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
| `GetPropProto` | shape + epoch | a data slot up the chain, read through its address; also a property absent everywhere (the address of a static that holds `undefined`); also a string's or a number's property of its prototype (`s.indexOf`, `n.toFixed`), the prototype's address with its low bit set in the shape words |
| `SetPropAdd` | shape (the child's parent) + epoch | a new property into a free inline slot, no setter or read-only property of that name up the chain |
| `GetPropGetter` / `SetPropSetter` | shape + epoch | an inherited accessor, entered as a frame ([interpreter.md](interpreter.md)) |
| `GetPropGetter` / `SetPropSetter` (epoch word 0) | shape | an own getter or setter, its pair read from the receiver's slot C, entered as a frame |
| `GetArrLen` | the receiver's kind | the `length` of an array, a typed array or a string; anything else takes the generic read |
| `SetPropNum` | shape | a typed field's converting store (a typed layout's) |
| `GetFieldD` / `SetFieldD` (a declared field: [language.md](language.md), "Declared fields"; 4 words, no epoch) | shape | an own inline slot (a write's writable, of no number kind), the first shape the site meets; another shape is asked of the shared cache, which the slow path fills |
| `GetPropPoly` / `SetPropPoly` | two inline entries (shape), then the shared table | a site that met a second shape |
| `GuardGetter` (an inlined getter's guard) | shape + epoch, a plain object | an inherited accessor whose getter is a closure of the inlined function, its pair read at the cached address; a site of several shapes asks the shared table, and fills it ([interpreter.md](interpreter.md), "Inlined calls") |

A site's own cache holds one shape. A cached form that misses on another becomes the `Poly` form
for good and asks a table the runtime shares (`interp/poly.rs`): 2048 entries, direct-mapped by
(shape, key), each one of the answers above but an own accessor's, with the same proof. Before
the table it compares two inline entries in its own words, the first two shapes it met whose
answer is an own inline data slot (proved by the shape alone; a site of more than four such
shapes empties them for good): a site of two shapes reads as one of one shape does. What no
shape proves (an own accessor at a site of several shapes, a getter of a primitive's
prototype, a name some receivers answer without their shape: `name`, `prototype`, `__proto__`,
a typed array's `byteLength`, a `length` past a site's `GetArrLen`) is looked up every time. Adding a property past the
inline capacity, to a prototype or to a dictionary is not cached. The `no-ic` feature of
`tsundere-core` keeps every site generic, for measuring what the caches give.

An object literal is one instruction, `NewObj`, whose final shape the compiler computed (a typed
one's with its slots' kinds: "Literal layouts"); a class's public field is defined by `DefField`,
which caches the shape the add leads to. The private-name instructions cache (shape, key) the same
way (`interp/private.rs`).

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

## Class layouts

An instance of a class compiled from TypeScript or from a bundler's tree has its class's
properties from its `new` (`func::layout_shape`, `Proto::layout_fields`), each undefined until
the code that defines or assigns it runs, a typed field a zero of its kind
([language.md](language.md), "Typed fields"). JavaScript text keeps JS's order: a property is
there once it is defined.

- **What a class lists** (the compiler, `class.rs`): its public fields under plain names, in
  order, up to the first field under a computed name; then, when every field is listed, the
  properties its constructor's own statements assign (`this.x = v;`), in order. That is the
  order a `new` makes them in when nothing else adds a property in between.
- **What `new` gives**: the lists of the new target's class and of the classes it extends (its
  constructor's prototypes, up to the first class that extends nothing, whatever that one's own
  prototype is: its constructor calls no other), the furthest one's first (a name two classes list
  keeps its first place and the furthest one's kind), as one shape (`shape::layout`): the shape the same definitions arrive at one after
  another; or, when a field is typed, a transition of its own from that shape with the slots'
  kinds (`shape.rs`, "Typed layouts"), whose numbers' slots hold a number of their kind and
  start as a zero of it (`structs.rs` converts every store). Nothing about the object is special
  afterwards: a property added, deleted or redefined, a new prototype, closing, moves it to
  another shape as it moves any object, a typed layout's object to an ordinary shape with no
  kinds (only an internal key, a private name or a `WeakMap`'s entry, keeps them), and every
  cache is proved as before. `DefField` of a field that is there writes its slot (a second cached
  form: the shape itself, not the shape an add arrives at), a typed one's converted to its kind.
- **A name up the prototype chain is left out.** With the property the instance's own from the
  start, `this.x = v` in a constructor would write it where JS calls a setter of the chain, and a
  read would find undefined where JS finds a prototype's default. So a name any object of the
  instance's prototype chain has a property of is not given at `new`; it comes when the
  program defines it. The other fields keep their kinds: an assignment that reaches a setter adds
  nothing, so the instance keeps its typed layout; a definition of the name (a field over a
  prototype's property) is an add, which moves the instance to an ordinary shape then. The shape is proved under the
  prototype epoch, as an add is, and is made again when a prototype changed (a setter put on the
  prototype later is called). A proxy on the chain or more fields than an instance's inline
  slots (32): no layout.
- **Why:** every instance of a class has one shape whichever branch its constructor took, so a
  site that reads them stays a site of one shape (x64, a field assigned after a branch, read off
  sixteen instances: compiled 7.0 ns before, 4.7 now; interpreted 9.3 and 9.0), and it is where a
  field of a declared number kind gets its slot. A `new` costs what it did.
- **Slots.** A field's slot depends on the classes above its class in the chain, which the
  compiler may not see: a typed field instruction proves the slot from the receiver's shape when
  it proves the shape (`structs::slot_of`) and keeps it in its C, as a property cache keeps its
  slot ([language.md](language.md), "Typed fields").
- **`new` without its call** (`NewStruct`: [language.md](language.md), "Typed fields"). The compiler gives a class that extends nothing, whose instances get nothing
  but its layout's fields, each initialiser a constant, the values they hold once defined
  (`Proto::layout_values`: no heap value, a number's of its kind, which the verifier checks; a
  string literal's field holds a placeholder there, and each `NewStruct` gives it the string as
  one more argument, loaded into the window after the call's).
  Writing a field by its place in the class's list is right only when the instance's shape is the
  layout of exactly those fields: when `new` caches its instance shape on the constructor's
  `Proto` it notes whether it is (`Proto::inst_whole`, `structs::is_layout_of`: every name there,
  in order, of its kind, as a plain data property in an inline slot). `NewStruct` makes the
  instance from that shape under the proofs the cache keeps it by (the closure's shape, its
  `prototype`, still a prototype, the epoch), and misses when the shape is no such layout (a name
  left out); compiled code tests the same words. The constructor of such a class, called,
  defines its fields at once by the same proof (`InitFields`: the instance's shape the cached
  one, and `inst_whole`): each slot its value, the definitions skipped; else they run. Not a class
  with a string field: its constructor defines its fields as written.
- **What differs from JS**, all of it before the constructors are done or in the order of the
  keys (`tests/cases/class-fields-differs.js` has each as JS has it; `class-layout.ts` what stays
  the same): a field of a derived class is there, undefined, while its parent's constructor runs
  (`"x" in this`, `Object.keys(this)` see it); a property a constructor adds under a condition,
  in a loop or in a method it calls comes after the fields of the classes that extend it, not
  before; a field over a `this` its parent froze is a redefinition's TypeError, and over one the
  parent only closed (`preventExtensions`) no error.

## Literal layouts

An object literal that is the value of a place declared with an object type (a type alias of an
object type literal, an interface) whose properties are declared `f64` / `i32` is made in a typed
layout too ([language.md](language.md), "Typed fields"): the places are a `const` / `let`
declared with the type, a function's result (`return { ... }`, an arrow's expression body), an
instance field (`at: Vec2 = { ... }`), a parameter of the module's function the literal is passed
to (by the function's name, which only its declaration binds and the module never assigns), a
property of such a literal whose own type is one, and an element of an array literal that is the
value of a place declared an array of the type (`Finger[]`).

- **The shape** (`shape::literal_shape`, the function a class's layout comes from:
  `shape::layout`): the literal's keys in its own order, each with the kind its type gives it (a
  property declared otherwise, or not in the type, any value), the typed transition of those keys
  from the root of plain objects. The compiler makes it with no prototype; loading moves it into
  the tree of the realm's `Object.prototype` (`with_proto`), as an ordinary literal's shape. Two
  literals of one type with their keys in two orders are two layouts: a typed field instruction
  proves its slot by name ("Class layouts", "Slots"), so a site that meets both has two shapes,
  as it would for two ordinary literals.
- **`NewObj`** makes it with its values: each typed property's value converted to its kind right
  after it is made, before the next property's (`ToF64` / `ToI32`, `+x` / `x | 0`; a typed value
  as it is, a literal as the slot holds it), as a store converts. The verifier proves each value
  moved into a number's slot a double or an int32 ([bytecode.md](bytecode.md), "The verifier"),
  and the file keeps the kinds with the shape's keys. From then on it is an object of a typed
  layout as a class's instance is: every store converts (`structs.rs`), and every change of its
  shape leaves it an ordinary object.
- **Nothing up the chain matters.** A literal defines its properties (CreateDataProperty): in JS
  each is its own from the start, whatever `Object.prototype` holds (a setter of the name, a data
  property, a method such as `constructor`), and so it is here. So no name is left out, unlike a
  class's layout, whose properties JS makes later by assignment, and no proof waits on the
  prototype epoch: the shape is the module's, made once.
- **Which literals** (`compile/structs/rules.rs`, `literal_layout`): one whose properties are all
  plain (a name or a number given once with a value, a shorthand, a method: no spread, computed
  key, getter, setter or `__proto__`), at most 32 of them (`structs::MAX_FIELDS`), with each
  property its type declares `f64` / `i32` as a value or a shorthand. Any other is an ordinary
  literal, as before. Not yet: a literal passed to a method or a constructor, or written into an
  array, which is made as before.

## The invariant of a typed layout

The runtime side of typed fields ([language.md](language.md), "Typed fields"): `crates/core/src/structs.rs`
and `shape.rs`, "Typed layouts". (The struct classes, whose closed layout refused what would
break it, are gone: language.md, "Struct classes (removed)".)

- **The invariant** the typed field instructions read by: a number's slot of a typed layout holds
  a raw number of its kind, for as long as the object has the shape. So every store converts
  first: the generic write (ToNumber, then the write again), the cached `SetPropNum`,
  `defineProperty` of a value, `DefField`, `InitFields` (constants of their kinds, which the
  verifier proves). The shared cache is never filled for such a slot.
- What cannot keep it moves the object to an ordinary shape of the same layout, whose slots are
  still what they held: a property added or deleted, an accessor, a new prototype, `freeze`, a
  field made read-only, the object made a prototype. An internal key (a private name, a `WeakMap`
  entry) keeps the kinds.
- The free reads by it too: an object of a layout whose every field is a number holds nothing in
  its slots, and its cell is given back with no loop over them ([values.md](values.md),
  "Reference counting"). An internal key's slot is past the fields, so a shape with one is freed
  as any.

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
