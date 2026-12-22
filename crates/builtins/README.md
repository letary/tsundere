# Writing a builtin

> Internal to [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library: published only because it needs this crate (`tsundere-builtins`). No stability: anything here may change in any release. Use `tsundere-vm`.

A builtin is a safe Rust function written against the native contract (`tsundere_core::native`) and
nothing else. You do not need to know how the VM counts references, lays out its frames or
unwinds: the types below make the rules hold for you. This crate (`tsundere-builtins`) sees only the
VM's public API, and `unsafe` is forbidden in it (`#![forbid(unsafe_code)]` in `lib.rs`), so the
compiler enforces the contract: there is nothing else to call.

```rust
use tsundere_core::native::{Args, Cx, Handle, Throw};

pub fn name(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw>
```

## The rules

**Values.** A `Handle` is a JS value that owns one reference. `clone()` takes another, dropping
one gives it back, returning one gives it to the VM. There is nothing to release by hand.

**Borrowed: `this` and `args`.** They live in the caller's frame for the whole call, so you can
read them as long as you like, also across `cx.call`. To keep one past the call (in an array you
return, say), `clone()` it. `args.get(i)` reads argument `i`, or undefined when fewer were
passed; there is no `args[i]`. `args.len()` is how many were passed, `args.as_slice()` passes
them all on.

**Owned: everything a `Cx` method returns.** Strings, arrays, objects, the result of a call, the
caught exception.

**Throwing.** Every fallible `Cx` method returns `Result<_, Throw>`; `Throw` means "an exception is
pending in the VM". Propagate it with `?`. Raise your own with
`return Err(cx.type_error("..."))` (also `range_error`, `error(kind, msg)`, `throw(value)`).
Use V8's message when it does not name source text: the test oracle is node. To catch one:

```rust
match cx.call(f, this_arg, &[v]) {
    Ok(r) => ...,
    Err(t) => {
        let e = cx.catch(t); // the thrown value, now yours; the exception is no longer pending
        ...
    }
}
```

Keep a `Throw` only to return it or to `catch` it, and never make two at once: the VM has one
pending exception, so a second raise replaces the first.

**Calling back into JS.** `cx.call(&f, &this_arg, &[a, b, c])?` runs a JS (or native) function to
its end and returns its result. An exception it does not catch comes back as `Err`, so `?` hands it
to the handlers around your caller. Arguments are borrowed (the callee gets its own counts). Calls
nest: the callee may call a builtin that calls back again; once the native stack has grown past the
VM's budget `call` raises JS's stack-overflow RangeError (so do the conversions of values nested
too deep). Check callability where the spec does (`callback` in `lib.rs` raises V8's "number 5 is
not a function").

**Follow the spec's steps, in its order.** A conversion of an object runs its `valueOf` /
`toString` (ToPrimitive), and a property read can run a getter, so the order is observable.
The usual openings are in `lib.rs`: `coercible` (RequireObjectCoercible, "X called on null or
undefined"), `to_object` (ToObject, "Cannot convert undefined or null to object"),
`relative_index` (a negative index counts from the end), `callback`. Then
`cx.length_of_array_like(o)`, `cx.has_index(o, k)`, `cx.get_index(o, k)`, `cx.get(o, "name")`:
they work on any value, with the fast path for an array inside.

**Names.** `cx.get(o, "name")` and `cx.set(o, "name", v)` take the name as text, which is hashed
on every call (a read looks it up, a write interns it). In a loop, intern it once:
`let n = cx.name("lastIndex");` then `cx.get(o, n)`. The names the VM itself knows are constants:
`Name::LENGTH`, `Name::PROTOTYPE`, `Name::NAME`, `Name::MESSAGE`, `Name::TO_STRING`,
`Name::VALUE_OF`.

**Numbers.** The numeric operations more than one part of the engine needs are the VM's, in
`tsundere_core::number`: `to_int32`, `to_integer_or_infinity`, `to_length`, `exponentiate` (`Math.pow`
and `**`), `array_index`. Do not write another. ToUint32 and ToUint16 are ToInt32's bits
(`cx.to_int32(v)? as u32`, `as u16`). White space as StringToNumber and `trim` know it is
`tsundere_core::native::is_space`.

**What the VM cannot represent yet** (an accessor as an array's element, ...): throw
`cx.unsupported("what")`, the TypeError `<what> is not supported by this engine` (a size past the
engine's limits is a RangeError worded the same).
The program goes on only if it catches it: a visible difference, never a behaviour JS does not
have, and never the end of the host's process.

**Do not** keep handles in statics or thread-locals (they outlive the run and the count balance
fails), and do not stash a `CycleGuard`.

## What `Cx` and `Handle` offer

| | |
|---|---|
| make a primitive | `Handle::undefined()`, `null()`, `bool(b)`, `int(i32)`, `integer(i64)` (an index, a length), `number(f64)` (any number; stored as an int32 when it is one), `well_known(WellKnown::Iterator)` (a well-known symbol) |
| make on the heap | `cx.string(&str)`, `cx.string_from(&StrBuf)`, `cx.substring(&s, from, to)`, `cx.latin1_string(len, \|units\| ...)` (a Latin-1 result of known length, written where it lives), `cx.array(Vec<Handle>)`, `cx.object()`, `cx.object_without_prototype()`, `cx.new_instance(&CLASS)` (a constructor's instance), `cx.new_object_from(Intrinsic::...)` (an object of a realm prototype no constructor has: an iterator), `cx.new_instance_with(&CLASS, data)` and `cx.new_object_with(Intrinsic::..., data)` (the same, carrying native data: see below), `cx.iter_result(v, done)` (`{ value, done }`), `cx.new_error(kind, msg)` (not thrown), `cx.function(name, f, length)` (a native function), `cx.function_with(name, f, length, &values)` (one that carries values: they come first in its `args`; a promise's resolving functions) |
| symbols | `cx.symbol(Some(&desc))`, `cx.symbol_description(&s)`, `cx.symbol_string(&s)` (`Symbol(desc)`, what `String(s)` gives), `cx.symbol_for(&key)`, `cx.symbol_key_for(&s)` (the registry) |
| look at a value | `is_undefined`, `is_null`, `is_nullish`, `is_bool`, `is_number`, `is_string`, `is_symbol`, `is_object`, `is_array`, `is_callable`, `is_error` (an error object), `is_builtin` (an object the realm made from a table: a prototype, `Math`, `JSON`); `as_f64`, `as_i32`, `as_bool`, `as_units` (a string's UTF-16 units, borrowed); `to_boolean`, `strict_equals`, `same_value`, `same_value_zero`, `same_value_zero_hash` (a hash: values SameValueZero calls equal hash alike, `Map`'s keys; a string's is 32 bits, kept in the string); `cx.describe(&v)` (V8's "number 5" of "... is not a function"), `cx.object_tag(&o)` (`#<Map>`: an object as V8's messages name it) |
| convert | `cx.to_number`, `to_int32`, `to_integer_or_infinity`, `to_length`, `to_string` (a string handle), `to_property_key` (a string, or a symbol as it is), `to_primitive(&v, Hint::Default)` (ToPrimitive), `ordinary_to_primitive(&o, Hint::String)` (`valueOf` / `toString` in the hint's order), `to_rust_string`, `append_string(&mut StrBuf, &v)` |
| properties | `cx.get(&o, name)`, `cx.set(&o, name, &v)` (a name is `"text"` or a `Name`: `cx.name("text")`, `Name::LENGTH`), `cx.get_key(&o, &key)`, `cx.set_key(&o, &key, &v)` (a key that is a value: `o[key]`, a symbol too), `cx.get_index(&o, k)`, `cx.set_index(&o, k, &v)`, `cx.has_index(&o, k)`, `cx.length_of_array_like(&o)`, `cx.push(&o, &[v])`, `cx.pop(&o)` |
| own properties | `cx.own_keys(&o)` (EnumerableOwnProperties: the names, in JS's order), `cx.own_symbols(&o, enumerable)` (the symbol keys, after the names in JS's order), `cx.has_own(&o, &key)`, `cx.create_data_property(&o, &key, &v)` (CreateDataPropertyOrThrow: defines, never runs a setter; what `JSON.parse` and `Object.fromEntries` do where `cx.set_key` would assign), `cx.delete(&o, &key)` (DeletePropertyOrThrow, as `delete` in strict code; an array's element before its last is a hole: `unsupported`), `cx.define_hidden(&o, name, &v)` (a non-enumerable one: an error's `message`), `cx.own_data(&o, name)` (an own data property, read without running anything), `cx.delete_hidden(&o, name)` (removes one, running nothing), `cx.new_internal_name()?` (a fresh `Name` no program can spell, made at run time; a RangeError past 2^31 - 1 symbols) |
| attributes | `cx.own_property(&o, &key)` ([[GetOwnProperty]]: a `Descriptor`, or `None`), `cx.define_property(&o, &key, &desc, throw)` ([[DefineOwnProperty]] as ValidateAndApplyPropertyDescriptor checks it: whether it was defined, or with `throw` V8's TypeError), `cx.own_property_keys(&o)` (every own key, hidden ones and symbols too), `cx.close(&o, Integrity::Frozen)` (`preventExtensions` / `seal` / `freeze`: `Integrity::NoAdds`, `Sealed`, `Frozen`), `cx.is_closed(&o, level)` (TestIntegrityLevel; `NoAdds`: not extensible), `cx.has_property(&o, &key)` (`in`), `cx.delete_property(&o, &key)` (false for one that is not configurable) |
| prototypes | `cx.prototype_of(&o)` (where the VM's lookup continues: an object's prototype, a primitive's class prototype; `None` for `Object.prototype`, undefined and null), `cx.set_prototype_of(&o, &proto, throw)`, `cx.object_with_prototype(&proto)` (`Object.create`), `cx.class_prototype(&CLASS)`, `cx.ordinary_has_instance(&f, &v)` |
| call | `cx.call(&f, &this, &[args])`, `cx.construct(&f, &[args], &new_target)`, `cx.is_constructor(&v)`, `cx.new_target()` (NewTarget of a constructor's call), `cx.class_constructor(&CLASS)` (the constructor the realm made), `cx.get_with_receiver(&o, &key, &receiver)` (a read whose getter gets `receiver`), `cx.set_with_receiver(&o, &key, &v, &receiver)` (OrdinarySet: whether it was written), `cx.plain_array_species(&o, array)` and `cx.spreadable_is_array()` (whether ArraySpeciesCreate and IsConcatSpreadable can ask nothing), `cx.bind(&f, &this, &[args])` (a bound function), `cx.is_construct()`, `cx.check_stack()` (the stack-overflow RangeError, for a builtin that recurses on its own), `cx.is_native(&f, function)` (whether `f` is the realm's native for that Rust function: a shortcut that is right only while a method is the realm's, `RegExp.prototype.exec`) |
| iterate | `cx.iterate(&iterable, method, \|cx, v\| ...)`: see below; `cx.step_iterator(&it, &next)` (IteratorStepValue of a record a builtin holds), `cx.close_iterator(&it)` and `cx.close_iterator_on_throw(&it, t)` (IteratorClose with a normal and a throw completion) |
| buffers | `cx.array_buffer(&CLASS, len)`, `cx.array_buffer_from(&CLASS, &bytes)`, `cx.array_buffer_len(&b)`, `cx.with_buffer(&b, \|bytes\| ...)` (the bytes, lent to a closure that cannot reach the VM), `cx.typed_array(&CLASS, elem, &buffer, offset, len)`, `cx.typed_array_info(&t)` (its `Elem` and length) |
| exceptions | `cx.throw(v)`, `cx.error(kind, msg)`, `cx.type_error(msg)`, `cx.range_error(msg)`, `cx.catch(t)` |
| strings | `StrBuf` (a builder: `push_str`, `push_units`, `push_unit`; it stops growing at the string length limit, and `string_from` / `append_string` then raise), `cx.cycle_guard(&o)` (join's protection against an array that contains itself) |
| JSON | `JsonWalk::new(gap, plain)` (a `JSON.stringify` call's text, stack and gap), `cx.json_write(&mut walk, &v, JsonVia::Root, steps)` (writes a prepared value: a primitive, a plain object or array walked by the VM, anything else handed back to `steps`, the builtin's `JsonSteps`; `json.rs` is the example), `quote_json(&mut StrBuf, units)` (QuoteJSONString) |

A `Handle` method only reads the value: it never allocates, throws or runs JS. Anything that can
is a `Cx` method.

**Consuming an iterable** (`Array.from`, `Object.fromEntries`, `Object.groupBy`): read the
method (`cx.get_key(items, &Handle::well_known(WellKnown::Iterator))`, once, and raise your own
TypeError when it is not callable), then `cx.iterate(items, method, |cx, v| { ...; Ok(true) })`.
The closure returns `Ok(false)` to stop early (the iterator's `return` is called), and an `Err`
from it closes the iterator before it comes out, as JS's IteratorClose does; a `next` that throws
closes nothing. An array or a string with the realm's iterator is walked by the VM, with no call.
Do not call `next` by hand. A builtin that holds an iterator itself (an iterator helper:
GetIteratorDirect, the iterator and the `next` read from it once) steps it with
`cx.step_iterator`, and closes it with `cx.close_iterator` when it stops early, or with
`cx.close_iterator_on_throw(&it, t)` when an exception is on its way out (IfAbruptCloseIterator:
the exception stays the one raised, whatever `return` does). `iterator_helpers.rs` is the
example.

**State on an object a builtin makes** (an iterator's position) lives in hidden properties
under `Name::internal(i)`: keys no program can spell and no listing shows. Write them with
`cx.define_hidden`, read them with `cx.own_data` (an inherited one does not count, which is the
brand check). `iterator.rs` is the example.

**Native data**: state that is no JS value (a `Map`'s table, a date's time value, a promise's
reactions) is any Rust value an object carries: `cx.new_instance_with(&CLASS, data)` makes the
instance (a subclass's when `new` named one), `cx.new_object_with(Intrinsic::..., data)` an
object of a prototype no constructor has. `cx.with_data(&o, |d: &mut T| ...)` borrows it; `None`
when `o` carries no `T`, which is the brand check. The closure gets no `Cx`: nothing can run JS
or reach the data again while it is borrowed. So a method that calls back (`forEach`) takes what
it needs out of the data (clones of handles), lets the borrow go, calls, and borrows again; and
a handle the data lets go of is best returned and dropped after the borrow (dropping one inside
is sound, but whatever it frees is freed there). The data is dropped with its object. `map.rs`,
`date.rs` and `promise.rs` are the examples. The data of a map, a set and their iterators is the
VM's own (`tsundere_core::native::collection`: the table, `MapData`, `SetData`, `MapIterator`,
`SetIterator`), because the interpreter reads it too: a `get` or `has` call and a `for..of` step
take the table where the builtin would, while the method is the one the realm made (its function
object, which the realm marks by its name: `Map.prototype.get` and `has`, `Set.prototype.has`,
the iterators' `next`). Such a method answers exactly what that read answers.

## A complete example

`Array.prototype.some` (the registered one, in `array_search.rs`, shares this loop with `every`):

```rust
/// `some(callbackfn, thisArg)`: whether `callbackfn(element, index, o)` is truthy for an element.
pub fn some(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "Array.prototype.some")?; // 1. ToObject(this)
    let len = cx.length_of_array_like(o)?; //                  2. LengthOfArrayLike(O)
    let f = callback(cx, args.get(0))?; //                     3. IsCallable(callbackfn)
    let this_arg = args.get(1);
    for k in 0..len {
        if cx.has_index(o, k)? {
            let v = cx.get_index(o, k)?;
            if cx.call(f, this_arg, &[v, Handle::integer(k as i64), o.clone()])?.to_boolean() {
                return Ok(Handle::bool(true));
            }
        }
    }
    Ok(Handle::bool(false))
}
```

## Registering it

One line in its object's table (`array.rs`):

```rust
pub const PROTOTYPE: Table = Table {
    methods: &[
        ...
        ("some", some, 1), // name, function, `length`
    ],
    ..Table::EMPTY
};
```

The third field is the function's `length`: the parameters the spec lists before the optional
ones. A number-valued property goes in `numbers` (`("PI", core::f64::consts::PI)`), a
string-valued one in `strings` (`("name", "TypeError")`), one whose value is a well-known symbol
in `symbols`, a second name for a method, the same function object, in `aliases`
(`("@@iterator", "values")`), an accessor with a getter only in `getters` (`("size", size)`: the
function is named `get size`), and one with both halves in `accessors` (`("constructor", get,
set)`: `get constructor`, `set constructor`). A name `@@iterator` (`@@toStringTag`, `@@hasInstance`,
`@@toPrimitive`, `@@match`, `@@matchAll`, `@@replace`, `@@search`, `@@split`) is the property
under that well-known symbol; a function there is named `[Symbol.iterator]`, and
`@@toStringTag`, `@@hasInstance` and `@@toPrimitive` are read-only, as in JS.

The tables reach the VM as data: `REALM` in `lib.rs` is what the embedder passes to `Vm::new`, and
its global names are what the embedder gives the compiler (`REALM.global_names()`), which resolves
them to the first module slots. The VM makes the objects (`tsundere_core`'s `realm.rs`). A new global is a
line in `GLOBALS`:

- `Global::Function(name, f, length)`, `Global::Object(name, &TABLE)` (`Math`, `console`),
  `Global::Number(name, value)` (`NaN`, `Infinity`);
- `Global::Hidden("%Name%", &CLASS)`: a class no program names, made as `Class` is
  (%TypedArray%: its binding's name is no identifier, and the global object has no property
  for it);
- `Global::Class(&CLASS)`: a constructor with a prototype made from a table. The error
  constructors are the example (`error.rs`):

```rust
pub static TYPE_ERROR: Class = Class {
    name: "TypeError",
    constructor: type_error,     // makes its instance with `cx.new_instance(&TYPE_ERROR)`
    length: 1,
    prototype: &TYPE_ERROR_PROTOTYPE, // a Table
    statics: &Table::EMPTY,      // the constructor's own (hidden) properties (`Array.isArray`, `Number.isInteger`), a Table
    extends: Some(Intrinsic::ErrorPrototype(ErrorKind::Error)), // the prototype's prototype
    intrinsic: Some(Intrinsic::ErrorPrototype(ErrorKind::Type)), // the VM raises these too
};
```

A class is a `static` (the VM finds its prototype by the class's address). `Array` and `Object`
are classes (`array.rs`, `object.rs`; `Object`'s prototype is `Intrinsic::ObjectPrototype`, the
root every other object and prototype inherits from); so are `String`, `Number` and `Boolean`,
whose prototypes are the intrinsics a primitive receiver reads its methods from (they answer
"", 0 and false to their own methods, being wrappers in JS): their constructors called without
`new` convert (`String(x)`), and with `new` make a wrapper object (`cx.is_construct()`,
`wrapper.rs`). `Map`, `Set`, `WeakMap`, `WeakSet`, `Date`, `Promise` and `DataView` are
classes whose instances carry native data. Every builtin prototype but `Function.prototype`, the
iterators' prototypes and %TypedArray%.prototype (which no constructor has: the typed arrays'
classes `extends` it) is carried by its class; `REALM.prototypes` holds those. %IteratorPrototype%
is one of them, made before the iterators' prototypes that inherit from it, and the `Iterator`
class takes it as its prototype (`intrinsic: Some(Intrinsic::IteratorPrototype)`: a class whose
intrinsic is made already takes that object; so does %TypedArray%, whose prototype the typed
arrays' classes `extends`). A class whose prototype `extends` the intrinsic of a class made
before it has its constructor inherit from that one (`TypeError` from `Error`, `Int8Array` from
%TypedArray%).

The VM gives a class's prototype a `constructor` (the class) and its constructor the statics as
own properties; none of a table's properties is enumerable (`Object.keys(Math)` and
`Object.keys(Array)` are empty, `Array.hasOwnProperty("isArray")` is true). A property a builtin
adds with `cx.set` is enumerable, as an assignment is in JS; `cx.define_hidden` adds one that is
not.

## Testing it

1. Add a case: `tests/cases/builtin-<object>-<topic>.js` (at the repository root), printing
   results with `print(...)`.
   Cover the edges the spec's steps produce: missing and extra arguments, negative, fractional,
   NaN and infinite positions, `-0` (`1 / x`), empty receivers, a callback that is not callable,
   one that throws (caught outside), `this` undefined (call an extracted method: `const f =
   [].some; f()`), and array-likes (`{ length: 2, some: [].some }`).
2. `bun tests/run.ts --bless builtin-<object>`: node runs the case and writes the expected `.out`.
3. `bun tests/run.ts builtin-<object>`: every executor must agree with node, and the `stats` ones
   also check that every count balances (`0 live`), including when an exception passes through
   your builtin.

What is not supported yet stays in the case with `// @skip: <reason>` on its first line; it is
the bug report.

Where an answer is the implementation's to choose (a number's digits in another radix, the last
bit of `Math.exp`), node's is the one to give: test it against node on thousands of random
inputs before trusting it (`number_format.rs` and `fdlibm.rs` were), and keep a sample as a case
(`builtin-*-sample`).

## Where the builtins knowingly differ from node

Deliberate limits, each with a skip-marked case where node's answer can be shown:

- `console` prints a value as node's inspector does (`inspect.rs`, `builtin-console-inspect`),
  except for what that file's header leaves out: `[util.inspect.custom]`, the previews of
  iterators (`[Map Entries]`), `%o`'s hidden entries of functions and typed arrays, and a wide
  character's width. A thrown error's `stack` is frames only in this engine, so the inspector
  puts its `name: message` first (`builtin-console-errors`).
- There is no locale data, as in an engine without `Intl` (QuickJS): `toLocaleLowerCase` and
  `toLocaleUpperCase` are the plain case mappings, `Number.prototype.toLocaleString` gives
  `toString`'s text (node groups digits by the machine's locale:
  `builtin-number-to-locale-string`), and `Array.prototype.toLocaleString` passes no arguments to
  the elements' `toLocaleString`. `normalize` is ICU4X's normalizer (`icu_normalizer`, 132 KB of
  binary), the same as node's on 24,000 random strings.
- `localeCompare` compares code units: there is no locale data. It agrees with node's collation
  on strings of one case and script only.
- `Math.sin` and `Math.cos` are fdlibm's; V8 builds glibc's, and about 1 argument in 150 differs
  in the last bit (`builtin-math-trig-last-bit`). Every other `Math` function is V8's to the bit.
- `Math.random` starts from a fixed seed, so every run draws the same sequence.
- `Number.parseInt` and `Number.parseFloat` behave as the globals but are other function objects
  (`builtin-global-parse-identity`).
- Wrapper objects (`new Number(1)`, `Object("a")`, `Object(Symbol())`) carry their primitive as
  native data (`wrapper.rs`); `JSON.stringify` and `Object.prototype.toString` see through them.
  A String wrapper has no index properties yet (`builtin-string-wrapper`). An `Array.prototype`
  method called on a primitive hands its wrapper to the callbacks and returns or writes the
  wrapper, but reads a string's units from the string itself (`this_object` in `lib.rs`).
- `Date`'s local time is UTC: no host supplies a time zone yet (`date_time::zone_offset` is where
  one goes), so the local getters and setters are the UTC ones and `toString` ends with
  `GMT+0000 (Coordinated Universal Time)`. There is no locale data: `toLocaleString`,
  `toLocaleDateString` and `toLocaleTimeString` give `toString`'s, `toDateString`'s and
  `toTimeString`'s text. `Date.parse` takes the ISO format and what `toString` and `toUTCString`
  write, and gives NaN for anything else (V8's fallback parser takes `1970/01/01`, `Jan 1 1970`
  and more: `builtin-date-parse-legacy`). The cases that print local time set the zone
  (`// @env: TZ=UTC`).
- A `WeakMap` keeps its entries on its keys (`weak.rs`), any kind of object (an array, a typed
  array, a proxy: `builtin-weakmap-keys`), and an entry whose value holds its key is a cycle the
  counts do not free. A symbol no registry made is a key too, kept in the collection's own list.
  The other limits are the design's, documented there.
- A receiver that is not the method's kind of object is named as V8 names it when its
  constructor is a data property up its chain (`#<Map>`, `#<Object>`); V8 names an iterator by
  its tag (`[object Set Iterator]`), this engine `#<Object>` (`builtin-map-iterator-receiver`).

- An array is frozen, sealed or made non-extensible whole (`arr-frozen`); its `length` alone
  made read-only, an element given other attributes than writable, enumerable and configurable,
  and an accessor as an element are each a TypeError that says so (`obj-freeze-array`,
  `unsupported-array-element`). One write or `length` that adds more than 2^24 holes is a
  RangeError (`unsupported-array-sparse`). `Reflect.set` answers false, with the target as its receiver,
  only where the property itself refuses the write; with another receiver it is OrdinarySet to
  the letter (`Cx::set_with_receiver`). V8's messages that quote a
  function's source show the engine's fixed text for it. A typed array that is not extensible
  counts as sealed, as V8 has it (the spec makes its elements configurable).
- Where V8 departs from the spec, the builtins follow the spec: a spread runs the getters of
  the string keys before the symbols' (V8 in the order they were added), an exhausted array
  iterator does not read its array-like's `length` again, `Object.fromEntries` does not close
  an iterator whose `next` threw, `RegExp.prototype[Symbol.replace]` reads `flags` (V8 reads
  `global` and `unicode`), `take` / `drop` refuse a finite limit past 2^53 - 1 (a RangeError
  the current spec has and node 24 not yet), a `Date` setter reads the time value before it
  converts its arguments (`builtin-date-setter-order`), and `split`, `replace`, `match` & co. ask
  only an object argument for its `[Symbol.split]` & co., not a primitive's prototype
  (`builtin-string-symbol-primitive`), `Promise.try` returns a promise of `this` that its
  callback returns as it is (test262 since 2026; node 24 wraps it), and `Error.prototype.stack`
  is an accessor that gives an error's `name: message` (V8 gives each error an own `stack`
  with its frames: `exc-error-stack-accessor`). So does the matcher: V8 starts a search with `u` or `v`
  inside a surrogate pair when its pattern begins with an assertion (`/\B/gu`), does not match
  U+212A with `\p{ASCII}` nor U+1E9E with `[\q{ß}]` under `/vi` (CharacterSetMatcher
  canonicalizes the set's characters too), and folds case without `u`'s rules in a modifier
  group (`/(?i:ſ)/u` does not match `s`). The cases leave those out.
- Regular expressions: the matcher (`crates/regexp`, behind `regexp_engine.rs`) ends a search
  that backtracks too long or too deep with an `Error` (`regexp-too-complex`), where V8 runs on,
  and refuses a pattern nested deeper than 256 groups; V8's messages for a pattern it rejects are
  replaced by the matcher's after V8's prefix (`Invalid regular expression: /(/: ...`). No legacy
  statics (`RegExp.$1`, `RegExp.lastMatch`), no `RegExp.escape`.

Not built: the Annex B aliases (`trimLeft`, `trimRight`) and HTML
methods, the `console` methods other than the five, the iterator helpers of the proposals not
in the language yet (`Iterator.concat`, `zip`, `chunks`, `windows`, `includes`, `join`), `Intl`
and the locale forms of `Date`'s texts, `Array.prototype[Symbol.unscopables]`. `eval` is a
function that gives back what is no string and refuses a string, as `Function(text)` does.
The constructors have their `get [Symbol.species]`; the typed arrays' `slice`, `map`, `filter`
and `subarray`, `ArrayBuffer.prototype.slice`, RegExp's `[Symbol.split]` and
`[Symbol.matchAll]` and a promise's `then` and `finally` consult it (SpeciesConstructor,
`species_constructor` in `lib.rs`), and so do the `Array.prototype` methods that make an array
(ArraySpeciesCreate, `array_species_create` in `array.rs`, which asks nothing of a plain array
while no program has touched `Symbol.species`: `Cx::plain_array_species`); `concat` reads
`[Symbol.isConcatSpreadable]` once a program has given one (`Cx::spreadable_is_array`).
